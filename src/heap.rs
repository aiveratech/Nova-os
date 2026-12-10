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
