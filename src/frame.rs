//! Allocation-free physical page-frame allocator (4 KiB frames).
use crate::fdt::Region;

const FRAME_SIZE: u64 = 4096;
const MAX_USABLE_RANGES: usize = 152;
const MAX_FREED_FRAMES: usize = 256;

#[derive(Clone, Copy, Default)]
struct Span { start: u64, end: u64 }

static mut USABLE: [Span; MAX_USABLE_RANGES] = [Span { start: 0, end: 0 }; MAX_USABLE_RANGES];
static mut USABLE_COUNT: usize = 0;
static mut RANGE_INDEX: usize = 0;
static mut NEXT_FRAME: u64 = 0;
static mut FREED: [u64; MAX_FREED_FRAMES] = [0; MAX_FREED_FRAMES];
static mut FREED_COUNT: usize = 0;

/// Build usable spans from every discovered RAM range, subtracting the kernel,
/// DTB and all /reserved-memory regions. Released frames use a bounded free stack.
pub unsafe fn init(
    memory: &[Region],
    reserved: &[Region],
    kernel_end: u64,
    dtb_start: u64,
    dtb_size: u64,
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

    let mut exclusions = [Region::default(); 18];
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
    available_frames() > 0
}

fn align_up(value: u64) -> u64 {
    value.saturating_add(FRAME_SIZE - 1) & !(FRAME_SIZE - 1)
}

/// Return the physical address of one 4 KiB frame.
pub fn allocate() -> Option<u64> {
    unsafe {
        if FREED_COUNT > 0 {
            FREED_COUNT -= 1;
            return Some(FREED[FREED_COUNT]);
        }
        while RANGE_INDEX < USABLE_COUNT {
            let span = USABLE[RANGE_INDEX];
            let frame = core::cmp::max(NEXT_FRAME, span.start);
            let next = frame.checked_add(FRAME_SIZE)?;
            if next <= span.end {
                NEXT_FRAME = next;
                return Some(frame);
            }
            RANGE_INDEX += 1;
            if RANGE_INDEX < USABLE_COUNT { NEXT_FRAME = USABLE[RANGE_INDEX].start; }
        }
        None
    }
}

/// Release a previously issued frame. The bounded stack rejects duplicate
/// entries and addresses outside the allocator's managed/issued ranges.
pub fn free(frame: u64) -> bool {
    if frame % FRAME_SIZE != 0 { return false; }
    unsafe {
        if FREED_COUNT == MAX_FREED_FRAMES { return false; }
        for i in 0..USABLE_COUNT {
            let span = USABLE[i];
            if frame >= span.start && frame < span.end && frame < NEXT_FRAME {
                for j in 0..FREED_COUNT {
                    if FREED[j] == frame { return false; }
                }
                FREED[FREED_COUNT] = frame;
                FREED_COUNT += 1;
                return true;
            }
        }
        false
    }
}

pub fn available_frames() -> u64 {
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
