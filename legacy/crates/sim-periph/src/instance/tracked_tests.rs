//! The rows of the dirty buffer as an instance uses them: the cost of an operation follows the words it read and
//! wrote, not the model's size; the watch at the take; nested operations; and the exits of a placed model.

use std::num::NonZeroU32;

use sim_types::track::{self, Place, Row};

use super::Tracked;
use crate::track::{
    CellId, CellVisitor, Cells, EntryIndex, EntryReaders, EntrySink, MasteredIndex,
};
use crate::{CellSpan, Instant, SlotId, State};

/// A model of `N` cells in one span (as a register block has them), then two plain cells `a` and `b`.
#[derive(Debug)]
struct Wide<const N: u32> {
    block: CellSpan,
    a: State<u32>,
    b: State<u32>,
}

impl<const N: u32> Wide<N> {
    fn new() -> Self {
        Self {
            block: CellSpan::NONE,
            a: State::new(0),
            b: State::new(0),
        }
    }

    /// The place of cell `k` of the span.
    fn cell(&self, k: u32) -> Place {
        self.block.place(k)
    }
}

impl<const N: u32> crate::track::CellsSeal for Wide<N> {}

impl<const N: u32> Cells for Wide<N> {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        v.fields(
            &mut self.block,
            &(0..N)
                .map(|first| crate::regs::WordFields::of(first, 1))
                .collect::<Vec<_>>(),
            N,
        );
        self.a.visit_cells(v);
        self.b.visit_cells(v);
    }
}

/// The entries an instance handed over.
#[derive(Default)]
struct Sink(EntryReaders);

impl EntrySink for Sink {
    fn flip(&mut self, entries: &EntryReaders) {
        self.0.union_with(entries);
    }
}

fn flipped<M: Cells>(t: &mut Tracked<M>) -> Vec<EntryIndex> {
    let mut sink = Sink::default();
    t.hand_flips(&mut sink);
    sink.0.iter().collect()
}

fn id(slot: u32, index: u32) -> CellId {
    CellId::of(Row::try_from(slot).unwrap(), index)
}

/// The words of the operations of a model of `N` cells whose memo and cache entry read one word, after a write of
/// that word and of another: the take's, the flip's, the recompute's, and whether the check found the memo red.
fn costs<const N: u32>() -> [usize; 4] {
    let mut t = Tracked::new(SlotId::new(1).row(), Wide::<N>::new(), 0);
    t.test_memos(1);
    let (read, other) = (N - 70, N - 1);
    let reader = move |m: &Wide<N>| {
        track::read(m.cell(read));
        0
    };
    let _ = t.evaluate(Instant::ZERO, 0, reader);
    t.register_entry(id(1, read), EntryIndex::Mastered(MasteredIndex::of(3)));
    t.with_operation(Instant::ZERO, |m, _| {
        track::write(m.cell(read));
        track::write(m.cell(other));
    });
    let taken = t.tables().2.words().len();
    let marked = usize::from(t.is_red(Instant::ZERO, 0));
    t.settle();
    let flips = flipped(&mut t).len();
    let _ = t.evaluate(Instant::ZERO, 0, reader);
    let mask = t.tables().1.mask(t.test_memo(0)).len();
    [taken, flips, mask, marked]
}

#[test]
fn an_operation_visits_the_words_it_read_and_wrote_whatever_the_model_s_size() {
    assert_eq!(costs::<{ 1 << 16 }>(), [1, 1, 1, 1]);
    assert_eq!(costs::<128>(), costs::<{ 1 << 16 }>());
}

/// A model of more than 2048 cells with a stream output (a framework cell), a cell a memo reads, and a cell a route
/// entry reads above them.
#[derive(Debug)]
struct Big {
    block: CellSpan,
    pulse: crate::Stream<()>,
    read: State<u32>,
    entry: State<u32>,
}

impl crate::track::CellsSeal for Big {}

impl Cells for Big {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        v.fields(
            &mut self.block,
            &(0..2100)
                .map(|first| crate::regs::WordFields::of(first, 1))
                .collect::<Vec<_>>(),
            2100,
        );
        self.pulse.visit_output(v);
        self.read.visit_cells(v);
        self.entry.visit_cells(v);
        v.stream_port(self.pulse.place());
    }
}

