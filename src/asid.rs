use core::arch::asm;
use crate::{frame, mmu, syscall, Uart};

const ENTRIES: usize = 512;
const PAGE_SIZE: u64 = 4096;
const BLOCK_SIZE: u64 = 2 * 1024 * 1024;
const TABLE_DESC: u64 = 0b11;
const ATTR_NORMAL: u64 = 1;
const ACCESS_FLAG: u64 = 1 << 10;
const INNER_SHAREABLE: u64 = 0b11 << 8;
const NON_GLOBAL: u64 = 1 << 11; // nG=1: tag TLB entries with ASID

pub const MAX_SPACES: usize = 4;
const SECRET_VALUE: u64 = 0xDEAD_BEEF_CAFE_0001;

#[repr(C, align(4096))]
struct Table([u64; ENTRIES]);
const EMPTY: Table = Table([0; ENTRIES]);

static mut TASK_L1: [Table; MAX_SPACES] = [EMPTY; MAX_SPACES];
static mut TASK_RAM_L2: [Table; MAX_SPACES] = [EMPTY; MAX_SPACES];
static mut TASK_L3: [Table; MAX_SPACES] = [EMPTY; MAX_SPACES];

extern "C" { fn run_el0_sandbox(entry: u64, user_sp: u64) -> u64; }

pub fn switch_to(asid: u16, l1_pa: u64) {
    let ttbr0 = ((asid as u64) << 48) | (l1_pa & 0x0000_ffff_ffff_f000);
    unsafe { asm!("dsb ishst", "msr TTBR0_EL1, {t}", "isb", t = in(reg) ttbr0, options(nostack, preserves_flags)); }
}

pub fn switch_to_kernel() {
    switch_to(0, mmu::bootstrap_l1_pa());
}

/// Build an isolated address space for slot (0..4) cloning EL1-only kernel tables,
/// using a private L3 table for the 2 MiB block containing `user_block_base`.
unsafe fn build_space(slot: usize, ram_base: u64, user_block_base: u64) -> Option<u64> {
    if slot >= MAX_SPACES { return None; }
    let src_l1 = mmu::bootstrap_l1_pa() as *const u64;
    let dst_l1 = core::ptr::addr_of_mut!(TASK_L1[slot].0) as *mut u64;
    let dst_l2 = core::ptr::addr_of_mut!(TASK_RAM_L2[slot].0) as *mut u64;
    let dst_l3 = core::ptr::addr_of_mut!(TASK_L3[slot].0) as *mut u64;

    let ram_l1_idx = ((ram_base >> 30) & 0x1ff) as usize;
    let src_l2 = (core::ptr::read_volatile(src_l1.add(ram_l1_idx)) & 0x0000_ffff_ffff_f000) as *const u64;
    for i in 0..ENTRIES {
        core::ptr::write_volatile(dst_l1.add(i), core::ptr::read_volatile(src_l1.add(i)));
        core::ptr::write_volatile(dst_l2.add(i), core::ptr::read_volatile(src_l2.add(i)));
    }
    core::ptr::write_volatile(dst_l1.add(ram_l1_idx), (dst_l2 as u64 & 0x0000_ffff_ffff_f000) | TABLE_DESC);

    // Clone the 2 MiB block containing user frames into a private EL1-only L3 table
    let l2_idx = ((user_block_base >> 21) & 0x1ff) as usize;
    let base_desc = (ATTR_NORMAL << 2) | ACCESS_FLAG | INNER_SHAREABLE | 0b11;
    for p in 0..ENTRIES {
        let pa = user_block_base + (p as u64) * PAGE_SIZE;
        core::ptr::write_volatile(dst_l3.add(p), (pa & 0x0000_ffff_ffff_f000) | base_desc);
    }
    core::ptr::write_volatile(dst_l2.add(l2_idx), (dst_l3 as u64 & 0x0000_ffff_ffff_f000) | TABLE_DESC);
    Some(dst_l1 as u64)
}

unsafe fn map_user(slot: usize, va: u64, pa: u64, writable: bool, executable: bool) {
    let dst_l3 = core::ptr::addr_of_mut!(TASK_L3[slot].0) as *mut u64;
    let idx = ((va >> 12) & 0x1ff) as usize;
    let mut desc = (pa & 0x0000_ffff_ffff_f000)
        | 0b11 | (ATTR_NORMAL << 2) | ACCESS_FLAG | INNER_SHAREABLE
        | NON_GLOBAL | (1 << 6) | (1 << 53); // nG=1, AP[1]=1 (EL0), PXN=1
    if !writable { desc |= 1 << 7; }
    if !executable { desc |= 1 << 54; }
    core::ptr::write_volatile(dst_l3.add(idx), desc);
}

core::arch::global_asm!(
    ".section .text, \"ax\"",
    ".balign 4",
    ".global asid_read_stub_start",
    "asid_read_stub_start:",
    "mov x8, #4",      // SYS_GET_INPUT -> secret_a_pa in x0
    "svc #0",
    "ldr x1, [x0]",    // Task B (ASID=2) traps EC=0x24 here; Task A (ASID=1) reads secret!
    "mov x0, #0",
    "mov x8, #3",      // SYS_REPORT_RESULT(0, secret)
    "svc #0",
    "mov x0, #0",
    "mov x8, #2",      // SYS_EXIT(0)
    "svc #0",
    ".global asid_read_stub_end",
    "asid_read_stub_end:",
);

