//! Latches: every source, the order of a set and a clear in one instant, `Continuous` with
//! its two terms (the set kept from before the hardware's place of the continuation instant, the new source's first
//! set), and time.md's timer and system timer cases, the numbers worked out in the comments.

use super::sealed::Source as _;
use super::*;
use crate::time::check::stamp;
use crate::time::stamp::{ACTIONS, HARDWARE};
use crate::time::testing::{ps, recompute};
use crate::time::{Clock, ClockEnable, Counter, Direction, TimelineExt};
use sim_types::SimDuration;

fn anchored<S: LatchSource>(latch: Latch<S>) -> Anchored<Latch<S>> {
    Anchored::first(latch)
}

/// The instant of a source's first set at or after the open of an instant; the places have tests of their own.
trait SetFrom: LatchSource {
    fn set_from(&self, from: Instant) -> Option<Instant> {
        self.first_set_from(Moment::open(from)).map(Moment::instant)
    }
}

impl<S: LatchSource> SetFrom for S {}

/// A stamp an action at place `order` of instant `at` recorded.
fn recorded(at: Instant, order: u32) -> Stamp {
    sim_types::track::at(at, order, || stamp(Some(at)))
}

/// The places of a bus access and of a hardware action.
const BUS: u32 = 1;
const ACTION: u32 = ACTIONS + 1;

/// An up counter on root / 100 wrapping after `top`, anchored at 0.
fn counter(top: u32) -> Anchored<Counter> {
    Anchored::first(Counter::on(Anchored::first(Clock::root().divide(100))).wrap(top))
}

// ----- sources -----------------------------------------------------------------------------------------------

#[test]
fn each_source_sets_at_its_own_events() {
    let cnt = counter(9); // 1 at 100, .., 9 at 900, 0 at 1 000 (a wrap)
    assert_eq!(cnt.wraps().set_from(ps(0)), Some(ps(1_000)));
    assert_eq!(
        cnt.wraps().set_from(ps(1_000)),
        Some(ps(1_000)),
        "inclusive"
    );
    assert_eq!(cnt.wraps().set_from(ps(1_001)), Some(ps(2_000)));
    assert_eq!(cnt.reaches(3).set_from(ps(0)), Some(ps(300)));
    assert_eq!(cnt.reaches(3).set_from(ps(301)), Some(ps(1_300)));
    assert_eq!(
        cnt.below(3).set_from(ps(0)),
        Some(ps(1_000)),
        "below 3 from the start: the next rise"
    );
}

#[test]
fn events_set_at_their_instant() {
    assert_eq!(
        Step::events(&stamp(Some(ps(50)))).set_from(ps(50)),
        Some(ps(50))
    );
    assert_eq!(Step::events(&stamp(Some(ps(50)))).set_from(ps(51)), None);
    assert_eq!(
        Step::events(&stamp(Some(ps(0)))).set_from(ps(0)),
        Some(ps(0)),
        "an event at instant 0"
    );
    assert_eq!(
        Step::events(&stamp(Some(Instant::MAX))).set_from(ps(0)),
        None
    );
}

/// A `bool` source counts only changes to `true`: `reaches(0)` of a counter at 0 from the start rises first at
/// the wrap; a step never rises, true or false from the start.
#[test]
fn a_bool_source_sets_only_at_a_rise() {
    let cnt = counter(9);
    assert_eq!(
        cnt.reaches(0).set_from(ps(0)),
        Some(ps(1_000)),
        "true at the start is no rise"
    );
    assert_eq!(cnt.reaches(0).set_from(ps(1_000)), Some(ps(1_000)));
    assert_eq!(cnt.reaches(0).set_from(ps(1)), Some(ps(1_000)));
    assert_eq!(cnt.reaches(0).set_from(ps(1_001)), Some(ps(2_000)));
    let stopped = Anchored::first(Counter::on(Anchored::first(
        Clock::root().gate(ClockEnable::Disabled),
    )));
    assert_eq!(stopped.reaches(0).set_from(ps(0)), None, "true forever");
    assert_eq!(Step::now(false).set_from(ps(0)), None);
    assert_eq!(Step::now(true).set_from(ps(0)), None);
}

/// A chain of steps sets at each change to `true`: false, true at 100, false at 200, true at 300; from a moment
/// past the hardware's place of 300, never again. A step true at its instant 0 is no rise.
#[test]
fn a_step_chain_sets_at_each_rise() {
    let chain = Step::now(false)
        .then_at(ps(100), true)
        .then_at(ps(200), false)
        .then_at(ps(300), true);
    assert_eq!(chain.set_from(ps(0)), Some(ps(100)));
    assert_eq!(chain.set_from(ps(100)), Some(ps(100)), "inclusive");
    assert_eq!(chain.set_from(ps(101)), Some(ps(300)));
    assert_eq!(chain.set_from(ps(300)), Some(ps(300)));
    assert_eq!(chain.first_set_from(Moment::hardware(ps(300)).next()), None);
    assert_eq!(Step::now(false).then_at(ps(0), true).set_from(ps(0)), None);
}

