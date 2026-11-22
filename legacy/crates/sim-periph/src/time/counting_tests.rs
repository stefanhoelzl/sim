//! The counting clock of time.md "Clocks" (`Clock::counting`): one edge for every change of its input that passes
//! the predicate, one per item of a stream input, counted where the framework continues the clock at the instant
//! of the change; the gates and prescalers after it, the clocks fed by it, and the rules where none counts (a
//! change that fails, another source before, another input, a ratio after it).

use super::*;
use crate::time::testing::{every, items, line, none, ps, recompute};
use crate::time::{Change, LevelChange};
use crate::{Level, Sampled};

fn rising(change: Change<Level>) -> bool {
    change.is_rising()
}

fn falling(change: Change<Level>) -> bool {
    change.is_falling()
}

const HIGH: Level = Level::High;
const LOW: Level = Level::Low;

/// The clock `form` of a line, anchored at 0 on a low line, then continued at each `(ps, level)`: every value.
fn run(form: impl Fn(&Sampled<Level>) -> Clock, changes: &[(u64, Level)]) -> Vec<Anchored<Clock>> {
    let mut clock = Anchored::<Clock>::fresh(form(&line(LOW)), ps(0));
    let mut out = vec![clock];
    for &(t, level) in changes {
        clock = recompute(&clock, form(&line(level)), ps(t));
        out.push(clock);
    }
    out
}

/// The count of each value of `clocks` at `t`.
fn counts(clocks: &[Anchored<Clock>], t: u64) -> Vec<u64> {
    clocks.iter().map(|c| c.value_at(ps(t))).collect()
}

#[test]
fn a_change_that_passes_the_predicate_is_one_edge_at_its_instant() {
    let c = run(|l| Clock::counting(l, rising), &[(10, HIGH)]);
    assert_eq!(counts(&c, 10), [0, 1], "the edge at the change");
    assert_eq!(c[1].value_at(ps(1_000_000)), 1, "no edge after it");
    assert_eq!(
        c[1].next_change(ps(10)),
        None,
        "a counting clock has no edge ahead"
    );
    assert_eq!(c[1].freq(), None);
}

#[test]
fn a_change_that_fails_the_predicate_is_no_edge_but_the_next_change_starts_from_it() {
    let c = run(
        |l| Clock::counting(l, rising),
        &[(10, HIGH), (20, LOW), (30, HIGH)],
    );
    assert_eq!(
        counts(&c, 40),
        [0, 1, 1, 2],
        "the fall counts nothing; the next rise counts"
    );
    let f = run(|l| Clock::counting(l, falling), &[(10, HIGH), (20, LOW)]);
    assert_eq!(counts(&f, 30), [0, 0, 1], "a rise kept, then a fall");
}

#[test]
fn an_unchanged_value_is_no_edge_and_continues_as_itself() {
    let c = run(|l| Clock::counting(l, rising), &[(10, HIGH), (20, HIGH)]);
    assert_eq!(c[2], c[1], "the same value: the clock before itself");
}

#[test]
fn a_bool_input_counts_its_changes_that_pass() {
    let mut on = Sampled::<bool>::default();
    let first = Anchored::<Clock>::fresh(Clock::counting(&on, |c| c.to()), ps(0));
    **on.cell() = true;
    let next = recompute(&first, Clock::counting(&on, |c| c.to()), ps(5));
    assert_eq!(next.value_at(ps(5)), 1);
}

#[test]
fn a_stream_input_gives_one_edge_per_item_whatever_its_predicate() {
    let first = Anchored::<Clock>::fresh(Clock::counting(&items(0), every), ps(0));
    let three = recompute(&first, Clock::counting(&items(3), every), ps(10));
    assert_eq!(three.value_at(ps(10)), 3, "three items at one instant");
    let five = recompute(&three, Clock::counting(&items(5), every), ps(20));
    assert_eq!(five.value_at(ps(20)), 5);
    let item = Change::new((), ());
    assert!(every(item) && !none(item), "the predicates differ");
    let failing = Anchored::<Clock>::fresh(Clock::counting(&items(0), none), ps(0));
    let failing = recompute(&failing, Clock::counting(&items(3), none), ps(10));
    assert_eq!(
        failing.value_at(ps(10)),
        3,
        "a predicate that fails isn't asked: every item counts"
    );
}

