//! Allocation-free physical page-frame allocator (4 KiB frames).
use crate::fdt::Region;
use core::sync::atomic::{AtomicBool, Ordering};

const FRAME_SIZE: u64 = 4096;
const MAX_USABLE_RANGES: usize = 152;
const MAX_FREED_FRAMES: usize = 4096;
const MAX_TRACKED_FRAMES: usize = 262_144;
const ALLOCATION_BITMAP_WORDS: usize = MAX_TRACKED_FRAMES / 64;

#[derive(Clone, Copy, Default)]
struct Span { start: u64, end: u64 }

static mut USABLE: [Span; MAX_USABLE_RANGES] = [Span { start: 0, end: 0 }; MAX_USABLE_RANGES];
static mut USABLE_COUNT: usize = 0;
static mut RANGE_INDEX: usize = 0;
static mut NEXT_FRAME: u64 = 0;
static mut FREED: [u64; MAX_FREED_FRAMES] = [0; MAX_FREED_FRAMES];
static mut FREED_COUNT: usize = 0;
static mut ALLOCATED_BITMAP: [u64; ALLOCATION_BITMAP_WORDS] = [0; ALLOCATION_BITMAP_WORDS];
static FRAME_LOCK: AtomicBool = AtomicBool::new(false);
struct FrameGuard;
impl Drop for FrameGuard { fn drop(&mut self) { FRAME_LOCK.store(false, Ordering::Release); } }
fn lock_frames() -> FrameGuard {
    while FRAME_LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() { core::hint::spin_loop(); }
    FrameGuard
}

/// Build usable spans from every discovered RAM range, subtracting the kernel,
/// DTB and all /reserved-memory regions. Released frames use a bounded free stack.
pub unsafe fn init(
    memory: &[Region],
    reserved: &[Region],
    kernel_end: u64,
    dtb_start: u64,
    dtb_size: u64,
    extra_reserved: Option<Region>,
) -> bool {
    let Some(dtb_end) = dtb_start.checked_add(dtb_size) else { return false; };
    if memory.is_empty() || dtb_size == 0 || dtb_end <= dtb_start { return false; }

    if memory.len() > 8 { return false; }
    let mut ram_ranges = [Region::default(); 8];
    for (index, region) in memory.iter().enumerate() {
        if region.size == 0 || region.base.checked_add(region.size).is_none() { return false; }
        ram_ranges[index] = *region;
    }
    // Sort RAM banks, then merge overlaps so no physical frame can be issued twice.
    for i in 1..memory.len() {
        let item = ram_ranges[i];
        let mut j = i;
        while j > 0 && ram_ranges[j - 1].base > item.base {
            ram_ranges[j] = ram_ranges[j - 1];
            j -= 1;
        }
        ram_ranges[j] = item;
    }
    let mut merged_count = 0usize;
    for i in 0..memory.len() {
        let item = ram_ranges[i];
        let item_end = item.base + item.size;
        if merged_count > 0 {
            let previous = &mut ram_ranges[merged_count - 1];
            let previous_end = previous.base + previous.size;
            if item.base <= previous_end {
                if item_end > previous_end { previous.size = item_end - previous.base; }
                continue;
            }
        }
        ram_ranges[merged_count] = item;
        merged_count += 1;
    }

    let mut exclusions = [Region::default(); 19];
    let mut exclusion_count = 0usize;
    if kernel_end > 0 {
        exclusions[exclusion_count] = Region { base: 0, size: kernel_end };
        exclusion_count += 1;
    }
    exclusions[exclusion_count] = Region { base: dtb_start, size: dtb_size };
    exclusion_count += 1;
    for region in reserved {
        if region.size == 0 || region.base.checked_add(region.size).is_none() { return false; }
        if exclusion_count == exclusions.len() { return false; }
        exclusions[exclusion_count] = *region;
        exclusion_count += 1;
    }
    if let Some(region) = extra_reserved {
        if region.size == 0 || region.base.checked_add(region.size).is_none() { return false; }
        if exclusion_count == exclusions.len() { return false; }
        exclusions[exclusion_count] = region;
        exclusion_count += 1;
    }

    // Insertion-sort exclusions by physical start address.
    for i in 1..exclusion_count {
        let item = exclusions[i];
        let mut j = i;
        while j > 0 && exclusions[j - 1].base > item.base {
            exclusions[j] = exclusions[j - 1];
            j -= 1;
        }
        exclusions[j] = item;
    }

    USABLE_COUNT = 0;
    RANGE_INDEX = 0;
    NEXT_FRAME = 0;
    FREED_COUNT = 0;
    for word in 0..ALLOCATION_BITMAP_WORDS { ALLOCATED_BITMAP[word] = 0; }
    for ram in &ram_ranges[..merged_count] {
        let Some(ram_end) = ram.base.checked_add(ram.size) else { return false; };
        if ram.size == 0 { return false; }
        let mut cursor = align_up(ram.base);
        let limit = ram_end & !(FRAME_SIZE - 1);
        if cursor >= limit { continue; }
        for excluded in &exclusions[..exclusion_count] {
            let Some(excluded_end) = excluded.base.checked_add(excluded.size) else { return false; };
            if excluded_end <= cursor || excluded.base >= limit { continue; }
            let cut_start = excluded.base & !(FRAME_SIZE - 1);
            if cut_start > cursor {
                if USABLE_COUNT == MAX_USABLE_RANGES { return false; }
                USABLE[USABLE_COUNT] = Span { start: cursor, end: core::cmp::min(cut_start, limit) };
                USABLE_COUNT += 1;
            }
            cursor = core::cmp::max(cursor, align_up(excluded_end));
            if cursor >= limit { break; }
        }
        if cursor < limit {
            if USABLE_COUNT == MAX_USABLE_RANGES { return false; }
            USABLE[USABLE_COUNT] = Span { start: cursor, end: limit };
            USABLE_COUNT += 1;
        }
    }
    while RANGE_INDEX < USABLE_COUNT && USABLE[RANGE_INDEX].start >= USABLE[RANGE_INDEX].end {
        RANGE_INDEX += 1;
    }
    if RANGE_INDEX < USABLE_COUNT { NEXT_FRAME = USABLE[RANGE_INDEX].start; }
    let mut managed_frames = 0u64;
    for i in 0..USABLE_COUNT {
        managed_frames = managed_frames.saturating_add((USABLE[i].end - USABLE[i].start) / FRAME_SIZE);
    }
    if managed_frames == 0 || managed_frames > MAX_TRACKED_FRAMES as u64 { return false; }
    available_frames() > 0
}