/// `left()` and `right()` of sources: each arm sets by its own rule (time.md "Latches").
#[test]
fn either_sets_by_the_arm_it_holds() {
    let cnt = counter(9);
    let arm = |ude: bool| {
        if ude {
            cnt.reaches(0).left()
        } else {
            Step::now(false).right()
        }
    };
    assert_eq!(arm(true).set_from(ps(1)), Some(ps(1_000)));
    assert_eq!(arm(false).set_from(ps(1)), None);
    let rises = Step::now(false).then_at(ps(50), true);
    assert_eq!(rises.right::<Reaches>().set_from(ps(0)), Some(ps(50)));
}

#[test]
fn either_joins_two_sources_each_by_its_own_rule() {
    let cnt = counter(9);
    let both = cnt.reaches(3).either(cnt.wraps());
    assert_eq!(both.set_from(ps(0)), Some(ps(300)));
    assert_eq!(both.set_from(ps(301)), Some(ps(1_000)));
    assert_eq!(
        Step::events(&stamp(None))
            .either(Step::events(&stamp(None)))
            .set_from(ps(0)),
        None
    );
}

// ----- the latch ---------------------------------------------------------------------------------------------

#[test]
fn a_latch_is_set_once_its_source_set_it_since_the_clear() {
    let ug = Step::events(&stamp(Some(ps(100))));
    let latch = anchored(Latch::since(ug, &stamp(None)));
    assert!(!latch.value_at(ps(99)));
    assert!(latch.value_at(ps(100)));
    assert!(latch.value_at(Instant::MAX));
    assert_eq!(latch.next_change(ps(0)), Some(ps(100)));
    assert_eq!(latch.next_change(ps(100)), None);
    assert!(
        !anchored(Latch::since(ug, &stamp(Some(ps(101))))).value_at(Instant::MAX),
        "a clear after the set"
    );
}

/// In the clear's instant the order decides. A set an earlier bus access recorded is cleared,
/// a set a later bus access or a hardware action recorded counts, and so does every set of the hardware (a wrap, an
/// event recorded for a later instant), which comes after every bus access and every hardware action. Only a clear
/// at the hardware's place itself takes the hardware's set of its instant.
#[test]
fn a_set_and_a_clear_at_one_instant_follow_the_order_of_the_instant() {
    let at = ps(100);
    let latch =
        |set: &Stamp, clear: &Stamp| anchored(Latch::since(Step::events(set), clear)).value_at(at);
    let (first, second) = (recorded(at, BUS), recorded(at, BUS + 1));
    assert!(!latch(&first, &second), "set, then cleared");
    assert!(latch(&second, &first), "cleared, then set");
    assert!(
        !latch(&first, &first),
        "one action: the set is no later than the clear"
    );
    assert!(
        latch(&recorded(at, ACTION), &second),
        "a hardware action after the bus accesses"
    );
    let mut hardware = Stamp::default();
    sim_types::track::at(ps(90), 0, || {
        hardware.record_after(SimDuration::from_ps(10));
    });
    assert!(
        latch(&hardware, &second),
        "the hardware comes after every bus access"
    );
    assert!(
        latch(&hardware, &recorded(at, ACTION)),
        "and after every hardware action"
    );
    assert!(
        !latch(&hardware, &recorded(at, HARDWARE)),
        "a clear at the hardware's place"
    );
}

/// The same through a continuation: set at 1 000 by a wrap, cleared at 1 000 by an action, and at the hardware's
/// place.
#[test]
fn a_continuation_follows_the_order_of_the_clear_s_instant() {
    let cnt = counter(9);
    let set = anchored(Latch::since(cnt.wraps(), &stamp(None)));
    let by_action = recompute(
        &set,
        Latch::since(cnt.wraps(), &recorded(ps(1_000), ACTION)),
        ps(1_000),
    );
    assert!(by_action.value_at(ps(1_000)));
    let through = recompute(
        &set,
        Latch::since(cnt.wraps(), &recorded(ps(1_000), HARDWARE)),
        ps(1_000),
    );
    assert!(!through.value_at(ps(1_000)));
    assert_eq!(through.next_change(ps(1_000)), Some(ps(2_000)));
}

