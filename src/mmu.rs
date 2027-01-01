//! Minimal identity-mapped AArch64 EL1 MMU setup for QEMU virt.
//! Uses a 39-bit VA space, 4 KiB pages and 2 MiB L2 blocks.
use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};

const ENTRIES: usize = 512;
const PAGE_SIZE: u64 = 4096;
const BLOCK_SIZE: u64 = 2 * 1024 * 1024;
const UART_BASE: u64 = 0x0900_0000;
const TABLE_DESC: u64 = 0b11;
const BLOCK_DESC: u64 = 0b01;
const ATTR_DEVICE: u64 = 0;
const ATTR_NORMAL: u64 = 1;
const ACCESS_FLAG: u64 = 1 << 10;
const INNER_SHAREABLE: u64 = 0b11 << 8;

#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct Table([u64; ENTRIES]);

const EMPTY_TABLE: Table = Table([0; ENTRIES]);
const L3_TABLE_COUNT: usize = 64;

static mut L1: Table = EMPTY_TABLE;
static mut DEVICE_L2: Table = EMPTY_TABLE;
static mut RAM_L2: Table = EMPTY_TABLE;
static mut L3_POOL: [Table; L3_TABLE_COUNT] = [EMPTY_TABLE; L3_TABLE_COUNT];
static mut L3_USED: [bool; L3_TABLE_COUNT] = [false; L3_TABLE_COUNT];
static mut RAM_BASE: u64 = 0;
static mut RAM_END: u64 = 0;
static MMU_LOCK: AtomicBool = AtomicBool::new(false);
struct MmuGuard;
impl Drop for MmuGuard { fn drop(&mut self) { MMU_LOCK.store(false, Ordering::Release); } }
fn lock_mmu() -> MmuGuard {
    while MMU_LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    MmuGuard
}

