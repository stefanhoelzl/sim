//! The cycle budget.

use sim::CycleBudget;
use sim::time::{CycleAt, CycleCount};

#[test]
fn a_budget_starts_at_cycle_0_and_charges_add_up() {
    let mut budget = CycleBudget::new(CycleAt::new(5));
    assert_eq!(budget.now(), CycleAt::ZERO);
    assert!(budget.has_time());
    budget.charge(CycleCount::new(4));
    assert!(budget.has_time());
    budget.charge(CycleCount::new(1));
    assert!(!budget.has_time());
    budget.charge(CycleCount::new(3));
    assert_eq!(budget.now(), CycleAt::new(8));
}

#[test]
fn a_new_deadline_leaves_now() {
    let mut budget = CycleBudget::new(CycleAt::new(5));
    budget.charge(CycleCount::new(7));
    budget.set_deadline(CycleAt::new(9));
    assert_eq!(budget.now(), CycleAt::new(7));
    assert!(budget.has_time());
    budget.charge(CycleCount::new(1));
    assert!(budget.has_time());
    budget.charge(CycleCount::new(1));
    assert!(!budget.has_time());
    budget.set_deadline(CycleAt::new(3));
    assert_eq!(budget.now(), CycleAt::new(9));
    assert!(!budget.has_time());
}