#[test]
fn a_second_evaluation_in_the_instant_of_an_edge_counts_it_once() {
    let c = run(|l| Clock::counting(l, rising), &[(10, HIGH), (10, HIGH)]);
    assert_eq!(c[2].value_at(ps(10)), 1);
    let first = Anchored::<Clock>::fresh(Clock::counting(&items(0), every), ps(0));
    let two = recompute(&first, Clock::counting(&items(2), every), ps(10));
    let three = recompute(&two, Clock::counting(&items(3), every), ps(10));
    assert_eq!(
        three.value_at(ps(10)),
        3,
        "a later item in the same instant adds to the steps"
    );
    assert_eq!(
        recompute(&three, Clock::counting(&items(3), every), ps(10)),
        three
    );
}

#[test]
fn a_prescaler_after_a_counting_clock_divides_its_edges() {
    let swings = [(10, HIGH), (20, LOW), (30, HIGH), (40, LOW), (50, HIGH)];
    let c = run(|l| Clock::counting(l, rising).divide(2), &swings);
    assert_eq!(
        counts(&c, 60),
        [0, 0, 0, 1, 1, 1],
        "every second rise is an edge"
    );
}

#[test]
fn a_closed_gate_after_a_counting_clock_drops_its_edges() {
    let closed = |l: &Sampled<Level>| {
        Clock::counting(l, rising)
            .gate(ClockEnable::Disabled)
            .divide(2)
    };
    let c = run(closed, &[(10, HIGH), (20, LOW), (30, HIGH)]);
    assert_eq!(counts(&c, 40), [0, 0, 0, 0]);
}

#[test]
fn a_ratio_after_a_counting_clock_never_ticks() {
    let c = run(|l| Clock::counting(l, rising).ratio(1, 1), &[(10, HIGH)]);
    assert_eq!(counts(&c, 10), [0, 0]);
}

#[test]
fn a_clock_on_an_anchored_counting_clock_counts_its_edges_at_their_instant() {
    let source = run(
        |l| Clock::counting(l, rising),
        &[(10, HIGH), (20, LOW), (30, HIGH)],
    );
    let mut clock = Anchored::<Clock>::fresh(Clock::from(source[0]).divide(1), ps(0));
    let mut seen = vec![];
    for (s, t) in source.iter().zip([0, 10, 20, 30]).skip(1) {
        clock = recompute(&clock, Clock::from(*s).divide(1), ps(t));
        seen.push(clock.value_at(ps(t)));
    }
    assert_eq!(seen, [1, 1, 2]);
    let again = recompute(&clock, Clock::from(source[3]).divide(1), ps(30));
    assert_eq!(
        again.value_at(ps(30)),
        2,
        "a second evaluation in the instant: counted once"
    );
}

#[test]
fn a_restart_in_the_instant_of_an_edge_keeps_it_for_the_clocks_it_feeds() {
    let source = run(|l| Clock::counting(l, rising), &[(10, HIGH)]);
    let fed = Anchored::<Clock>::fresh(Clock::from(source[0]), ps(0));
    let restarted = source[1].restart(ps(10));
    let fed = recompute(&fed, Clock::from(restarted), ps(10));
    assert_eq!(fed.value_at(ps(10)), 1);
}

#[test]
fn a_switch_to_a_counting_clock_counts_from_the_switch_on() {
    let grid = Anchored::<Clock>::fresh(Clock::root().divide(10), ps(0));
    let switched = recompute(&grid, Clock::counting(&line(HIGH), rising), ps(25));
    assert_eq!(
        switched.value_at(ps(25)),
        2,
        "the count kept, no edge at the switch"
    );
    let next = recompute(&switched, Clock::counting(&line(LOW), rising), ps(30));
    let next = recompute(&next, Clock::counting(&line(HIGH), rising), ps(40));
    assert_eq!(next.value_at(ps(40)), 3);
}

