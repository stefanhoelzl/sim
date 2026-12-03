use std::hint::black_box;

use super::allocations;

#[test]
fn a_zeroed_allocation_counts_one() {
    assert_eq!(allocations(|| drop(black_box(vec![0_u8; 1 << 20]))), 1);
}

#[test]
fn a_vec_pushed_past_its_capacity_counts_its_reallocation() {
    let mut values = Vec::with_capacity(1);
    values.push(1_u32);
    let counted = allocations(|| {
        values.push(2);
        black_box(&values);
    });
    assert!(counted >= 1, "{counted}");
    assert_eq!(values, [1, 2]);
}

#[test]
fn nothing_allocated_counts_zero() {
    let mut values = Vec::with_capacity(2);
    assert_eq!(allocations(|| values.push(black_box(1_u32))), 0);
    assert_eq!(values, [1]);
}
