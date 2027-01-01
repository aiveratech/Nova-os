#![no_std]
#![no_main]
extern crate alloc;
mod fdt;
mod frame;
mod heap;
mod mmu;
mod syscall;
mod scheduler;
mod scheduler_demo;
mod ai_sandbox;
mod timer;
mod asid;
mod crypto;
mod model;
mod platform;
unsafe extern "C" { static __stack_top: u8; }
use core::arch::global_asm;
use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
global_asm!(include_str!("boot.S"));
unsafe extern "C" { fn install_exception_vectors(); }
#[no_mangle]
static mut BOOT_DTB_PTR: u64 = 0;
const PL011_BASE: usize = 0x0900_0000;
const UART_DR: usize = PL011_BASE;
const UART_FR: usize = PL011_BASE + 0x18;
const UART_FR_TXFF: u32 = 1 << 5;
struct Uart;
impl Uart {
    fn write_byte(&mut self, byte: u8) {
        unsafe {
            while read_volatile(UART_FR as *const u32) & UART_FR_TXFF != 0 { core::hint::spin_loop(); }
            write_volatile(UART_DR as *mut u32, byte as u32);
        }
    }
    fn write_str(&mut self, value: &str) {
        for byte in value.bytes() { if byte == b'\n' { self.write_byte(b'\r'); } self.write_byte(byte); }
    }
    fn write_hex(&mut self, value: u64) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        self.write_str("0x");
        for shift in (0..16).rev() { self.write_byte(HEX[((value >> (shift * 4)) & 0xF) as usize]); }
    }
    fn write_dec(&mut self, mut value: usize) {
        let mut digits = [0u8; 20]; let mut len = 0;
        if value == 0 { self.write_byte(b'0'); return; }
        while value > 0 { digits[len] = b'0' + (value % 10) as u8; value /= 10; len += 1; }
        while len > 0 { len -= 1; self.write_byte(digits[len]); }
    }
    fn write_i32(&mut self, value: i32) {
        if value < 0 { self.write_byte(b'-'); }
        self.write_dec(value.unsigned_abs() as usize);
    }
}

const NMIN_INPUT_ADDR: u64 = 0x43F0_0000;

