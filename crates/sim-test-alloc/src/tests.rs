use std::hint::black_box;
use std::io;
use std::path::Path;
use std::sync::Barrier;
use std::thread;

use super::{allocations, resident, resident_in};

/// A zeroed allocation is one `calloc`, whose untouched pages cost nothing: 32 MiB of zeros leave the resident memory
/// under 1 MiB above where it was.
#[test]
fn a_zeroed_allocation_counts_one_and_leaves_its_pages_untouched() {
    let before = resident().unwrap();
    let mut zeroed = Vec::new();
    let counted = allocations(|| zeroed = black_box(vec![0_u8; 32 << 20]));
    let grown = resident().unwrap().saturating_sub(before);
    assert_eq!(counted, 1);
    assert!(grown < 1 << 20, "{grown} bytes");
    assert_eq!(zeroed.len(), 32 << 20);
}

#[test]
fn a_missing_statm_is_an_error() {
    let error = resident_in(Path::new("/proc/self/no-statm")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

/// `/dev/null` reads empty: it has no second field.
#[test]
fn a_statm_without_a_second_field_is_invalid_data() {
    let error = resident_in(Path::new("/dev/null")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

/// The second field of `/proc/self/stat` is the command's name in parentheses, not a number.
#[test]
fn a_statm_whose_second_field_is_no_number_is_an_error() {
    let error = resident_in(Path::new("/proc/self/stat")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Other);
}

#[test]
fn a_vec_pushed_past_its_capacity_counts_its_reallocation() {
    let mut values = Vec::with_capacity(1);
    values.push(1_u32);
    let counted = allocations(|| {
        values.push(2);
        black_box(&values);
    });
    assert_eq!(counted, 1);
    assert_eq!(values, [1, 2]);
}

#[test]
fn nothing_allocated_counts_zero() {
    let mut values = Vec::with_capacity(2);
    assert_eq!(allocations(|| values.push(black_box(1_u32))), 0);
    assert_eq!(values, [1]);
}

/// The thread starts before `f`; `f` waits for it at `start`, and it reaches `done` only after its allocation, so the
/// allocation falls between the two reads of the counter.
#[test]
fn another_threads_allocation_counts_zero() {
    let start = Barrier::new(2);
    let done = Barrier::new(2);
    let counted = thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            drop(black_box(vec![1_u8; 64]));
            done.wait();
        });
        allocations(|| {
            start.wait();
            done.wait();
        })
    });
    assert_eq!(counted, 0);
}
