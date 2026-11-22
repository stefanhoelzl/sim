//! The tracking core: cells, their readers, and red-green memoization, on a `#[model]` model of plain cells.

use proptest::prelude::*;

use sim_types::Instant;
use sim_types::track::{self, Place, Row};

use super::memo::Change;
use super::*;
use crate::model::{Description, ModelDef};

/// The model of plain cells: `a`, `b`, the group `pair`, and `last`, ids 0 to 4.
#[sim_regs_macro::model]
pub(super) mod plain {
    use crate::State;
    use crate::model::{Each, PortIndex, PortNumber};

    /// The index of the group `pair`.
    type Two = PortNumber<0, 1>;

    /// The model's description.
    pub struct Plain {}

    struct Model {
        #[default(1)]
        a: State<u32>,
        #[default(2)]
        b: State<u32>,
        #[default(3)]
        pair: Each<Two, State<u32>>,
        #[default(5)]
        last: State<u32>,
    }

    impl Model {
        pub(crate) const fn a(&self) -> &State<u32> {
            &self.a
        }

        pub(crate) const fn a_mut(&mut self) -> &mut State<u32> {
            &mut self.a
        }

        pub(crate) const fn b(&self) -> &State<u32> {
            &self.b
        }

        pub(crate) const fn b_mut(&mut self) -> &mut State<u32> {
            &mut self.b
        }

        pub(crate) fn pair(&self, n: usize) -> &State<u32> {
            &self.pair[Two::from_index(n).expect("a member of the pair")]
        }

        pub(crate) fn pair_mut(&mut self, n: usize) -> &mut State<u32> {
            &mut self.pair[Two::from_index(n).expect("a member of the pair")]
        }

        pub(crate) const fn last(&self) -> &State<u32> {
            &self.last
        }

        pub(crate) const fn last_mut(&mut self) -> &mut State<u32> {
            &mut self.last
        }
    }
}

/// The model of the tracking tests.
pub(super) type Model = <plain::Plain as Description>::Model;

impl super::CellsSeal for Model {}

/// The cells of the model as the tracking of its instance visits them (`InstanceOf`'s): the model has no deferral.
impl Cells for Model {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        ModelDef::visit_cells(self, v);
    }
}

/// The value of a cell that holds a cell: the visit can't reach the inner cell.
#[derive(Debug)]
enum Phase {
    Busy(State<u32>),
}

const A: CellId = CellId::new(0);
const B: CellId = CellId::new(1);
const LAST: CellId = CellId::new(4);

/// One instance's tracking: the model, its tables, and the flips its drains handed over.
pub(super) struct Fixture<M = Model> {
    pub(super) model: M,
    cells: CellTable,
    memos: MemoTable<u32>,
    flips: EntryReaders,
    dirty: Dirty,
}

impl Fixture {
    pub(super) fn new(memos: usize) -> Self {
        Self::with(plain::Plain::default().create(), memos)
    }
}

impl<M: Cells> Fixture<M> {
    /// The tracking of `model` with `memos` memos in slot 0, its cells placed from word 1.
    pub(super) fn with(mut model: M, memos: usize) -> Self {
        let mut f = Self {
            cells: CellTable::new(Row::FIRST, &mut model),
            model,
            memos: MemoTable::new(memos),
            flips: EntryReaders::default(),
            dirty: Dirty::new(),
        };
        f.memos.own(track::fresh_tag());
        f.memos.assign(&mut f.cells, &mut f.model, &mut f.flips);
        f
    }

    /// Runs `change` in an operation of the instance and drains its take.
    pub(super) fn operation(&mut self, change: impl FnOnce(&mut M)) {
        self.memos.install(&self.cells);
        let mark = track::enter();
        change(&mut self.model);
        self.memos.take(&self.cells, &mark, &mut self.dirty);
        self.memos.drain(
            &mut self.cells,
            &self.dirty,
            &mut self.model,
            &mut self.flips,
        );
        track::leave(mark);
    }

    /// Evaluates memo `id` in an operation of the instance.
    pub(super) fn eval(&mut self, id: usize, compute: impl FnOnce(&M) -> u32) -> (Change, u32) {
        self.eval_at(id, Instant::ZERO, compute)
    }

    /// Evaluates memo `id` at `now` in an operation of the instance.
    pub(super) fn eval_at(
        &mut self,
        id: usize,
        now: Instant,
        compute: impl FnOnce(&M) -> u32,
    ) -> (Change, u32) {
        self.memos.install(&self.cells);
        let mark = track::enter();
        let model = &self.model;
        let (change, &value) =
            (self.memos).evaluate(MemoId::new(id), (&self.cells, now), || compute(model));
        self.memos.take(&self.cells, &mark, &mut self.dirty);
        track::leave(mark);
        (change, value)
    }

    pub(super) fn red(&self, id: usize) -> bool {
        self.red_at(id, Instant::ZERO)
    }

    /// Whether memo `id` is red at `now`.
    pub(super) fn red_at(&self, id: usize, now: Instant) -> bool {
        self.memos.is_red(MemoId::new(id), now)
    }

    /// The memos of the instance, lent at `now`, for the tests of a served memo.
    pub(super) fn memos_at(&mut self, now: Instant) -> Memos<'_, u32> {
        self.memos.with(&self.cells, now)
    }

    /// The memo table, for the tests of the verify.
    pub(super) const fn table(&mut self) -> &mut MemoTable<u32> {
        &mut self.memos
    }

    /// Lists cache entry `entry` as a reader of cell `id`.
    pub(super) fn register(&mut self, id: CellId, entry: EntryIndex) {
        let memos = &self.memos;
        (self.cells).register_entry(id, entry, |w| memos.read_word(w));
    }

    /// The index of the cell at `place` in the table (`None`: no place in its row).
    pub(super) fn index(&self, place: Place) -> Option<u32> {
        self.cells.place().index_of(place)
    }
}

pub(super) fn read_a(m: &Model) -> u32 {
    **m.a()
}

pub(super) fn bump_a(m: &mut Model) {
    **m.a_mut() += 1;
}

fn read_b(m: &Model) -> u32 {
    **m.b()
}

#[test]
fn places_follow_the_declaration_order() {
    let f = Fixture::new(0);
    let m = &f.model;
    let ids = [m.a(), m.b(), m.pair(0), m.pair(1)].map(|c| f.index(c.place()));
    assert_eq!(ids, [0, 1, 2, 3].map(Some));
    assert_eq!(f.index(m.last().place()), Some(LAST.local()));
    assert_eq!(m.a().place(), f.cells.place().place(0));
    let mut phase = State::new(Phase::Busy(State::new(0)));
    let mut changed = Vec::new();
    phase.visit_cells(&mut CellVisitor::new(
        (Row::FIRST, f.cells.place()),
        &mut changed,
        &mut super::cell::FrameworkCells::default(),
        crate::regs::image::Images::off(),
    ));
    let Phase::Busy(cell) = &*phase;
    assert_eq!(phase.place(), f.cells.place().place(0), "the outer cell");
    assert_eq!(
        (cell.place(), changed),
        (Place::NONE, vec![(0, 1)]),
        "the inner one"
    );
}