/// An acknowledge noted at 60 clears the latch at the open of 60 before the receiver takes it,
/// so the set at 50 drops and a set by a bus access in 60 stays, noted before or after it; the reaction at 61,
/// which records the clear and takes the acknowledge, moves no clear, so the set at 60 stays though it is not the
/// latch's first set.
#[test]
fn a_noted_acknowledge_clears_at_its_open_before_the_receiver_takes_it() {
    use crate::model::noted::NotedStream;
    let (t, early) = (ps(60), recorded(ps(50), BUS));
    let form = |set: &Stamp, cleared: &Stamp, acks: &NotedStream<()>| {
        Latch::since(Step::events(&early).either(Step::events(set)), cleared).noted(acks)
    };
    let (none, mut cleared, mut acks) =
        (Stamp::default(), Stamp::default(), NotedStream::default());
    let before_ack = anchored(form(&none, &cleared, &acks));
    assert!(before_ack.value_at(ps(59)), "set at 50");
    let _ = acks.note(t);
    let acked = recompute(&before_ack, form(&none, &cleared, &acks), t);
    assert!(!acked.value_at(t), "the acknowledge clears at once");
    let set = recorded(t, BUS);
    let set_after = recompute(&acked, form(&set, &cleared, &acks), t);
    let set_before = recompute(&before_ack, form(&set, &cleared, &acks), t);
    for (latch, order) in [
        (&set_after, "noted, then set"),
        (&set_before, "set, then noted"),
    ] {
        assert_eq!(latch.carried(t), Some(Moment::new(t, BUS)), "{order}");
    }
    let taken_ack = acks.pop().expect("one noted acknowledge");
    sim_types::track::at(ps(61), BUS, || cleared.record_note(&taken_ack));
    let taken = recompute(&set_after, form(&set, &cleared, &acks), ps(61));
    assert_eq!(
        taken.carried(ps(61)),
        Some(Moment::new(t, BUS)),
        "the set at 60 stays"
    );
    let unset = recompute(&acked, form(&none, &cleared, &acks), ps(61));
    assert_eq!(unset.carried(ps(61)), None, "the set at 50 stays cleared");
}

/// The timeline contract holds for latches whose sets and clears meet in one instant at every pair of places: a
/// wrap and an update generation at 1 000, cleared there by a bus access before and after the generation, by a
/// hardware action, and at the hardware's place, also through a continuation at that instant.
#[test]
fn latches_with_events_in_the_clear_s_instant_keep_the_timeline_contract() {
    use crate::time::check::check_timeline;
    let cnt = counter(9);
    let at = ps(1_000);
    let ug = recorded(at, BUS + 1);
    let form = |clear: &Stamp| Latch::since(cnt.wraps().either(Step::events(&ug)), clear);
    for order in [BUS, BUS + 2, ACTION, HARDWARE] {
        let clear = recorded(at, order);
        let latch = anchored(form(&clear));
        check_timeline(&latch);
        let before = anchored(form(&stamp(None)));
        check_timeline(&recompute(&before, form(&clear), at));
    }
}

/// Each source gives its set at its place: a timeline's change at the hardware's place of its instant, from a
/// moment at or before that place; from a moment after it, the next instant's; an event at its stamp's moment.
#[test]
fn a_source_sets_at_its_place_in_the_instant() {
    let cnt = counter(9);
    let at = |instant: u64, order: u32| Moment::new(ps(instant), order);
    assert_eq!(
        cnt.wraps().first_set_from(at(1_000, BUS)),
        Some(Moment::hardware(ps(1_000)))
    );
    assert_eq!(
        cnt.wraps().first_set_from(at(1_000, ACTION)),
        Some(Moment::hardware(ps(1_000)))
    );
    assert_eq!(
        cnt.wraps().first_set_from(at(1_000, HARDWARE)),
        Some(Moment::hardware(ps(1_000)))
    );
    assert_eq!(
        cnt.wraps().first_set_from(at(1_000, HARDWARE + 1)),
        Some(Moment::hardware(ps(2_000)))
    );
    let ug = Step::events(&recorded(ps(50), BUS + 1));
    assert_eq!(ug.first_set_from(at(50, BUS + 1)), Some(at(50, BUS + 1)));
    assert_eq!(ug.first_set_from(at(50, BUS + 2)), None);
}

#[test]
fn an_unanchored_latch_reads_as_its_first_anchoring() {
    let form = Latch::since(Step::events(&stamp(Some(ps(100)))), &stamp(None));
    assert_eq!(
        Anchored(form).value_at(ps(100)),
        anchored(form).value_at(ps(100))
    );
    assert_eq!(form.carried(ps(0)), Some(Moment::new(ps(100), 0)));
}

/// `carried` is the stored first set, before, at, and after it.
#[test]
fn carried_is_the_first_set_at_every_instant() {
    let latch = anchored(Latch::since(counter(9).wraps(), &stamp(None)));
    for t in [500, 1_000, 1_500] {
        assert_eq!(
            latch.carried(ps(t)),
            Some(Moment::hardware(ps(1_000))),
            "at {t}"
        );
    }
}

