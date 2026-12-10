//! Small, aligned, single-kernel heap for early boot services.
use core::sync::atomic::{AtomicUsize, Ordering};

const HEAP_SIZE: usize = 64 * 1024;
#[repr(align(4096))]
struct Heap([u8; HEAP_SIZE]);
static mut HEAP: Heap = Heap([0; HEAP_SIZE]);
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// Allocate bytes with a power-of-two alignment. Returns null on exhaustion
/// or invalid alignment. This initial allocator is monotonic (no deallocation).
pub fn allocate(size: usize, align: usize) -> *mut u8 {
    if align == 0 || !align.is_power_of_two() || size == 0 {
        return core::ptr::null_mut();
    }

    // SAFETY: Taking the address does not create a reference to the mutable
    // static. The allocator only exposes disjoint ranges reserved via NEXT.
    let base = unsafe { core::ptr::addr_of_mut!(HEAP.0) as *mut u8 as usize };

    let mut current = NEXT.load(Ordering::Relaxed);
    loop {
        let Some(aligned) = base
            .checked_add(current)
            .and_then(|p| p.checked_add(align - 1))
            .map(|p| p & !(align - 1))
        else {
            return core::ptr::null_mut();
        };
        let offset = aligned - base;
        let Some(end) = offset.checked_add(size) else {
            return core::ptr::null_mut();
        };
        if end > HEAP_SIZE {
            return core::ptr::null_mut();
        }
        match NEXT.compare_exchange_weak(current, end, Ordering::AcqRel, Ordering::Relaxed) {
            Ok(_) => return aligned as *mut u8,
            Err(actual) => current = actual,
        }
    }
}

pub fn used() -> usize {
    NEXT.load(Ordering::Acquire)
}

pub const fn capacity() -> usize {
    HEAP_SIZE
}


// Page-backed heap window. Its physical counterpart is excluded from the frame allocator.
const PAGE_SIZE: usize = 4096;
const PAGED_HEAP_SIZE: usize = 16 * 1024 * 1024;
static PAGED_BASE: AtomicUsize = AtomicUsize::new(0);
static PAGED_NEXT: AtomicUsize = AtomicUsize::new(0);
static PAGED_MAPPED: AtomicUsize = AtomicUsize::new(0);
static PAGED_LOCK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

struct HeapGuard;
impl Drop for HeapGuard {
    fn drop(&mut self) { PAGED_LOCK.store(false, Ordering::Release); }
}
fn lock_paged() -> HeapGuard {
    while PAGED_LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    HeapGuard
}

/// Initialize a 16 MiB virtual heap window. The matching physical range must
/// already have been excluded from the frame allocator.
pub fn init_paged(base: usize, size: usize) -> bool {
    if base == 0 || base % PAGE_SIZE != 0 || size < PAGED_HEAP_SIZE || size % PAGE_SIZE != 0
        || base.checked_add(PAGED_HEAP_SIZE).is_none()
    { return false; }
    PAGED_NEXT.store(0, Ordering::Release);
    PAGED_MAPPED.store(0, Ordering::Release);
    unsafe {
        for index in 0..PAGE_HEAP_PAGES {
            PAGE_FRAMES[index] = 0;
            PAGE_ALLOCATED[index] = false;
            PAGE_RUN_LENGTH[index] = 0;
        }
    }
    PAGED_BASE.store(base, Ordering::Release);
    true
}

/// Allocate from the page-backed heap, mapping physical frames on demand.
/// This early implementation is serialized and monotonic; individual frees
/// and heap compaction are intentionally not supported yet.
pub fn allocate_paged(size: usize, align: usize) -> *mut u8 {
    if size == 0 || align == 0 || !align.is_power_of_two() { return core::ptr::null_mut(); }
    let _guard = lock_paged();
    let base = PAGED_BASE.load(Ordering::Acquire);
    if base == 0 { return core::ptr::null_mut(); }
    let current = PAGED_NEXT.load(Ordering::Relaxed);
    let Some(aligned_address) = base.checked_add(current)
        .and_then(|p| p.checked_add(align - 1))
        .map(|p| p & !(align - 1)) else { return core::ptr::null_mut(); };
    let offset = aligned_address - base;
    let Some(end) = offset.checked_add(size) else { return core::ptr::null_mut(); };
    if end > PAGED_HEAP_SIZE { return core::ptr::null_mut(); }
    let required_pages = (end + PAGE_SIZE - 1) / PAGE_SIZE;
    let mut mapped = PAGED_MAPPED.load(Ordering::Relaxed);
    while mapped < required_pages {
        let Some(frame_address) = crate::frame::allocate() else { return core::ptr::null_mut(); };
        let virtual_address = base + mapped * PAGE_SIZE;
        if !crate::mmu::map_page(virtual_address as u64, frame_address, true, false) {
            let _ = crate::frame::free(frame_address);
            return core::ptr::null_mut();
        }
        unsafe {
            core::ptr::write_bytes(virtual_address as *mut u8, 0, PAGE_SIZE);
            PAGE_FRAMES[mapped] = frame_address;
            PAGE_ALLOCATED[mapped] = true;
        }
        mapped += 1;
        PAGED_MAPPED.store(mapped, Ordering::Release);
    }
    PAGED_NEXT.store(end, Ordering::Release);
    aligned_address as *mut u8
}

