#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use std::alloc::System;

use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};

/// The process's allocator in every binary that links this crate: the system allocator, counted.
#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// The allocations and reallocations of the process while `f` runs.
///
/// The count is the process's: it is exact only while no other thread allocates, as under nextest, which runs each
/// test in its own process. Another thread's allocations only raise it.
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
    let region = Region::new(ALLOCATOR);
    f();
    let change = region.change();
    change.allocations + change.reallocations
}

#[cfg(test)]
mod tests;