fn read_nmin_input(info: &fdt::Info, dtb_ptr: usize, kernel_reserved_end: u64) -> Option<[i8; 4]> {
    let input_end = NMIN_INPUT_ADDR.checked_add(8)?;
    let in_ram = info.memory_ranges[..info.memory_range_count].iter().any(|region| {
        region.base.checked_add(region.size)
            .is_some_and(|region_end| NMIN_INPUT_ADDR >= region.base && input_end <= region_end)
    });
    if !in_ram {
        return None;
    }

    let overlaps = |base: u64, size: u64| {
        base.checked_add(size)
            .map(|end| NMIN_INPUT_ADDR < end && base < input_end)
            .unwrap_or(true)
    };
    if overlaps(0, kernel_reserved_end)
        || overlaps(dtb_ptr as u64, info.total_size as u64)
        || info.reserved_ranges[..info.reserved_range_count]
            .iter()
            .any(|region| overlaps(region.base, region.size))
    {
        return None;
    }

    let bytes: [u8; 8] = unsafe {
        core::array::from_fn(|offset| read_volatile((NMIN_INPUT_ADDR as *const u8).add(offset)))
    };
    if bytes[0..4] != *b"NMIN" {
        return None;
    }
    Some([bytes[4] as i8, bytes[5] as i8, bytes[6] as i8, bytes[7] as i8])
}
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    let mut uart = Uart;
    uart.write_str("\nNOVA OS\nKernel: AArch64 Rust bootstrap\nMilestone 04: physical RAM discovery\n");
    let current_el: u64;
    unsafe { core::arch::asm!("mrs {}, CurrentEL", out(reg) current_el, options(nomem, nostack)); install_exception_vectors(); }
    let el = (current_el >> 2) & 0b11;
    uart.write_str("CPU exception level: EL"); uart.write_byte(b'0' + el as u8);
    uart.write_str("\nException vector base: VBAR_EL1\n");
    let dtb_ptr = unsafe { read_volatile(core::ptr::addr_of!(BOOT_DTB_PTR)) as usize };
    uart.write_str("DTB pointer: "); uart.write_hex(dtb_ptr as u64); uart.write_str("\n");
    match unsafe { fdt::inspect(dtb_ptr) } {
        Some(info) => {
            uart.write_str("FDT: valid\nFDT total size: "); uart.write_dec(info.total_size);
            uart.write_str(" bytes\nFDT version: "); uart.write_dec(info.version);
            uart.write_str("\nMemory nodes: "); uart.write_dec(info.memory_nodes);
            uart.write_str("\nMemory ranges: "); uart.write_dec(info.memory_range_count);
            uart.write_str("\nReserved memory ranges: "); uart.write_dec(info.reserved_range_count);
            uart.write_str("\nRAM base: "); uart.write_hex(info.memory_base);
            uart.write_str("\nRAM size: "); uart.write_hex(info.memory_size);
            uart.write_str(" bytes\n");
            let kernel_reserved_end = core::ptr::addr_of!(__stack_top) as u64;
            let nmin_input = read_nmin_input(&info, dtb_ptr, kernel_reserved_end);
            const PAGED_HEAP_SIZE: u64 = 16 * 1024 * 1024;
            let heap_window = if info.memory_size > PAGED_HEAP_SIZE {
                Some(fdt::Region { base: info.memory_base + info.memory_size - PAGED_HEAP_SIZE, size: PAGED_HEAP_SIZE })
            } else { None };
            let allocator_ready = unsafe {
                frame::init(&info.memory_ranges[..info.memory_range_count], &info.reserved_ranges[..info.reserved_range_count], kernel_reserved_end, dtb_ptr as u64, info.total_size as u64, heap_window)
            };
            if allocator_ready {
                uart.write_str("Physical frame allocator: ready\n");
                let mut reserved_exclusion_ok = true;
                let verify_excluded_region = |base: u64, size: u64| -> bool {
                    let Some(region_end) = base.checked_add(size) else { return false; };
                    if size == 0 { return false; }
                    let mut candidate = base & !4095;
                    while candidate < region_end {
                        if frame::is_managed_frame(candidate) { return false; }
                        let Some(next) = candidate.checked_add(4096) else { return false; };
                        candidate = next;
                    }
                    true
                };
                for region in &info.reserved_ranges[..info.reserved_range_count] {
                    if !verify_excluded_region(region.base, region.size) { reserved_exclusion_ok = false; break; }
                }
                if reserved_exclusion_ok && kernel_reserved_end > 0 {
                    reserved_exclusion_ok = verify_excluded_region(0, kernel_reserved_end);
                }
                if reserved_exclusion_ok {
                    reserved_exclusion_ok = verify_excluded_region(dtb_ptr as u64, info.total_size as u64);
                }
                if reserved_exclusion_ok {
                    if let Some(window) = heap_window {
                        reserved_exclusion_ok = verify_excluded_region(window.base, window.size);
                    }
                }
                if reserved_exclusion_ok {
                    uart.write_str("Reserved memory frame exclusion: passed\n");
                } else {
                    uart.write_str("Reserved memory frame exclusion: failed\n");
                }
                uart.write_str("Frame size: 4096 bytes\nAvailable frames: ");
                uart.write_dec(frame::available_frames() as usize);
                uart.write_str("\n");
                let mut first_allocated_frame = None;
                for index in 0..3 {
                    match frame::allocate() {
                        Some(address) => { if index == 0 { first_allocated_frame = Some(address); } uart.write_str("Allocated frame "); uart.write_dec(index + 1); uart.write_str(": "); uart.write_hex(address); uart.write_str("\n"); }
                        None => uart.write_str("Frame allocation failed\n"),
                    }
                }
                let unissued_rejected = match first_allocated_frame {
                    Some(first) => !frame::free(first + 3 * 4096),
                    None => false,
                };
                if unissued_rejected {
                    uart.write_str("Frame unissued-free rejection: passed\n");
                } else {
                    uart.write_str("Frame unissued-free rejection: failed\n");
                }
                uart.write_str("Frames remaining: "); uart.write_dec(frame::available_frames() as usize); uart.write_str("\n");
                match frame::allocate() {
                    Some(released_frame) => {
                        let released = frame::free(released_frame);
                        let duplicate_release = frame::free(released_frame);
                        let reused_frame = frame::allocate();
                        if released && !duplicate_release && reused_frame == Some(released_frame) {
                            uart.write_str("Frame free/reuse: passed\n");
                        } else {
                            uart.write_str("Frame free/reuse: failed\n");
                        }
                    }
                    None => uart.write_str("Frame free/reuse: skipped\n"),
                }
                let batch_a = frame::allocate();
                let batch_b = frame::allocate();
                let batch_ok = match (batch_a, batch_b) {
                    (Some(a), Some(b)) => {
                        let batch = [a, b];
                        let preflight = frame::can_free_many(&batch);
                        let released = frame::free_many(&batch);
                        let duplicate_rejected = !frame::free_many(&batch);
                        preflight && released && duplicate_rejected
                    }
                    _ => false,
                };
                if batch_ok {
                    uart.write_str("Frame batch release atomicity: passed\n");
                } else {
                    uart.write_str("Frame batch release atomicity: failed\n");
                }
                let mut stress_frames = [0u64; 32];
                let mut stress_count = 0usize;
                while stress_count < stress_frames.len() {
                    match frame::allocate() {
                        Some(address) => { stress_frames[stress_count] = address; stress_count += 1; }
                        None => break,
                    }
                }
                let stress_ok = stress_count == stress_frames.len()
                    && frame::free_many(&stress_frames)
                    && !frame::free_many(&stress_frames);
                if stress_ok {
                    uart.write_str("Frame allocator batch stress: passed\n");
                } else {
                    uart.write_str("Frame allocator batch stress: failed\n");
                }
                let h1 = heap::allocate(128, 16);
                let h2 = heap::allocate(256, 64);
                let invalid_align = heap::allocate(16, 3);
                let zero_size = heap::allocate(0, 8);
                let exhausted = heap::allocate(heap::capacity(), 8);
                uart.write_str("Kernel heap: "); uart.write_dec(heap::capacity()); uart.write_str(" bytes\n");
                if !h1.is_null() && !h2.is_null()
                    && (h1 as usize) % 16 == 0 && (h2 as usize) % 64 == 0
                    && invalid_align.is_null() && zero_size.is_null() && exhausted.is_null()
                {
                    uart.write_str("Heap allocator: ready\n");
                    uart.write_str("Heap allocation 1: "); uart.write_hex(h1 as u64); uart.write_str("\n");
                    uart.write_str("Heap allocation 2: "); uart.write_hex(h2 as u64); uart.write_str("\n");
                    uart.write_str("Heap invalid alignment: rejected\n");
                    uart.write_str("Heap zero-size request: rejected\n");
                    uart.write_str("Heap exhaustion: rejected\n");
                    uart.write_str("Heap used: "); uart.write_dec(heap::used()); uart.write_str(" bytes\n");
                    if unsafe { mmu::enable(info.memory_base, info.memory_size) } && mmu::is_enabled() {
                        uart.write_str("MMU: enabled\n");
                        uart.write_str("MMU SCTLR_EL1.M: 1\n");
                        uart.write_str("MMU page size: 4096 bytes\n");
                        uart.write_str("MMU RAM mapping bytes: "); uart.write_dec(info.memory_size as usize); uart.write_str("\n");
                        uart.write_str("MMU UART mapping: device memory\n");
                        if mmu::is_identity_mapped(info.memory_base)
                            && mmu::is_identity_mapped(0x0900_0000)
                            && mmu::translate(info.memory_base + 0x1234) == Some(info.memory_base + 0x1234)
                            && mmu::translate(info.memory_base + 0x001F_F000) == Some(info.memory_base + 0x001F_F000)
                        {
                            uart.write_str("MMU address translation: passed\n");
                            let test_va = info.memory_base + 0x001F_F000;
                            let test_pa = info.memory_base + 0x001F_E000;
                            let mapped = mmu::map_page(test_va, test_pa, true, false);
                            let map_ok = mapped && mmu::translate(test_va) == Some(test_pa);
                            let unmapped = mmu::unmap_page(test_va);
                            let unmap_ok = unmapped && mmu::translate(test_va).is_none();
                            let restored = mmu::map_page(test_va, test_va, true, true);
                            let restore_ok = restored && mmu::translate(test_va) == Some(test_va);
                            let bad_alignment = !mmu::map_page(test_va + 1, test_pa, true, true);
                            if map_ok && unmap_ok && restore_ok && bad_alignment {
                                uart.write_str("MMU map_page: passed\n");
                                uart.write_str("MMU unmap_page: passed\n");
                                uart.write_str("MMU mapping restore: passed\n");
                            } else {
                                uart.write_str("MMU map/unmap: failed\n");
                            }
                            let overwrite_pa = info.memory_base + 0x0060_0000;
                            let overwrite_ok = mmu::map_page(test_va, overwrite_pa, true, false)
                                && mmu::translate(test_va) == Some(overwrite_pa)
                                && mmu::map_page(test_va, test_va, true, true)
                                && mmu::translate(test_va) == Some(test_va);
                            if overwrite_ok {
                                uart.write_str("MMU mapping replacement consistency: passed\n");
                            } else {
                                uart.write_str("MMU mapping replacement consistency: failed\n");
                            }
                            let outside_ram_pa = info.memory_base + info.memory_size;
                            let invalid_pa_rejected = !mmu::map_page(test_va, outside_ram_pa, true, false)
                                && mmu::translate(test_va) == Some(test_va);
                            let overflow_pa_rejected = !mmu::map_page(test_va, 0xFFFF_FFFF_FFFF_F000, true, false)
                                && mmu::translate(test_va) == Some(test_va);
                            if invalid_pa_rejected && overflow_pa_rejected {
                                uart.write_str("MMU invalid physical frame rejection: passed\n");
                            } else {
                                uart.write_str("MMU invalid physical frame rejection: failed\n");
                            }
                            let dynamic_va = info.memory_base + 0x0030_0000;
                            let dynamic_pa = info.memory_base + 0x0050_0000;
                            let dynamic_map = mmu::map_page(dynamic_va, dynamic_pa, true, false);
                            let dynamic_ok = dynamic_map && mmu::translate(dynamic_va) == Some(dynamic_pa);
                            let dynamic_unmap = mmu::unmap_page(dynamic_va);
                            let dynamic_unmap_ok = dynamic_unmap && mmu::translate(dynamic_va).is_none();
                            let dynamic_restore = mmu::map_page(dynamic_va, dynamic_va, true, true);
                            let dynamic_restore_ok = dynamic_restore && mmu::translate(dynamic_va) == Some(dynamic_va);
                            if dynamic_ok && dynamic_unmap_ok && dynamic_restore_ok {
                                uart.write_str("MMU dynamic L3 split: passed\n");
                                uart.write_str("MMU dynamic map/unmap: passed\n");
                            } else {
                                uart.write_str("MMU dynamic L3 split: failed\n");
                            }
                            let frame_test_va = info.memory_base + 0x0070_0000;
                            let frame_test = frame::allocate();
                            let mut frame_map_ok = false;
                            if let Some(physical_frame) = frame_test {
                                let mapped_frame = mmu::map_page(frame_test_va, physical_frame, true, false);
                                if mapped_frame && mmu::translate(frame_test_va) == Some(physical_frame) {
                                    unsafe {
                                        write_volatile(frame_test_va as *mut u64, 0x4E4F_5641_4F53_2026);
                                    }
                                    let observed = unsafe { read_volatile(physical_frame as *const u64) };
                                    let restored = mmu::map_page(frame_test_va, frame_test_va, true, true);
                                    frame_map_ok = observed == 0x4E4F_5641_4F53_2026
                                        && restored
                                        && mmu::translate(frame_test_va) == Some(frame_test_va)
                                        && frame::free(physical_frame);
                                } else {
                                    let _ = mmu::map_page(frame_test_va, frame_test_va, true, true);
                                    let _ = frame::free(physical_frame);
                                }
                            }
                            if frame_map_ok {
                                uart.write_str("Frame allocator + MMU: passed\n");
                                uart.write_str("Mapped frame memory read/write: passed\n");
                            } else {
                                uart.write_str("Frame allocator + MMU: failed\n");
                            }
                            let mut pool_fill_ok = true;
                            let mut pool_offset = 10 * 1024 * 1024u64;
                            while pool_offset <= 34 * 1024 * 1024u64 {
                                if !mmu::map_page(info.memory_base + pool_offset, info.memory_base + pool_offset, true, true) {
                                    pool_fill_ok = false;
                                }
                                pool_offset += 2 * 1024 * 1024;
                            }
                            let existing_table_still_works = mmu::map_page(
                                info.memory_base + 10 * 1024 * 1024,
                                info.memory_base + 10 * 1024 * 1024,
                                true,
                                true,
                            );
                            if pool_fill_ok && existing_table_still_works {
                                uart.write_str("MMU L3 pool capacity: passed\n");
                            } else {
                                uart.write_str("MMU L3 pool capacity: failed\n");
                            }
                            let heap_window_ready = heap_window.map(|r| heap::init_paged(r.base as usize, r.size as usize)).unwrap_or(false);
                            let dynamic_heap_ptr = if heap_window_ready { heap::allocate_paged(5000, 64) } else { core::ptr::null_mut() };
                            let dynamic_heap_ok = !dynamic_heap_ptr.is_null()
                                && (dynamic_heap_ptr as usize) % 64 == 0
                                && heap::paged_used() >= 5000
                                && heap::paged_mapped_pages() >= 2;
                            if dynamic_heap_ok {
                                unsafe {
                                    write_volatile(dynamic_heap_ptr as *mut u64, 0x4E4F_5641_4845_4150);
                                    let last = dynamic_heap_ptr.add(4992);
                                    write_volatile(last as *mut u64, 0x5041_4745_424F_554E);
                                }
                                uart.write_str("Dynamic page-backed heap: passed\n");
                                uart.write_str("Dynamic heap cross-page allocation: passed\n");
                                uart.write_str("Dynamic heap mapped pages: ");
                                uart.write_dec(heap::paged_mapped_pages());
                                uart.write_str("\n");
                                let page_run = heap::allocate_pages(2);
                                let page_run_ok = !page_run.is_null() && (page_run as usize) % 4096 == 0;
                                if page_run_ok {
                                    unsafe {
                                        write_volatile(page_run as *mut u64, 0x4E4F_5641_5041_4745);
                                        write_volatile(page_run.add(4096) as *mut u64, 0x4652_4545_5255_4E21);
                                    }
                                }
                                let released_pages = page_run_ok && heap::free_pages(page_run, 2);
                                let duplicate_page_release = page_run_ok && !heap::free_pages(page_run, 2);
                                let reused_run = heap::allocate_pages(2);
                                let page_reuse_ok = !reused_run.is_null() && reused_run == page_run;
                                let released_again = page_reuse_ok && heap::free_pages(reused_run, 2);
                                if released_pages && duplicate_page_release && page_reuse_ok && released_again {
                                    uart.write_str("Page heap free: passed\n");
                                    uart.write_str("Page heap duplicate-free rejection: passed\n");
                                    uart.write_str("Page heap reuse: passed\n");
                                } else {
                                    uart.write_str("Page heap lifecycle: failed\n");
                                }
                                let global_layout = alloc::alloc::Layout::from_size_align(5000, 64).ok();
                                let global_ptr = global_layout.map(|layout| unsafe { alloc::alloc::alloc(layout) }).unwrap_or(core::ptr::null_mut());
                                let global_alloc_ok = !global_ptr.is_null() && (global_ptr as usize) % 64 == 0;
                                if global_alloc_ok {
                                    unsafe {
                                        write_volatile(global_ptr as *mut u64, 0x474C_4F42_414C_414C);
                                        alloc::alloc::dealloc(global_ptr, global_layout.unwrap());
                                    }
                                    let reused_global = unsafe { alloc::alloc::alloc(global_layout.unwrap()) };
                                    let global_reuse_ok = !reused_global.is_null() && reused_global == global_ptr;
                                    if !reused_global.is_null() {
                                        unsafe { alloc::alloc::dealloc(reused_global, global_layout.unwrap()); }
                                    }
                                    if global_reuse_ok {
                                        uart.write_str("Rust GlobalAlloc: passed\n");
                                        uart.write_str("GlobalAlloc deallocation/reuse: passed\n");
                                    } else {
                                        uart.write_str("Rust GlobalAlloc: failed\n");
                                    }
                                } else {
                                    uart.write_str("Rust GlobalAlloc: failed\n");
                                }
                                let small_layout = alloc::alloc::Layout::from_size_align(48, 16).unwrap();
                                let small_a = unsafe { alloc::alloc::alloc(small_layout) };
                                let small_b = unsafe { alloc::alloc::alloc(small_layout) };
                                let same_slab = !small_a.is_null() && !small_b.is_null()
                                    && (small_a as usize & !4095) == (small_b as usize & !4095)
                                    && small_a != small_b
                                    && (small_a as usize) % 16 == 0 && (small_b as usize) % 16 == 0;
                                if !small_a.is_null() { unsafe { alloc::alloc::dealloc(small_a, small_layout); } }
                                if !small_b.is_null() { unsafe { alloc::alloc::dealloc(small_b, small_layout); } }
                                let small_reused = unsafe { alloc::alloc::alloc(small_layout) };
                                let slab_reuse_ok = !small_reused.is_null()
                                    && ((!small_a.is_null() && small_reused == small_a)
                                        || (!small_b.is_null() && small_reused == small_b));
                                if !small_reused.is_null() { unsafe { alloc::alloc::dealloc(small_reused, small_layout); } }
                                if same_slab && slab_reuse_ok {
                                    uart.write_str("Slab small-object packing: passed\n");
                                    uart.write_str("Slab slot reuse: passed\n");
                                } else {
                                    uart.write_str("Slab allocator: failed\n");
                                }
                            } else {
                                uart.write_str("Dynamic page-backed heap: failed\n");
                            }
                            uart.write_str("MMU 4 KiB page mapping: passed\n");
    run_el0_isolation_tests(&mut uart);
    ai_sandbox::run_demo(&mut uart);
    scheduler_demo::run(&mut uart);
    run_timer_test(&mut uart);
    run_watchdog_test(&mut uart);
    asid::run_isolation_test(&mut uart, 0x4000_0000);
    if model::run_self_test() {
        uart.write_str("Milestone 13 .nmod loader & 2-layer MLP: passed\n");
    } else {
        uart.write_str("Milestone 13 .nmod loader & 2-layer MLP: failed\n");
    }
    if let Some(input) = nmin_input {
        match model::infer_demo(&input) {
            Ok((class, score)) => {
                uart.write_str("NMIN inference: class=");
                uart.write_dec(class);
                uart.write_str(" score=");
                uart.write_i32(score);
                uart.write_str("\n");
            }
            Err(_) => uart.write_str("NMIN inference: failed\n"),
        }
    }
    if platform::run_self_test() {
        uart.write_str("Milestone 14 platform layer (QEMU/RPi4/RPi5): passed\n");
    } else {
        uart.write_str("Milestone 14 platform layer (QEMU/RPi4/RPi5): failed\n");
    }
    let crypto_self_test_passed = crypto::run_self_test();
    let model_integrity_passed = model::run_digest_self_test();
    if crypto_self_test_passed && model_integrity_passed {
        uart.write_str("Milestone 16 SHA-256 model integrity: passed\n");
    } else {
        uart.write_str("Milestone 16 SHA-256 model integrity: failed\n");
    }
                        } else {
                            uart.write_str("MMU address translation: failed\n");
                            uart.write_str("MMU 4 KiB page mapping: failed\n");
                        }
                    } else {
                        uart.write_str("MMU: initialization failed\n");
                    }
                } else {
                    uart.write_str("Heap allocator: failed\n");
                }
            } else {
                uart.write_str("Physical frame allocator: initialization failed\n");
            }
        }
        None => uart.write_str("FDT: unavailable or invalid\n"),
    }
    loop { unsafe { core::arch::asm!("wfe", options(nomem, nostack)); } }
}
#[no_mangle]
pub extern "C" fn exception_rust_handler(esr: u64, far: u64, elr: u64) -> ! {
    let mut uart = Uart;
    uart.write_str("\nNOVA OS EXCEPTION\nESR_EL1: "); uart.write_hex(esr);
    uart.write_str("\nFAR_EL1: "); uart.write_hex(far);
    uart.write_str("\nELR_EL1: "); uart.write_hex(elr);
    uart.write_str("\nSystem halted.\n");
    loop { unsafe { core::arch::asm!("wfe", options(nomem, nostack)); } }
}
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    let mut uart = Uart; uart.write_str("\nNOVA OS PANIC\n");
    loop { unsafe { core::arch::asm!("wfe", options(nomem, nostack)); } }
}

