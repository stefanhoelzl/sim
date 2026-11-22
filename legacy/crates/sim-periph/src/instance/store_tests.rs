//! The store kinds of the register image on an instance: the image may take the
//! stores of a word cell inline only while no cache entry and no green memo reads it and no memo is direct; a reader
//! that comes to the cell afterwards, or a memo that turns direct, hands the entry that set the kind over with the
//! next flips.

use sim_types::track::{self, Row};

use super::Tracked;
use crate::track::{
    CellId, CellVisitor, Cells, CellsSeal, EntryIndex, EntryReaders, EntrySink, MasteredIndex,
};
use crate::{Instant, State};

/// Two plain cells: `a` (local id 0) and `b` (1).
#[derive(Debug)]
struct Two {
    a: State<u32>,
    b: State<u32>,
}

impl CellsSeal for Two {}

impl Cells for Two {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.a.visit_cells(v);
        self.b.visit_cells(v);
    }
}

const ROW: u32 = 1;

fn two() -> Tracked<Two> {
    let model = Two {
        a: State::new(1),
        b: State::new(2),
    };
    let mut t = Tracked::new(Row::try_from(ROW).unwrap(), model, 0);
    t.test_memos(2);
    t
}

fn cell(local: u32) -> CellId {
    CellId::of(Row::try_from(ROW).unwrap(), local)
}

/// Collects what an instance hands over.
#[derive(Default)]
struct Handed(Vec<EntryIndex>);

impl EntrySink for Handed {
    fn flip(&mut self, entries: &EntryReaders) {
        self.0.extend(entries.iter());
    }
}

fn handed(t: &mut Tracked<Two>) -> Vec<EntryIndex> {
    let mut sink = Handed::default();
    t.hand_flips(&mut sink);
    sink.0
}

const fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

#[test]
fn a_route_entry_that_comes_to_a_store_direct_cell_hands_its_entry_over() {
    let mut t = two();
    assert!(t.store_ok((1, 1), 5), "no reader");
    assert!(t.store_ok((0, 1), 6));
    t.register_entry(cell(1), EntryIndex::Mastered(MasteredIndex::of(3)));
    assert!(t.lost_stores(), "the entry waits for the hand-over");
    assert_eq!(
        handed(&mut t),
        [EntryIndex::Image(5)],
        "only the read cell's entry"
    );
    assert!(!t.store_ok((1, 1), 5), "the cache entry reads it");
    assert_eq!(handed(&mut t), [], "handed over once");
}

#[test]
fn a_memo_that_turns_green_on_a_store_direct_cell_hands_its_entry_over_and_reads_it_until_red() {
    let mut t = two();
    assert!(t.store_ok((0, 1), 7));
    assert_eq!(t.evaluate(ps(10), 0, |m| *m.a), 1);
    assert!(t.lost_stores());
    assert_eq!(handed(&mut t), [EntryIndex::Image(7)]);
    assert!(!t.store_ok((0, 1), 7), "a green memo reads it");
    assert!(t.store_ok((1, 1), 8), "another cell");
    t.with_operation(ps(20), |m, _| *m.a = 3);
    t.settle();
    assert!(t.store_ok((0, 1), 7), "the memo went red: the reader went");
}

#[test]
fn a_memo_that_turns_direct_hands_every_entry_over_and_no_store_kind_comes_while_it_is() {
    let mut t = two();
    assert!(t.store_ok((0, 1), 1));
    assert!(t.store_ok((1, 1), 2));
    // The recorder's untracked read of the time: the memo is unmemoizable, so it turns direct.
    let at = |_: &Two| {
        track::read(track::Place::NONE);
        0
    };
    t.evaluate(ps(10), 1, at);
    assert_eq!(handed(&mut t), [EntryIndex::Image(1), EntryIndex::Image(2)]);
    assert!(!t.store_ok((1, 1), 2), "a direct memo reads every cell");
}

