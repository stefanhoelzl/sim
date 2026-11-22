//! `map`, `zip`, `Either`, and `Change`.

use super::*;
use crate::time::Step;
use crate::time::testing::ps;

/// time.md's `irq()` with UIE 0: the mapped value never changes, and `map` passes UIF's set on as a change
/// (time.md "Timelines": a reported change at which the value stays is allowed).
#[test]
fn map_reports_every_change_of_its_source() {
    let uif = Step::now(false).then_at(ps(100), true);
    let uie = false;
    let irq = uif.map(move |uif| Level::from(uif && uie));
    assert_eq!(irq.value_at(ps(100)), Level::Low);
    assert_eq!(irq.next_change(ps(0)), Some(ps(100)));
    assert_eq!(format!("{irq:?}"), format!("Map {{ inner: {uif:?}, .. }}"));
}

#[test]
fn zip_pairs_the_values_and_takes_the_earlier_change() {
    let a = Step::now(0u8).then_at(ps(10), 1);
    let b = Step::now(false).then_at(ps(20), true);
    let both = a.zip(b);
    assert_eq!(both.value_at(ps(15)), (1, false));
    assert_eq!(both.next_change(ps(0)), Some(ps(10)));
    assert_eq!(both.next_change(ps(10)), Some(ps(20)));
    assert_eq!(both.next_change(ps(20)), None);
}

#[test]
fn earlier_takes_the_instant_that_comes() {
    assert_eq!(earlier(Some(ps(2)), Some(ps(1))), Some(ps(1)));
    assert_eq!(earlier(None, Some(ps(1))), Some(ps(1)));
    assert_eq!(earlier(Some(ps(2)), None), Some(ps(2)));
    assert_eq!(earlier::<Instant>(None, None), None);
}

#[test]
fn a_change_has_its_values_and_its_edge() {
    let rise = Change::new(Level::Low, Level::High);
    assert_eq!((rise.from(), rise.to()), (Level::Low, Level::High));
    assert!(rise.is_rising() && !rise.is_falling());
    let fall = Change::new(Level::High, Level::Low);
    assert!(fall.is_falling() && !fall.is_rising());
    let same = Change::new(Level::High, Level::High);
    assert!(!same.is_rising() && !same.is_falling());
}

/// An `Either` seeks in the arm a cell chose: a rise at 10 on the left, `false` forever on the right.
#[test]
fn either_seeks_in_its_chosen_arm() {
    type Rise = crate::time::Then<Step<bool>, bool>;
    let seek = |arm: Either<Rise, Step<bool>>, value| arm.seek_from(ps(0), value);
    let rise = || Step::now(false).then_at(ps(10), true);
    assert_eq!(seek(Either::Left(rise()), true), Some(ps(10)));
    assert_eq!(seek(Either::Right(Step::now(false)), true), None);
    assert_eq!(seek(Either::Right(Step::now(false)), false), Some(ps(0)));
}
