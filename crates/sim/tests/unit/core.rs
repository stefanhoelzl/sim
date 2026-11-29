//! The cycle budget and the core state.

use sim::time::{CycleAt, CycleCount};
use sim::{CoreState, CycleBudget, Slot};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum R {
    A,
    B,
}

impl Slot for R {
    const COUNT: usize = 2;

    fn index(self) -> usize {
        self as usize
    }
}

#[test]
fn a_core_state_is_its_pc_and_its_slots_words() {
    let mut state = CoreState::<R>::default();
    assert_eq!((state.pc(), state.words()), (0, &[0, 0][..]));
    state[R::B] = 0xB;
    state[R::A] = 0xA;
    state.set_pc(0x100);
    assert_eq!(
        (state.pc(), state[R::A], state[R::B], state.words()),
        (0x100, 0xA, 0xB, &[0xA, 0xB][..])
    );
    let copy = state.clone();
    assert_eq!(copy, state);
    state[R::A] = 0;
    assert_ne!(copy, state);
    let mut moved = copy.clone();
    moved.set_pc(0x104);
    assert_ne!(copy, moved);
    assert_eq!(format!("{copy:x?}"), "CoreState { pc: 100, words: [a, b] }");
}