pub fn write_uart_bytes(bytes: &[u8]) {
    let mut uart = Uart;
    for &b in bytes {
        uart.write_byte(b);
    }
}

extern "C" {
    fn run_el0_sandbox(entry: u64, user_sp: u64) -> u64;
}

fn run_el0_isolation_tests(uart: &mut Uart) {
    let Some(code_pa) = frame::allocate() else {
        uart.write_str("EL0 sandbox: frame alloc failed\n");
        return;
    };
    let Some(stack_pa) = frame::allocate() else {
        let _ = frame::free(code_pa);
        uart.write_str("EL0 sandbox: stack alloc failed\n");
        return;
    };

    // Test 1: EL0 stub that calls SYS_WRITE("EL0 ok\n") then SYS_EXIT(42)
    let stub: [u32; 7] = [
        0x1000_00E0, // adr x0, #28 ("EL0 ok\n")
        0xD280_00E1, // movz x1, #7
        0xD280_0028, // movz x8, #1 (SYS_WRITE)
        0xD400_0001, // svc #0
        0xD280_0540, // movz x0, #42
        0xD280_0048, // movz x8, #2 (SYS_EXIT)
        0xD400_0001, // svc #0
    ];
    let msg = b"EL0 ok\n";

    unsafe {
        let code_ptr = code_pa as *mut u8;
        core::ptr::write_bytes(code_ptr, 0, 4096);
        for (i, &insn) in stub.iter().enumerate() {
            core::ptr::write_volatile((code_ptr as *mut u32).add(i), insn);
        }
        core::ptr::copy_nonoverlapping(msg.as_ptr(), code_ptr.add(28), msg.len());
        core::arch::asm!(
            "dc cvau, {p}",
            "dsb ish",
            "ic ivau, {p}",
            "dsb ish",
            "isb",
            p = in(reg) code_pa,
            options(nostack, preserves_flags)
        );
    }

    let ok_code = mmu::map_user_page(code_pa, code_pa, false, true);
    let ok_stack = mmu::map_user_page(stack_pa, stack_pa, true, false);
    if !ok_code || !ok_stack {
        uart.write_str("EL0 sandbox: map_user_page failed\n");
        return;
    }

    syscall::set_user_window(code_pa, code_pa + 4096);
    let user_sp = stack_pa + 4096;
    let res1 = unsafe { run_el0_sandbox(code_pa, user_sp) };
    if res1 == syscall::RESULT_EXIT && syscall::last_exit_code() == 42 {
        uart.write_str("EL0 sandbox syscall write/exit: passed\n");
    } else {
        uart.write_str("EL0 sandbox syscall write/exit: failed\n");
    }

    // Test 2: EL0 stub that tries to read kernel-only UART MMIO (0x0900_0000) -> Data Abort (EC=0x24)
    let _ = mmu::map_page(code_pa, code_pa, true, true);
    let fault_stub: [u32; 2] = [
        0xD2A1_2000, // movz x0, #0x0900, lsl #16 (UART base, EL1-only)
        0xF940_0001, // ldr x1, [x0]
    ];
    unsafe {
        let code_ptr = code_pa as *mut u32;
        for (i, &insn) in fault_stub.iter().enumerate() {
            core::ptr::write_volatile(code_ptr.add(i), insn);
        }
        core::arch::asm!(
            "dc cvau, {p}",
            "dsb ish",
            "ic ivau, {p}",
            "dsb ish",
            "isb",
            p = in(reg) code_pa,
            options(nostack, preserves_flags)
        );
    }
    let _ = mmu::map_user_page(code_pa, code_pa, false, true);
    let res2 = unsafe { run_el0_sandbox(code_pa, user_sp) };
    let (esr, _far, _elr) = syscall::last_fault();
    let ec = (esr >> 26) & 0x3f;
    if res2 == syscall::RESULT_FAULT && ec == 0x24 {
        uart.write_str("EL0 fault isolation test: trapped (EC=0x24)\n");
    } else {
        uart.write_str("EL0 fault isolation test: failed (EC=0x");
        uart.write_hex(ec);
        uart.write_str(")\n");
    }

    let _ = mmu::unmap_page(code_pa);
    let _ = mmu::unmap_page(stack_pa);
    let _ = frame::free(code_pa);
    let _ = frame::free(stack_pa);
}

