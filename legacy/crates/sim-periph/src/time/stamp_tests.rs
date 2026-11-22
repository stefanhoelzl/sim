//! `Stamp`: the instant of the running handler, a span after it, and an edge of a clock after it as the clock runs
//! then; a stopped clock's edge never comes.

use super::*;
use crate::time::testing::{at, ps, recompute};
use crate::time::{ClockEnable, Step, Timeline};

/// The root clock divided by 100, from its anchor at 0.
fn by_100() -> Anchored<Clock> {
    Anchored::first(Clock::root().divide(100))
}

#[test]
fn a_record_takes_the_handler_s_instant_and_a_span_after_it() {
    let mut s = Stamp::default();
    assert_eq!(*s, None);
    at(ps(40), || s.record());
    assert_eq!(*s, Some(ps(40)));
    at(ps(40), || s.record_after(SimDuration::from_ps(15)));
    assert_eq!(*s, Some(ps(55)));
    at(Instant::MAX, || s.record_after(SimDuration::from_ps(1)));
    assert_eq!(*s, Some(Instant::MAX), "past the end of time");
}

#[test]
fn an_edge_record_is_the_nth_edge_after_the_instant_as_the_clock_runs_then() {
    let clock = by_100();
    let mut s = Stamp::default();
    at(ps(250), || s.record_after_edges(&clock, 1));
    assert_eq!(*s, Some(ps(300)));
    at(ps(300), || s.record_after_edges(&clock, 2));
    assert_eq!(
        *s,
        Some(ps(500)),
        "an edge at the instant counts as before it"
    );
    let gated = recompute(
        &clock,
        Clock::from(clock).gate(ClockEnable::Disabled),
        ps(320),
    );
    let faster = recompute(&clock, Clock::root().divide(10), ps(320));
    assert_eq!(
        *s,
        Some(ps(500)),
        "a later gate-off or frequency change doesn't move it"
    );
    let (mut off, mut fast) = (Stamp::default(), Stamp::default());
    at(ps(320), || {
        off.record_after_edges(&gated, 2);
        fast.record_after_edges(&faster, 2);
    });
    // The divide keeps its group position clamped into the new group: 20 of 100 becomes 9 of 10, so the
    // faster clock's edges after 320 ps fall at 321 and 331 ps.
    assert_eq!(
        (*off, *fast),
        (Some(Instant::MAX), Some(ps(331))),
        "recorded against the new clocks"
    );
}

#[test]
fn an_edge_of_a_stopped_clock_never_comes() {
    let off = Anchored::first(Clock::root().divide(100).gate(ClockEnable::Disabled));
    let mut s = Stamp::default();
    at(ps(250), || s.record_after_edges(&off, 1));
    assert_eq!(*s, Some(Instant::MAX));
    let events = Step::events(&s);
    assert!(
        !events.value_at(Instant::MAX),
        "an event that never comes is false forever"
    );
    assert_eq!(events.next_change(ps(0)), None);
}