#[test]
fn a_memo_is_red_until_it_is_computed_and_then_green() {
    let mut f = Fixture::new(1);
    assert!(f.red(0));
    assert_eq!(f.eval(0, read_a), (Change::Changed, 1));
    assert!(!f.red(0));
    assert_eq!(
        f.eval(0, |_| unreachable!("a green memo isn't computed")),
        (Change::Unchanged, 1)
    );
    assert_eq!(f.eval(0, read_a), (Change::Unchanged, 1));
}

#[test]
fn a_write_marks_exactly_its_readers_red() {
    let mut f = Fixture::new(3);
    let _ = f.eval(0, read_a);
    let _ = f.eval(1, read_b);
    let _ = f.eval(2, |m| **m.a() + **m.b());
    f.operation(|m| **m.b_mut() = 7);
    assert_eq!((f.red(0), f.red(1), f.red(2)), (false, true, true));
    assert_eq!(f.eval(1, read_b), (Change::Changed, 7));
    assert_eq!(f.eval(2, |m| **m.a() + **m.b()), (Change::Changed, 8));
}

/// A watched write outside every operation lists its word, and the next operation of the instance takes it.
#[test]
fn a_write_outside_an_operation_is_taken_by_the_next_one() {
    let mut f = Fixture::new(1);
    let _ = f.eval(0, read_a);
    **f.model.a_mut() = 9;
    f.operation(|_| {});
    assert!(f.red(0));
    assert_eq!(f.eval(0, read_a), (Change::Changed, 9));
}

#[test]
fn an_equal_recompute_backdates_and_an_unequal_one_doesnt() {
    let mut f = Fixture::new(1);
    let parity = |m: &Model| **m.a() % 2;
    let _ = f.eval(0, parity);
    f.operation(|m| **m.a_mut() = 3);
    assert_eq!(f.eval(0, parity), (Change::Unchanged, 1));
    f.operation(|m| **m.a_mut() = 4);
    assert_eq!(f.eval(0, parity), (Change::Changed, 0));
}

#[test]
fn a_read_of_a_cell_without_a_place_makes_the_result_unmemoizable() {
    let mut f = Fixture::new(2);
    let loose = State::new(10_u32);
    let mut calls = 0;
    for _ in 0..2 {
        let (_, value) = f.eval(0, |m| {
            calls += 1;
            *loose + **m.a()
        });
        assert_eq!(value, 11);
        assert!(f.red(0));
    }
    assert_eq!(calls, 2);
    let _ = f.eval(1, read_a);
    f.operation(|m| **m.b_mut() = 5);
    assert!(
        !f.red(1),
        "the unmemoizable memo still lists its other reads only"
    );
    assert_eq!(f.memos.readers(A), [MemoId::new(0), MemoId::new(1)]);
}

#[test]
fn a_write_of_a_cell_without_a_place_writes_nothing() {
    let mut f = Fixture::new(2);
    let _ = f.eval(0, read_a);
    let _ = f.eval(1, |m| **m.last());
    f.register(B, EntryIndex::Image(9));
    let mut loose = State::new(0_u32);
    f.operation(|_| *loose = 1);
    assert_eq!(
        (f.red(0), f.red(1)),
        (false, false),
        "a write of a cell without a place marks no reader"
    );
    assert!(!f.flips.contains(EntryIndex::Image(9)));
}

#[test]
fn a_whole_cell_assignment_reassigns_the_ids_and_its_readers_go_red() {
    let mut f = Fixture::new(2);
    let _ = f.eval(0, read_a);
    let _ = f.eval(1, read_b);
    f.operation(|m| *m.b_mut() = State::new(20));
    assert_eq!(f.index(f.model.b().place()), Some(B.local()));
    assert_eq!((f.red(0), f.red(1)), (false, true));
    assert_eq!(f.eval(1, read_b), (Change::Changed, 20));
}

#[test]
fn a_placed_cell_dropped_outside_every_operation_lists_nothing_and_sets_no_flag() {
    let mut f = Fixture::new(1);
    let _ = f.eval(0, read_a);
    *f.model.a_mut() = State::new(1);
    assert_eq!((track::listed(), track::replacement_waits()), (0, false));
    f.operation(|_| {});
    assert!(!f.red(0));
}

#[test]
fn a_shrunk_read_set_leaves_the_reverse_index_without_the_memo() {
    let mut f = Fixture::new(1);
    let both = |m: &Model| if **m.a() == 1 { **m.b() } else { 0 };
    let _ = f.eval(0, both);
    assert_eq!(f.memos.readers(B), [MemoId::new(0)]);
    f.operation(|m| **m.a_mut() = 2);
    assert_eq!(f.eval(0, both), (Change::Changed, 0));
    assert_eq!(f.memos.readers(B), []);
    assert_eq!(f.memos.readers(A), [MemoId::new(0)]);
    f.operation(|m| **m.b_mut() = 3);
    assert!(!f.red(0));
}

#[test]
fn a_repeated_read_lists_the_memo_once() {
    let mut f = Fixture::new(1);
    let _ = f.eval(0, |m| **m.a() + **m.a());
    assert_eq!(f.memos.readers(A), [MemoId::new(0)]);
}

#[test]
fn registering_an_entry_twice_sets_one_bit_and_a_flip_clears_it() {
    let mut f = Fixture::new(0);
    for entry in [
        EntryIndex::Mastered(MasteredIndex::of(8)),
        EntryIndex::Page(7),
    ] {
        f.register(A, entry);
        f.register(A, entry);
    }
    let listed: Vec<_> = f.cells.entries(A).iter().collect();
    assert_eq!(
        listed,
        [
            EntryIndex::Mastered(MasteredIndex::of(8)),
            EntryIndex::Page(7)
        ]
    );
    f.operation(|m| **m.a_mut() = 5);
    assert!(f.cells.entries(A).is_empty());
    assert_eq!(f.flips.iter().collect::<Vec<_>>(), listed);
}

