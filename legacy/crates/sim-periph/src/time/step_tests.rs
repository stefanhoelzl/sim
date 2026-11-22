//! Steps: chains of 0 to 5 changes, changes at and before an instant, counts of an anchored clock, events, and
//! `Either`.

use super::*;
use crate::time::check::stamp;
use crate::time::testing::{ps, recompute};
use crate::time::{ClockEnable, TimelineExt};

#[test]
fn a_step_without_changes_is_constant() {
    let s = Step::now(7u8);
    assert_eq!(s.value_at(ps(0)), 7);
    assert_eq!(s.value_at(Instant::MAX), 7);
    assert_eq!(s.next_change(ps(0)), None);
}

#[test]
fn one_and_two_changes() {
    let one = Step::now(0u8).then_at(ps(10), 1);
    assert_eq!((one.value_at(ps(9)), one.value_at(ps(10))), (0, 1));
    assert_eq!(one.next_change(ps(0)), Some(ps(10)));
    assert_eq!(one.next_change(ps(10)), None);
    let two = one.then_at(ps(20), 2);
    assert_eq!(two.value_at(ps(15)), 1);
    assert_eq!(two.next_change(ps(5)), Some(ps(10)));
    assert_eq!(
        two.next_change(ps(10)),
        Some(ps(20)),
        "at a change: the value is the new one, the next the following"
    );
    assert_eq!(two.value_at(ps(10)), 1);
    assert_eq!(two.next_change(ps(20)), None);
}

#[test]
fn a_change_before_the_instant_is_the_value() {
    let s = Step::now(false).then_at(ps(10), true);
    assert!(s.value_at(ps(50)));
    assert_eq!(s.next_change(ps(50)), None);
}

#[test]
fn of_two_changes_at_one_instant_the_later_wins() {
    let s = Step::now(0u8).then_at(ps(10), 1).then_at(ps(10), 2);
    assert_eq!(s.value_at(ps(10)), 2);
    assert_eq!(s.next_change(ps(0)), Some(ps(10)));
}

/// A chain of steps has no limit.
#[test]
fn a_chain_of_five_changes() {
    let s = Step::now(0u8)
        .then_at(ps(10), 1)
        .then_at(ps(20), 2)
        .then_at(ps(30), 3)
        .then_at(ps(40), 4)
        .then_at(ps(50), 5);
    let values: Vec<u8> = [5, 15, 25, 35, 45, 55]
        .iter()
        .map(|&t| s.value_at(ps(t)))
        .collect();
    assert_eq!(values, [0, 1, 2, 3, 4, 5]);
    assert_eq!(s.next_change(ps(35)), Some(ps(40)));
}

/// `then_at_count` on root / 10 restarted at 25 with count 2 (edges at 35, 45, ..): a count above the anchor's at
/// its edge, a count at or below it holds from the start, and a count a stopped clock never reaches never comes.
#[test]
fn then_at_count_follows_the_anchored_clock() {
    let first = Anchored::first(Clock::root().divide(10));
    let clock = first.restart(ps(25));
    let above = Step::now(false).then_at_count(clock, 4, true);
    assert_eq!(above.next_change(ps(25)), Some(ps(45)));
    assert!(!above.value_at(ps(44)));
    for count in [2, 1] {
        let past = Step::now(false).then_at_count(clock, count, true);
        assert!(past.value_at(ps(0)), "count {count}");
        assert_eq!(past.next_change(ps(0)), None);
    }
    let moved = recompute(
        &first,
        Clock::root().divide(10).gate(ClockEnable::Disabled),
        ps(25),
    );
    let never = Step::now(false)
        .then_at_count(moved, 4, true)
        .then_at_count(moved, 2, true);
    assert!(never.value_at(ps(0)), "the count at the anchor is past");
    let only_never = Step::now(false)
        .then_at(ps(5), false)
        .then_at_count(moved, 4, true);
    assert!(!only_never.value_at(Instant::MAX));
    assert_eq!(only_never.next_change(ps(0)), Some(ps(5)));
    assert_eq!(only_never.next_change(ps(5)), None);
}