#[test]
fn a_stamp_shows_and_serializes_as_its_instant_and_place() {
    let mut s = Stamp::default();
    at(ps(7), || s.record());
    assert_eq!(format!("{s:?}"), "Stamp(Some(Instant(7)), 0)");
    let json = serde_json::to_string(&s).unwrap();
    assert_eq!(json, r#"{"at":7,"order":0,"kept":null}"#);
    let back: Stamp = serde_json::from_str(&json).unwrap();
    assert_eq!((*back, back.moment()), (Some(ps(7)), s.moment()));
}

/// `record` takes the running entry's place in the order of its instant; `record_after` and
/// `record_after_edges` the place of the hardware's changes at the instant they record.
#[test]
fn a_stamp_keeps_its_place_in_the_order_of_the_instant() {
    let mut s = Stamp::default();
    track::at(ps(40), 3, || s.record());
    assert_eq!(s.moment(), Some(Moment::new(ps(40), 3)));
    at(ps(40), || s.record_after(SimDuration::ZERO));
    assert_eq!(
        s.moment(),
        Some(Moment::hardware(ps(40))),
        "after every action"
    );
    at(ps(250), || s.record_after_edges(&by_100(), 1));
    assert_eq!(s.moment(), Some(Moment::hardware(ps(300))));
}

/// A moment's next place, and the first instant whose hardware's place lies at or after it.
#[test]
fn a_moment_finds_the_hardware_s_place_at_or_after_it() {
    let at = ps(10);
    assert_eq!(Moment::open(at).first_hardware_instant(), at);
    assert_eq!(Moment::hardware(at).first_hardware_instant(), at);
    assert_eq!(Moment::hardware(at).next().first_hardware_instant(), ps(11));
    assert_eq!(
        Moment::new(at, u32::MAX).next(),
        Moment::new(at, u32::MAX),
        "saturates"
    );
    assert_eq!(Moment::hardware(at).instant(), at);
}

/// An event recorded with `record_after` is a change of the hardware: its set follows the open of its instant.
#[test]
fn an_event_after_a_span_follows_the_open_of_its_instant() {
    use crate::time::latch::sealed::Source as _;
    let mut done = Stamp::default();
    at(ps(0), || done.record_after(SimDuration::from_ps(5)));
    let set = Step::events(&done).first_set_from(Moment::open(Instant::ZERO));
    assert_eq!(set.map(Moment::instant), Some(ps(5)));
    assert!(set > Some(Moment::open(ps(5))));
}

/// A record keeps the earliest event the stamp held at the record's instant, and only that: a record at another
/// instant drops it, and the stamp's own instant is the last record's.
#[test]
fn a_record_keeps_the_event_the_stamp_held_at_its_instant() {
    let mut s = Stamp::default();
    at(ps(10), || s.record());
    assert_eq!(s.kept(), None, "nothing held before");
    at(ps(10), || s.record_after(SimDuration::from_ps(5)));
    assert_eq!(s.kept(), Some(Moment::new(ps(10), 0)));
    track::at(ps(10), 7, || s.record());
    assert_eq!(s.kept(), Some(Moment::new(ps(10), 0)), "the earliest");
    assert_eq!(s.moment(), Some(Moment::new(ps(10), 7)));
    at(ps(15), || s.record_after(SimDuration::from_ps(5)));
    assert_eq!(s.kept(), None, "the event at 10 lies before the record");
    at(ps(20), || s.record());
    assert_eq!(s.kept(), Some(Moment::hardware(ps(20))));
    assert_eq!(*s, Some(ps(20)));
}

/// A noted acknowledge's clear records the open of the note's instant: a set by the receiver's own
/// action in that instant stays set, whether the action ran before or after the clear; a set before the instant is
/// cleared.
#[test]
fn a_noted_clear_lies_at_the_open_of_the_note_s_instant() {
    use crate::model::noted::{Note, NoteChange};
    use crate::time::Latch;
    let t = ps(60);
    let note = Note {
        line: 0,
        at: t,
        change: NoteChange::<bool>::Occurrence,
    };
    let latched = |set: &Stamp, clear: &Stamp| {
        Anchored::first(Latch::since(Step::events(set), clear)).value_at(t)
    };
    let (mut set, mut clear) = (Stamp::default(), Stamp::default());
    track::at(t, 3, || {
        set.record();
        clear.record_note(&note);
    });
    assert_eq!(clear.moment(), Some(Moment::open(t)));
    assert!(
        latched(&set, &clear),
        "a set after the clear in the order of the run"
    );
    let (mut set, mut clear) = (Stamp::default(), Stamp::default());
    track::at(t, 3, || clear.record_note(&note));
    track::at(t, 4, || set.record());
    assert!(latched(&set, &clear), "a set run after the clear");
    let (mut set, mut clear) = (Stamp::default(), Stamp::default());
    track::at(ps(50), 3, || set.record());
    track::at(t, 3, || clear.record_note(&note));
    assert!(
        !latched(&set, &clear),
        "a set of an instant before is cleared"
    );
}