#[test]
fn cells_above_index_2047_are_watched_taken_and_turn_their_readers_red() {
    let big = Big {
        block: CellSpan::NONE,
        pulse: crate::Stream::default(),
        read: State::new(0),
        entry: State::new(0),
    };
    let mut t = Tracked::new(SlotId::new(2).row(), big, 0);
    t.test_memos(1);
    let _ = t.evaluate(Instant::ZERO, 0, |m| *m.read);
    t.register_entry(id(2, 2102), EntryIndex::Mastered(MasteredIndex::of(4)));
    let logged = t.take_logged();
    t.give_logged(logged);
    t.with_operation(Instant::ZERO, |m, _| m.pulse.push(()));
    assert!(t.logged().pushed(), "the framework's cell 2100");
    t.with_operation(Instant::ZERO, |m, _| *m.read = 1);
    assert!(t.is_red(Instant::ZERO, 0), "the memo's cell 2101");
    t.with_operation(Instant::ZERO, |m, _| *m.entry = 1);
    assert_eq!(
        flipped(&mut t),
        [EntryIndex::Mastered(MasteredIndex::of(4))],
        "the entry's cell 2102"
    );
}

#[test]
fn a_cell_without_a_place_on_the_last_row_leaves_every_row_clean_and_its_reader_direct() {
    let mut t = Tracked::new(SlotId::new(Row::LAST).row(), Wide::<128>::new(), 0);
    t.test_memos(2);
    let _ = t.evaluate(Instant::ZERO, 0, |m| *m.a);
    let mut loose = State::new(0_u32);
    t.with_operation(Instant::ZERO, |_, _| {
        *loose = 1;
        loose = State::new(2);
        assert_eq!((track::listed(), track::replacement_waits()), (0, false));
    });
    assert!(!t.is_red(Instant::ZERO, 0), "no row was written");
    let mut calls = 0;
    for _ in 0..2 {
        let _ = t.evaluate(Instant::ZERO, 1, |_| {
            calls += 1;
            *loose
        });
    }
    assert_eq!(calls, 2, "a read of a cell without a place: direct");
    assert_ne!(id(Row::LAST, 127).index(), CellId::NONE.index());
}

#[test]
fn the_take_drains_the_watched_bits_of_a_word_and_clears_it() {
    let mut t = Tracked::new(SlotId::new(1).row(), Wide::<62>::new(), 0);
    t.test_memos(1);
    let _ = t.evaluate(Instant::ZERO, 0, |m| *m.a);
    t.with_operation(Instant::ZERO, |m, _| {
        *m.a = 1;
        *m.b = 1;
    });
    assert_eq!(
        t.tables().2.words(),
        [(0, 1 << 62)],
        "cell 63 is not watched"
    );
    assert_eq!(track::listed(), 0);
    assert!(t.is_red(Instant::ZERO, 0));
}

#[test]
fn a_bit_watched_during_an_operation_forgets_its_writes_before_and_the_others_keep_theirs() {
    let mut t = Tracked::new(SlotId::new(1).row(), Wide::<62>::new(), 0);
    t.test_memos(2);
    let _ = t.evaluate(Instant::ZERO, 0, |m| *m.a);
    let second = t.test_memo(1);
    t.with_memos(Instant::ZERO, |m, _, memos| {
        *m.a = 1;
        *m.b = 1;
        let _ = memos.recompute(second, || *m.b);
    });
    assert!(
        t.is_red(Instant::ZERO, 0),
        "written before the other bit became watched"
    );
    assert!(
        !t.is_red(Instant::ZERO, 1),
        "its reader read the written value"
    );
}

/// A frame sees a write of a word the operation dirtied before and one of a cell without a place (the scratch
/// word): its memo stays red, and the `RED_STREAK`-th writing evaluation in a row turns it direct.
#[test]
fn a_frame_that_writes_a_cell_keeps_its_memo_red_until_a_write_streak_turns_it_direct() {
    let mut t = Tracked::new(SlotId::new(1).row(), Wide::<62>::new(), 0);
    t.test_memos(2);
    let (first, second) = (t.test_memo(0), t.test_memo(1));
    let mut loose = State::new(0_u32);
    t.with_memos(Instant::ZERO, |m, _, memos| {
        *m.a = 1;
        for i in 1..=crate::track::RED_STREAK {
            memos.recompute(first, || *m.b = 2);
            memos.recompute(second, || *loose = 3);
            let direct = i == crate::track::RED_STREAK;
            for (id, word) in [(first, "a dirtied word"), (second, "the scratch word")] {
                assert!(memos.is_red(id), "{word}, write {i}: red");
                assert_eq!(memos.is_direct(id), direct, "{word}, write {i}");
            }
        }
    });
}