pub const fn paged_capacity() -> usize { PAGED_HEAP_SIZE }
pub fn paged_used() -> usize { PAGED_NEXT.load(Ordering::Acquire) }
pub fn paged_mapped_pages() -> usize { PAGED_MAPPED.load(Ordering::Acquire) }

const PAGE_HEAP_PAGES: usize = PAGED_HEAP_SIZE / PAGE_SIZE;
static mut PAGE_FRAMES: [u64; PAGE_HEAP_PAGES] = [0; PAGE_HEAP_PAGES];
static mut PAGE_ALLOCATED: [bool; PAGE_HEAP_PAGES] = [false; PAGE_HEAP_PAGES];
static mut PAGE_RUN_LENGTH: [usize; PAGE_HEAP_PAGES] = [0; PAGE_HEAP_PAGES];

/// Allocate a contiguous virtual run of whole pages, backed by individual frames.
pub fn allocate_pages(count: usize) -> *mut u8 {
    if count == 0 || count > PAGE_HEAP_PAGES { return core::ptr::null_mut(); }
    let _guard = lock_paged();
    let base = PAGED_BASE.load(Ordering::Acquire);
    if base == 0 { return core::ptr::null_mut(); }
    let mut start = None;
    let mut run = 0usize;
    for index in 0..PAGE_HEAP_PAGES {
        let occupied = unsafe { PAGE_ALLOCATED[index] };
        if occupied { run = 0; } else {
            run += 1;
            if run == count { start = Some(index + 1 - count); break; }
        }
    }
    let Some(first) = start else { return core::ptr::null_mut(); };
    let mut mapped = 0usize;
    while mapped < count {
        let Some(frame) = crate::frame::allocate() else { break; };
        let va = base + (first + mapped) * PAGE_SIZE;
        if !crate::mmu::map_page(va as u64, frame, true, false) {
            let _ = crate::frame::free(frame);
            break;
        }
        unsafe {
            PAGE_FRAMES[first + mapped] = frame;
            PAGE_ALLOCATED[first + mapped] = true;
            core::ptr::write_bytes(va as *mut u8, 0, PAGE_SIZE);
        }
        mapped += 1;
    }
    if mapped != count {
        while mapped > 0 {
            mapped -= 1;
            let va = base + (first + mapped) * PAGE_SIZE;
            let frame = unsafe { PAGE_FRAMES[first + mapped] };
            let _ = crate::mmu::map_page(va as u64, va as u64, true, true);
            let _ = crate::frame::free(frame);
            unsafe {
                PAGE_FRAMES[first + mapped] = 0;
                PAGE_ALLOCATED[first + mapped] = false;
            }
        }
        return core::ptr::null_mut();
    }
    unsafe { PAGE_RUN_LENGTH[first] = count; }
    (base + first * PAGE_SIZE) as *mut u8
}

/// Free exactly the whole-page allocation returned by allocate_pages.
/// Invalid, partial, and duplicate frees are rejected without changing state.
pub fn free_pages(pointer: *mut u8, count: usize) -> bool {
    if pointer.is_null() || count == 0 || (pointer as usize) % PAGE_SIZE != 0 { return false; }
    let _guard = lock_paged();
    let base = PAGED_BASE.load(Ordering::Acquire);
    let address = pointer as usize;
    let Some(end) = base.checked_add(PAGED_HEAP_SIZE) else { return false; };
    if address < base || address >= end { return false; }
    let first = (address - base) / PAGE_SIZE;
    if first.checked_add(count).map_or(true, |last| last > PAGE_HEAP_PAGES) { return false; }
    if unsafe { PAGE_RUN_LENGTH[first] != count } { return false; }
    for index in first..first + count {
        if !unsafe { PAGE_ALLOCATED[index] } || unsafe { PAGE_FRAMES[index] == 0 } { return false; }
    }
    // Validate the complete run before mutating any mapping.
    for index in first..first + count {
        let va = base + index * PAGE_SIZE;
        let frame = unsafe { PAGE_FRAMES[index] };
        if !crate::mmu::map_page(va as u64, va as u64, true, true) { return false; }
        if !crate::frame::free(frame) { return false; }
        unsafe {
            PAGE_FRAMES[index] = 0;
            PAGE_ALLOCATED[index] = false;
        }
    }
    unsafe { PAGE_RUN_LENGTH[first] = 0; }
    true
}


/// First-stage global allocator: each allocation owns a whole-page run.
/// This favors correctness and simple reclamation over small-object density;
/// slab classes will replace this backend once the kernel's object model grows.
pub struct KernelGlobalAllocator;

unsafe impl core::alloc::GlobalAlloc for KernelGlobalAllocator {
    unsafe fn alloc(&self, layout: core::alloc::Layout) -> *mut u8 {
        if layout.size() == 0 || layout.align() > PAGE_SIZE { return core::ptr::null_mut(); }
        let rounded = match layout.size().checked_add(PAGE_SIZE - 1) {
            Some(value) => value / PAGE_SIZE,
            None => return core::ptr::null_mut(),
        };
        allocate_pages(rounded)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: core::alloc::Layout) {
        if pointer.is_null() || layout.size() == 0 || layout.align() > PAGE_SIZE { return; }
        let count = match layout.size().checked_add(PAGE_SIZE - 1) {
            Some(value) => value / PAGE_SIZE,
            None => return,
        };
        let _ = free_pages(pointer, count);
    }
}

#[global_allocator]
static GLOBAL_ALLOCATOR: KernelGlobalAllocator = KernelGlobalAllocator;
