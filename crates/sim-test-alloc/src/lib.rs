#![doc = include_str!("../README.md")]
#![deny(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::Path;
use std::{fs, io};

thread_local! {
    /// The allocations and reallocations this thread has made, wrapping.
    static COUNTED: Cell<usize> = const { Cell::new(0) };
}

/// Counts one allocation or reallocation of this thread. It wraps: an allocator must not unwind, and the tests build
/// with overflow checks.
fn count() {
    COUNTED.with(|counted| counted.set(counted.get().wrapping_add(1)));
}

/// The system allocator, counted per thread: `alloc`, `alloc_zeroed`, and `realloc` count one each, `dealloc` nothing.
struct Counting;

#[expect(
    unsafe_code,
    reason = "the one global allocator of the allocation tests (coding-guidelines.md, \"unsafe\")"
)]
// SAFETY: each method calls the same method of `System` with the same arguments, so the caller's `GlobalAlloc` contract
// passes to `System` unchanged. Counting inside the allocator is sound: `COUNTED` is a const-initialized `Cell<usize>`,
// which lives in native thread-local storage, so its first access allocates nothing and can't re-enter the allocator;
// and it has no destructor, so `with` can't panic during a thread's teardown.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's contract of `GlobalAlloc::alloc` passes to `System` unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract of `GlobalAlloc::dealloc` passes to `System` unchanged; `System` made `ptr`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's contract of `GlobalAlloc::alloc_zeroed` passes to `System` unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: the caller's contract of `GlobalAlloc::realloc` passes to `System` unchanged; `System` made `ptr`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// The process's allocator in every binary that links this crate: the system allocator, counted per thread.
#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The allocations and reallocations the calling thread makes while `f` runs.
///
/// Another thread's allocations don't count, so the measure is exact under any test runner.
///
/// # Examples
///
/// ```
/// use std::hint::black_box;
///
/// use sim_test_alloc::allocations;
///
/// let mut values = Vec::with_capacity(4);
/// assert_eq!(allocations(|| values.push(black_box(1))), 0);
/// assert_eq!(allocations(|| drop(black_box(vec![0_u8; 64]))), 1);
/// ```
#[must_use]
pub fn allocations(f: impl FnOnce()) -> usize {
    let before = COUNTED.with(Cell::get);
    f();
    COUNTED.with(Cell::get).wrapping_sub(before)
}

/// The process's resident memory in bytes: the second field of `/proc/self/statm`, in pages of 4 KiB (the base page
/// of x86-64, the translator's only host).
///
/// # Errors
///
/// Fails when `/proc/self/statm` can't be read or its second field isn't a number.
///
/// # Examples
///
/// ```
/// assert!(sim_test_alloc::resident()? > 0);
/// # Ok::<(), std::io::Error>(())
/// ```
pub fn resident() -> io::Result<usize> {
    resident_in(Path::new("/proc/self/statm"))
}

/// The resident memory in bytes that the `statm` file at `statm` states.
fn resident_in(statm: &Path) -> io::Result<usize> {
    let statm = fs::read_to_string(statm)?;
    let pages = statm
        .split_whitespace()
        .nth(1)
        .ok_or(io::ErrorKind::InvalidData)?;
    let pages: usize = pages.parse().map_err(io::Error::other)?;
    Ok(pages * 4096)
}

#[cfg(test)]
mod tests;