/// `cache_flips` counts one flip per change of a cell that a learned entry read: two changed cells, each read by
/// its own entry, are two; one changed cell read by two entries is one.
#[test]
fn a_flip_counts_each_changed_cell_that_an_entry_read_once() {
    let mut f = Fixture::new(0);
    f.register(A, EntryIndex::Image(1));
    f.register(B, EntryIndex::Image(2));
    f.operation(|m| {
        **m.a_mut() = 5;
        **m.b_mut() = 6;
    });
    assert_eq!(f.flips.changes(), 2, "two cells, two entries");

    let mut f = Fixture::new(0);
    f.register(A, EntryIndex::Image(1));
    f.register(A, EntryIndex::Image(2));
    f.operation(|m| **m.a_mut() = 5);
    assert_eq!(f.flips.iter().count(), 2);
    assert_eq!(f.flips.changes(), 1, "one cell, two entries");

    let mut f = Fixture::new(0);
    f.register(A, EntryIndex::Image(1));
    f.register(B, EntryIndex::Image(1));
    f.operation(|m| {
        **m.a_mut() = 5;
        **m.b_mut() = 6;
    });
    assert_eq!(f.flips.changes(), 2, "two cells, one entry");
}

#[test]
fn a_change_of_a_cell_no_entry_read_counts_no_flip() {
    let mut f = Fixture::new(0);
    f.register(A, EntryIndex::Image(1));
    f.operation(|m| **m.b_mut() = 6);
    assert_eq!(f.flips.changes(), 0);
    assert!(f.flips.is_empty());
    assert!(
        f.cells.entries(A).contains(EntryIndex::Image(1)),
        "still listed"
    );
}

/// Every cell counted as written (a restore, a replacement): one flip per cell of the table that an entry read.
#[test]
fn a_write_of_every_cell_counts_the_cells_the_entries_read() {
    let mut f = Fixture::new(0);
    f.register(A, EntryIndex::Image(1));
    f.register(B, EntryIndex::Image(2));
    f.register(B, EntryIndex::Image(3));
    f.memos.written_all(&mut f.cells, &mut f.flips);
    assert_eq!(f.flips.iter().count(), 3);
    assert_eq!(f.flips.changes(), 2, "cells a and b");
    assert!(f.cells.entries(B).is_empty());
}

/// A bit one table watches keeps its write when the other table starts to watch it in the same operation.
#[test]
fn a_bit_watched_by_one_table_keeps_its_write_when_the_other_starts_watching_it() {
    let mut f = Fixture::new(1);
    f.register(A, EntryIndex::Image(2));
    f.memos.install(&f.cells);
    let mark = track::enter();
    **f.model.a_mut() = 4;
    let model = &f.model;
    let _ = f
        .memos
        .evaluate(MemoId::new(0), (&f.cells, Instant::ZERO), || **model.a());
    f.memos.take(&f.cells, &mark, &mut f.dirty);
    f.memos
        .drain(&mut f.cells, &f.dirty, &mut f.model, &mut f.flips);
    track::leave(mark);
    assert!(f.flips.contains(EntryIndex::Image(2)), "the entry flips");

    let mut f = Fixture::new(1);
    let _ = f.eval(0, read_a);
    f.memos.install(&f.cells);
    let mark = track::enter();
    **f.model.a_mut() = 4;
    f.register(A, EntryIndex::Image(2));
    f.memos.take(&f.cells, &mark, &mut f.dirty);
    f.memos
        .drain(&mut f.cells, &f.dirty, &mut f.model, &mut f.flips);
    track::leave(mark);
    assert!(f.red(0), "the memo goes red");
}

/// Runs `f` in an operation of the fixture's instance after a write of `b`, with `b`'s bit left in the mirror from
/// a memo green on it before every memo went red (a watch that dropped while the mirror kept it), and drains the take.
fn after_a_stale_write_of_b(f: &mut Fixture, then: impl FnOnce(&mut Fixture)) {
    let _ = f.eval(0, read_b);
    f.memos.all_red();
    f.memos.install(&f.cells);
    let mark = track::enter();
    **f.model.b_mut() = 7;
    then(f);
    f.memos.take(&f.cells, &mark, &mut f.dirty);
    f.memos
        .drain(&mut f.cells, &f.dirty, &mut f.model, &mut f.flips);
    track::leave(mark);
}

/// A memo that reads a cell after its write in one operation read the written value: the write it now watches is
/// forgotten, and the memo stays green.
#[test]
fn a_memo_that_starts_watching_a_written_cell_forgets_the_write() {
    let mut f = Fixture::new(1);
    after_a_stale_write_of_b(&mut f, |f| {
        let model = &f.model;
        let _ = f
            .memos
            .evaluate(MemoId::new(0), (&f.cells, Instant::ZERO), || **model.b());
    });
    assert!(!f.red(0));
}

/// An entry learned after a write of its cell in one operation read the written value: the write it now watches is
/// forgotten, and the entry stays listed.
#[test]
fn an_entry_that_starts_watching_a_written_cell_forgets_the_write() {
    let mut f = Fixture::new(1);
    after_a_stale_write_of_b(&mut f, |f| f.register(B, EntryIndex::Image(4)));
    assert!(!f.flips.contains(EntryIndex::Image(4)));
    assert!(f.cells.entries(B).contains(EntryIndex::Image(4)));
}

#[test]
fn an_entry_of_a_cell_beyond_the_table_is_not_listed() {
    let mut f = Fixture::new(0);
    f.register(CellId::NONE, EntryIndex::Image(1));
    f.operation(|m| **m.a_mut() = 5);
    assert!(f.flips.is_empty());
}