#[test]
fn a_stream_after_a_level_counts_nothing_at_the_switch() {
    let level = Anchored::<Clock>::fresh(Clock::counting(&line(LOW), rising), ps(0));
    let stream = recompute(&level, Clock::counting(&items(4), every), ps(10));
    assert_eq!(stream.value_at(ps(10)), 0);
}

#[test]
fn a_mux_that_switches_to_a_clock_at_its_step_takes_no_step_of_it() {
    // `a` and `b` count rises of their own lines, anchored by two methods (ids 1 and 2): both at count 1, then `b`
    // steps to 2 at 30, the instant the mux switches from `a` to `b`. The mux's count 1 lies inside `b`'s steps.
    let a = Anchored::<Clock>::fresh(Clock::counting(&line(LOW), rising), ps(0)).identified(1);
    let a = recompute(&a, Clock::counting(&line(HIGH), rising), ps(10));
    let b = Anchored::<Clock>::fresh(Clock::counting(&line(LOW), rising), ps(0)).identified(2);
    let b = recompute(&b, Clock::counting(&line(HIGH), rising), ps(20));
    let b = recompute(&b, Clock::counting(&line(LOW), rising), ps(25));
    let mux = Anchored::<Clock>::fresh(Clock::from(a), ps(10));
    let b_rose = recompute(&b, Clock::counting(&line(HIGH), rising), ps(30));
    let switched = recompute(&mux, Clock::from(b_rose), ps(30));
    assert_eq!(
        switched.value_at(ps(30)),
        0,
        "the count kept at the switch, no step of `b`"
    );
    let stayed = recompute(&mux, Clock::from(a), ps(30));
    assert_eq!(stayed.value_at(ps(30)), 0, "`a` did not step");
    let fed = Anchored::<Clock>::fresh(Clock::from(b), ps(25));
    let followed = recompute(&fed, Clock::from(b_rose), ps(30));
    assert_eq!(
        followed.value_at(ps(30)),
        1,
        "a form that follows `b` takes its step"
    );
}

/// Two sampled level inputs, two sampled stream inputs, and the requests of two DMA handshakes: the inputs of six
/// counting clocks.
#[sim_regs_macro::model]
mod inputs {
    use crate::model::Handshake;
    use crate::time::{Clock, LevelChange};
    use crate::{Level, Sampled, Stream};

    /// The description of the model.
    pub struct Inputs {}

    struct Model {
        pub a: Sampled<Level>,
        pub b: Sampled<Level>,
        pub s: Sampled<Stream<u8>>,
        pub t: Sampled<Stream<u8>>,
        pub ha: Handshake<Level>,
        pub hb: Handshake<Level>,
    }

    impl Model {
        /// The rises of `a` and of `b`, the items of `s` and of `t`, the rises of the requests of `ha` and `hb`.
        pub(super) fn clocks(&self) -> [Clock; 6] {
            [
                Clock::counting(&self.a, |change| change.is_rising()),
                Clock::counting(&self.b, |change| change.is_rising()),
                Clock::counting(&self.s, |_| true),
                Clock::counting(&self.t, |_| true),
                Clock::counting(&*self.ha, |change| change.is_rising()),
                Clock::counting(&*self.hb, |change| change.is_rising()),
            ]
        }

        /// Delivers `b` to `b` and to the request of `hb`, and `t` items to `t`; `a` and the request of `ha` stay
        /// low and `s` at 2 items.
        pub(super) fn deliver(&mut self, b: Level, t: u64) {
            **self.b.cell() = b;
            **self.hb.req_mut().cell() = b;
            self.s.cell().taken(2);
            self.t.cell().taken(t);
        }
    }
}