/// Construct identity mappings for QEMU virt and enable EL1 stage-1 translation.
/// This is an initial board-specific map, not yet a general device-tree mapper.
pub unsafe fn enable(ram_base: u64, ram_size: u64) -> bool {
    let _guard = lock_mmu();
    let l1 = core::ptr::addr_of_mut!(L1.0) as *mut u64;
    let device_l2 = core::ptr::addr_of_mut!(DEVICE_L2.0) as *mut u64;
    let ram_l2 = core::ptr::addr_of_mut!(RAM_L2.0) as *mut u64;
    let l3_pool = core::ptr::addr_of_mut!(L3_POOL) as *mut Table;
    let l3_used = core::ptr::addr_of_mut!(L3_USED) as *mut bool;
    core::ptr::write_volatile(core::ptr::addr_of_mut!(RAM_BASE), ram_base);
    core::ptr::write_volatile(core::ptr::addr_of_mut!(RAM_END), ram_base.saturating_add(ram_size));

    for i in 0..ENTRIES {
        core::ptr::write_volatile(l1.add(i), 0);
        core::ptr::write_volatile(device_l2.add(i), 0);
        core::ptr::write_volatile(ram_l2.add(i), 0);
        for table_index in 0..L3_TABLE_COUNT {
            let table = core::ptr::addr_of_mut!((*l3_pool.add(table_index)).0) as *mut u64;
            core::ptr::write_volatile(table.add(i), 0);
        }
    }
    for i in 0..L3_TABLE_COUNT { core::ptr::write_volatile(l3_used.add(i), false); }

    if ram_size == 0 || ram_base % BLOCK_SIZE != 0 || ram_size % BLOCK_SIZE != 0 {
        return false;
    }
    let Some(ram_end) = ram_base.checked_add(ram_size) else { return false; };
    let device_l1_index = ((UART_BASE >> 30) & 0x1ff) as usize;
    let ram_l1_index = ((ram_base >> 30) & 0x1ff) as usize;
    let end_l1_index = (((ram_end - 1) >> 30) & 0x1ff) as usize;
    if device_l1_index == ram_l1_index || ram_l1_index != end_l1_index {
        return false;
    }

    core::ptr::write_volatile(
        l1.add(device_l1_index),
        (device_l2 as u64 & 0x0000_ffff_ffff_f000) | TABLE_DESC,
    );
    core::ptr::write_volatile(
        l1.add(ram_l1_index),
        (ram_l2 as u64 & 0x0000_ffff_ffff_f000) | TABLE_DESC,
    );

    let device_index = ((UART_BASE >> 21) & 0x1ff) as usize;
    let device_address = UART_BASE & !(BLOCK_SIZE - 1);
    let device_descriptor = (device_address & 0x0000_ffff_ffe0_0000)
        | BLOCK_DESC | (ATTR_DEVICE << 2) | ACCESS_FLAG;
    core::ptr::write_volatile(device_l2.add(device_index), device_descriptor);
    let gic_index = ((0x0800_0000u64 >> 21) & 0x1ff) as usize;
    let gic_desc = 0x0800_0000u64 | BLOCK_DESC | (ATTR_DEVICE << 2) | ACCESS_FLAG;
    core::ptr::write_volatile(device_l2.add(gic_index), gic_desc);

    let ram_blocks = (ram_size / BLOCK_SIZE) as usize;
    if ram_blocks > ENTRIES {
        return false;
    }
    for i in 0..ram_blocks {
        let address = ram_base + (i as u64) * BLOCK_SIZE;
        let descriptor = (address & 0x0000_ffff_ffe0_0000)
            | BLOCK_DESC | (ATTR_NORMAL << 2) | ACCESS_FLAG | INNER_SHAREABLE;
        core::ptr::write_volatile(ram_l2.add(i), descriptor);
    }

    // Keep the first RAM block page-granular; additional blocks are split on demand.
    let first_l3 = core::ptr::addr_of_mut!((*l3_pool).0) as *mut u64;
    core::ptr::write_volatile(l3_used, true);
    core::ptr::write_volatile(ram_l2, (first_l3 as u64 & 0x0000_ffff_ffff_f000) | TABLE_DESC);
    for page in 0..ENTRIES {
        let address = ram_base + (page as u64) * PAGE_SIZE;
        let descriptor = (address & 0x0000_ffff_ffff_f000)
            | 0b11 | (ATTR_NORMAL << 2) | ACCESS_FLAG | INNER_SHAREABLE;
        core::ptr::write_volatile(first_l3.add(page), descriptor);
    }

    // Attr0: Device-nGnRnE (0x00); Attr1: Normal WB/RA/WA (0xFF).
    let mair: u64 = 0x0000_0000_0000_ff00;
    // 39-bit TTBR0 VA, 4 KiB granule, inner-shareable WB caches, 40-bit PA.
    let tcr: u64 = 25 | (1 << 8) | (1 << 10) | (0b11 << 12) | (0b010 << 32);
    let ttbr0 = l1 as u64;

    asm!(
        "dsb sy",
        "msr MAIR_EL1, {mair}",
        "msr TCR_EL1, {tcr}",
        "msr TTBR0_EL1, {ttbr0}",
        "isb",
        "tlbi vmalle1",
        "dsb sy",
        "isb",
        "mrs x9, SCTLR_EL1",
        "orr x9, x9, #1",
        "msr SCTLR_EL1, x9",
        "isb",
        mair = in(reg) mair,
        tcr = in(reg) tcr,
        ttbr0 = in(reg) ttbr0,
        out("x9") _,
        options(nostack),
    );

    let sctlr: u64;
    asm!("mrs {}, SCTLR_EL1", out(reg) sctlr, options(nomem, nostack, preserves_flags));
    (sctlr & 1) != 0
}


