//! `check_timeline` and `check_seek` catch each broken clause and pass correct timelines.

use super::*;
use crate::time::testing::ps;
use crate::time::{Step, TimelineExt};

/// A step from `false` to `true` at `at`, whose `next_change` before it reports `reported`.
struct Broken {
    at: u64,
    reported: Option<u64>,
}

impl Timeline for Broken {
    type Value = bool;

    fn value_at(&self, t: Instant) -> bool {
        t.as_ps() >= self.at
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        if t.as_ps() < self.at {
            self.reported.map(ps)
        } else {
            None
        }
    }
}

/// A step from `false` to `true` at 100 whose `seek_from(t, true)` before it answers `answer`.
struct BadSeek(Option<u64>);

impl Timeline for BadSeek {
    type Value = bool;

    fn value_at(&self, t: Instant) -> bool {
        t.as_ps() >= 100
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        (t.as_ps() < 100).then_some(ps(100))
    }
}

impl Seek for BadSeek {
    fn seek_from(&self, t: Instant, v: bool) -> Option<Instant> {
        if self.value_at(t) == v {
            Some(t)
        } else if v {
            self.0.map(ps)
        } else {
            None
        }
    }
}

/// The same step whose `seek_from(t, false)` from 100 on answers 0, an instant before `t` that has the value.
struct EarlySeek;

impl Timeline for EarlySeek {
    type Value = bool;

    fn value_at(&self, t: Instant) -> bool {
        BadSeek(None).value_at(t)
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        BadSeek(None).next_change(t)
    }
}

impl Seek for EarlySeek {
    fn seek_from(&self, t: Instant, v: bool) -> Option<Instant> {
        match BadSeek(Some(100)).seek_from(t, v) {
            None => Some(Instant::ZERO),
            found => found,
        }
    }
}

#[test]
fn correct_timelines_pass() {
    check_timeline(&Step::now(false).then_at(ps(100), true));
    check_timeline(&Step::now(1u8));
    check_timeline(&Broken {
        at: 100,
        reported: Some(100),
    });
    check_seek(&BadSeek(Some(100)));
    let clock = anchor(Clock::root().divide(1_000));
    check_timeline(&clock);
    check_seek(&clock);
}

/// A reported change at which the value stays is allowed.
#[test]
fn a_reported_change_that_changes_nothing_passes() {
    check_timeline(&Step::now(false).then_at(ps(100), true).map(|_| 0u8));
}

#[test]
#[should_panic(expected = "constant")]
fn a_change_before_next_change_is_caught() {
    check_timeline(&Broken {
        at: 100,
        reported: Some(200),
    });
}

#[test]
#[should_panic(expected = "after")]
fn a_next_change_at_or_before_the_instant_is_caught() {
    check_timeline(&Broken {
        at: 100,
        reported: Some(0),
    });
}

#[test]
#[should_panic(expected = "never-changes")]
fn none_with_a_later_change_is_caught() {
    check_timeline(&Broken {
        at: 100,
        reported: None,
    });
}

#[test]
#[should_panic(expected = "seek-value")]
fn a_seek_to_an_instant_with_another_value_is_caught() {
    check_seek(&BadSeek(Some(50)));
}

#[test]
#[should_panic(expected = "seek-value: seek_from(Instant(100)) gives Instant(0), before it")]
fn a_seek_to_an_earlier_instant_with_the_value_is_caught() {
    check_seek(&EarlySeek);
}

#[test]
#[should_panic(expected = "seek-first")]
fn a_seek_that_is_not_the_first_is_caught() {
    check_seek(&BadSeek(Some(150)));
}

#[test]
#[should_panic(expected = "seek-first")]
fn a_seek_that_misses_the_value_is_caught() {
    check_seek(&BadSeek(None));
}

/// The test anchoring gives the framework's values: a continuation, a restart, and a load.
#[test]
fn the_test_anchoring_is_the_frameworks() {
    let c = anchor(Clock::root().divide(10));
    let moved = continued(&c, Clock::root().divide(20), ps(25));
    assert_eq!(moved.next_change(ps(25)), Some(ps(40)));
    assert_eq!(restart(&c, ps(25)).next_change(ps(25)), Some(ps(35)));
    let cnt = anchor(crate::time::Counter::on(c).wrap(9));
    assert_eq!(load(&cnt, ps(25), 7).value_at(ps(30)), 8);
}

/// `first_set` gives the instant of a source's first set at or after the open of an instant: a stamp's event at
/// its own instant, none after it.
#[test]
fn first_set_finds_a_source_s_set_from_the_open_of_an_instant() {
    let ug = Step::events(&stamp(Some(ps(5))));
    assert_eq!(first_set(&ug, ps(0)), Some(ps(5)));
    assert_eq!(first_set(&ug, ps(5)), Some(ps(5)));
    assert_eq!(first_set(&ug, ps(6)), None);
}