/// `continue_from` with the stored first set, the wrap at 1 000, and a clear before it, by a bus access and by a
/// hardware action in its instant, at the hardware's place there, and after it: kept three times (the wrap comes
/// after the access and the action), dropped twice (the source's next set, the wrap at 2 000, counts).
#[test]
fn continue_from_keeps_a_set_after_the_clear() {
    let cnt = counter(9);
    let previous = Some(Moment::hardware(ps(1_000)));
    for (clear, order, set) in [
        (900, BUS, 1_000),
        (1_000, BUS, 1_000),
        (1_000, ACTION, 1_000),
        (1_000, HARDWARE, 2_000),
        (1_100, BUS, 2_000),
    ] {
        let latch = Latch::since(cnt.wraps(), &recorded(ps(clear), order))
            .continue_from(&previous, ps(1_200));
        assert_eq!(
            latch.carried(ps(1_200)).map(Moment::instant),
            Some(ps(set)),
            "clear at {clear}, place {order}"
        );
    }
}

/// A stored first set after the continuation instant was only a forecast of the form before: not counted.
#[test]
fn a_forecast_set_is_not_carried() {
    let never = Step::events(&stamp(None));
    let latch = Latch::since(never, &stamp(None))
        .continue_from(&Some(Moment::hardware(ps(1_000))), ps(900));
    assert_eq!(latch.carried(ps(900)), None);
}

/// A counter loaded at its wrap's instant 1 000 keeps that wrap as the step of its motion before: a latch over
/// its wraps is set by the hardware at 1 000, so a clear by a bus access or a hardware action in that instant
/// leaves it and a clear at the hardware's place drops it; the counter's own timeline makes no change at 1 000.
#[test]
fn a_wrap_before_a_load_in_its_instant_is_a_set_of_the_hardware() {
    let at = ps(1_000);
    let loaded = counter(9).load(at, 5);
    assert_eq!(loaded.wraps().next_change(ps(999)), Some(ps(1_500)));
    let continued = |clear: &Stamp| {
        Latch::since(loaded.wraps(), clear)
            .continue_from(&Some(Moment::hardware(ps(100))), at)
            .carried(at)
    };
    assert_eq!(continued(&recorded(at, BUS)), Some(Moment::hardware(at)));
    assert_eq!(continued(&recorded(at, ACTION)), Some(Moment::hardware(at)));
    assert_eq!(
        continued(&recorded(at, HARDWARE)),
        Some(Moment::hardware(ps(1_500)))
    );
}

/// The step of the motion before an anchor sets a source over the counter only where it is that source's event:
/// a reach of the value it stepped onto, but no step below or wrap it did not take; a later anchor in the same
/// instant keeps it.
#[test]
fn the_step_before_an_anchor_sets_each_source_at_its_own_event() {
    let first = |source: &dyn LatchSourceAt, at: u64| source.at(Moment::open(ps(at)));
    // 4 -> 5 at 500, then 0 from 500 on: 5 again at 1 000, the wrap at 1 500
    let stepped = counter(9).load(ps(500), 0);
    assert_eq!(first(&stepped.reaches(5), 500), Some(ps(500)));
    assert_eq!(first(&stepped.reaches(4), 500), Some(ps(900)));
    assert_eq!(first(&stepped.below(5), 500), Some(ps(1_500)));
    assert_eq!(first(&stepped.wraps(), 500), Some(ps(1_500)));
    assert_eq!(first(&stepped.reaches(5), 501), Some(ps(1_000)));
    assert_eq!(
        first(&stepped.load(ps(500), 7).reaches(5), 500),
        Some(ps(500))
    );
}

/// The step of a wrap before an anchor sets a wrap, a step below a bound, and a reach of 0; an anchor at an instant
/// without an edge keeps no step.
#[test]
fn a_wrap_before_an_anchor_sets_its_sources_and_no_edge_keeps_no_step() {
    let first = |source: &dyn LatchSourceAt, at: u64| source.at(Moment::open(ps(at)));
    // 9 -> 0 at 1 000, a wrap, then 3 from 1 000 on
    let wrapped = counter(9).load(ps(1_000), 3);
    assert_eq!(first(&wrapped.below(5), 1_000), Some(ps(1_000)));
    assert_eq!(first(&wrapped.wraps(), 1_000), Some(ps(1_000)));
    assert_eq!(first(&wrapped.reaches(0), 1_000), Some(ps(1_000)));
    // no edge at 550: 0 from 550 on, the clock keeps its phase, so 5 at 1 000
    let quiet = counter(9).load(ps(550), 0);
    assert_eq!(first(&quiet.reaches(5), 550), Some(ps(1_000)));
}