/// Resolve a virtual address through the active bootstrap tables.
/// The current mapper uses 2 MiB L2 block descriptors only.
pub fn translate(virtual_address: u64) -> Option<u64> {
    let _guard = lock_mmu();
    let l1_index = ((virtual_address >> 30) & 0x1ff) as usize;
    let l2_index = ((virtual_address >> 21) & 0x1ff) as usize;
    unsafe {
        let l1 = core::ptr::addr_of!(L1.0) as *const u64;
        let l1_desc = core::ptr::read_volatile(l1.add(l1_index));
        if (l1_desc & 0b11) != TABLE_DESC { return None; }

        let l2_table = (l1_desc & 0x0000_ffff_ffff_f000) as *const u64;
        let l2_desc = core::ptr::read_volatile(l2_table.add(l2_index));
        match l2_desc & 0b11 {
            BLOCK_DESC => {
                let physical_base = l2_desc & 0x0000_ffff_ffe0_0000;
                Some(physical_base | (virtual_address & (BLOCK_SIZE - 1)))
            }
            TABLE_DESC => {
                let l3_table = (l2_desc & 0x0000_ffff_ffff_f000) as *const u64;
                let l3_index = ((virtual_address >> 12) & 0x1ff) as usize;
                let l3_desc = core::ptr::read_volatile(l3_table.add(l3_index));
                if (l3_desc & 0b11) != 0b11 { return None; }
                let physical_base = l3_desc & 0x0000_ffff_ffff_f000;
                Some(physical_base | (virtual_address & (PAGE_SIZE - 1)))
            }
            _ => None,
        }
    }
}


/// Find or create an L3 table for a RAM virtual address.
/// A 2 MiB block is split while preserving its memory attributes.
unsafe fn l3_table_for(virtual_address: u64) -> Option<*mut u64> {
    let ram_base = core::ptr::read_volatile(core::ptr::addr_of!(RAM_BASE));
    let ram_end = core::ptr::read_volatile(core::ptr::addr_of!(RAM_END));
    if virtual_address < ram_base || virtual_address >= ram_end { return None; }
    let l1_index = ((virtual_address >> 30) & 0x1ff) as usize;
    let l2_index = ((virtual_address >> 21) & 0x1ff) as usize;
    let l1 = core::ptr::addr_of!(L1.0) as *const u64;
    let l1_desc = core::ptr::read_volatile(l1.add(l1_index));
    if (l1_desc & 0b11) != TABLE_DESC { return None; }
    let l2 = (l1_desc & 0x0000_ffff_ffff_f000) as *mut u64;
    let l2_desc = core::ptr::read_volatile(l2.add(l2_index));
    if (l2_desc & 0b11) == TABLE_DESC {
        let table_address = l2_desc & 0x0000_ffff_ffff_f000;
        let pool = core::ptr::addr_of_mut!(L3_POOL) as *mut Table;
        for i in 0..L3_TABLE_COUNT {
            let candidate = core::ptr::addr_of_mut!((*pool.add(i)).0) as *mut u64;
            if candidate as u64 == table_address { return Some(candidate); }
        }
        return None;
    }
    if (l2_desc & 0b11) != BLOCK_DESC { return None; }
    let used = core::ptr::addr_of_mut!(L3_USED) as *mut bool;
    let pool = core::ptr::addr_of_mut!(L3_POOL) as *mut Table;
    let mut slot = None;
    for i in 0..L3_TABLE_COUNT {
        if !core::ptr::read_volatile(used.add(i)) { slot = Some(i); break; }
    }
    let index = slot?;
    let table = core::ptr::addr_of_mut!((*pool.add(index)).0) as *mut u64;
    let block_base = l2_desc & 0x0000_ffff_ffe0_0000;
    let attributes = (l2_desc & 0x0000_0000_0000_0fff) | (l2_desc & ((1u64 << 53) | (1u64 << 54)));
    for page in 0..ENTRIES {
        let physical = block_base + (page as u64) * PAGE_SIZE;
        core::ptr::write_volatile(table.add(page), (physical & 0x0000_ffff_ffff_f000) | attributes | TABLE_DESC);
    }
    core::ptr::write_volatile(used.add(index), true);
    core::ptr::write_volatile(l2.add(l2_index), (table as u64 & 0x0000_ffff_ffff_f000) | TABLE_DESC);
    Some(table)
}