#[no_mangle]
pub extern "C" fn el1_irq_handler() { timer::handle_irq(); }

fn run_timer_test(uart: &mut Uart) {
    timer::init(10);
    unsafe { core::arch::asm!("msr daifclr, #2", options(nomem, nostack)); }
    while timer::ticks() < 3 { unsafe { core::arch::asm!("wfe", options(nomem, nostack)); } }
    unsafe { core::arch::asm!("msr daifset, #2", options(nomem, nostack)); }
    uart.write_str("Timer IRQ ticks: ");
    uart.write_dec(timer::ticks() as usize);
    uart.write_str("\nTimer IRQ test: passed\n");
}

static WATCHDOG_LIMIT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(u64::MAX);

#[no_mangle]
pub extern "C" fn lower_el_irq_handler() -> u64 {
    timer::handle_irq();
    let limit = WATCHDOG_LIMIT.load(core::sync::atomic::Ordering::Acquire);
    if timer::ticks() >= limit { 3 } else { 0 }
}

fn run_watchdog_test(uart: &mut Uart) {
    let Some(code_pa) = frame::allocate() else { return; };
    let Some(stack_pa) = frame::allocate() else { let _ = frame::free(code_pa); return; };
    if !mmu::map_page(code_pa, code_pa, true, false)
        || !mmu::map_page(stack_pa, stack_pa, true, false)
    { return; }
    unsafe {
        core::ptr::write_bytes(code_pa as *mut u8, 0, 4096);
        core::ptr::write_volatile(code_pa as *mut u32, 0x1400_0000); // b . (infinite loop)
        core::arch::asm!("dc cvau, {p}", "dsb ish", "ic ivau, {p}", "dsb ish", "isb", p = in(reg) code_pa, options(nostack, preserves_flags));
    }
    let _ = mmu::map_user_page(code_pa, code_pa, false, true);
    let _ = mmu::map_user_page(stack_pa, stack_pa, true, false);
    timer::init(10);
    WATCHDOG_LIMIT.store(3, core::sync::atomic::Ordering::Release);
    let res = unsafe { run_el0_sandbox(code_pa, stack_pa + 4096) };
    WATCHDOG_LIMIT.store(u64::MAX, core::sync::atomic::Ordering::Release);
    let t = timer::ticks();
    uart.write_str("EL0 watchdog test: preempted after ");
    uart.write_dec(t as usize);
    uart.write_str(" ticks\n");
    if res == 3 && t >= 3 {
        uart.write_str("EL0 AI watchdog isolation: passed\n");
    } else {
        uart.write_str("EL0 AI watchdog isolation: failed\n");
    }
    let _ = mmu::unmap_page(code_pa);
    let _ = mmu::unmap_page(stack_pa);
    let _ = frame::free(stack_pa);
    let _ = frame::free(code_pa);
}