/// A latch source's first set as an instant, for a table of sources of different types.
trait LatchSourceAt {
    fn at(&self, from: Moment) -> Option<Instant>;
}

impl<S: LatchSource> LatchSourceAt for S {
    fn at(&self, from: Moment) -> Option<Instant> {
        self.first_set_from(from).map(Moment::instant)
    }
}

/// The mirror: the form before set nothing at `t`, the source of the form after it sets at `t` (a write at a wrap's
/// instant that gates the wrap on): the latch reads set at `t`.
#[test]
fn a_new_source_that_sets_at_the_continuation_instant_sets_the_latch() {
    let cnt = counter(9);
    let before = anchored(Latch::since(Step::now(false), &stamp(None)));
    let continued = Latch::since(cnt.wraps(), &stamp(None))
        .continue_from(&before.carried(ps(1_000)), ps(1_000));
    assert_eq!(
        continued.carried(ps(1_000)),
        Some(Moment::hardware(ps(1_000)))
    );
    assert!(Anchored(continued).value_at(ps(1_000)));
}

/// The boundary of the kept set: a stored set before the hardware's place of the
/// continuation instant is kept; one at that place is the new source's to decide, so a source that never sets drops
/// it and the wraps, which wrap there, keep it.
#[test]
fn a_stored_set_at_the_hardware_s_place_of_the_continuation_is_the_new_source_s() {
    let at = ps(1_000);
    let never = |previous: Moment| {
        Latch::since(Step::now(false), &stamp(None))
            .continue_from(&Some(previous), at)
            .carried(at)
    };
    assert_eq!(
        never(Moment::new(at, ACTION)),
        Some(Moment::new(at, ACTION))
    );
    assert_eq!(never(Moment::hardware(at)), None);
    let wraps = Latch::since(counter(9).wraps(), &stamp(None))
        .continue_from(&Some(Moment::hardware(at)), at);
    assert_eq!(wraps.carried(at), Some(Moment::hardware(at)));
}

/// A trigger at a stamp's event that records the next one, at its own event's instant (an action there, before the
/// hardware's place of the event): the latch over the stamp's events keeps the set at the event, and the stamp's
/// timeline turns to the next event.
#[test]
fn a_stamp_re_recorded_at_its_event_s_instant_keeps_the_set_of_its_event() {
    let mut done = Stamp::default();
    sim_types::track::at(ps(900), ACTION, || {
        done.record_after(SimDuration::from_ps(100));
    });
    let before = anchored(Latch::since(Step::events(&done), &stamp(None)));
    assert_eq!(before.carried(ps(1_000)), Some(Moment::hardware(ps(1_000))));
    sim_types::track::at(ps(1_000), ACTION, || {
        done.record_after(SimDuration::from_ps(500));
    });
    let after = Latch::since(Step::events(&done), &stamp(None))
        .continue_from(&before.carried(ps(1_000)), ps(1_000));
    assert_eq!(after.carried(ps(1_000)), Some(Moment::hardware(ps(1_000))));
    assert!(Anchored(after).value_at(ps(1_000)));
    assert_eq!(Step::events(&done).next_change(ps(1_000)), Some(ps(1_500)));
    let cleared = recorded(ps(1_200), BUS);
    let next = Latch::since(Step::events(&done), &cleared).continue_from(&None, ps(1_200));
    assert_eq!(
        next.carried(ps(1_200)),
        Some(Moment::hardware(ps(1_500))),
        "after a clear, the next event"
    );
}

/// The step before an anchor at a boundary of each filter: a wrap 9 -> 0 is a step below 9 (from 9 itself); a
/// down count 6 -> 5 is no step below 5; a counter wrapping after 0 stays at 0, so a load at its edge is no reach of
/// 0.
#[test]
fn the_step_before_an_anchor_sets_only_across_each_bound() {
    let first = |source: &dyn LatchSourceAt, at: u64| source.at(Moment::open(ps(at)));
    let wrapped = counter(9).load(ps(1_000), 3);
    assert_eq!(first(&wrapped.below(9), 1_000), Some(ps(1_000)));
    let clock = Anchored::first(Clock::root().divide(100));
    let down = Anchored::first(Counter::on(clock).wrap(9).direction(Direction::Down));
    // 0, then 9 at 100, 8 at 200, .., 5 at 500: loaded with 7 there, 4 at 800
    let loaded = down.load(ps(500), 7);
    assert_eq!(first(&loaded.below(5), 500), Some(ps(800)));
    let zero = counter(0).load(ps(1_000), 0);
    assert_eq!(first(&zero.reaches(0), 1_000), None);
}

// ----- forecasts, re-anchors, a source over cells, snapshots -------------------------------------------------