#[test]
fn the_verify_and_the_recompute_of_a_warmed_memo_allocate_nothing() {
    let mut f = Fixture::new(1);
    let sum = |m: &Model| **m.a() + **m.pair(1);
    let round = |f: &mut Fixture, v: u32| {
        f.operation(|m| **m.a_mut() = v);
        let _ = f.eval(0, sum);
        let _ = f.eval(0, sum);
    };
    round(&mut f, 1);
    round(&mut f, 2);
    let info = allocation_counter::measure(|| round(&mut f, 3));
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_cell_serializes_as_its_value_and_prints_as_it() {
    let cell = State::new([1_u8, 2]);
    assert_eq!(serde_json::to_string(&cell).unwrap(), "[1,2]");
    let back: State<[u8; 2]> = serde_json::from_str("[3,4]").unwrap();
    assert_eq!((*back, back.place()), ([3, 4], Place::NONE));
    assert_eq!(format!("{back:?}"), "[3, 4]");
}

#[test]
fn entry_readers_join_touching_page_runs_and_keep_apart_runs() {
    let mut set = EntryReaders::default();
    for p in [4, 5, 3, 9, u32::MAX] {
        set.insert(EntryIndex::Page(p));
    }
    let mut other = EntryReaders::default();
    other.insert(EntryIndex::Page(6));
    other.insert(EntryIndex::Mastered(MasteredIndex::of(64 + 5)));
    set.union_with(&other);
    let pages: Vec<_> = set.iter().collect();
    let mut expected: Vec<_> = [EntryIndex::Mastered(MasteredIndex::of(5))].into();
    // The joined run of 3 to 6 is one entry, the lone pages their own (`EntryIndex::pages`).
    expected.extend(EntryIndex::pages(3..=6).chain([9, u32::MAX].map(EntryIndex::Page)));
    assert_eq!(pages, expected);
    assert!(set.contains(EntryIndex::Page(6)) && !set.contains(EntryIndex::Page(7)));
    assert!(!set.contains(EntryIndex::Image(0)));
    assert!(set.contains(EntryIndex::Mastered(MasteredIndex::of(5))));
    assert!(!set.contains(EntryIndex::Mastered(MasteredIndex::of(6))));
    assert_eq!(MasteredIndex::of(69).index(), 5);
    set.clear();
    assert!(set.is_empty());
}

/// One step of the property test: a write of a value to a cell in an operation, or an evaluation of a memo.
#[derive(Clone, Debug)]
enum Step {
    Write(usize, u32),
    Eval(usize),
}

/// Memo `id` of the property test: a computation whose read set depends on the values (a branch on a cell).
fn memo_of(id: usize, m: &Model) -> u32 {
    let cells = [m.a(), m.b(), m.pair(0), m.pair(1), m.last()];
    let first = **cells[id % 5];
    if first.is_multiple_of(2) {
        first.wrapping_add(**cells[(id + 1) % 5])
    } else {
        first ^ **cells[(id + 3) % 5]
    }
}

fn cell_mut(m: &mut Model, i: usize) -> &mut State<u32> {
    match i {
        0 => m.a_mut(),
        1 => m.b_mut(),
        2 | 3 => m.pair_mut(i - 2),
        _ => m.last_mut(),
    }
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        (0..5_usize, 0..4_u32).prop_map(|(c, v)| Step::Write(c, v)),
        (0..4_usize).prop_map(Step::Eval),
    ];
    prop::collection::vec(step, 1..60)
}

proptest! {
    /// Random operations, writes, drains, and memo reads give what recomputing every memo always gives.
    #[test]
    fn memoized_results_are_the_recomputed_ones(steps in steps()) {
        let mut f = Fixture::new(4);
        for step in steps {
            match step {
                Step::Write(c, v) => f.operation(|m| **cell_mut(m, c) = v),
                Step::Eval(id) => {
                    let expected = memo_of(id, &f.model);
                    prop_assert_eq!(f.eval(id, |m| memo_of(id, m)).1, expected);
                }
            }
        }
    }
}

/// A deferral among plain cells: ids 0 (`plain`) and 1 (`deferral`).
#[derive(Debug)]
struct Deferred {
    plain: State<u32>,
    deferral: crate::Deferral,
}

impl super::CellsSeal for Deferred {}

/// The fields in declaration order, as the tracking of a deferred writer's instance visits them (`InstanceOf`'s:
/// its cells, then its deferral).
impl Cells for Deferred {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.plain.visit_cells(v);
        self.deferral.visit(v);
    }
}

/// The cell of a deferral's covered ranges is a framework cell: noted when written, and a plain cell's write notes
/// nothing.
#[test]
fn a_deferral_s_cell_is_noted_when_written() {
    let mut m = Deferred {
        plain: State::new(0),
        deferral: crate::Deferral::new(),
    };
    let (mut cells, mut changed, mut flips) = (
        CellTable::new(Row::FIRST, &mut m),
        Vec::new(),
        EntryReaders::default(),
    );
    cells.assign(&mut m, &mut changed);
    cells.written(&changed, &mut flips);
    assert!(cells.logged().deferral(), "a new model: every cell written");
    let mut write = |id| {
        cells.logged_mut().clear();
        cells.written(&[(0, 1_u64 << id)], &mut flips);
        (cells.logged().is_empty(), cells.logged().deferral())
    };
    assert_eq!(write(0), (true, false), "a plain cell");
    assert_eq!(write(1), (false, true), "the covered ranges");
    cells.logged_mut().clear();
    cells.written_all(&mut flips);
    assert!(cells.logged().deferral(), "every cell written (a restore)");
}

/// A stream output among plain cells and a deferral: ids 0 (`plain`), 1 (`stream`), and 2 (`deferral`).
#[derive(Debug)]
struct Pushing {
    plain: State<u32>,
    stream: crate::model::Stream<u32>,
    deferral: crate::Deferral,
}

impl super::CellsSeal for Pushing {}

/// The fields in declaration order, as the tracking of a `#[model]` instance visits them, then the stream's cell
/// named for stream port 0.
impl Cells for Pushing {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.plain.visit_cells(v);
        self.stream.visit_output(v);
        self.deferral.visit(v);
        v.stream_port(self.stream.place());
    }
}

/// The cell of a stream output is a framework cell: its write is a push, which the framework takes once, and which
/// notes no deferral; the deferral's write is no push and stays when the push is taken.
#[test]
fn a_stream_output_s_cell_is_a_push_when_written() {
    let mut m = Pushing {
        plain: State::new(0),
        stream: crate::model::Stream::default(),
        deferral: crate::Deferral::new(),
    };
    let (mut cells, mut changed, mut flips) = (
        CellTable::new(Row::FIRST, &mut m),
        Vec::new(),
        EntryReaders::default(),
    );
    cells.assign(&mut m, &mut changed);
    assert_eq!(
        cells.watch(0),
        0b110,
        "the stream's and the deferral's cells are watched"
    );
    let mut out = sim_types::BitSet::new(1);
    let mut write = |bits: u64| {
        cells.logged_mut().clear();
        cells.written(&[(0, bits)], &mut flips);
        let deferral = cells.logged().deferral();
        let pushed = cells.logged_mut().take_pushed(&mut out);
        let after = (
            cells.logged().is_empty(),
            cells.logged_mut().take_pushed(&mut out),
        );
        (deferral, pushed, after)
    };
    assert_eq!(write(0b001), (false, false, (true, false)), "a plain cell");
    assert_eq!(
        write(0b010),
        (false, true, (true, false)),
        "a push, taken once"
    );
    assert_eq!(
        write(0b100),
        (true, false, (false, false)),
        "the covered ranges"
    );
    assert_eq!(
        write(0b110),
        (true, true, (false, false)),
        "both: the deferral's write stays"
    );
    cells.logged_mut().clear();
    cells.written_all(&mut flips);
    let mut out = sim_types::BitSet::new(1);
    assert!(
        cells.logged_mut().take_pushed(&mut out),
        "every cell written (a restore)"
    );
    assert_eq!(out.iter().collect::<Vec<_>>(), [0], "the stream pushed");
}

/// Three stream outputs with plain cells before and between them: ids 0 (`plain`), 1 (`first`), 2 (`between`), 3
/// (`second`), and 4 (`spare`). The port table names `second`'s cell for stream port 0 and `first`'s for port 1,
/// against the visit's order, and `spare`'s for none.
#[derive(Debug)]
struct TwoStreams {
    plain: State<u32>,
    first: crate::model::Stream<u32>,
    between: State<u32>,
    second: crate::model::Stream<u32>,
    spare: crate::model::Stream<u32>,
}