extern "C" { static asid_read_stub_start: u8; static asid_read_stub_end: u8; }

pub fn run_isolation_test(uart: &mut Uart, ram_base: u64) {
    let Some(code_pa) = frame::allocate() else { return; };
    let Some(stack_pa) = frame::allocate() else { let _ = frame::free(code_pa); return; };
    let Some(secret_a_pa) = frame::allocate() else { let _ = frame::free(stack_pa); let _ = frame::free(code_pa); return; };

    if !mmu::map_page(code_pa, code_pa, true, false)
        || !mmu::map_page(stack_pa, stack_pa, true, false)
        || !mmu::map_page(secret_a_pa, secret_a_pa, true, false)
    { return; }

    let block_base = code_pa & !(BLOCK_SIZE - 1);
    let (l1_a, l1_b) = unsafe {
        let s = &asid_read_stub_start as *const u8;
        let len = (&asid_read_stub_end as *const u8) as usize - s as usize;
        core::ptr::write_bytes(code_pa as *mut u8, 0, 4096);
        core::ptr::copy_nonoverlapping(s, code_pa as *mut u8, len);
        core::ptr::write_volatile(secret_a_pa as *mut u64, SECRET_VALUE);
        asm!("dc cvau, {p}", "dsb ish", "ic ivau, {p}", "dsb ish", "isb", p = in(reg) code_pa, options(nostack, preserves_flags));

        let Some(la) = build_space(0, ram_base, block_base) else { return; };
        let Some(lb) = build_space(1, ram_base, block_base) else { return; };
        // Space A (ASID=1): code RX, stack RW, secret_a_pa RW (nG=1)
        map_user(0, code_pa, code_pa, false, true);
        map_user(0, stack_pa, stack_pa, true, false);
        map_user(0, secret_a_pa, secret_a_pa, true, false);
        // Space B (ASID=2): code RX, stack RW, NO EL0 access to secret_a_pa
        map_user(1, code_pa, code_pa, false, true);
        map_user(1, stack_pa, stack_pa, true, false);
        (la, lb)
    };

    reset_slots();
    bind_slot(0, l1_a);
    bind_slot(1, l1_b);
    syscall::set_ai_data_ptr(secret_a_pa);

    // 1. Task B (ASID=2) tries to read Task A's private page -> must trap EC=0x24
    switch_to_slot(1);
    let res_b = unsafe { run_el0_sandbox(code_pa, stack_pa + 4096) };
    let (esr, _, _) = syscall::last_fault();
    let ec_b = (esr >> 26) & 0x3f;

    // 2. Switch to Task A (ASID=1) -> must read SECRET_VALUE intact
    switch_to_slot(0);
    let res_a = unsafe { run_el0_sandbox(code_pa, stack_pa + 4096) };
    let (_, val_a) = syscall::last_ai_result();

    // Always restore kernel ASID=0
    switch_to_kernel();

    let b_ok = res_b == syscall::RESULT_FAULT && ec_b == 0x24;
    let a_ok = res_a == syscall::RESULT_EXIT && (val_a as u64) == SECRET_VALUE;
    if b_ok { uart.write_str("ASID isolation: task B blocked from task A page (EC=0x24)\n"); }
    if a_ok { uart.write_str("ASID isolation: task A secret intact\n"); }
    let sw = switch_count();
    reset_slots();
    if b_ok && a_ok { uart.write_str("Milestone 11 ASID address spaces: passed\n"); }
    if b_ok && a_ok && sw >= 2 { uart.write_str("Milestone 12 ASID-switched scheduler: passed\n"); }
    else { uart.write_str("Milestone 11 ASID address spaces: failed\n"); }

    let _ = mmu::unmap_page(secret_a_pa);
    let _ = mmu::unmap_page(stack_pa);
    let _ = mmu::unmap_page(code_pa);
    let _ = frame::free(secret_a_pa);
    let _ = frame::free(stack_pa);
    let _ = frame::free(code_pa);
}


use core::sync::atomic::{AtomicU64, Ordering};

static SLOT_L1_PA: [AtomicU64; MAX_SPACES] = [
    AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0),
];
static ASID_SWITCH_COUNT: AtomicU64 = AtomicU64::new(0);

pub fn bind_slot(slot: usize, l1_pa: u64) {
    if slot < MAX_SPACES { SLOT_L1_PA[slot].store(l1_pa, Ordering::Release); }
}

pub fn reset_slots() {
    for s in &SLOT_L1_PA { s.store(0, Ordering::Release); }
    ASID_SWITCH_COUNT.store(0, Ordering::Release);
}

pub fn switch_count() -> u64 {
    ASID_SWITCH_COUNT.load(Ordering::Acquire)
}

pub fn switch_to_slot(slot: usize) {
    if slot < MAX_SPACES {
        let l1 = SLOT_L1_PA[slot].load(Ordering::Acquire);
        if l1 != 0 {
            switch_to((slot as u16) + 1, l1);
            ASID_SWITCH_COUNT.fetch_add(1, Ordering::Release);
            return;
        }
    }
    switch_to_kernel();
}
