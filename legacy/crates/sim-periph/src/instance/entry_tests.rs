//! The entries of an instance and the recorder's instant: each operation, pure read, and recompute sets the
//! instant model code reads and restores the one before; the first operation at an instant opens it, a quiet one
//! doesn't; a timeline's value gives the memo that asked it its expiry, an untracked time read makes it direct;
//! and a stamp records the instant of the operation that runs, a tracked write.

use sim_types::track::{self, Row};

use super::{Operation, Tracked, bookkeeping};
use crate::time::{Now, Stamp, Step};
use crate::track::{CellVisitor, Cells, CellsSeal, MemoId};
use crate::{Instant, ReadMemos, State};

const fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

/// A model with a stamp and a plain cell that counts the opens of its instance in the timer queue's placement
/// count (the inspection seam the open can reach: the queue the operation lends).
#[derive(Debug)]
struct Stamped {
    sent: Stamp,
    n: State<u32>,
}

impl Stamped {
    fn new() -> Self {
        Self {
            sent: Stamp::default(),
            n: State::new(0),
        }
    }
}

impl CellsSeal for Stamped {}

impl Cells for Stamped {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.sent.visit_cells(v);
        self.n.visit_cells(v);
    }

    const __OPEN_INSTANT: Option<fn(&mut Self, Instant, &mut Operation<'_>)> =
        Some(|_, _, operation| operation.timers().placed += 1);
}

fn stamped(slot: u32) -> Tracked<Stamped> {
    let mut t = Tracked::new(Row::try_from(slot).unwrap(), Stamped::new(), 0);
    t.test_memos(1);
    t
}

fn opens(t: &Tracked<Stamped>) -> usize {
    t.timers().placed
}

#[test]
fn each_operation_sets_the_instant_and_restores_the_one_before() {
    let mut t = stamped(1);
    let before = track::instant();
    assert_eq!(t.with_operation(ps(30), |_, _| track::instant()), ps(30));
    assert_eq!(t.with_memos(ps(40), |_, _, _| track::instant()), ps(40));
    assert_eq!(t.read(ps(50), 0, |_, _| track::instant()), ps(50));
    assert_eq!(t.read_pure(ps(60), 0, |_, _| track::instant()), ps(60));
    assert_eq!(t.with_quiet_operation(ps(70), |_| track::instant()), ps(70));
    assert_eq!(
        t.evaluate(ps(80), 0, |_| u32::try_from(track::instant().as_ps())
            .unwrap()),
        80
    );
    assert_eq!(track::instant(), before, "restored after each");
}

#[test]
fn a_nested_operation_sees_its_own_instant_and_the_outer_one_its_own_after_it() {
    let (mut outer, mut inner) = (stamped(1), stamped(2));
    outer.with_operation(ps(100), |m, _| {
        inner.with_operation(ps(250), |n, _| n.sent.record());
        m.sent.record();
    });
    assert_eq!(
        (*outer.model().sent, *inner.model().sent),
        (Some(ps(100)), Some(ps(250)))
    );
}

/// The order of stamps (instants.md "The order of actions in one instant"): the instance numbers its operations
/// in each instant in the order they run; a bus access takes a place before every hardware action, any other
/// operation one after the accesses, both before the hardware's changes, and the next instant starts over. A nested
/// operation sets its own place and restores the outer one's.
#[test]
fn each_operation_takes_its_place_in_the_order_of_its_instant() {
    use crate::time::ACTIONS;
    let (mut t, mut inner) = (stamped(1), stamped(2));
    assert_eq!(t.with_access(ps(10), |_| track::order()), 1);
    assert_eq!(t.read(ps(10), 0, |_, _| track::order()), 2);
    assert_eq!(t.with_operation(ps(10), |_, _| track::order()), ACTIONS + 3);
    assert_eq!(
        t.with_quiet_operation(ps(10), |_| track::order()),
        ACTIONS + 4
    );
    assert_eq!(
        t.with_access(ps(20), |_| track::order()),
        1,
        "a new instant"
    );
    let (outer, nested) = t.with_operation(ps(20), |_, _| {
        let nested = inner.with_access(ps(20), |_| track::order());
        (track::order(), nested)
    });
    assert_eq!(
        (outer, nested),
        (ACTIONS + 2, 1),
        "each instance numbers its own"
    );
    assert_eq!(track::order(), 0, "restored outside every entry");
    let stamps = t.with_access(ps(30), |m| {
        m.sent.record();
        m.sent.moment()
    });
    assert!(
        stamps
            < t.with_operation(ps(30), |m, _| {
                m.sent.record();
                m.sent.moment()
            }),
        "an action's stamp lies after an access's"
    );
}