impl super::CellsSeal for TwoStreams {}

impl Cells for TwoStreams {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.plain.visit_cells(v);
        self.first.visit_output(v);
        self.between.visit_cells(v);
        self.second.visit_output(v);
        self.spare.visit_output(v);
        v.stream_port(self.second.place());
        v.stream_port(self.first.place());
    }
}

/// A push names the stream port whose entry names its cell, whatever the visit's order, so a refresh compares only
/// the streams that pushed; a stream cell no port names is no push; every cell written (a restore) is a push of each
/// port.
#[test]
fn a_push_names_the_port_whose_entry_names_its_cell() {
    let mut m = TwoStreams {
        plain: State::new(0),
        first: crate::model::Stream::default(),
        between: State::new(0),
        second: crate::model::Stream::default(),
        spare: crate::model::Stream::default(),
    };
    let (mut cells, mut changed, mut flips) = (
        CellTable::new(Row::FIRST, &mut m),
        Vec::new(),
        EntryReaders::default(),
    );
    cells.assign(&mut m, &mut changed);
    let mut out = sim_types::BitSet::new(2);
    let mut pushed = |bits: u64| {
        cells.written(&[(0, bits)], &mut flips);
        let any = cells.logged_mut().take_pushed(&mut out);
        any.then(|| out.iter().collect::<Vec<_>>())
    };
    assert_eq!(pushed(0b1000), Some(vec![0]), "the second stream: port 0");
    assert_eq!(pushed(0b0010), Some(vec![1]), "the first stream: port 1");
    assert_eq!(pushed(0b1010), Some(vec![0, 1]), "both");
    assert_eq!(pushed(0b0101), None, "plain cells only");
    assert_eq!(pushed(0b1_0000), None, "a stream cell no port names");
    cells.written_all(&mut flips);
    let any = cells.logged_mut().take_pushed(&mut out);
    let streams: Vec<_> = out.iter().collect();
    assert_eq!(
        (any, streams),
        (true, vec![0, 1]),
        "every stream (a restore)"
    );
}

/// A stream output, 69 plain cells, and a second stream output in the next word of the row: ids 0 (`first`), 1 to
/// 69 (`plain`), and 70 (`second`), named for stream ports 1 and 0.
#[derive(Debug)]
struct FarStreams {
    first: crate::model::Stream<u32>,
    plain: Vec<State<u32>>,
    second: crate::model::Stream<u32>,
}

impl super::CellsSeal for FarStreams {}

impl Cells for FarStreams {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.first.visit_output(v);
        for cell in &mut self.plain {
            cell.visit_cells(v);
        }
        self.second.visit_output(v);
        v.stream_port(self.second.place());
        v.stream_port(self.first.place());
    }
}

/// A push of a stream cell in a later word of the row names the port whose entry names that cell.
#[test]
fn a_push_in_a_later_word_names_its_port() {
    let mut m = FarStreams {
        first: crate::model::Stream::default(),
        plain: (0..69).map(State::new).collect(),
        second: crate::model::Stream::default(),
    };
    let (mut cells, mut changed, mut flips) = (
        CellTable::new(Row::FIRST, &mut m),
        Vec::new(),
        EntryReaders::default(),
    );
    cells.assign(&mut m, &mut changed);
    let mut out = sim_types::BitSet::new(2);
    cells.written(&[(1, 1 << 6)], &mut flips);
    assert!(cells.logged_mut().take_pushed(&mut out));
    let streams: Vec<_> = out.iter().collect();
    assert_eq!(streams, [0], "the second stream: port 0");
    cells.written(&[(0, 1)], &mut flips);
    assert!(cells.logged_mut().take_pushed(&mut out));
    let streams: Vec<_> = out.iter().collect();
    assert_eq!(streams, [1], "the first stream: port 1");
}

/// A slot whose cells no green memo read hands no write to its memos; once a memo is green, the next write marks it.
#[test]
fn an_unwatched_slot_becoming_watched_starts_marking() {
    let mut f = Fixture::new(1);
    f.operation(|m| **m.a_mut() = 7);
    assert!(f.red(0), "never computed");
    assert_eq!(f.eval(0, read_a), (Change::Changed, 7));
    assert!(!f.red(0));
    f.operation(|m| **m.a_mut() = 8);
    assert!(f.red(0), "watched now: the write marks its reader");
    assert_eq!(f.eval(0, read_a), (Change::Changed, 8));
}

/// Writes handed over while another memo is green are pending; a memo computed after them is fresh and stays
/// green, and the pending writes still mark the memo that read them.
#[test]
fn a_memo_registered_after_writes_is_computed_fresh() {
    let mut f = Fixture::new(3);
    let _ = f.eval(0, read_b);
    let _ = f.eval(2, read_a);
    f.operation(|m| **m.a_mut() = 9);
    assert!(
        f.red(2) && !f.red(0),
        "pending: the reader of a is red before any settle"
    );
    assert_eq!(
        f.eval(1, read_a),
        (Change::Changed, 9),
        "computed after the write"
    );
    assert!(!f.red(1), "fresh: the earlier write doesn't mark it");
    assert!(
        f.red(2) && !f.red(0),
        "the settle marked the old reader of a only"
    );
    assert_eq!(f.eval(2, read_a), (Change::Changed, 9));
}

/// A write marks a memo with an expiry as it marks one without: red while the write is pending and after the
/// settle. A table whose only green memo has an expiry watches the writes.
#[test]
fn a_write_turns_a_memo_with_an_expiry_red() {
    let mut f = Fixture::new(2);
    let (at, before) = (Instant::from_ps(10), Instant::from_ps(50));
    let timed = |m: &Model| {
        track::expire(before);
        read_a(m)
    };
    let _ = f.eval_at(0, Instant::ZERO, timed);
    assert!(!f.red_at(0, at), "green before its expiry");
    f.operation(|m| **m.a_mut() = 9);
    assert!(f.red_at(0, at), "pending: red before the settle");
    f.memos.settle();
    assert!(f.red_at(0, at), "marked by the settle");
    assert_eq!(f.eval_at(0, at, timed), (Change::Changed, 9));
    assert!(!f.red_at(0, at));
}

/// Evaluates memo 0 (`a`) once per epoch for `epochs` epochs, `a` written before each: whether it is green after
/// each evaluation.
fn green_after_each(f: &mut Fixture, epochs: usize, skip: Option<usize>) -> Vec<bool> {
    (0..epochs)
        .map(|e| {
            f.memos.tick();
            if skip == Some(e) {
                f.memos.tick();
            }
            f.operation(|m| **m.a_mut() += 1);
            let _ = f.eval(0, read_a);
            !f.red(0)
        })
        .collect()
}