/// Map a 4 KiB RAM virtual page to a physical page.
pub fn map_page(virtual_address: u64, physical_address: u64, writable: bool, executable: bool) -> bool {
    let _guard = lock_mmu();
    if virtual_address % PAGE_SIZE != 0 || physical_address % PAGE_SIZE != 0
        || virtual_address >= (1u64 << 39) || physical_address >= (1u64 << 40)
    { return false; }
    unsafe {
        let ram_base = core::ptr::read_volatile(core::ptr::addr_of!(RAM_BASE));
        let ram_end = core::ptr::read_volatile(core::ptr::addr_of!(RAM_END));
        let Some(physical_end) = physical_address.checked_add(PAGE_SIZE) else { return false; };
        if physical_address < ram_base || physical_end > ram_end { return false; }
        let Some(table) = l3_table_for(virtual_address) else { return false; };
        let index = ((virtual_address >> 12) & 0x1ff) as usize;
        let mut descriptor = (physical_address & 0x0000_ffff_ffff_f000)
            | 0b11 | (ATTR_NORMAL << 2) | ACCESS_FLAG | INNER_SHAREABLE;
        if !writable { descriptor |= 1 << 7; }
        if !executable { descriptor |= (1 << 53) | (1 << 54); }
        core::ptr::write_volatile(table.add(index), descriptor);
        invalidate_page(virtual_address);
    }
    true
}


/// Map a 4 KiB RAM virtual page for EL0 sandbox execution.
/// PXN is always set so EL1 cannot execute user memory.
pub fn map_user_page(virtual_address: u64, physical_address: u64, writable: bool, executable: bool) -> bool {
    let _guard = lock_mmu();
    if virtual_address % PAGE_SIZE != 0 || physical_address % PAGE_SIZE != 0
        || virtual_address >= (1u64 << 39) || physical_address >= (1u64 << 40)
    { return false; }
    unsafe {
        let ram_base = core::ptr::read_volatile(core::ptr::addr_of!(RAM_BASE));
        let ram_end = core::ptr::read_volatile(core::ptr::addr_of!(RAM_END));
        let Some(physical_end) = physical_address.checked_add(PAGE_SIZE) else { return false; };
        if physical_address < ram_base || physical_end > ram_end { return false; }
        let Some(table) = l3_table_for(virtual_address) else { return false; };
        let index = ((virtual_address >> 12) & 0x1ff) as usize;
        let mut descriptor = (physical_address & 0x0000_ffff_ffff_f000)
            | 0b11 | (ATTR_NORMAL << 2) | ACCESS_FLAG | INNER_SHAREABLE
            | (1 << 6)   // AP[1]=1: EL0 accessible
            | (1 << 53); // PXN=1: EL1 execute-never
        if !writable { descriptor |= 1 << 7; }      // AP[2]=1: read-only
        if !executable { descriptor |= 1 << 54; }   // UXN=1: EL0 execute-never
        core::ptr::write_volatile(table.add(index), descriptor);
        invalidate_page(virtual_address);
    }
    true
}

/// Remove a 4 KiB RAM virtual mapping. The empty L3 table remains reserved for reuse.
pub fn unmap_page(virtual_address: u64) -> bool {
    let _guard = lock_mmu();
    if virtual_address % PAGE_SIZE != 0 || virtual_address >= (1u64 << 39) { return false; }
    unsafe {
        let Some(table) = l3_table_for(virtual_address) else { return false; };
        let index = ((virtual_address >> 12) & 0x1ff) as usize;
        core::ptr::write_volatile(table.add(index), 0);
        invalidate_page(virtual_address);
    }
    true
}

fn invalidate_page(virtual_address: u64) {
    unsafe {
        let operand = virtual_address >> 12;
        asm!(
            "dsb ishst",
            "tlbi vae1is, {address}",
            "dsb ish",
            "isb",
            address = in(reg) operand,
            options(nostack),
        );
    }
}

/// Check whether a virtual address resolves to the same physical address.
pub fn is_identity_mapped(address: u64) -> bool {
    translate(address) == Some(address)
}

/// Read the architectural SCTLR_EL1.M bit after activation.
pub fn is_enabled() -> bool {
    let sctlr: u64;
    unsafe {
        asm!("mrs {}, SCTLR_EL1", out(reg) sctlr, options(nomem, nostack, preserves_flags));
    }
    (sctlr & 1) != 0
}

/// Return physical address of the bootstrap L1 table (ASID 0).
pub fn bootstrap_l1_pa() -> u64 {
    unsafe { core::ptr::addr_of!(L1.0) as u64 }
}