/// A recompute at 0 forecasts the first wrap at 1 000 (top 9 on root / 100); a load of 0 at
/// 500 moves it to 1 500; a write of top 19 at 1 200 (value 7) moves it to 1 200 + 13 * 100 = 2 500. The latch
/// reads 0 at 1 200 and turns 1 at 2 500, never counting 1 000 or 1 500.
#[test]
fn a_forecast_the_new_form_cancels_never_sets() {
    let clock = Anchored::first(Clock::root().divide(100));
    let mut cnt = Anchored::first(Counter::on(clock).wrap(9));
    let mut uif = anchored(Latch::since(cnt.wraps(), &stamp(None)));
    assert_eq!(uif.next_change(ps(0)), Some(ps(1_000)));
    cnt = cnt.load(ps(500), 0);
    uif = recompute(&uif, Latch::since(cnt.wraps(), &stamp(None)), ps(500));
    assert_eq!(uif.next_change(ps(500)), Some(ps(1_500)));
    cnt = recompute(&cnt, Counter::on(clock).wrap(19), ps(1_200));
    uif = recompute(&uif, Latch::since(cnt.wraps(), &stamp(None)), ps(1_200));
    assert!(!uif.value_at(ps(1_200)));
    assert_eq!(uif.next_change(ps(1_200)), Some(ps(2_500)));
}

/// A wrap after the latch's last recompute, then a CNT write (a load re-anchors the counter): UIF reads 1; the
/// same with the carried instant written to a snapshot and read back between the wrap and the write.
#[test]
fn a_set_before_a_re_anchor_is_carried_also_across_a_snapshot() {
    let cnt = counter(9);
    let uif = anchored(Latch::since(cnt.wraps(), &stamp(None)));
    let loaded = cnt.load(ps(1_200), 5);
    let after = recompute(&uif, Latch::since(loaded.wraps(), &stamp(None)), ps(1_200));
    assert!(after.value_at(ps(1_200)));
    let snapshot = serde_json::to_string(&uif.carried(ps(1_100))).unwrap();
    let restored: Option<Moment> = serde_json::from_str(&snapshot).unwrap();
    let after_restore = Anchored::continued(
        Latch::since(loaded.wraps(), &stamp(None)),
        &restored,
        ps(1_200),
    );
    assert_eq!(after_restore, after);
}

/// TIM-060's shape: a request over the wraps gated by a cell (UDE). UDE set at 1 500, after the wrap at 1 000,
/// raises no request until the next wrap, 2 000.
#[test]
fn a_source_over_cells_sets_nothing_before_the_cell_did() {
    let cnt = counter(9);
    let request = |ude: bool| {
        let zero = if ude {
            cnt.reaches(0).left()
        } else {
            Step::now(false).right()
        };
        Latch::since(zero, &stamp(None))
    };
    let mut dma = anchored(request(false));
    assert_eq!(dma.next_change(ps(0)), None);
    dma = recompute(&dma, request(true), ps(1_500));
    assert!(!dma.value_at(ps(1_500)));
    assert_eq!(dma.next_change(ps(1_500)), Some(ps(2_000)));
}

/// A `reaches(3)` latch over an up counter on 1 ns edges: 3 at 3 000; loads of 7 at 3 500 and 1 at 4 500 (no
/// visit of 3): still set at 4 800. Cleared at 3 200 instead: clear at 4 800, set at the next 3, at 6 000 (1 at
/// 4 500, 2 at 5 000, 3 at 6 000).
#[test]
fn a_reaches_latch_behind_two_loads() {
    let form = Counter::on(Anchored::first(Clock::root().divide(1_000))).wrap(9);
    for (cleared, at_4800, next) in [
        (None, true, None),
        (Some(ps(3_200)), false, Some(ps(6_000))),
    ] {
        let mut cnt = Anchored::first(form);
        let mut latch = anchored(Latch::since(cnt.reaches(3), &stamp(None)));
        assert!(latch.value_at(ps(3_000)));
        for (t, v) in [
            (ps(3_200), None),
            (ps(3_500), Some(7)),
            (ps(4_500), Some(1)),
        ] {
            if let Some(v) = v {
                cnt = cnt.load(t, v);
            }
            latch = recompute(&latch, Latch::since(cnt.reaches(3), &stamp(cleared)), t);
        }
        assert_eq!(cnt.value_at(ps(4_800)), 1);
        assert_eq!(latch.value_at(ps(4_800)), at_4800);
        assert_eq!(latch.next_change(ps(4_800)), next);
    }
}

// ----- time.md's TIM2 ----------------------------------------------------------------------------------------

type UifSource = Sources<Wraps, Events>;