/// A memo a refresh evaluates (an output) red in 4 refresh epochs in a row turns direct at the 4th; one green in
/// the 4th epoch (evaluated, nothing written) doesn't, and its next red epoch counts from 1 again.
#[test]
fn an_output_memo_red_in_four_epochs_turns_direct() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(1);
    let mut want = vec![true; k - 1];
    want.extend([false, false]);
    assert_eq!(green_after_each(&mut f, k + 1, None), want);
    assert_eq!(
        f.eval(0, read_a).1,
        **f.model.a(),
        "a direct memo computes afresh"
    );
    f.memos.all_red();
    assert_eq!(
        green_after_each(&mut f, 1, None),
        [true],
        "a restore records it again"
    );
    let mut f = Fixture::new(1);
    assert_eq!(green_after_each(&mut f, k - 1, None), vec![true; k - 1]);
    f.memos.tick();
    assert_eq!(f.eval(0, read_a).0, Change::Unchanged, "green in the 4th");
    assert_eq!(green_after_each(&mut f, k - 1, None), vec![true; k - 1]);
    assert!(!direct(&mut f), "the green epoch started the count again");
}

#[test]
fn an_epoch_without_an_evaluation_breaks_the_streak() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(1);
    assert_eq!(green_after_each(&mut f, k, Some(k - 1)), vec![true; k]);
}

/// Writes `a` and evaluates memo 0 (`a`) `times` times in the current epoch: whether it is green after each.
fn green_in_one_epoch(f: &mut Fixture, times: usize) -> Vec<bool> {
    (0..times)
        .map(|_| {
            f.operation(|m| **m.a_mut() += 1);
            let _ = f.eval(0, read_a);
            !f.red(0)
        })
        .collect()
}

/// The red streak counts refresh epochs, not recordings: red recomputes in one epoch count it once.
#[test]
fn red_recomputes_in_one_epoch_count_one_red_epoch() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(1);
    assert_eq!(green_in_one_epoch(&mut f, 2 * k), vec![true; 2 * k]);
    let mut want = vec![true; k - 2];
    want.push(false);
    assert_eq!(green_after_each(&mut f, k - 1, None), want);
}

/// A memo that turns direct takes the cells only it read out of the owner's watch: their writes list nothing once
/// the mirror dropped them, and the green memo of another cell stays green.
#[test]
fn a_memo_that_turns_direct_leaves_the_watch_of_the_cells_only_it_read() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(2);
    let _ = f.eval(1, read_b);
    let (a, b) = (1 << A.local(), 1 << B.local());
    let _ = green_after_each(&mut f, k - 1, None);
    assert_eq!(f.memos.read_word(0), a | b, "both memos green");
    let _ = green_after_each(&mut f, 1, None);
    assert!(direct(&mut f));
    assert_eq!(f.memos.read_word(0), b, "only the green memo's cells");
    f.operation(|m| **m.a_mut() += 1);
    let mut listed = 0;
    f.operation(|m| {
        let before = track::listed();
        **m.a_mut() += 1;
        listed = track::listed() - before;
    });
    assert_eq!(listed, 0, "the take before dropped `a` from the mirror");
    assert!(!f.red(1), "memo 1 read only `b`");
}

/// Two red recordings in each epoch: the memo turns direct at the first recording of its `RED_STREAK`-th epoch, and
/// the second use of that epoch is a plain call.
#[test]
fn a_memo_red_twice_in_each_epoch_counts_each_epoch_once() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(1);
    let green: Vec<_> = (0..k)
        .flat_map(|_| {
            f.memos.tick();
            green_in_one_epoch(&mut f, 2)
        })
        .collect();
    let mut want = vec![true; 2 * (k - 1)];
    want.extend([false, false]);
    assert_eq!(green, want);
}

/// A recording right after a restore counts its epoch as the first of a streak.
#[test]
fn a_streak_after_a_restore_counts_the_epoch_of_it() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(1);
    assert_eq!(green_after_each(&mut f, 1, None), [true]);
    f.memos.all_red();
    assert_eq!(green_in_one_epoch(&mut f, 1), [true]);
    let mut want = vec![true; k - 2];
    want.push(false);
    assert_eq!(green_after_each(&mut f, k - 1, None), want);
}

/// Green answers inside its red epochs don't break an output's red streak: recorded once in each refresh epoch and
/// answered green after it, it turns direct at the `RED_STREAK`-th epoch.
#[test]
fn green_answers_in_its_red_epochs_keep_an_output_s_red_streak() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(1);
    let mut want = vec![true; k - 1];
    want.push(false);
    assert_eq!(green_with(&mut f, k, (0, 3)), want);
    assert!(direct(&mut f));
}

/// A read method's memo has no red streak: recorded in every refresh epoch, with or without a green answer after
/// each recording, it stays memoized and serves its green answers.
#[test]
fn a_read_method_memo_red_in_every_epoch_stays_memoized() {
    let k = usize::from(super::memo::RED_STREAK);
    for greens in [0, 1] {
        let mut f = Fixture::new(1);
        f.memos.set_read_methods(0..1);
        let recorded = green_with(&mut f, 3 * k, (0, greens));
        assert_eq!(recorded, vec![true; 3 * k], "{greens} green answers");
        assert!(!direct(&mut f), "{greens} green answers");
    }
}

/// Records memo 0 (`a`) `recordings` times, each in its own refresh epoch after `quiet` epochs without one and
/// followed by `greens` green answers: whether it is green after each recording.
fn green_with(f: &mut Fixture, recordings: usize, (quiet, greens): (usize, usize)) -> Vec<bool> {
    (0..recordings)
        .map(|_| {
            for _ in 0..quiet {
                f.memos.tick();
            }
            let green = green_after_each(f, 1, None)[0];
            for _ in 0..greens {
                let served = f.memos_at(Instant::ZERO).use_green(MemoId::new(0));
                assert_eq!(served.is_some(), green, "a green answer while green");
            }
            green
        })
        .collect()
}

/// A refresh epoch in which an output was green, between its recordings, starts its red streak again: recorded in
/// every other epoch, it stays memoized.
#[test]
fn an_output_green_in_a_refresh_between_its_recordings_stays_memoized() {
    let mut f = Fixture::new(1);
    assert_eq!(green_with(&mut f, 8, (1, 1)), vec![true; 8]);
}

/// Whether memo 0 is direct, without counting a use.
fn direct(f: &mut Fixture) -> bool {
    f.memos_at(Instant::ZERO).is_direct(MemoId::new(0))
}

