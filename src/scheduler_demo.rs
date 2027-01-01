use crate::{
    frame, mmu,
    scheduler::{self, TaskSpec},
    syscall, Uart,
};
use core::arch::{asm, global_asm};

const ENDPOINT_A: u64 = 0x11;
const ENDPOINT_B: u64 = 0x22;
const PAGE_SIZE: u64 = 4096;

global_asm!(
    ".section .text, \"ax\"",
    ".balign 4",
    ".global scheduler_task_a_start",
    "scheduler_task_a_start:",
    "mov x0, #0x33",
    "mov x1, #99",
    "mov x8, #6",
    "svc #0",
    "cmn x0, #1",
    "b.eq 1f",
    "mov x0, #101",
    "b 9f",
    "1:",
    "mov x0, #0x22",
    "mov x1, #40",
    "mov x8, #6",
    "svc #0",
    "mov x0, #0x22",
    "mov x1, #99",
    "mov x8, #6",
    "svc #0",
    "cmn x0, #2",
    "b.eq 2f",
    "mov x0, #102",
    "b 9f",
    "2:",
    "mov x8, #5",
    "svc #0",
    "mov x0, #0x22",
    "mov x1, #41",
    "mov x8, #6",
    "svc #0",
    "mov x8, #7",
    "svc #0",
    "cmp x0, #42",
    "b.eq 3f",
    "mov x0, #103",
    "b 9f",
    "3:",
    "mov x1, x0",
    "mov x0, #7",
    "mov x8, #3",
    "svc #0",
    "mov x0, #0",
    "mov x8, #2",
    "svc #0",
    "9:",
    "mov x1, x0",
    "mov x0, #255",
    "mov x8, #3",
    "svc #0",
    "mov x0, #1",
    "mov x8, #2",
    "svc #0",
    ".global scheduler_task_a_end",
    "scheduler_task_a_end:",
    ".balign 4",
    ".global scheduler_task_b_start",
    "scheduler_task_b_start:",
    "mov x8, #7",
    "svc #0",
    "cmp x0, #40",
    "b.ne 8f",
    "mov x8, #7",
    "svc #0",
    "add x1, x0, #1",
    "mov x0, #0x11",
    "mov x8, #6",
    "svc #0",
    "mov x0, #0",
    "mov x8, #2",
    "svc #0",
    "8:",
    "mov x1, #201",
    "mov x0, #255",
    "mov x8, #3",
    "svc #0",
    "mov x0, #1",
    "mov x8, #2",
    "svc #0",
    ".global scheduler_task_b_end",
    "scheduler_task_b_end:",
);

extern "C" {
    static scheduler_task_a_start: u8;
    static scheduler_task_a_end: u8;
    static scheduler_task_b_start: u8;
    static scheduler_task_b_end: u8;
    fn run_el0_sandbox(entry: u64, user_sp: u64) -> u64;
}

pub fn run(uart: &mut Uart) {
    let mut pages = [0u64; 4];
    for index in 0..pages.len() {
        let Some(page) = frame::allocate() else {
            release_pages(&pages, index);
            uart.write_str("EL0 scheduler: frame allocation failed\n");
            return;
        };
        pages[index] = page;
        if !mmu::map_page(page, page, true, false) {
            release_pages(&pages, index + 1);
            uart.write_str("EL0 scheduler: kernel mapping failed\n");
            return;
        }
    }

    let (a_start, a_len, b_start, b_len) = unsafe {
        let a_start = &scheduler_task_a_start as *const u8;
        let a_len = (&scheduler_task_a_end as *const u8 as usize) - a_start as usize;
        let b_start = &scheduler_task_b_start as *const u8;
        let b_len = (&scheduler_task_b_end as *const u8 as usize) - b_start as usize;
        (a_start, a_len, b_start, b_len)
    };
    if a_len == 0 || b_len == 0 || a_len > PAGE_SIZE as usize || b_len > PAGE_SIZE as usize {
        release_pages(&pages, pages.len());
        uart.write_str("EL0 scheduler: invalid task image\n");
        return;
    }

    unsafe {
        for page in &pages[..2] {
            core::ptr::write_bytes(*page as *mut u8, 0, PAGE_SIZE as usize);
        }
        core::ptr::copy_nonoverlapping(a_start, pages[0] as *mut u8, a_len);
        core::ptr::copy_nonoverlapping(b_start, pages[1] as *mut u8, b_len);
        flush_instruction_cache(pages[0], a_len);
        flush_instruction_cache(pages[1], b_len);
    }

    if !mmu::map_user_page(pages[0], pages[0], false, true)
        || !mmu::map_user_page(pages[1], pages[1], false, true)
        || !mmu::map_user_page(pages[2], pages[2], true, false)
        || !mmu::map_user_page(pages[3], pages[3], true, false)
    {
        release_pages(&pages, pages.len());
        uart.write_str("EL0 scheduler: user mapping failed\n");
        return;
    }

    let specs = [
        TaskSpec {
            entry: pages[0],
            stack_top: pages[2] + PAGE_SIZE,
            endpoint: ENDPOINT_A,
            send_mask: 0b10,
        },
        TaskSpec {
            entry: pages[1],
            stack_top: pages[3] + PAGE_SIZE,
            endpoint: ENDPOINT_B,
            send_mask: 0b01,
        },
    ];
    if !scheduler::start(&specs) {
        release_pages(&pages, pages.len());
        uart.write_str("EL0 scheduler: initialization failed\n");
        return;
    }

    let result = unsafe { run_el0_sandbox(pages[0], pages[2] + PAGE_SIZE) };
    let (class, score) = syscall::last_ai_result();
    let passed = result == syscall::RESULT_EXIT
        && syscall::last_exit_code() == 0
        && class == 7
        && score == 42
        && !scheduler::is_active();
    if passed {
        uart.write_str("EL0 scheduler: round-robin yield passed\n");
        uart.write_str("EL0 IPC: blocked receive and wakeup passed\n");
        uart.write_str("EL0 IPC: capability denial passed\n");
        uart.write_str("EL0 IPC: mailbox capacity enforced\n");
    } else {
        uart.write_str("EL0 scheduler/IPC: failed\n");
        uart.write_str("EL0 scheduler result: exit=");
        uart.write_dec(syscall::last_exit_code() as usize);
        uart.write_str(" class=");
        uart.write_dec(class as usize);
        uart.write_str(" score=");
        if score >= 0 {
            uart.write_dec(score as usize);
        } else {
            uart.write_str("-");
            uart.write_dec((-score) as usize);
        }
        uart.write_str("\n");
    }
    release_pages(&pages, pages.len());
}

unsafe fn flush_instruction_cache(base: u64, len: usize) {
    let mut offset = 0usize;
    while offset < len {
        let address = base + offset as u64;
        asm!(
            "dc cvau, {address}",
            "dsb ish",
            "ic ivau, {address}",
            "dsb ish",
            "isb",
            address = in(reg) address,
            options(nostack, preserves_flags)
        );
        offset += 64;
    }
}

fn release_pages(pages: &[u64], count: usize) {
    for page in pages[..count].iter().rev() {
        let _ = mmu::unmap_page(*page);
        let _ = frame::free(*page);
    }
}