/// An operation of the framework's bookkeeping at `at` ([`bookkeeping`]): its place.
fn kept(t: &mut Tracked<Stamped>, at: Instant) -> u32 {
    bookkeeping(t, |t| t, |t| t.with_operation(at, |_, _| track::order()))
}

/// The order of stamps, the bookkeeping: an access after any number of bookkeeping operations at its instant takes
/// the place it takes after none.
#[test]
fn an_access_after_bookkeeping_at_its_instant_takes_the_place_it_takes_without() {
    let access_after = |n: usize| {
        let mut t = stamped(1);
        for _ in 0..n {
            kept(&mut t, ps(10));
        }
        t.with_access(ps(10), |_| track::order())
    };
    assert_eq!(access_after(0), 1);
    assert_eq!(access_after(3), 1, "after three bookkeeping operations");
}

/// The bookkeeping runs at the place of the last numbered operation of its instant (the open before the first),
/// numbers nothing whatever its phase, and a nested bookkeeping ends with the outermost.
#[test]
fn bookkeeping_runs_at_the_place_of_the_last_numbered_operation() {
    use crate::time::ACTIONS;
    let mut t = stamped(1);
    assert_eq!(kept(&mut t, ps(10)), 0, "the open of the instant");
    t.with_access(ps(10), |_| ());
    assert_eq!(kept(&mut t, ps(10)), 1, "the access's place");
    t.with_operation(ps(10), |_, _| ());
    let nested = bookkeeping(
        &mut t,
        |t| t,
        |t| {
            let access = bookkeeping(t, |t| t, |t| t.with_access(ps(10), |_| track::order()));
            (access, t.with_operation(ps(10), |_, _| track::order()))
        },
    );
    assert_eq!(
        nested,
        (ACTIONS + 2, ACTIONS + 2),
        "the outer one still keeps"
    );
    assert_eq!(
        t.with_operation(ps(10), |_, _| track::order()),
        ACTIONS + 3,
        "numbered again after it"
    );
    assert_eq!(kept(&mut t, ps(20)), 0, "a new instant");
}

/// The bookkeeping changes no place: before the first numbered operation of an instant and after one, the places
/// (the snapshot state) stay as they are, so a run split at the instant snapshots the same places.
#[test]
fn bookkeeping_leaves_the_places_as_they_are() {
    let mut t = stamped(1);
    t.with_operation(ps(10), |_, _| ());
    let before = t.places();
    kept(&mut t, ps(20));
    assert_eq!(t.places(), before, "at an instant numbered nothing yet");
    kept(&mut t, ps(10));
    assert_eq!(t.places(), before, "after a numbered operation");
}

/// A restore ([`Tracked::resume_places`]) takes the places of the snapshot: the operations after it continue the
/// order of the instant where the instance that took the snapshot left it, whatever the restored instance ran at
/// that instant before.
#[test]
fn a_restore_continues_the_order_of_the_instant_of_its_snapshot() {
    use crate::time::ACTIONS;
    let mut saved = stamped(1);
    saved.with_operation(ps(10), |_, _| ());
    let places = saved.places();
    let mut t = stamped(2);
    for _ in 0..3 {
        t.with_operation(ps(10), |_, _| ());
    }
    t.resume_places(places);
    assert_eq!(
        kept(&mut t, ps(10)),
        ACTIONS + 1,
        "the snapshot's last place"
    );
    assert_eq!(
        t.with_operation(ps(10), |_, _| track::order()),
        saved.with_operation(ps(10), |_, _| track::order()),
        "as the instance that took the snapshot"
    );
}