/// time.md's TIM2 with the framework's part played by hand: CEN at 100 000 ps, PSC 1, ARR 3 on HSI16
/// (62 500 ps): `CK_CNT` edges at 187 500 + 125 000 k, CNT wraps at 562 500, 1 062 500, ...
struct Tim2 {
    ker: Anchored<Clock>,
    cen: bool,
    arr_active: u32,
    uif_cleared: Option<Instant>,
    ug: Option<Instant>,
    ck_cnt: Anchored<Clock>,
    cnt: Anchored<Counter>,
    uif: Anchored<Latch<UifSource>>,
}

impl Tim2 {
    fn ck_cnt_form(&self) -> Clock {
        self.ker.gate(ClockEnable::from(self.cen)).divide(2)
    }

    fn cnt_form(&self) -> Counter {
        Counter::on(self.ck_cnt).wrap(self.arr_active)
    }

    fn uif_form(&self) -> Latch<UifSource> {
        Latch::since(
            self.cnt.wraps().either(Step::events(&stamp(self.ug))),
            &stamp(self.uif_cleared),
        )
    }

    fn running() -> Self {
        let ker = Anchored::first(Clock::root().divide(62_500));
        let ck_cnt = Anchored::first(ker.gate(ClockEnable::Disabled).divide(2));
        let cnt = Anchored::first(Counter::on(ck_cnt).wrap(3));
        let uif = anchored(Latch::since(
            cnt.wraps().either(Step::events(&stamp(None))),
            &stamp(None),
        ));
        let mut tim = Self {
            ker,
            cen: true,
            arr_active: 3,
            uif_cleared: None,
            ug: None,
            ck_cnt,
            cnt,
            uif,
        };
        tim.commit(ps(100_000));
        tim
    }

    /// The commit at `t`, in dependency order.
    fn commit(&mut self, t: Instant) {
        self.ck_cnt = recompute(&self.ck_cnt, self.ck_cnt_form(), t);
        self.cnt = recompute(&self.cnt, self.cnt_form(), t);
        self.uif = recompute(&self.uif, self.uif_form(), t);
    }

    fn clear_uif(&mut self, t: Instant) {
        self.uif_cleared = Some(t);
        self.commit(t);
    }

    /// UG: the prescaler restarts, the counter loads 0, and UIF is set (URS = 0).
    fn update_generation(&mut self, t: Instant) {
        self.ck_cnt = self.ck_cnt.restart(t);
        self.cnt = recompute(&self.cnt, self.cnt_form(), t).load(t, 0);
        self.ug = Some(t);
        self.commit(t);
    }
}

#[test]
fn tim2_uif_is_set_by_the_first_wrap() {
    let tim = Tim2::running();
    assert!(!tim.uif.value_at(ps(562_499)));
    assert!(tim.uif.value_at(ps(562_500)));
    assert_eq!(tim.uif.next_change(ps(0)), Some(ps(562_500)));
}

/// ARR preload 1 applied at the wrap at 562 500: UIF is 1 there (the wrap at the re-anchor instant is carried);
/// CNT then wraps at 812 500. A clear at 600 000 drops UIF until 812 500.
#[test]
fn uif_is_set_at_a_wrap_that_applies_a_preload() {
    let mut tim = Tim2::running();
    tim.arr_active = 1;
    tim.commit(ps(562_500));
    assert!(tim.uif.value_at(ps(562_500)));
    assert_eq!(tim.cnt.value_at(ps(562_500)), 0);
    assert_eq!(tim.cnt.wraps().next_change(ps(562_500)), Some(ps(812_500)));
    tim.clear_uif(ps(600_000));
    assert!(!tim.uif.value_at(ps(600_000)));
    assert_eq!(tim.uif.next_change(ps(600_000)), Some(ps(812_500)));
}

/// After that clear, CEN off at 700 000 (CNT 1 since 687 500, an HSI16 edge, so the prescaler at phase 0) and on
/// at 900 000: CNT stays 1 and UIF 0; the gate stands before the prescaler, so its next edge is the 2nd HSI16
/// edge after 900 000, 1 000 000: the wrap to 0 that sets UIF.
#[test]
fn cen_off_and_on_mid_count_keeps_the_count_and_uif_clear() {
    let mut tim = Tim2::running();
    tim.arr_active = 1;
    tim.commit(ps(562_500));
    tim.clear_uif(ps(600_000));
    tim.cen = false;
    tim.commit(ps(700_000));
    assert_eq!(tim.cnt.value_at(ps(800_000)), 1);
    assert!(!tim.uif.value_at(ps(800_000)));
    tim.cen = true;
    tim.commit(ps(900_000));
    assert_eq!(tim.cnt.value_at(ps(999_999)), 1);
    assert!(!tim.uif.value_at(ps(999_999)));
    assert_eq!(tim.cnt.value_at(ps(1_000_000)), 0);
    assert!(tim.uif.value_at(ps(1_000_000)));
}