fn align_up(value: u64) -> u64 {
    value.saturating_add(FRAME_SIZE - 1) & !(FRAME_SIZE - 1)
}

/// Convert a managed frame address into its compact bitmap index.
unsafe fn frame_index(frame: u64) -> Option<usize> {
    if frame % FRAME_SIZE != 0 { return None; }
    let mut base_index = 0usize;
    for i in 0..USABLE_COUNT {
        let span = USABLE[i];
        if frame >= span.start && frame < span.end {
            return Some(base_index + ((frame - span.start) / FRAME_SIZE) as usize);
        }
        base_index += ((span.end - span.start) / FRAME_SIZE) as usize;
    }
    None
}

unsafe fn is_allocated(index: usize) -> bool {
    (ALLOCATED_BITMAP[index / 64] & (1u64 << (index % 64))) != 0
}

unsafe fn set_allocated(index: usize, allocated: bool) {
    let word = &mut ALLOCATED_BITMAP[index / 64];
    let mask = 1u64 << (index % 64);
    if allocated { *word |= mask; } else { *word &= !mask; }
}

/// Report whether an aligned physical frame belongs to a managed RAM span.
pub fn is_managed_frame(frame: u64) -> bool {
    let _guard = lock_frames();
    unsafe { frame_index(frame).is_some() }
}

/// Return one tracked 4 KiB physical frame.
pub fn allocate() -> Option<u64> {
    let _guard = lock_frames();
    unsafe {
        let frame = if FREED_COUNT > 0 {
            FREED_COUNT -= 1;
            FREED[FREED_COUNT]
        } else {
            let mut result = None;
            while RANGE_INDEX < USABLE_COUNT {
                let span = USABLE[RANGE_INDEX];
                let current = core::cmp::max(NEXT_FRAME, span.start);
                let Some(next) = current.checked_add(FRAME_SIZE) else { return None; };
                if next <= span.end {
                    NEXT_FRAME = next;
                    result = Some(current);
                    break;
                }
                RANGE_INDEX += 1;
                if RANGE_INDEX < USABLE_COUNT { NEXT_FRAME = USABLE[RANGE_INDEX].start; }
            }
            result?
        };
        let index = frame_index(frame)?;
        if is_allocated(index) { return None; }
        set_allocated(index, true);
        Some(frame)
    }
}

/// Check whether a complete frame batch can be released without mutation.
/// The allocator is currently single-core; callers must serialize frame operations.
unsafe fn validate_free_many(frames: &[u64]) -> bool {
    if frames.is_empty() || frames.len() > MAX_FREED_FRAMES - FREED_COUNT { return false; }
    for (position, frame) in frames.iter().enumerate() {
        let Some(index) = frame_index(*frame) else { return false; };
        if !is_allocated(index) { return false; }
        for earlier in &frames[..position] {
            if earlier == frame { return false; }
        }
    }
    true
}

/// Check whether a complete frame batch can be released without mutation.
pub fn can_free_many(frames: &[u64]) -> bool {
    let _guard = lock_frames();
    unsafe { validate_free_many(frames) }
}

/// Release a complete batch atomically after validating every frame and capacity.
pub fn free_many(frames: &[u64]) -> bool {
    let _guard = lock_frames();
    unsafe {
        if !validate_free_many(frames) { return false; }
        for frame in frames {
            let index = match frame_index(*frame) { Some(value) => value, None => return false };
            set_allocated(index, false);
            FREED[FREED_COUNT] = *frame;
            FREED_COUNT += 1;
        }
    }
    true
}

/// Release only a frame that is currently allocated by this allocator.
pub fn free(frame: u64) -> bool {
    free_many(core::slice::from_ref(&frame))
}

pub fn available_frames() -> u64 {
    let _guard = lock_frames();
    unsafe {
        let mut total = FREED_COUNT as u64;
        for i in RANGE_INDEX..USABLE_COUNT {
            let span = USABLE[i];
            let start = if i == RANGE_INDEX { core::cmp::max(NEXT_FRAME, span.start) } else { span.start };
            total = total.saturating_add(span.end.saturating_sub(start) / FRAME_SIZE);
        }
        total
    }
}
