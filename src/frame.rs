//! Minimal monotonic physical page-frame allocator (4 KiB frames).
const FRAME_SIZE: u64 = 4096;

static mut NEXT_FRAME: u64 = 0;
static mut FRAME_LIMIT: u64 = 0;

/// Initialize a usable RAM interval, excluding the kernel and boot-time DTB.
/// The allocator intentionally does not free frames yet.
pub unsafe fn init(ram_base: u64, ram_size: u64, reserved_end: u64, dtb_start: u64, dtb_size: u64) -> bool {
    let Some(ram_end) = ram_base.checked_add(ram_size) else { return false; };
    let Some(dtb_end) = dtb_start.checked_add(dtb_size) else { return false; };
    let start = align_up(core::cmp::max(ram_base, reserved_end));
    // Keep the DTB and all memory after it out of this first contiguous pool.
    let end = core::cmp::min(ram_end, dtb_start);
    if start >= end || dtb_end <= dtb_start { return false; }
    NEXT_FRAME = start;
    FRAME_LIMIT = end & !(FRAME_SIZE - 1);
    NEXT_FRAME < FRAME_LIMIT
}

fn align_up(value: u64) -> u64 {
    value.saturating_add(FRAME_SIZE - 1) & !(FRAME_SIZE - 1)
}

/// Return the physical address of one 4 KiB frame.
pub fn allocate() -> Option<u64> {
    unsafe {
        let frame = NEXT_FRAME;
        let next = frame.checked_add(FRAME_SIZE)?;
        if next > FRAME_LIMIT { return None; }
        NEXT_FRAME = next;
        Some(frame)
    }
}

pub fn available_frames() -> u64 {
    unsafe { FRAME_LIMIT.saturating_sub(NEXT_FRAME) / FRAME_SIZE }
}