/// A memo whose evaluations write a cell turns direct at the `RED_STREAK`-th in a row: the store kinds end.
#[test]
fn a_memo_that_turns_direct_for_its_writes_hands_every_entry_over() {
    let mut t = two();
    assert!(t.store_ok((0, 1), 4));
    let memo = t.test_memo(0);
    t.with_memos(ps(10), |m, _, memos| {
        *m.a = 1;
        for _ in 0..crate::track::RED_STREAK {
            memos.recompute(memo, || *m.b = 2);
        }
    });
    assert_eq!(handed(&mut t), [EntryIndex::Image(4)]);
    assert!(!t.store_ok((0, 1), 4), "a direct memo reads every cell");
}

/// A memo recorded in each refresh epoch, without one it was green in, turns direct for its red streak at the
/// `RED_STREAK`-th epoch in a row. The store kinds end then, not before.
#[test]
fn a_memo_that_turns_direct_for_its_red_streak_hands_every_entry_over() {
    let mut t = two();
    assert!(t.store_ok((1, 1), 4), "the memo reads `a` only");
    for i in 1..=u32::from(crate::track::RED_STREAK) {
        assert!(!t.lost_stores(), "recording {i}: the kind holds");
        let at = ps(u64::from(i) * 10);
        t.tick();
        t.with_operation(at, |m, _| *m.a = i);
        t.settle();
        assert_eq!(t.evaluate(at, 0, |m| *m.a), i, "recorded, red before");
    }
    assert_eq!(handed(&mut t), [EntryIndex::Image(4)]);
    assert!(!t.store_ok((1, 1), 4), "a direct memo reads every cell");
}

/// A green memo with an expiry reads its cells as one without does: no store kind on them until it goes red.
#[test]
fn a_timed_green_memo_reads_its_cells_until_it_goes_red() {
    let mut t = two();
    let value = |m: &Two| {
        track::expire(ps(100));
        *m.a
    };
    assert_eq!(t.evaluate(ps(10), 0, value), 1);
    assert!(!t.is_red(ps(99), 0), "green until its expiry");
    assert!(!t.store_ok((0, 1), 7), "a timed green memo reads it");
    t.with_operation(ps(20), |m, _| *m.a = 3);
    t.settle();
    assert!(t.store_ok((0, 1), 7), "the memo went red: the reader went");
}

/// Whether a cache entry reads the cell is exact: once a change of the cell flipped the entry away, the cell takes
/// a store kind again, though the cell table's superset of read bits keeps its bit.
#[test]
fn a_cell_whose_route_entry_flipped_away_takes_a_store_kind_again() {
    let mut t = two();
    t.register_entry(cell(1), EntryIndex::Mastered(MasteredIndex::of(3)));
    assert!(!t.store_ok((1, 1), 5), "the cache entry reads it");
    t.with_operation(ps(10), |m, _| *m.b = 7);
    t.settle();
    assert_eq!(handed(&mut t), [EntryIndex::Mastered(MasteredIndex::of(3))]);
    assert!(t.store_ok((1, 1), 5), "the entry went with the change");
}

/// The rule per field cell: `a` and `b` as the two field cells of one word's run. A store that covers `b` only is
/// inline while a reader reads `a`, and refused while one reads `b`; its entry is listed on `b` alone.
#[test]
fn a_store_is_inline_with_a_reader_of_another_field_and_refused_with_one_of_a_written_field() {
    let mut t = two();
    t.register_entry(cell(0), EntryIndex::Mastered(MasteredIndex::of(1)));
    assert_eq!(t.evaluate(ps(10), 0, |m| *m.a), 1);
    assert!(
        t.store_ok((0, 0b10), 4),
        "the readers read `a`, the store covers `b`"
    );
    assert!(!t.store_ok((0, 0b11), 5), "the store covers `a` too");
    assert!(!t.lost_stores());
    t.register_entry(cell(1), EntryIndex::Mastered(MasteredIndex::of(2)));
    assert_eq!(
        handed(&mut t),
        [EntryIndex::Image(4)],
        "a reader came to `b`"
    );
    assert!(!t.store_ok((0, 0b10), 4), "the cache entry reads `b`");
}
