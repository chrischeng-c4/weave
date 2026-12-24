//! An allocator that counts, for the benchmark and its test only. A count does
//! not change with the load of the machine.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The number of counts that run now, on all threads. With none, the allocator
/// only reads this, so that the count costs no time in the runs that measure
/// time. A number and not a switch: the tests count on several threads.
static COUNTS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static COUNT: Cell<u64> = const { Cell::new(0) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
}

/// The system allocator. It counts each allocation and each reallocation of
/// this thread, and the bytes that they asked for.
struct Counting;

fn note(bytes: usize) {
    if COUNTS.load(Ordering::Relaxed) == 0 {
        return;
    }
    // `try_with`: a thread that ends still frees and allocates.
    let _ = COUNT.try_with(|count| count.set(count.get() + 1));
    let _ = BYTES.try_with(|total| total.set(total.get() + bytes as u64));
}

// SAFETY: each method gives its arguments to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: the caller keeps the contract of `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note(size);
        // SAFETY: the caller keeps the contract of `realloc`.
        unsafe { System.realloc(pointer, layout, size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller keeps the contract of `dealloc`.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The allocations of one piece of work.
#[derive(Clone, Copy, Debug)]
pub struct Cost {
    pub allocations: u64,
    pub bytes: u64,
}

/// The allocations and bytes of `work` on this thread, and what it gives. The
/// result is dropped by the caller, after the count.
pub fn count<T>(work: impl FnOnce() -> T) -> (Cost, T) {
    let start = (COUNT.get(), BYTES.get());
    COUNTS.fetch_add(1, Ordering::Relaxed);
    let result = work();
    COUNTS.fetch_sub(1, Ordering::Relaxed);
    let cost = Cost {
        allocations: COUNT.get() - start.0,
        bytes: BYTES.get() - start.1,
    };
    (cost, result)
}