/// UIF cleared at 1 070 000, after the wrap at 1 062 500; UG at 1 100 000 sets it at once, CNT is 0, and the
/// prescaler restarts: the next `CK_CNT` edge is the 2nd HSI16 edge after the write, 1 187 500.
#[test]
fn ug_loads_restarts_and_sets_uif() {
    let mut tim = Tim2::running();
    tim.clear_uif(ps(1_070_000));
    assert!(!tim.uif.value_at(ps(1_070_000)));
    tim.update_generation(ps(1_100_000));
    assert!(tim.uif.value_at(ps(1_100_000)));
    assert_eq!(tim.cnt.value_at(ps(1_100_000)), 0);
    assert_eq!(tim.cnt.next_change(ps(1_100_000)), Some(ps(1_187_500)));
    assert_eq!(tim.cnt.value_at(ps(1_187_500)), 1);
}

// ----- time.md's SysTick ------------------------------------------------------------------------------------------

/// The system timer on 100 MHz (root / 10 000): ENABLE at 5 000 with RVR 4: CVR 4 at 10 000, 0 at 50 000
/// (COUNTFLAG set; no rise at the anchor, where CVR was already 0).
struct SysTickTimer {
    core: Anchored<Clock>,
    enable: bool,
    rvr: u32,
    cleared: Option<Instant>,
    cvr: Anchored<Counter>,
    countflag: Anchored<Latch<Reaches>>,
}

impl SysTickTimer {
    fn cvr_form(&self) -> Counter {
        Counter::on(self.core.gate(ClockEnable::from(self.enable)))
            .wrap(self.rvr)
            .direction(Direction::Down)
    }

    fn countflag_form(&self) -> Latch<Reaches> {
        Latch::since(self.cvr.reaches(0), &stamp(self.cleared))
    }

    fn enabled() -> Self {
        let core = Anchored::first(Clock::root().divide(10_000));
        let cvr = Anchored::first(
            Counter::on(core.gate(ClockEnable::Disabled)).direction(Direction::Down),
        );
        let countflag = anchored(Latch::since(cvr.reaches(0), &stamp(None)));
        let mut s = Self {
            core,
            enable: true,
            rvr: 4,
            cleared: None,
            cvr,
            countflag,
        };
        s.commit(ps(5_000));
        s
    }

    fn commit(&mut self, t: Instant) {
        self.cvr = recompute(&self.cvr, self.cvr_form(), t);
        self.countflag = recompute(&self.countflag, self.countflag_form(), t);
    }

    /// A read of CSR: COUNTFLAG, cleared by the read when set.
    fn read_countflag(&mut self, t: Instant) -> bool {
        let set = self.countflag.value_at(t);
        if set {
            self.cleared = Some(t);
            self.commit(t);
        }
        set
    }
}

#[test]
fn countflag_is_set_when_cvr_reaches_zero() {
    let s = SysTickTimer::enabled();
    assert_eq!(s.cvr.value_at(ps(10_000)), 4);
    assert_eq!(s.countflag.next_change(ps(5_000)), Some(ps(50_000)));
}

/// Set at 50 000, then RVR 7 at 52 000 and RVR 9 at 55 000: a read at 57 000 returns 1 and clears it; the next
/// reach of 0: the wrap to 9 at 60 000, 0 nine edges later at 150 000. An RVR write mid-count at 100 000 (CVR 5)
/// leaves it clear: a read at 120 000 returns 0.
#[test]
fn countflag_survives_rvr_writes_until_a_read() {
    let mut s = SysTickTimer::enabled();
    s.rvr = 7;
    s.commit(ps(52_000));
    s.rvr = 9;
    s.commit(ps(55_000));
    assert!(s.read_countflag(ps(57_000)));
    assert!(!s.read_countflag(ps(58_000)));
    assert_eq!(s.countflag.next_change(ps(58_000)), Some(ps(150_000)));
    s.rvr = 6;
    s.commit(ps(100_000));
    assert!(!s.read_countflag(ps(120_000)));
}

/// A CVR write (a load of 0) mid-count is no reach of 0 (DDI0553 §B11.1): COUNTFLAG reads 0 after it.
#[test]
fn a_cvr_write_is_no_reach_of_zero() {
    let mut s = SysTickTimer::enabled();
    assert!(s.read_countflag(ps(55_000)));
    s.cvr = s.cvr.load(ps(73_000), 0);
    s.commit(ps(73_000));
    assert!(!s.read_countflag(ps(74_000)));
    // the next edge wraps to 4 at 80 000, then 0 at 120 000
    assert_eq!(s.countflag.next_change(ps(74_000)), Some(ps(120_000)));
}