#[test]
fn a_frame_that_reads_a_cell_of_another_slot_turns_its_memo_direct() {
    let mut other = Tracked::new(SlotId::new(2).row(), Wide::<62>::new(), 0);
    let _ = other.move_to(NonZeroU32::new(9).unwrap(), track::fresh_tag());
    let mut t = Tracked::new(SlotId::new(1).row(), Wide::<62>::new(), 0);
    t.test_memos(1);
    let first = t.test_memo(0);
    let theirs = other.model();
    t.with_memos(Instant::ZERO, |_, _, memos| {
        let _ = memos.recompute(first, || *theirs.a);
        assert!(memos.is_direct(first));
    });
}

/// Two instances of one machine: `inner` in the row after `outer`'s.
fn pair() -> (Tracked<Wide<62>>, Tracked<Wide<62>>) {
    let mut outer = Tracked::new(SlotId::new(1).row(), Wide::new(), 0);
    let mut inner = Tracked::new(SlotId::new(2).row(), Wide::new(), 0);
    let owner = track::fresh_tag();
    let row = outer.move_to(NonZeroU32::MIN, owner);
    let _ = inner.move_to(NonZeroU32::new(row.end()).unwrap(), owner);
    for t in [&mut outer, &mut inner] {
        t.test_memos(1);
        let _ = t.evaluate(Instant::ZERO, 0, |m| *m.a);
    }
    (outer, inner)
}

#[test]
fn a_nested_operation_takes_its_row_only_and_the_outermost_take_empties_the_list() {
    let (mut outer, mut inner) = pair();
    outer.with_operation(Instant::ZERO, |m, _| {
        *m.a = 1;
        inner.with_operation(Instant::ZERO, |n, _| *n.a = 1);
        assert_eq!(track::listed(), 1, "the outer slot's word stays listed");
    });
    assert_eq!(track::listed(), 0);
    assert!(outer.is_red(Instant::ZERO, 0) && inner.is_red(Instant::ZERO, 0));
}

#[test]
fn a_recompute_outside_every_operation_takes_as_the_outermost_one() {
    let mut t = Tracked::new(SlotId::new(3).row(), Wide::<62>::new(), 0);
    t.test_memos(2);
    let _ = t.evaluate(Instant::ZERO, 0, |m| *m.b);
    *t.model_mut().b = 5;
    // One closure for both recomputes: one copy of the generic `recompute` runs both of its paths.
    let read_a = |m: &Wide<62>| *m.a;
    assert_eq!(
        track::listed(),
        1,
        "a watched cell written outside every operation"
    );
    assert_eq!(t.recompute(Instant::ZERO, t.test_memo(1), read_a), Some(0));
    assert_eq!(track::listed(), 0);
    assert!(
        t.is_red(Instant::ZERO, 0),
        "the recompute's take took the write"
    );
    assert_eq!(
        t.recompute(Instant::ZERO, t.test_memo(1), read_a),
        None,
        "green"
    );
}

#[test]
fn an_operation_writing_only_unwatched_cells_runs_no_take() {
    let mut t = Tracked::new(SlotId::new(1).row(), Wide::<62>::new(), 0);
    t.test_memos(1);
    let _ = t.evaluate(Instant::ZERO, 0, |m| *m.a);
    t.with_operation(Instant::ZERO, |m, _| {
        *m.b = 1;
        track::write(m.cell(3));
        assert_eq!(
            track::listed(),
            0,
            "nothing listed: the operation's drain runs no take"
        );
    });
    assert!(!t.is_red(Instant::ZERO, 0));
}

