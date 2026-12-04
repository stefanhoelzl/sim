#![doc = include_str!("../README.md")]
#![deny(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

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
/// use sim_test_support::allocations;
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

pub mod routes;
pub mod wide;

#[cfg(test)]
mod tests;

#[cfg(target_os = "linux")]
mod watchdog;

// On a host other than Linux the limits of the unit tests aren't enforced, and the binary says so once.
// SAFETY: the constructor runs once, before `main`, and only writes a line to the standard error, which std allows
// before `main`. `ctor!` allows the `unsafe` of its own expansion.
#[cfg(not(target_os = "linux"))]
ctor::declarative::ctor! {
    #[ctor(unsafe)]
    fn before_main() {
        eprintln!("sim-test-support: the watchdog runs on Linux only; this binary's tests run without their limits");
    }
}

/// One test per value of a sweep's domain, or per combination of two domains, each named by its values.
///
/// Each test calls the sweep's check with its values: `test_each!(check; [a = 0, b = 1])` gives the tests `a` and `b`,
/// which call `check(0)` and `check(1)`; `test_each!(check; [a = 0, ...]; [x = 'x', ...])` a module per value of the
/// first domain with a test per value of the second, `a::x` calling `super::check(0, 'x')`. The values are literals or
/// paths from the crate root, since the tests of two domains lie in a module of their own. With
/// `const LIST: &[T] = [a = 0, ...]` as its first domain, it also names the first domain's values `LIST`, in their
/// order, for a test that compares the domain with where it comes from. The tests of a sweep cover its domain by
/// construction, a failure names its combination, and each test runs one combination's share of the sweep's time.
///
/// # Examples
///
/// ```
/// fn check(first: u32, second: u32) {
///     assert!(first < second);
/// }
///
/// mod pairs {
///     use super::check;
///
///     sim_test_support::test_each!(check; [one = 1, two = 2]; [three = 3, four = 4]);
/// }
/// # fn main() {}
/// ```
#[macro_export]
macro_rules! test_each {
    ($check:ident; [$($a:ident = $av:expr),+ $(,)?]) => {
        $(
            #[test]
            fn $a() {
                $check($av);
            }
        )+
    };
    ($check:ident; [$($a:ident = $av:expr),+ $(,)?]; $bs:tt) => {
        $($crate::test_each!(@row $check; $a = $av; $bs);)+
    };
    ($check:ident; const $list:ident: $ty:ty = [$($a:ident = $av:expr),+ $(,)?]; $bs:tt) => {
        const $list: $ty = &[$($av),+];
        $crate::test_each!($check; [$($a = $av),+]; $bs);
    };
    (@row $check:ident; $a:ident = $av:expr; [$($b:ident = $bv:expr),+ $(,)?]) => {
        mod $a {
            $(
                #[test]
                fn $b() {
                    super::$check($av, $bv);
                }
            )+
        }
    };
}
