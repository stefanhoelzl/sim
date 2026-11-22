//! A counter on a counting clock (time.md "Clocks", `Clock::counting`): it steps at the instant of each edge, as
//! a form of its own or on an anchored counting clock, and the step of the instant carries its wrap.

use super::*;
use crate::time::testing::{every, items, line, ps, recompute};
use crate::time::{Change, LevelChange};
use crate::{Level, Sampled};

fn rising(change: Change<Level>) -> bool {
    change.is_rising()
}

const SWINGS: [(u64, Level); 3] = [(10, Level::High), (20, Level::Low), (30, Level::High)];

#[test]
fn a_counter_on_a_counting_clock_steps_at_each_edge_and_wraps() {
    let form = |l: &Sampled<Level>| Counter::on(Clock::counting(l, rising)).wrap(1);
    let mut cnt = Anchored::<Counter>::fresh(&form(&line(Level::Low)), ps(0));
    let mut values = vec![];
    for (t, level) in SWINGS {
        cnt = recompute(&cnt, form(&line(level)), ps(t));
        values.push(cnt.value_at(ps(t)));
    }
    assert_eq!(values, [1, 1, 0], "0 -> 1, then the wrap to 0");
    let entry = cnt.entry_at(ps(30)).expect("a step at the edge's instant");
    assert_eq!((entry.before, entry.reached, entry.wrapped), (1, 0, true));
}

#[test]
fn a_counter_on_an_anchored_counting_clock_steps_at_each_edge() {
    let mut clock = Anchored::<Clock>::fresh(Clock::counting(&line(Level::Low), rising), ps(0));
    let mut cnt = Anchored::<Counter>::fresh(&Counter::on(clock), ps(0));
    for (t, level) in SWINGS {
        clock = recompute(&clock, Clock::counting(&line(level), rising), ps(t));
        cnt = recompute(&cnt, Counter::on(clock), ps(t));
    }
    assert_eq!(cnt.value_at(ps(30)), 2);
}

#[test]
fn items_in_two_evaluations_of_one_instant_make_one_step_with_both() {
    let form = |n| Counter::on(Clock::counting(&items(n), every)).wrap(2);
    let first = Anchored::<Counter>::fresh(&form(0), ps(0));
    let one = recompute(&first, form(2), ps(10));
    let both = recompute(&one, form(3), ps(10));
    assert_eq!(
        both.value_at(ps(10)),
        0,
        "0 -> 2, then the wrap to 0 in the same instant"
    );
    let entry = both.entry_at(ps(10)).expect("a step at the instant");
    assert_eq!((entry.before, entry.reached, entry.wrapped), (0, 0, true));
}
