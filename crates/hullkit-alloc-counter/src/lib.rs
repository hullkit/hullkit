//! Test-only global allocator that counts heap activity.
//!
//! Allocation-free contracts are tested by installing [`CountingAllocator`] as the global
//! allocator in a dedicated integration test, taking a [`snapshot`] after setup, running the
//! operation under test, and checking that no allocation, reallocation or deallocation happened.
//!
//! ```ignore
//! use hullkit_alloc_counter::{CountingAllocator, snapshot};
//!
//! #[global_allocator]
//! static GLOBAL: CountingAllocator = CountingAllocator;
//!
//! let before = snapshot();
//! run_operation_under_test();
//! assert_eq!(snapshot(), before);
//! ```
//!
//! Run such tests alone and serially (`-- --test-threads=1`), because the counters are global.
//! A passing test proves only the paths and inputs it exercised.
//!
//! # Memory profile
//!
//! Not applicable: test support only, never linked into shipped binaries.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static DEALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

/// Heap activity counted since the process started.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeapActivity {
    /// Calls to `alloc`, `alloc_zeroed` and `realloc`.
    pub allocations: usize,
    /// Calls to `dealloc`.
    pub deallocations: usize,
}

/// Returns the heap activity counted so far.
#[must_use]
pub fn snapshot() -> HeapActivity {
    HeapActivity {
        allocations: ALLOCATIONS.load(Ordering::Relaxed),
        deallocations: DEALLOCATIONS.load(Ordering::Relaxed),
    }
}

/// A global allocator that forwards to [`System`] and counts every call.
#[derive(Clone, Copy, Debug, Default)]
pub struct CountingAllocator;

#[expect(
    unsafe_code,
    reason = "GlobalAlloc is an unsafe trait; every method forwards to System"
)]
// SAFETY: each method forwards its arguments unchanged to `System`, which upholds the
// `GlobalAlloc` contract. Counting uses relaxed atomics and never allocates.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract for `layout`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract for `layout`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        DEALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `ptr` was returned by this allocator, which forwards to `System`, for `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `ptr` came from `System` via this allocator with `layout`; the caller upholds
        // `GlobalAlloc::realloc`'s contract for `new_size`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}