#[test]
fn a_mirror_bit_left_after_its_watch_dropped_gives_no_false_red_and_the_take_clears_it() {
    let mut t = Tracked::new(SlotId::new(1).row(), Wide::<62>::new(), 0);
    t.test_memos(2);
    let _ = t.evaluate(Instant::ZERO, 0, |m| *m.a);
    let _ = t.evaluate(Instant::ZERO, 1, |m| *m.b);
    t.memos_all_red();
    let _ = t.evaluate(Instant::ZERO, 1, |m| *m.b);
    t.with_operation(Instant::ZERO, |m, _| *m.a = 1);
    assert!(
        !t.is_red(Instant::ZERO, 1),
        "a's bit was stale: nobody reads a now"
    );
    t.with_operation(Instant::ZERO, |m, _| {
        *m.a = 2;
        assert_eq!(track::listed(), 0, "the first take cleared the stale bit");
    });
}

#[test]
fn a_replacement_across_a_nested_operation_places_the_cell_again_at_the_outermost_take() {
    let (mut outer, mut inner) = pair();
    outer.register_entry(id(1, 62), EntryIndex::Mastered(MasteredIndex::of(5)));
    let place = outer.model().a.place();
    outer.with_operation(Instant::ZERO, |m, _| {
        m.a = State::new(7);
        inner.with_operation(Instant::ZERO, |n, _| *n.a = 1);
        assert!(track::replacement_waits(), "the inner take leaves it");
    });
    assert!(!track::replacement_waits());
    assert_eq!(outer.model().a.place(), place, "placed again");
    assert!(outer.is_red(Instant::ZERO, 0));
    assert_eq!(
        flipped(&mut outer),
        [EntryIndex::Mastered(MasteredIndex::of(5))]
    );
}

#[test]
fn a_replacement_in_a_nested_operation_alone_ends_with_the_outer_operation() {
    let (mut outer, mut inner) = pair();
    let place = inner.model().a.place();
    outer.with_operation(Instant::ZERO, |_, _| {
        inner.with_operation(Instant::ZERO, |n, _| n.a = State::new(7));
        assert_eq!(
            track::listed(),
            0,
            "the outer operation has nothing to take"
        );
    });
    assert!(
        !track::replacement_waits(),
        "no later take of any slot sees it"
    );
    assert_eq!(
        inner.model().a.place(),
        place,
        "placed again by its own take"
    );
    assert!(inner.is_red(Instant::ZERO, 0));
}

#[test]
fn a_warmed_operation_with_writes_a_drain_a_nested_frame_and_a_flip_allocates_nothing() {
    let (mut outer, _) = pair();
    let second = outer.test_memo(0);
    let round = |t: &mut Tracked<Wide<62>>| {
        t.register_entry(id(1, 63), EntryIndex::Mastered(MasteredIndex::of(6)));
        t.with_memos(Instant::ZERO, |m, _, memos| {
            *m.a += 1;
            *m.b += 1;
            let _ = memos.recompute(second, || {
                let _ = track::frame(sim_types::track::RowPlace::UNPLACED, &mut Vec::new(), || ());
                *m.a
            });
        });
        t.settle();
        let mut sink = Sink::default();
        t.hand_flips(&mut sink);
        assert!(sink.0.contains(EntryIndex::Mastered(MasteredIndex::of(6))));
    };
    round(&mut outer);
    round(&mut outer);
    let info = allocation_counter::measure(|| round(&mut outer));
    assert_eq!(info.count_total, 0);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a second thread: the recorder is per thread"
)]
fn the_first_operation_on_a_fresh_thread_grows_the_buffers_once() {
    std::thread::spawn(|| {
        let mut t = Tracked::new(SlotId::new(1).row(), Wide::<62>::new(), 0);
        let first =
            allocation_counter::measure(|| t.with_operation(Instant::ZERO, |m, _| *m.a = 1));
        let second =
            allocation_counter::measure(|| t.with_operation(Instant::ZERO, |m, _| *m.a = 2));
        assert_eq!(
            (first.count_total, second.count_total),
            (2, 0),
            "the buffer and the row tags, at the operation's install"
        );
    })
    .join()
    .unwrap();
}

#[test]
fn a_register_word_without_a_place_above_the_first_word_writes_no_row() {
    let word = crate::regs::WordCell::new(
        CellSpan::NONE,
        const { &crate::regs::WordFields::of(100, 1) },
    );
    let mark = track::enter();
    word.changed(0, 1);
    assert_eq!(track::listed(), 0);
    track::leave(mark);
}