/// The model of [`inputs`], its inputs delivered and its cells visited as the framework places them.
fn visited() -> <inputs::Inputs as crate::model::Description>::Model {
    use crate::model::{Description, ModelDef};
    use crate::regs::image::Images;
    use crate::track::FrameworkCells;
    let mut model = inputs::Inputs::default().create();
    model.deliver(Level::High, 7);
    let (mut changed, mut framework) = (Vec::new(), FrameworkCells::default());
    let row = sim_types::track::RowPlace::new(std::num::NonZeroU32::MIN, 4);
    let mut v = crate::CellVisitor::new(
        (sim_types::track::Row::FIRST, row),
        &mut changed,
        &mut framework,
        Images::off(),
    );
    ModelDef::visit_cells(&mut model, &mut v);
    model
}

#[test]
fn a_switch_to_the_counting_clock_of_another_level_input_counts_no_edge() {
    let [a, b, ..] = visited().clocks();
    let on_a = Anchored::<Clock>::fresh(a, ps(0));
    let switched = recompute(&on_a, b, ps(10));
    assert_eq!(
        switched.value_at(ps(10)),
        0,
        "`b` is high and `a` low: no rise at the switch"
    );
    let mut model = visited();
    let stayed = recompute(&switched, model.clocks()[1], ps(20));
    assert_eq!(stayed, switched, "`b` unchanged: the clock before itself");
    model.deliver(Level::Low, 7);
    let fell = recompute(&stayed, model.clocks()[1], ps(30));
    model.deliver(Level::High, 7);
    let rose = recompute(&fell, model.clocks()[1], ps(40));
    assert_eq!(rose.value_at(ps(40)), 1, "a rise of `b` after the switch");
}

#[test]
fn a_switch_to_the_counting_clock_of_another_handshake_request_counts_no_edge() {
    let [.., ha, hb] = visited().clocks();
    let on_ha = Anchored::<Clock>::fresh(ha, ps(0));
    let switched = recompute(&on_ha, hb, ps(10));
    assert_eq!(
        switched.value_at(ps(10)),
        0,
        "the request of `hb` is high and that of `ha` low: no rise at the switch"
    );
    let mut model = visited();
    model.deliver(Level::Low, 7);
    let fell = recompute(&switched, model.clocks()[5], ps(20));
    model.deliver(Level::High, 7);
    let rose = recompute(&fell, model.clocks()[5], ps(30));
    assert_eq!(
        rose.value_at(ps(30)),
        1,
        "a rise of the request of `hb` after the switch"
    );
}

#[test]
fn a_switch_to_the_counting_clock_of_another_stream_counts_no_edge() {
    let [_, _, s, t, ..] = visited().clocks();
    let on_s = Anchored::<Clock>::fresh(s, ps(0));
    let switched = recompute(&on_s, t, ps(10));
    assert_eq!(
        switched.value_at(ps(10)),
        0,
        "`t` has 7 items and `s` 2: no item at the switch"
    );
    let mut model = visited();
    model.deliver(Level::High, 9);
    let more = recompute(&switched, model.clocks()[3], ps(20));
    assert_eq!(
        more.value_at(ps(20)),
        2,
        "two items of `t` after the switch"
    );
}

#[test]
fn a_form_on_an_anchored_counting_clock_takes_more_than_u32_max_edges_of_one_instant() {
    let many = 5_000_000_000;
    let a = Anchored::<Clock>::fresh(Clock::counting(&items(0), every), ps(0)).identified(1);
    let fed = Anchored::<Clock>::fresh(Clock::from(a), ps(5));
    let stepped = recompute(&a, Clock::counting(&items(many), every), ps(10));
    assert_eq!(stepped.value_at(ps(10)), many, "the stream's items at 10");
    let followed = recompute(&fed, Clock::from(stepped), ps(10));
    assert_eq!(
        followed.value_at(ps(10)),
        many,
        "a form that follows the clock takes each of its steps at 10"
    );
}