#[test]
fn a_stamp_outside_every_entry_records_instant_zero() {
    let mut m = Stamped::new();
    assert_eq!(*m.sent, None, "not recorded");
    m.sent.record();
    assert_eq!(*m.sent, Some(Instant::ZERO), "as in a constructor");
}

#[test]
fn the_first_operation_at_an_instant_opens_it_and_a_quiet_one_never() {
    let mut t = stamped(1);
    assert_eq!(opens(&t), 0, "a new instance has not opened");
    t.with_quiet_operation(ps(10), |_| ());
    assert_eq!(opens(&t), 0, "the light catch-up opens nothing");
    t.with_operation(ps(10), |_, _| ());
    t.with_operation(ps(10), |_, _| ());
    t.read(ps(10), 0, |_, _| ());
    assert_eq!(opens(&t), 1, "once at 10 ps");
    let _ = t.recompute(ps(20), MemoId::new(0), |_| ());
    assert_eq!(opens(&t), 2, "again at 20 ps");
    t.read_pure(ps(30), 0, |_, _| ());
    assert_eq!(opens(&t), 2, "a pure read opens nothing");
    t.replaced_in_place();
    t.with_operation(ps(20), |_, _| ());
    assert_eq!(
        opens(&t),
        3,
        "a restored model opens again on its first operation"
    );
}

#[test]
fn a_timeline_s_value_keeps_the_memo_green_until_its_next_change() {
    let mut t = stamped(1);
    let step = Step::now(1u32).then_at(ps(100), 2);
    let value = |_: &Stamped| Now::default().value(&step);
    assert_eq!(t.evaluate(ps(10), 0, value), 1);
    assert!(!t.is_red(ps(99), 0), "green before the change");
    assert!(t.is_red(ps(100), 0), "red at the change");
    assert_eq!(t.evaluate(ps(100), 0, value), 2);
    assert!(!t.is_red(Instant::MAX, 0), "no change after the last one");
    assert_eq!(
        t.recompute(ps(200), t.test_memo(0), value),
        None,
        "green: no recompute"
    );
}

#[test]
fn an_untracked_time_read_makes_the_memo_direct() {
    let mut t = stamped(1);
    // The recorder's untracked read of the time (what `Now::instant` records; the core's resume point and GPDMA's kept
    // engine call it).
    let at = |_: &Stamped| {
        track::read(track::Place::NONE);
        u32::try_from(track::instant().as_ps()).unwrap()
    };
    assert_eq!(t.evaluate(ps(10), 0, at), 10);
    assert!(t.is_red(ps(10), 0), "direct: red at its own instant");
    assert_eq!(t.evaluate(ps(11), 0, at), 11);
}

#[test]
fn a_stamp_is_a_tracked_cell_its_reader_goes_red_at_a_record() {
    let mut t = stamped(1);
    let sent = |m: &Stamped| u32::from(m.sent.is_some());
    assert_eq!(t.evaluate(ps(10), 0, sent), 0);
    t.with_operation(ps(10), |_, _| ());
    assert!(!t.is_red(ps(10), 0), "nothing recorded");
    t.with_operation(ps(20), |m, _| m.sent.record());
    assert!(t.is_red(ps(20), 0), "the record wrote the stamp's cell");
    assert_eq!(t.evaluate(ps(20), 0, sent), 1);
}

#[test]
fn a_read_with_effects_and_a_pure_read_lend_the_memos_at_their_instant() {
    let mut t = stamped(1);
    let step = Step::now(1u32).then_at(ps(100), 2);
    let base = t.test_memos;
    let read = |_: &Stamped, memos: &mut ReadMemos<'_>| {
        memos.shared(0, || Some(Ok(Now::default().value(&step))))
    };
    assert_eq!(t.read_pure(ps(10), base, read), Some(Ok(1)));
    assert_eq!(t.read_pure(ps(99), base, read), Some(Ok(1)), "green");
    assert_eq!(
        t.read(ps(100), base, |m, memos| read(m, memos)),
        Some(Ok(2))
    );
}
