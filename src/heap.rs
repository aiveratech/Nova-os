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

#[allow(dead_code)]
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
    // Preflight the entire physical batch before changing virtual mappings.
    let frames = unsafe {
        core::slice::from_raw_parts(core::ptr::addr_of!(PAGE_FRAMES[first]), count)
    };
    if !crate::frame::can_free_many(frames) { return false; }
    let mut remapped = 0usize;
    while remapped < count {
        let index = first + remapped;
        let va = base + index * PAGE_SIZE;
        if !crate::mmu::map_page(va as u64, va as u64, true, true) {
            // Restore every mapping already changed; ownership remains untouched.
            while remapped > 0 {
                remapped -= 1;
                let rollback_index = first + remapped;
                let rollback_va = base + rollback_index * PAGE_SIZE;
                let rollback_frame = unsafe { PAGE_FRAMES[rollback_index] };
                let _ = crate::mmu::map_page(rollback_va as u64, rollback_frame, true, false);
            }
            return false;
        }
        remapped += 1;
    }
    // Frame operations are serialized by the page-heap lock in this single-core
    // kernel; the preflight guarantees capacity and ownership for the whole batch.
    if !crate::frame::free_many(frames) {
        for index in first..first + count {
            let va = base + index * PAGE_SIZE;
            let frame = unsafe { PAGE_FRAMES[index] };
            let _ = crate::mmu::map_page(va as u64, frame, true, false);
        }
        return false;
    }
    for index in first..first + count {
        unsafe {
            PAGE_FRAMES[index] = 0;
            PAGE_ALLOCATED[index] = false;
        }
    }
    unsafe { PAGE_RUN_LENGTH[first] = 0; }
    true
}


// Small-object allocator: each slab owns one page and serves a fixed size class.
const SLAB_CLASSES: [usize; 8] = [16, 32, 64, 128, 256, 512, 1024, 2048];
const MAX_SLABS: usize = 128;
#[derive(Clone, Copy)]
struct Slab {
    page: usize,
    class_size: usize,
    used: usize,
    bitmap: [u64; 4],
}
const EMPTY_SLAB: Slab = Slab { page: 0, class_size: 0, used: 0, bitmap: [0; 4] };
static mut SLABS: [Slab; MAX_SLABS] = [EMPTY_SLAB; MAX_SLABS];
static GLOBAL_LOCK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
struct GlobalGuard;
impl Drop for GlobalGuard {
    fn drop(&mut self) { GLOBAL_LOCK.store(false, Ordering::Release); }
}
fn lock_global() -> GlobalGuard {
    while GLOBAL_LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    GlobalGuard
}
fn slab_class(size: usize, align: usize) -> Option<(usize, usize)> {
    let need = core::cmp::max(size, align);
    SLAB_CLASSES.iter().enumerate().find(|(_, class)| **class >= need).map(|(i, class)| (i, *class))
}
fn allocate_small(_class_index: usize, class_size: usize) -> *mut u8 {
    let _guard = lock_global();
    let mut free_slot = None;
    let mut free_meta = None;
    unsafe {
        for index in 0..MAX_SLABS {
            let slab = &SLABS[index];
            if slab.page == 0 {
                if free_meta.is_none() { free_meta = Some(index); }
                continue;
            }
            if slab.class_size != class_size { continue; }
            let slots = PAGE_SIZE / class_size;
            for slot in 0..slots {
                let word = slot / 64;
                let mask = 1u64 << (slot % 64);
                if slab.bitmap[word] & mask == 0 {
                    free_slot = Some((index, slot));
                    break;
                }
            }
            if free_slot.is_some() { break; }
        }
        if free_slot.is_none() {
            let Some(meta) = free_meta else { return core::ptr::null_mut(); };
            let page = allocate_pages(1);
            if page.is_null() { return core::ptr::null_mut(); }
            SLABS[meta] = Slab { page: page as usize, class_size, used: 0, bitmap: [0; 4] };
            free_slot = Some((meta, 0));
        }
        let (index, slot) = free_slot.unwrap();
        let slab = &mut SLABS[index];
        slab.bitmap[slot / 64] |= 1u64 << (slot % 64);
        slab.used += 1;
        (slab.page + slot * class_size) as *mut u8
    }
}
fn release_small(pointer: *mut u8, class_size: usize) {
    let _guard = lock_global();
    let address = pointer as usize;
    let page = address & !(PAGE_SIZE - 1);
    unsafe {
        for index in 0..MAX_SLABS {
            let slab = &mut SLABS[index];
            if slab.page != page || slab.class_size != class_size { continue; }
            let offset = address - page;
            if offset >= PAGE_SIZE || offset % class_size != 0 { return; }
            let slot = offset / class_size;
            let mask = 1u64 << (slot % 64);
            if slab.bitmap[slot / 64] & mask == 0 { return; }
            slab.bitmap[slot / 64] &= !mask;
            slab.used -= 1;
            if slab.used == 0 && free_pages(page as *mut u8, 1) {
                *slab = EMPTY_SLAB;
            }
            return;
        }
    }
}

/// Global allocator with 16–2048 byte slabs and page-run fallback.
pub struct KernelGlobalAllocator;
unsafe impl core::alloc::GlobalAlloc for KernelGlobalAllocator {
    unsafe fn alloc(&self, layout: core::alloc::Layout) -> *mut u8 {
        if layout.size() == 0 || layout.align() > PAGE_SIZE { return core::ptr::null_mut(); }
        if let Some((class_index, class_size)) = slab_class(layout.size(), layout.align()) {
            return allocate_small(class_index, class_size);
        }
        let Some(rounded) = layout.size().checked_add(PAGE_SIZE - 1) else { return core::ptr::null_mut(); };
        allocate_pages(rounded / PAGE_SIZE)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: core::alloc::Layout) {
        if pointer.is_null() || layout.size() == 0 || layout.align() > PAGE_SIZE { return; }
        if let Some((_, class_size)) = slab_class(layout.size(), layout.align()) {
            release_small(pointer, class_size);
            return;
        }
        let Some(rounded) = layout.size().checked_add(PAGE_SIZE - 1) else { return; };
        let _ = free_pages(pointer, rounded / PAGE_SIZE);
    }
}
#[global_allocator]
static GLOBAL_ALLOCATOR: KernelGlobalAllocator = KernelGlobalAllocator;
