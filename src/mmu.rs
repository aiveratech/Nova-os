//! Minimal identity-mapped AArch64 EL1 MMU setup for QEMU virt.
//! Uses a 39-bit VA space, 4 KiB pages and 2 MiB L2 blocks.
use core::arch::asm;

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
struct Table([u64; ENTRIES]);

static mut L1: Table = Table([0; ENTRIES]);
static mut DEVICE_L2: Table = Table([0; ENTRIES]);
static mut RAM_L2: Table = Table([0; ENTRIES]);
static mut RAM_L3: Table = Table([0; ENTRIES]);

/// Construct identity mappings for QEMU virt and enable EL1 stage-1 translation.
/// This is an initial board-specific map, not yet a general device-tree mapper.
pub unsafe fn enable(ram_base: u64, ram_size: u64) -> bool {
    let l1 = core::ptr::addr_of_mut!(L1.0) as *mut u64;
    let device_l2 = core::ptr::addr_of_mut!(DEVICE_L2.0) as *mut u64;
    let ram_l2 = core::ptr::addr_of_mut!(RAM_L2.0) as *mut u64;
    let ram_l3 = core::ptr::addr_of_mut!(RAM_L3.0) as *mut u64;

    for i in 0..ENTRIES {
        core::ptr::write_volatile(l1.add(i), 0);
        core::ptr::write_volatile(device_l2.add(i), 0);
        core::ptr::write_volatile(ram_l2.add(i), 0);
        core::ptr::write_volatile(ram_l3.add(i), 0);
    }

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

    // Split the first 2 MiB RAM block into 512 independently mapped 4 KiB pages.
    core::ptr::write_volatile(
        ram_l2,
        (ram_l3 as u64 & 0x0000_ffff_ffff_f000) | TABLE_DESC,
    );
    for page in 0..ENTRIES {
        let address = ram_base + (page as u64) * PAGE_SIZE;
        let descriptor = (address & 0x0000_ffff_ffff_f000)
            | 0b11 | (ATTR_NORMAL << 2) | ACCESS_FLAG | INNER_SHAREABLE;
        core::ptr::write_volatile(ram_l3.add(page), descriptor);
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


/// Map one 4 KiB page inside the bootstrap RAM window.
/// This first-stage API deliberately rejects addresses outside the prebuilt L3 table.
pub fn map_page(virtual_address: u64, physical_address: u64, writable: bool, executable: bool) -> bool {
    if virtual_address % PAGE_SIZE != 0 || physical_address % PAGE_SIZE != 0
        || physical_address >= (1u64 << 40)
    { return false; }
    let l1_index = ((virtual_address >> 30) & 0x1ff) as usize;
    let l2_index = ((virtual_address >> 21) & 0x1ff) as usize;
    let l3_index = ((virtual_address >> 12) & 0x1ff) as usize;
    unsafe {
        let l1 = core::ptr::addr_of!(L1.0) as *const u64;
        let l1_desc = core::ptr::read_volatile(l1.add(l1_index));
        if (l1_desc & 0b11) != TABLE_DESC { return false; }
        let l2 = (l1_desc & 0x0000_ffff_ffff_f000) as *const u64;
        let l2_desc = core::ptr::read_volatile(l2.add(l2_index));
        if (l2_desc & 0b11) != TABLE_DESC { return false; }
        let l3 = (l2_desc & 0x0000_ffff_ffff_f000) as *mut u64;
        if l3 != (core::ptr::addr_of!(RAM_L3.0) as *mut u64) { return false; }
        let mut descriptor = (physical_address & 0x0000_ffff_ffff_f000)
            | 0b11 | (ATTR_NORMAL << 2) | ACCESS_FLAG | INNER_SHAREABLE;
        if !writable { descriptor |= 1 << 7; }
        if !executable { descriptor |= (1 << 53) | (1 << 54); }
        core::ptr::write_volatile(l3.add(l3_index), descriptor);
        invalidate_page(virtual_address);
    }
    true
}

/// Remove one 4 KiB mapping from the bootstrap RAM window.
pub fn unmap_page(virtual_address: u64) -> bool {
    if virtual_address % PAGE_SIZE != 0 { return false; }
    let l1_index = ((virtual_address >> 30) & 0x1ff) as usize;
    let l2_index = ((virtual_address >> 21) & 0x1ff) as usize;
    let l3_index = ((virtual_address >> 12) & 0x1ff) as usize;
    unsafe {
        let l1 = core::ptr::addr_of!(L1.0) as *const u64;
        let l1_desc = core::ptr::read_volatile(l1.add(l1_index));
        if (l1_desc & 0b11) != TABLE_DESC { return false; }
        let l2 = (l1_desc & 0x0000_ffff_ffff_f000) as *const u64;
        let l2_desc = core::ptr::read_volatile(l2.add(l2_index));
        if (l2_desc & 0b11) != TABLE_DESC { return false; }
        let l3 = (l2_desc & 0x0000_ffff_ffff_f000) as *mut u64;
        if l3 != (core::ptr::addr_of!(RAM_L3.0) as *mut u64) { return false; }
        core::ptr::write_volatile(l3.add(l3_index), 0);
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