/// The way back: a memo direct after a red streak records again at its second use. Quiet, it
/// stays green from there, over refresh epochs, without a call.
#[test]
fn a_memo_direct_after_a_red_streak_returns_to_green_when_quiet() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(1);
    let _ = green_after_each(&mut f, k, None);
    assert!(direct(&mut f));
    let mut calls = 0;
    let mut counted = |f: &mut Fixture| {
        f.eval(0, |m| {
            calls += 1;
            read_a(m)
        })
    };
    f.memos.tick();
    let _ = counted(&mut f);
    assert!(direct(&mut f), "the first use: a plain call");
    let _ = counted(&mut f);
    assert!(
        !direct(&mut f) && !f.red(0),
        "the second use records: green"
    );
    for _ in 0..3 {
        f.memos.tick();
        assert_eq!(counted(&mut f).0, Change::Unchanged);
    }
    assert_eq!(calls, 2, "quiet: served from the memo");
}

/// After its way back, a memo that is red in the next refresh epoch again turns direct at once, now until its
/// fourth use; a quiet epoch between is a gap that starts its streak again.
#[test]
fn a_memo_back_from_a_red_streak_is_one_red_epoch_short_of_direct() {
    let k = usize::from(super::memo::RED_STREAK);
    for (gap, want, turns) in [(None, [false], 2), (Some(0), [true], 1)] {
        let mut f = Fixture::new(1);
        let _ = green_after_each(&mut f, k, None);
        f.memos.tick();
        let _ = f.eval(0, read_a);
        let _ = f.eval(0, read_a);
        assert!(!direct(&mut f), "back: green");
        assert_eq!(green_after_each(&mut f, 1, gap), want, "gap {gap:?}");
        assert_eq!(f.memos.turns(MemoId::new(0)), turns, "gap {gap:?}");
    }
}

/// An evaluation of memo 0 (`a`) that writes `b`.
fn writing(m: &Model) -> u32 {
    track::write(m.b().place());
    read_a(m)
}

/// A memo whose evaluations all write a cell stays red (recorded, never green) until its `RED_STREAK`-th writing
/// evaluation in a row turns it direct, in one refresh epoch or in several.
#[test]
fn a_writing_streak_of_four_turns_a_memo_direct() {
    let k = usize::from(super::memo::RED_STREAK);
    for ticks in [false, true] {
        let mut f = Fixture::new(1);
        for i in 1..=k {
            if ticks {
                f.memos.tick();
            }
            let _ = f.eval(0, writing);
            assert!(f.red(0), "use {i}: a writing memo is never green");
            assert_eq!(direct(&mut f), i == k, "use {i}, ticks {ticks}");
        }
        assert_eq!(f.memos.turns(MemoId::new(0)), 1);
    }
}

/// The way back from a streak records at the `2^k`-th use since the memo turned direct, `k` being how often it
/// turned direct: a writing memo records again at uses 6, 10, 18, 34, ..., each recording writing again and
/// turning it direct with `k` + 1, and from `k` = 16 on every `2^16` uses. A memo red in every epoch records at
/// its way back (green, one red epoch short of its streak) and turns direct at its next red epoch: green after
/// uses 6, 11, 20, and 37.
#[test]
fn the_way_back_records_at_power_of_two_uses() {
    let mut f = Fixture::new(1);
    let recorded_at = [4, 6, 10, 18, 34];
    for i in 1..=34 {
        let _ = f.eval(0, writing);
        let turns = recorded_at.iter().filter(|&&r| r <= i).count();
        assert_eq!(usize::from(f.memos.turns(MemoId::new(0))), turns, "use {i}");
    }
    let turns = |f: &Fixture| f.memos.turns(MemoId::new(0));
    let mut uses = 0_u64;
    while turns(&f) < 16 {
        let _ = f.eval(0, writing);
        uses += 1;
    }
    assert_eq!(
        uses,
        (5..16).map(|k| 1_u64 << k).sum::<u64>(),
        "at 2^k up to 16"
    );
    for _ in 1..1 << 16 {
        let _ = f.eval(0, writing);
    }
    assert!(direct(&mut f), "2^16 - 1 uses at k = 16: still direct");
    let _ = f.eval(0, writing);
    assert_eq!(
        turns(&f),
        16,
        "the 2^16-th recorded and turned direct, k capped"
    );

    let mut f = Fixture::new(1);
    let green: Vec<usize> = (1..=40)
        .filter(|_| green_after_each(&mut f, 1, None)[0])
        .collect();
    assert_eq!(green, [1, 2, 3, 6, 11, 20, 37]);
}

/// A writing evaluation followed by one that writes nothing: the memo turns green, never direct.
#[test]
fn a_memo_that_wrote_once_turns_green_at_its_next_quiet_evaluation() {
    let mut f = Fixture::new(1);
    let _ = f.eval(0, |m| {
        track::write(m.b().place());
        read_a(m)
    });
    assert!(f.red(0) && !direct(&mut f), "it wrote: red, still recorded");
    let _ = f.eval(0, read_a);
    assert!(!f.red(0), "it wrote nothing: green");
}

#[test]
fn the_red_members_of_a_set_are_one_and_per_word() {
    let mut f = Fixture::new(3);
    let _ = f.eval(0, read_a);
    let _ = f.eval(2, read_b);
    let all = sim_types::BitSet::full(3);
    assert_eq!(f.memos.red_word(&all, 0), 0b010);
    let green = sim_types::BitSet::from_fn(3, |m| m != 1);
    assert_eq!(f.memos.red_word(&green, 0), 0);
    f.operation(|m| **m.a_mut() = 9);
    assert_eq!(
        f.memos.red_word(&green, 0),
        0b101,
        "waiting writes: every member counts"
    );
    f.memos.settle();
    assert_eq!(f.memos.red_word(&green, 0), 0b001);
}

/// A set is all green while each member is green and no write waits to be applied: a waiting write the members
/// did not read still counts until a settle applies it.
#[test]
fn a_set_is_all_green_only_with_no_waiting_write() {
    let mut f = Fixture::new(2);
    let _ = f.eval(0, read_a);
    let first = sim_types::BitSet::from_fn(2, |m| m == 0);
    assert!(f.memos.all_green(&first));
    assert!(
        !f.memos.all_green(&sim_types::BitSet::full(2)),
        "memo 1 is red"
    );
    let _ = f.eval(1, read_b);
    f.operation(|m| **m.b_mut() = 9);
    assert!(!f.memos.all_green(&first), "a write waits");
    f.memos.settle();
    assert!(f.memos.all_green(&first), "memo 0 read `a` only");
    assert!(!f.memos.all_green(&sim_types::BitSet::full(2)));
}

/// While writes wait to be applied, a set whose members read none of them is green: the verify tests each
/// member's mask.
#[test]
fn a_waiting_write_no_member_read_leaves_a_set_green() {
    let mut f = Fixture::new(2);
    let _ = f.eval(0, read_a);
    let _ = f.eval(1, read_b);
    f.operation(|m| **m.b_mut() = 9);
    assert!(
        !f.memos.any_red_in(0..1, Instant::ZERO),
        "memo 0 read `a` only"
    );
    assert!(f.memos.any_red_in(0..2, Instant::ZERO));
}

