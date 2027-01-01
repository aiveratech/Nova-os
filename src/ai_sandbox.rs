use core::arch::{asm, global_asm};
use crate::{frame, mmu, syscall, Uart};

// Data layout mapped into EL0 (at data_pa):
//   [0..4]   : inputs  ([i8; 4])
//   [4..16]  : weights ([[i8; 4]; 3] row-major)
//   [16..28] : biases  ([i32; 3], little-endian, 4-byte aligned)
const INPUT: [i8; 4] = [12, 8, -4, 15];
const WEIGHTS: [[i8; 4]; 3] = [
    [5, 4, 6, -3],   // Class 0 (SAFE):  23
    [2, 6, 1, 4],    // Class 1 (WARN):  130 (bias +2)
    [8, 7, -5, 10],  // Class 2 (BLOCK): 327 (bias +5)
];
const BIASES: [i32; 3] = [0, 2, 5];

global_asm!(
    ".section .text, \"ax\"",
    ".balign 4",
    ".global ai_sandbox_code_start",
    "ai_sandbox_code_start:",
    // x8 = SYS_GET_INPUT (4) -> returns data_pa in x0
    "mov x8, #4",
    "svc #0",
    "mov x9, x0",         // x9 = base pointer to tensor page

    // Best tracking: x10 = best_class (0), x11 = best_score (uninitialized flag x12=0)
    "mov x10, #0",
    "mov x11, #0",
    "mov x12, #0",        // has_best = 0
    "mov x13, #0",        // class_idx = 0

    "1:",                 // class loop (0..3)
    "cmp x13, #3",
    "b.ge 4f",

    // acc (x14) = biases[class_idx] (offset 16 + class_idx*4)
    "add x15, x9, #16",
    "lsl x16, x13, #2",
    "ldrsw x14, [x15, x16]",

    // weights row pointer (x17) = base + 4 + class_idx*4
    "add x17, x9, #4",
    "add x17, x17, x16",

    // dot product of 4 int8 elements
    "mov x19, #0",
    "2:",
    "cmp x19, #4",
    "b.ge 3f",
    "ldrsb x20, [x9, x19]",
    "ldrsb x21, [x17, x19]",
    "madd x14, x20, x21, x14",
    "add x19, x19, #1",
    "b 2b",

    "3:",
    "cbz x12, 5f",
    "cmp x14, x11",
    "b.le 6f",
    "5:",
    "mov x12, #1",
    "mov x11, x14",
    "mov x10, x13",
    "6:",
    "add x13, x13, #1",
    "b 1b",

    "4:",
    // Report (best_class, best_score) via SYS_REPORT_RESULT (3)
    "mov x0, x10",
    "mov x1, x11",
    "mov x8, #3",
    "svc #0",
    // Exit cleanly via SYS_EXIT (2) with code 0
    "mov x0, #0",
    "mov x8, #2",
    "svc #0",
    ".global ai_sandbox_code_end",
    "ai_sandbox_code_end:",
);

extern "C" {
    static ai_sandbox_code_start: u8;
    static ai_sandbox_code_end: u8;
    fn run_el0_sandbox(entry: u64, user_sp: u64) -> u64;
}

pub fn run_demo(uart: &mut Uart) {
    let Some(code_pa) = frame::allocate() else {
        uart.write_str("EL0 AI sandbox: code alloc failed\n");
        return;
    };
    let Some(data_pa) = frame::allocate() else {
        let _ = frame::free(code_pa);
        uart.write_str("EL0 AI sandbox: data alloc failed\n");
        return;
    };
    let Some(stack_pa) = frame::allocate() else {
        let _ = frame::free(data_pa);
        let _ = frame::free(code_pa);
        uart.write_str("EL0 AI sandbox: stack alloc failed\n");
        return;
    };

    // Re-map recycled frames as EL1 RW before writing code/tensor data
    if !mmu::map_page(code_pa, code_pa, true, false)
        || !mmu::map_page(data_pa, data_pa, true, false)
        || !mmu::map_page(stack_pa, stack_pa, true, false)
    {
        uart.write_str("EL0 AI sandbox: kernel remap failed\n");
        return;
    }

    unsafe {
        let start = &ai_sandbox_code_start as *const u8;
        let end = &ai_sandbox_code_end as *const u8;
        let code_len = end as usize - start as usize;
        if code_len == 0 || code_len > 4096 {
            uart.write_str("EL0 AI sandbox: invalid code size\n");
            return;
        }
        core::ptr::write_bytes(code_pa as *mut u8, 0, 4096);
        core::ptr::copy_nonoverlapping(start, code_pa as *mut u8, code_len);

        // Populate tensor page (inputs + weights + biases)
        let d = data_pa as *mut u8;
        core::ptr::write_bytes(d, 0, 4096);
        for (i, &val) in INPUT.iter().enumerate() {
            core::ptr::write_volatile(d.add(i), val as u8);
        }
        for c in 0..3 {
            for j in 0..4 {
                core::ptr::write_volatile(d.add(4 + c * 4 + j), WEIGHTS[c][j] as u8);
            }
            let bias_bytes = BIASES[c].to_le_bytes();
            for b in 0..4 {
                core::ptr::write_volatile(d.add(16 + c * 4 + b), bias_bytes[b]);
            }
        }

        // Flush I-cache / D-cache across the copied user code page
        let mut off = 0usize;
        while off < code_len {
            let p = code_pa + off as u64;
            asm!(
                "dc cvau, {p}",
                "dsb ish",
                "ic ivau, {p}",
                "dsb ish",
                "isb",
                p = in(reg) p,
                options(nostack, preserves_flags)
            );
            off += 64;
        }
    }

    let ok_code = mmu::map_user_page(code_pa, code_pa, false, true);
    let ok_data = mmu::map_user_page(data_pa, data_pa, true, false);
    let ok_stack = mmu::map_user_page(stack_pa, stack_pa, true, false);
    if !ok_code || !ok_data || !ok_stack {
        uart.write_str("EL0 AI sandbox: map failed\n");
        return;
    }

    syscall::set_ai_data_ptr(data_pa);
    let res = unsafe { run_el0_sandbox(code_pa, stack_pa + 4096) };
    let (cls, score) = syscall::last_ai_result();

    uart.write_str("EL0 AI inference: class=");
    uart.write_dec(cls as usize);
    uart.write_str(" score=");
    if score >= 0 {
        uart.write_dec(score as usize);
    } else {
        uart.write_str("-");
        uart.write_dec((-score) as usize);
    }
    uart.write_str(" (expected: class=2 score=327)\n");

    if res == syscall::RESULT_EXIT && syscall::last_exit_code() == 0 && cls == 2 && score == 327 {
        uart.write_str("EL0 AI sandbox inference: passed\n");
    } else {
        uart.write_str("EL0 AI sandbox inference: failed\n");
    }

    let _ = mmu::unmap_page(code_pa);
    let _ = mmu::unmap_page(data_pa);
    let _ = mmu::unmap_page(stack_pa);
    let _ = frame::free(stack_pa);
    let _ = frame::free(data_pa);
    let _ = frame::free(code_pa);
}