/// One chain type, `Then<Then<Step<bool>, bool>, bool>`, through every case of `Then`: a change that never comes
/// (the step before it rules), a change of the step before it first, the change itself, and after it.
#[test]
fn every_case_of_then_in_one_chain_type() {
    let stopped = Anchored::first(Clock::root().gate(ClockEnable::Disabled));
    let never = Step::now(false)
        .then_at(ps(10), true)
        .then_at_count(stopped, 1, false);
    assert_eq!(never.next_change(ps(0)), Some(ps(10)));
    assert!(never.value_at(Instant::MAX));
    let off = Step::now(false)
        .then_at(ps(10), true)
        .then_at(ps(20), false);
    assert_eq!(
        off.next_change(ps(0)),
        Some(ps(10)),
        "the step before it changes first"
    );
    assert_eq!(off.next_change(ps(15)), Some(ps(20)));
    assert_eq!(off.next_change(ps(20)), None);
    assert!(off.value_at(ps(15)));
    assert!(!off.value_at(ps(20)));
}

/// USART TC (time.md "Steps"): a frame of 10 edges from count 1 at 12 345 ps on 100 MHz ends at count 11,
/// 110 000 ps; after a change to 50 MHz at 50 000 (count 5, phase 0), at 70 000 + 5 * 20 000 = 170 000.
#[test]
fn a_count_step_follows_a_clock_change() {
    let mut ker = Anchored::first(Clock::root().divide(10_000));
    let end = ker.value_at(ps(12_345)) + 10;
    assert_eq!(
        Step::now(false)
            .then_at_count(ker, end, true)
            .next_change(ps(12_345)),
        Some(ps(110_000))
    );
    ker = recompute(&ker, Clock::root().divide(20_000), ps(50_000));
    assert_eq!(
        Step::now(false)
            .then_at_count(ker, end, true)
            .next_change(ps(50_000)),
        Some(ps(170_000))
    );
}

#[test]
fn events_are_false_before_and_true_from_the_instant() {
    let e = Step::events(&stamp(Some(ps(100))));
    assert!(!e.value_at(ps(99)));
    assert!(e.value_at(ps(100)));
    assert_eq!(e.next_change(ps(0)), Some(ps(100)));
    assert_eq!(e.next_change(ps(100)), None);
    for never in [
        Step::events(&stamp(None)),
        Step::events(&stamp(Some(Instant::MAX))),
    ] {
        assert!(!never.value_at(Instant::MAX));
        assert_eq!(never.next_change(ps(0)), None);
    }
}

/// time.md's `tc()`: the arms of a `match` as one type, each with its own values and next changes.
#[test]
fn either_joins_the_arms_of_a_match() {
    let tc = |frame: Option<u64>| match frame {
        Some(end) => Step::now(false).then_at(ps(end), true).left(),
        None => Step::now(true).right(),
    };
    let busy = tc(Some(100));
    assert!(!busy.value_at(ps(50)));
    assert_eq!(busy.next_change(ps(50)), Some(ps(100)));
    let idle = tc(None);
    assert!(idle.value_at(ps(50)));
    assert_eq!(idle.next_change(ps(50)), None);
}

/// `seek_from` of a chain: 0, 1 from 100, 2 from 200. Before an instant the step before it answers, from it on `w`;
/// a value neither has never comes.
#[test]
fn a_chain_seeks_through_its_steps() {
    let chain = Step::now(0u8).then_at(ps(100), 1).then_at(ps(200), 2);
    assert_eq!(chain.seek_from(ps(0), 0), Some(ps(0)));
    assert_eq!(chain.seek_from(ps(0), 1), Some(ps(100)));
    assert_eq!(chain.seek_from(ps(50), 2), Some(ps(200)));
    assert_eq!(chain.seek_from(ps(250), 2), Some(ps(250)));
    assert_eq!(chain.seek_from(ps(250), 1), None, "past it");
    assert_eq!(chain.seek_from(ps(0), 3), None, "no step has it");
}

/// A change that never comes (a stopped clock's count) leaves the step before it; a step of the same type whose
/// instant comes answers by its instant.
#[test]
fn a_step_whose_instant_never_comes_seeks_as_the_step_before_it() {
    let stopped = Anchored::first(Clock::root().gate(ClockEnable::Disabled));
    let never = Step::now(false).then_at_count(stopped, 1, true);
    assert_eq!(never.seek_from(ps(0), true), None);
    assert_eq!(never.seek_from(ps(5), false), Some(ps(5)));
    let rise = Step::now(false).then_at(ps(10), true);
    assert_eq!(
        rise.seek_from(ps(0), true),
        Some(ps(10)),
        "of the same type: the instant itself"
    );
    assert_eq!(
        rise.seek_from(ps(0), false),
        Some(ps(0)),
        "the step before it"
    );
    assert_eq!(rise.seek_from(ps(20), false), None, "past it");
}