/// A walk's read names a model's cell by its place: the row of its slot maps it to the cell's index, and a place
/// outside the row to no cell. A machine's cell is named by its index.
#[test]
fn a_walk_s_read_names_its_cell_by_its_slot_s_row() {
    // A row of 64 cells from word 2: cell `i` is bit `128 + i` of the buffer.
    let row = track::RowPlace::new(std::num::NonZeroU32::MIN.saturating_add(1), 64);
    let slot = Row::try_from(3).unwrap();
    let named = |cell: CellRef| (cell.slot.index(), cell.cell);
    assert_eq!(
        named(CellRef::placed(slot, 128 + 5, row)),
        (3, CellId::new(5))
    );
    assert_eq!(
        named(CellRef::placed(slot, 64 + 5, row)),
        (3, CellId::NONE),
        "before the row"
    );
    assert_eq!(
        named(CellRef::placed(slot, 192, row)),
        (3, CellId::NONE),
        "after it"
    );
    assert_eq!(
        named(CellRef::machine(7)),
        (crate::SlotId::MACHINE.index(), CellId::new(7))
    );
}

/// Cells over two words of a row: the group `cells`, ids 0 to 64.
#[sim_regs_macro::model]
mod wide {
    use crate::State;
    use crate::model::{Each, PortIndex, PortNumber};

    type Cell = PortNumber<0, 64>;

    /// The model's description.
    pub struct Wide {}

    struct Model {
        cells: Each<Cell, State<u32>>,
    }

    impl Model {
        pub(crate) fn cell(&self, n: usize) -> &State<u32> {
            &self.cells[Cell::from_index(n).expect("a cell of the group")]
        }

        pub(crate) fn cell_mut(&mut self, n: usize) -> &mut State<u32> {
            &mut self.cells[Cell::from_index(n).expect("a cell of the group")]
        }
    }
}

type Wide = <wide::Wide as Description>::Model;

impl super::CellsSeal for Wide {}

/// The cells of the model as the tracking of its instance visits them (`InstanceOf`'s): the model has no deferral.
impl Cells for Wide {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        ModelDef::visit_cells(self, v);
    }
}

/// A memo recorded again over other words is found by its new words only, and one recorded over the same words
/// keeps being found by them.
#[test]
fn a_memo_recorded_over_other_words_is_found_by_its_new_words() {
    let mut f = Fixture::with(wide::Wide::default().create(), 1);
    let _ = f.eval(0, |m: &Wide| **m.cell(0));
    f.operation(|m| **m.cell_mut(0) = 1);
    let _ = f.eval(0, |m| **m.cell(64));
    f.operation(|m| **m.cell_mut(0) = 2);
    f.table().settle();
    assert!(!f.red(0), "the word it no longer reads");
    f.operation(|m| **m.cell_mut(64) = 1);
    f.table().settle();
    assert!(f.red(0), "the word it reads now");
    let _ = f.eval(0, |m| **m.cell(64));
    f.operation(|m| **m.cell_mut(64) = 2);
    f.table().settle();
    assert!(f.red(0), "recorded over the same word");
}

/// `serving` hands back the evaluation's result, for a model without `#[continuous]` methods and for one with
/// them. Which memos it serves: `sim-machine`'s `tests/periph/continuous.rs`
/// `a_green_counter_serves_its_stored_value_without_its_form`.
#[test]
fn serving_hands_back_the_evaluation_s_result_with_or_without_continuous_methods() {
    fn evaluate(memos: &MemoTable<u32>) -> u32 {
        memos.serving(|| 7)
    }
    let mut memos = MemoTable::<u32>::new(2);
    assert_eq!(evaluate(&memos), 7, "no #[continuous] method");
    memos.set_continuous(0..1);
    assert_eq!(evaluate(&memos), 7, "with the served set");
}

/// A memo whose read set the cycle check watches records every evaluation: red in every epoch of a streak, with no
/// green answer between, it stays recorded instead of turning direct for a red streak.
#[test]
fn a_memo_that_records_always_never_turns_direct_for_a_red_streak() {
    let k = usize::from(super::memo::RED_STREAK);
    let mut f = Fixture::new(1);
    f.memos.record_always(MemoId::new(0));
    assert_eq!(green_after_each(&mut f, k + 2, None), vec![true; k + 2]);
    assert!(!direct(&mut f));
}

/// An unmemoizable evaluation leaves a memo that records always direct (never green), but its next evaluation
/// records again, so its read set follows what it reads; a plain memo direct for the same read keeps its old one.
#[test]
fn a_memo_that_records_always_records_again_after_an_unknown_read() {
    let loose = State::new(10_u32);
    for always in [true, false] {
        let mut f = Fixture::new(1);
        if always {
            f.memos.record_always(MemoId::new(0));
        }
        let _ = f.eval(0, |m| *loose + **m.a());
        assert!(direct(&mut f), "always {always}: unmemoizable");
        let _ = f.eval(0, |m| *loose + **m.b());
        let read_b = f.memos.readers(B) == [MemoId::new(0)];
        assert_eq!(
            read_b, always,
            "always {always}: the second read set is recorded"
        );
        assert!(f.red(0), "always {always}: never green");
    }
}

/// A memo keeps the warnings its last recorded evaluation raised: one inline, more in a list,
/// each change replacing what it kept, none dropping it; another memo keeps its own. Each warning keeps the register
/// bits of the read method that raised it.
#[test]
fn a_memo_keeps_the_warnings_of_its_last_evaluation() {
    let w = |name| crate::Warning::Model { model: "M", name };
    let (a, b, c) = (w("A"), w("B"), w("C"));
    let mut memos = MemoTable::<u32>::new(2);
    let (first, second) = (MemoId::new(0), MemoId::new(1));
    let bits = [0x1, 0x100, 0x1_0000];
    assert_eq!(memos.warnings(first), []);
    memos.keep_warnings(first, &[]);
    assert_eq!(memos.warnings(first), [], "nothing kept for none");
    for kept in [&[a][..], &[a, b], &[c, a, b], &[b], &[c, c], &[a]] {
        let tagged: Vec<_> = kept.iter().copied().zip(bits).collect();
        memos.keep_warnings(first, &tagged);
        assert_eq!(memos.warnings(first), tagged);
    }
    memos.keep_warnings(second, &[(b, u32::MAX), (c, u32::MAX)]);
    memos.keep_warnings(first, &[]);
    assert_eq!(memos.warnings(first), [], "dropped");
    assert_eq!(
        memos.warnings(second),
        [(b, u32::MAX), (c, u32::MAX)],
        "its own"
    );
}
