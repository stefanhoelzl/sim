use super::*;

const fn nz(n: u32) -> NonZeroU32 {
    match NonZeroU32::new(n) {
        Some(n) => n,
        None => NonZeroU32::MIN,
    }
}

/// A row of 256 cells from word 1, and one of 128 cells after it.
const ROW: RowPlace = RowPlace::new(nz(1), 256);
const OTHER: RowPlace = RowPlace::new(nz(5), 128);

/// The table of slot `index`.
fn slot(index: u32) -> Table {
    Table::Slot(Row::try_from(index).unwrap())
}

/// The cell indices a frame over `row` read, and whether it read a cell outside the row.
fn frame_reads(row: RowPlace, f: impl FnOnce()) -> (Vec<u32>, bool) {
    let mut reads = Words::new();
    let ((), _, rec) = frame(row, &mut reads, f);
    (ids(&reads), rec.unknown)
}

/// Whether a cell was written while `f` ran in a frame over `ROW`.
fn frame_wrote(f: impl FnOnce()) -> Wrote {
    frame(ROW, &mut Words::new(), f).1
}

/// The cell indices of `row` that `f` wrote, every cell watched, in an operation of its own.
fn row_log(row: RowPlace, f: impl FnOnce()) -> (Vec<u32>, Closed) {
    let mark = enter();
    f();
    let mut log = Words::new();
    let closed = take(OWNER, row, &mark, all(), &mut log);
    leave(mark);
    (ids(&log), closed)
}

#[test]
fn a_row_is_a_slot_below_the_slot_of_a_cell_without_a_place() {
    assert_eq!(Row::try_from(4094).map(Row::index), Ok(4094));
    assert_eq!(Row::try_from(4095), Err(NoRow(4095)));
    assert_eq!(Row::try_from(1 << 16), Err(NoRow(1 << 16)), "past 16 bits");
    assert_eq!(
        NoRow(4095).to_string(),
        "slot 4095 is above the last slot whose cells have ids, 4094"
    );
    let last = Row::try_from(Row::LAST).unwrap();
    assert_eq!(cell_id(last, 5), (4094 << CELL_BITS) | 5);
    assert_ne!(
        cell_id(last, u32::MAX),
        u32::MAX,
        "no id of a row is the id of a cell without a place"
    );
    assert_eq!(index_of(cell_id(last, u32::MAX)), CELL_MASK);
    assert_eq!(index_of(cell_id(last, 5)), 5);
}

#[test]
fn the_rows_are_the_slots_from_0_to_the_last() {
    let rows: Vec<u32> = Row::all().map(Row::index).collect();
    assert_eq!(rows.len(), 4095);
    assert_eq!((rows[0], rows[4094]), (0, 4094));
    assert!(rows.windows(2).all(|w| w[1] == w[0] + 1), "in slot order");
    assert_eq!(Row::FIRST.index(), 0);
}

#[test]
fn a_row_places_its_cells_word_by_word_and_none_beyond_it() {
    assert_eq!((ROW.offset(), ROW.words(), ROW.end()), (1, 4, 5));
    assert_eq!(ROW.place(0), Place::at(1, 0));
    assert_eq!(ROW.place(130), Place::at(3, 2));
    assert_eq!(ROW.place(256), Place::NONE);
    assert_eq!(RowPlace::UNPLACED.place(0), Place::NONE);
}

#[test]
fn a_row_maps_positions_back_to_its_words_and_cells() {
    assert_eq!(format!("{:?}", ROW.place(130)), "Place(3, 2)");
    assert_eq!((ROW.pos_of(3), ROW.pos_of(4)), (Some(4), None));
    assert_eq!(
        (ROW.word_of(4), ROW.word_of(5), ROW.word_of(0)),
        (Some(3), None, None)
    );
    assert_eq!(ROW.local(ROW.place(130).raw()), Some(130));
    assert_eq!(ROW.local(OTHER.place(1).raw()), None);
    assert_eq!(ROW.local(Place::NONE.raw()), None);
}

#[test]
fn a_span_places_consecutive_cells_and_a_span_without_a_place_the_scratch_word() {
    let span = ROW.span(60, 10);
    assert_eq!(span.place(0), ROW.place(60));
    assert_eq!(span.place(9), ROW.place(69), "across a word");
    assert_eq!(ROW.span(250, 6).place(5), ROW.place(255));
    assert_eq!(
        ROW.span(250, 7),
        Span::NONE,
        "the last cell is beyond the row"
    );
    assert_eq!(Span::NONE.place(200).pos(), 0);
    assert_eq!(RowPlace::UNPLACED.span(0, 1), Span::NONE);
    assert_eq!(
        (format!("{span:?}"), format!("{:?}", Span::NONE)),
        ("Span".to_owned(), "Span".to_owned()),
        "no place shown: two layouts print alike"
    );
}

#[test]
fn a_read_in_a_frame_enters_its_words_and_a_read_outside_its_row_is_unknown() {
    let mut reads = Words::new();
    let ((), _, rec) = frame(ROW, &mut reads, || {
        read(ROW.place(4));
        read(ROW.place(1));
        read(ROW.place(1));
        read_with(|| ROW.place(200));
    });
    assert_eq!(
        (reads, rec.unknown),
        (vec![(0, 0b1_0010), (3, 1 << 8)], false),
        "one pair per word read, in the order of the first reads"
    );
    assert_eq!(frame_reads(ROW, || read(Place::NONE)), (vec![], true));
    assert_eq!(
        frame_reads(ROW, || read(OTHER.place(0))),
        (vec![], true),
        "another slot's cell"
    );
}

#[test]
fn a_read_outside_a_frame_records_nothing() {
    read(ROW.place(1));
    assert_eq!(frame_reads(ROW, || {}), (vec![], false));
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a second thread: the recorder is per thread"
)]
fn a_read_on_a_thread_without_a_frame_records_nothing_while_another_thread_has_one() {
    let reads = frame_reads(ROW, || {
        std::thread::spawn(|| {
            read(ROW.place(2));
            assert_eq!(frame_reads(ROW, || read(ROW.place(3))), (vec![3], false));
        })
        .join()
        .unwrap();
    });
    assert_eq!(reads, (vec![], false));
}

#[test]
fn nested_frames_record_into_the_innermost_one_and_the_outer_one_keeps_its_words() {
    let outer = frame_reads(ROW, || {
        read(ROW.place(1));
        assert_eq!(
            frame_reads(OTHER, || {
                read(OTHER.place(2));
                read(ROW.place(1));
            }),
            (vec![2], true),
            "a cell of the outer frame's row is outside the inner one's"
        );
        read(ROW.place(130));
    });
    assert_eq!(
        outer,
        (vec![1, 130], false),
        "the inner unknown stays inner"
    );
    let outer = frame_reads(ROW, || {
        read(Place::NONE);
        assert_eq!(
            frame_reads(OTHER, || read(OTHER.place(2))),
            (vec![2], false),
            "a frame opens known"
        );
    });
    assert_eq!(outer, (vec![], true), "and the outer unknown comes back");
}

#[test]
fn a_nested_frame_over_a_larger_row_keeps_the_outer_frame_s_words() {
    let small = RowPlace::new(nz(9), 64);
    let large = RowPlace::new(nz(10), 64 * 4096);
    let outer = frame_reads(small, || {
        read(small.place(3));
        assert_eq!(
            frame_reads(large, || read(large.place(64 * 4000))).0,
            [64 * 4000]
        );
        read(small.place(5));
    });
    assert_eq!(outer, (vec![3, 5], false));
}

#[test]
fn a_walk_records_each_read_under_the_slot_it_was_told() {
    let outer = frame_reads(ROW, || {
        read(ROW.place(3));
        let mut reads = Vec::new();
        let r = walk(slot(9), &mut reads, || {
            read(ROW.place(1));
            assert_eq!(record_for(slot(4)), slot(9));
            read(OTHER.place(2));
            read_in(Table::Machine, 3);
            let plain = frame_reads(ROW, || {
                read(ROW.place(8));
                read_in(Table::Machine, 5);
            });
            assert_eq!(
                plain,
                (vec![8], false),
                "the plain frame keeps its own reads"
            );
            assert_eq!(record_for(slot(9)), slot(4));
            read(Place::NONE);
            "walked"
        });
        assert_eq!(r, "walked", "the walk's result");
        let at = |table, cell| Read { table, cell };
        let raw = |p: Place| p.raw();
        assert_eq!(
            reads,
            [
                at(slot(9), raw(ROW.place(1))),
                at(slot(4), raw(OTHER.place(2))),
                at(Table::Machine, 3),
                at(slot(9), raw(Place::NONE))
            ],
            "the read_in in the plain frame is no read of the walk"
        );
        assert_eq!(OTHER.local(reads[1].cell), Some(2));
    });
    assert_eq!(outer, (vec![3], false), "the walk's reads stay apart");
    assert_eq!(record_for(slot(1)), slot(1), "no walk: nothing changes");
    read_in(Table::Machine, 6);
    let walked = FRAME.with(|f| f.walked.get());
    assert_eq!(walked, 0, "no walk: read_in records nothing");
}

#[test]
fn a_write_goes_to_its_word_and_the_take_of_its_row_takes_it() {
    watch_rows();
    let (log, closed) = row_log(ROW, || {
        write(ROW.place(70));
        write(ROW.place(2));
        write(OTHER.place(1));
        write(Place::NONE);
    });
    assert_eq!((log, closed), (vec![2, 70], Closed::Kept));
    assert_eq!(listed(), 1, "the other row's word stays listed");
    assert_eq!(row_log(OTHER, || {}).0, [1]);
    assert_eq!(listed(), 0);
}

#[test]
fn two_writes_of_a_word_list_it_once_and_the_take_clears_it() {
    watch_rows();
    let mark = enter();
    write(ROW.place(1));
    write(ROW.place(1));
    write(ROW.place(2));
    assert_eq!(listed(), 1);
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &mark, all(), &mut log);
    assert_eq!((log, listed()), (vec![(0, 0b110)], 0));
    let mut again = Words::new();
    let _ = take(OWNER, ROW, &mark, all(), &mut again);
    leave(mark);
    assert!(again.is_empty(), "the word was cleared");
}

#[test]
fn the_take_drops_the_unwatched_bits_and_clears_the_word() {
    watch_rows();
    let mark = enter();
    write(ROW.place(2));
    write(ROW.place(3));
    write(ROW.place(64 + 3));
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &mark, [&[1 << 3, 0, 0, 0], &[0; 4]], &mut log);
    assert_eq!(log, [(0, 1 << 3)]);
    write(ROW.place(64 + 4));
    assert_eq!(
        listed(),
        0,
        "the take cleared the mirror of word 1, which nothing watches"
    );
    watch_rows();
    write(ROW.place(64 + 4));
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &mark, all(), &mut log);
    leave(mark);
    assert_eq!(
        ids(&log),
        [68],
        "the unwatched bits of the first take are gone"
    );
}

#[test]
fn unwatch_forgets_the_writes_of_the_newly_watched_bits_only() {
    watch_rows();
    let mark = enter();
    write(ROW.place(1));
    write(ROW.place(2));
    unwatch(ROW, 0, 1 << 2);
    unwatch(ROW, 4, u64::MAX);
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &mark, all(), &mut log);
    assert_eq!(ids(&log), [1]);
    write(ROW.place(2));
    unwatch(ROW, 0, 1 << 2);
    write(ROW.place(3));
    assert_eq!(listed(), 2, "a word cleared by unwatch is listed again");
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &mark, all(), &mut log);
    leave(mark);
    assert_eq!((ids(&log), listed()), (vec![3], 0));
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a second thread: the recorder is per thread"
)]
fn a_write_on_a_fresh_thread_grows_the_buffers_and_is_taken() {
    std::thread::spawn(|| {
        let far = RowPlace::new(nz(5000), 64 * 200);
        write(far.place(1));
        assert_eq!(
            listed(),
            0,
            "grown, but no watch mirrored on this thread yet"
        );
        install(OWNER, (2, fresh_tag()), far, all());
        let (log, _) = row_log(far, || {
            for w in 0..200 {
                write(far.place(w * 64 + 1));
            }
        });
        assert_eq!(log.len(), 200);
        assert_eq!(listed(), 0);
    })
    .join()
    .unwrap();
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a second thread: the recorder is per thread"
)]
fn a_write_of_a_cell_without_a_place_lands_in_the_scratch_word_and_lists_nothing() {
    std::thread::spawn(|| {
        write(Place::NONE);
        write(Place::NONE);
        replaced(Place::NONE);
        assert_eq!((listed(), replacement_waits()), (0, false));
        assert_eq!(
            frame_wrote(|| write(Place::NONE)),
            Wrote::Cells,
            "but a write"
        );
    })
    .join()
    .unwrap();
}

#[test]
fn a_replacement_is_taken_with_its_row_and_only_by_its_operation_s_take() {
    watch_rows();
    assert_eq!(
        row_log(ROW, || replaced(ROW.place(0))),
        (vec![0], Closed::Replaced)
    );
    let unplaced = row_log(ROW, || {
        replaced(Place::NONE);
        assert_eq!(
            (listed(), replacement_waits()),
            (0, false),
            "no place: nothing"
        );
    });
    assert_eq!(unplaced.1, Closed::Kept);
    let outer = enter();
    replaced(ROW.place(1));
    let inner = enter();
    write(OTHER.place(0));
    let mut log = Words::new();
    assert_eq!(
        take(OWNER, OTHER, &inner, all(), &mut log),
        Closed::Kept,
        "a listed word, but the drop was before the inner operation"
    );
    leave(inner);
    assert!(replacement_waits(), "until the outermost operation closes");
    assert_eq!(
        take(OWNER, OTHER, &outer, all(), &mut log),
        Closed::Kept,
        "nothing of the row listed"
    );
    assert_eq!(take(OWNER, ROW, &outer, all(), &mut log), Closed::Replaced);
    leave(outer);
    assert!(!replacement_waits());
}

#[test]
fn an_inner_replacement_reaches_the_outer_take_and_no_later_operation() {
    watch_rows();
    let outer = enter();
    write(ROW.place(2));
    let inner = enter();
    replaced(OTHER.place(0));
    let mut log = Words::new();
    assert_eq!(
        take(OWNER, OTHER, &inner, all(), &mut log),
        Closed::Replaced
    );
    leave(inner);
    let sibling = enter();
    write(OTHER.place(1));
    assert_eq!(
        take(OWNER, OTHER, &sibling, all(), &mut log),
        Closed::Kept,
        "the drop was before it"
    );
    leave(sibling);
    assert_eq!(
        take(OWNER, ROW, &outer, all(), &mut log),
        Closed::Replaced,
        "the inner drop happened in the outer operation"
    );
    leave(outer);
    assert_eq!(row_log(ROW, || write(ROW.place(2))).1, Closed::Kept);
}

#[test]
fn a_replacement_in_an_inner_operation_alone_ends_with_the_outermost_one() {
    watch_rows();
    let outer = enter();
    let inner = enter();
    replaced(OTHER.place(0));
    let mut log = Words::new();
    assert_eq!(
        take(OWNER, OTHER, &inner, all(), &mut log),
        Closed::Replaced
    );
    leave(inner);
    assert_eq!(
        (listed(), replacement_waits()),
        (0, true),
        "the outer operation has nothing to take"
    );
    leave(outer);
    assert!(!replacement_waits());
    assert_eq!(
        row_log(OTHER, || write(OTHER.place(1))).1,
        Closed::Kept,
        "a later operation"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a second thread: the recorder is per thread"
)]
fn a_replacement_on_a_fresh_thread_grows_the_buffer_and_is_taken() {
    std::thread::spawn(|| {
        let far = RowPlace::new(nz(3000), 64);
        let mark = enter();
        replaced(far.place(5));
        install(OWNER, (0, fresh_tag()), far, all());
        let mut log = Words::new();
        let closed = take(OWNER, far, &mark, all(), &mut log);
        leave(mark);
        assert_eq!((closed, ids(&log)), (Closed::Replaced, vec![5]));
    })
    .join()
    .unwrap();
}

#[test]
fn a_drop_outside_every_operation_lists_nothing() {
    replaced(ROW.place(1));
    assert_eq!((listed(), replacement_waits()), (0, false));
}

#[test]
fn a_frame_says_whether_a_cell_was_written_while_it_was_open() {
    watch_rows();
    let mark = enter();
    let section = |f: &dyn Fn()| {
        write(ROW.place(9));
        frame_wrote(f)
    };
    assert_eq!(section(&|| read(ROW.place(1))), Wrote::Nothing);
    assert_eq!(
        section(&|| write(ROW.place(9))),
        Wrote::Cells,
        "a word already dirty"
    );
    assert_eq!(
        section(&|| write(Place::NONE)),
        Wrote::Cells,
        "the scratch word"
    );
    assert_eq!(section(&|| replaced(ROW.place(2))), Wrote::Cells);
    let outer = frame_wrote(|| {
        assert_eq!(frame_wrote(|| write(ROW.place(3))), Wrote::Cells);
    });
    assert_eq!(outer, Wrote::Cells, "the nested write reaches it");
    let outer = frame_wrote(|| {
        write(ROW.place(3));
        assert_eq!(frame_wrote(|| {}), Wrote::Nothing, "a frame opens clean");
    });
    assert_eq!(outer, Wrote::Cells, "and the outer write comes back");
    let _ = take(OWNER, ROW, &mark, all(), &mut Words::new());
    leave(mark);
}

#[test]
fn walk_wrote_true_and_false() {
    watch_rows();
    let mark = enter();
    let mut reads = Vec::new();
    let (r, wrote, _) = walk_wrote(slot(2), &mut reads, || {
        read(ROW.place(1));
        "read"
    });
    assert_eq!((r, wrote), ("read", Wrote::Nothing));
    let ((), wrote, _) = walk_wrote(slot(2), &mut reads, || write(ROW.place(4)));
    assert_eq!(wrote, Wrote::Cells, "a step that acted");
    let raw = ROW.place(1).raw();
    assert_eq!(
        reads,
        [Read {
            table: slot(2),
            cell: raw
        }],
        "the reads go to the list as a plain walk's"
    );
    let _ = take(OWNER, ROW, &mark, all(), &mut Words::new());
    leave(mark);
}

/// A walk hands back the earliest expiry recorded in it, none without one; it still folds into the level it opened
/// over, as every level's does.
#[test]
fn walk_wrote_hands_back_the_walk_s_expiry() {
    let mut reads = Vec::new();
    let outer = frame_expiry(|| {
        let ((), _, none) = walk_wrote(slot(2), &mut reads, || read(ROW.place(1)));
        assert_eq!(none, Expiry::NONE, "no expiry recorded");
        let ((), _, at) = walk_wrote(slot(2), &mut reads, || {
            expire(ps(30));
            expire(ps(10));
        });
        assert_eq!(at, Expiry(10), "the earliest");
    });
    assert_eq!(outer, Some(ps(10)), "and it folds into the outer level");
}

/// An expiry is reached at its instant and after it; no expiry is reached before the instant that never comes.
#[test]
fn an_expiry_is_reached_at_its_instant() {
    assert_eq!(
        [ps(9), ps(10), ps(11)].map(|at| Expiry(10).reached(at)),
        [false, true, true]
    );
    assert!(!Expiry::NONE.reached(ps(u64::MAX - 1)));
    assert!(Expiry(10) < Expiry::NONE, "the earlier is the smaller");
    assert_eq!(Option::<Instant>::from(Expiry(10)), Some(ps(10)));
    assert_eq!(
        Option::<Instant>::from(Expiry::NONE),
        None,
        "none as an instant"
    );
}

#[test]
fn reserved_cells_are_the_top_ids_a_walk_records() {
    assert!(
        reserved(MARK_CELL) && reserved(ATTRS_CELL) && reserved(REPLY_CELL) && reserved(u32::MAX)
    );
    assert_ne!(MARK_CELL, ATTRS_CELL);
    assert_ne!(MARK_CELL, REPLY_CELL);
    assert_ne!(ATTRS_CELL, REPLY_CELL);
    assert!(
        !reserved(0) && !reserved(RESERVED - 1),
        "the Watch and the last id below the reserved ones aren't"
    );
    let mut reads = Vec::new();
    walk(Table::Machine, &mut reads, || {
        read_in(Table::Machine, ATTRS_CELL);
        read_in(Table::Machine, REPLY_CELL);
    });
    let at = |cell| Read {
        table: Table::Machine,
        cell,
    };
    assert_eq!(
        reads,
        [at(ATTRS_CELL), at(REPLY_CELL)],
        "a walk records them"
    );
}

#[test]
fn warmed_recorder_allocates_nothing() {
    watch_rows();
    let round = || {
        let mark = enter();
        let mut reads = Words::new();
        let _ = frame(ROW, &mut reads, || {
            read(ROW.place(1));
            let _ = frame(OTHER, &mut Words::new(), || read(OTHER.place(1)));
            write(ROW.place(2));
        });
        let _ = take(OWNER, ROW, &mark, all(), &mut reads);
        leave(mark);
        reads
    };
    let mut keep = round();
    let info = allocation_counter::measure(|| {
        keep.clear();
        let _ = frame(ROW, &mut keep, || {
            read(ROW.place(1));
            write(ROW.place(2));
        });
        let mark = enter();
        let _ = take(OWNER, ROW, &mark, all(), &mut keep);
        leave(mark);
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_take_from_a_mark_scans_only_the_words_listed_after_it() {
    watch_rows();
    let outer = enter();
    write(ROW.place(1));
    let inner = enter();
    assert!(!listed_since(&inner) && listed_since(&outer));
    write(OTHER.place(1));
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &inner, all(), &mut log);
    assert_eq!(log, [], "the outer operation's word is before the mark");
    let _ = take(OWNER, OTHER, &inner, all(), &mut log);
    assert_eq!(log, [(0, 1 << 1)]);
    leave(inner);
    assert_eq!(listed(), 1);
    log.clear();
    let _ = take(OWNER, ROW, &outer, all(), &mut log);
    leave(outer);
    assert_eq!((ids(&log), listed()), (vec![1], 0));
}

static ONES: [u64; 1024] = [u64::MAX; 1024];
static ZEROS: [u64; 1024] = [0; 1024];

/// A watch of every cell of a row of up to 1024 words.
fn all() -> [&'static [u64]; 2] {
    [&ONES, &ZEROS]
}

/// The owner of the tests' rows: no fresh tag is ever this one.
const OWNER: u64 = u64::MAX - 1;

/// Mirrors a watch of every cell of [`ROW`] (row index 0) and [`OTHER`] (row index 1) on this thread.
fn watch_rows() {
    install(OWNER, (0, fresh_tag()), ROW, all());
    install(OWNER, (1, fresh_tag()), OTHER, all());
}

#[test]
fn an_operation_writing_only_unwatched_cells_lists_nothing() {
    let none = [&[0_u64; 4][..], &[0; 4][..]];
    install(OWNER, (0, fresh_tag()), ROW, none);
    let mark = enter();
    let wrote = frame_wrote(|| {
        write(ROW.place(1));
        write(ROW.place(200));
        assert!(!listed_since(&mark), "no take to run");
    });
    assert_eq!(wrote, Wrote::Cells, "a frame still sees the write");
    leave(mark);
}

#[test]
fn a_mirror_holds_only_the_running_owner_s_watch_and_grows_with_it() {
    let tag = fresh_tag();
    install(OWNER, (0, tag), ROW, [&[1, 0, 0, 0], &[0; 4]]);
    install(OWNER - 1, (0, fresh_tag()), ROW, all());
    install(OWNER, (0, tag), ROW, [&[1, 0, 0, 0], &[0; 4]]);
    let mark = enter();
    write(ROW.place(1));
    assert!(
        !listed_since(&mark),
        "the re-install of the row overwrote the other owner's mirror"
    );
    let grown = fresh_tag();
    watch_more(OWNER, (0, tag, grown), ROW, 0, 1 << 1);
    write(ROW.place(1));
    assert!(listed_since(&mark));
    watch_more(OWNER, (0, tag, fresh_tag()), ROW, 0, 1 << 2);
    write(ROW.place(2));
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &mark, all(), &mut log);
    leave(mark);
    assert_eq!(
        ids(&log),
        [1],
        "a stale tag adds nothing: the next install does"
    );
}

#[test]
fn a_replaced_unwatched_cell_still_says_replaced() {
    install(OWNER, (0, fresh_tag()), ROW, [&[0; 4], &[0; 4]]);
    let mark = enter();
    replaced(ROW.place(5));
    let mut log = Words::new();
    let closed = take(OWNER, ROW, &mark, [&[0; 4], &[0; 4]], &mut log);
    leave(mark);
    assert_eq!((closed, log), (Closed::Replaced, vec![]));
}

#[test]
fn two_rows_meeting_at_a_word_boundary_keep_their_mirrors_apart() {
    let first = RowPlace::new(nz(1), 64);
    let second = RowPlace::new(nz(first.end()), 64);
    install(OWNER, (0, fresh_tag()), first, [&[u64::MAX], &[0]]);
    install(OWNER, (1, fresh_tag()), second, [&[0], &[0]]);
    let mark = enter();
    write(first.place(63));
    write(second.place(0));
    let mut log = Words::new();
    let _ = take(OWNER, second, &mark, [&[u64::MAX], &[0]], &mut log);
    assert_eq!(log, [], "the second row's cell is unwatched");
    let _ = take(OWNER, first, &mark, [&[u64::MAX], &[0]], &mut log);
    leave(mark);
    assert_eq!(ids(&log), [63]);
}

#[test]
fn an_install_for_another_owner_clears_the_mirror_of_every_row() {
    let other = fresh_tag();
    install(OWNER, (0, fresh_tag()), ROW, all());
    install(OWNER, (1, other), OTHER, all());
    install(OWNER - 1, (0, fresh_tag()), ROW, all());
    let mark = enter();
    write(OTHER.place(0));
    assert!(
        !listed_since(&mark),
        "the first owner's watch of the other row went with the switch"
    );
    install(OWNER, (0, fresh_tag()), ROW, all());
    watch_more(OWNER, (1, other, fresh_tag()), OTHER, 0, 1);
    write(OTHER.place(0));
    assert!(
        !listed_since(&mark),
        "a tag from before the switch adds nothing"
    );
    leave(mark);
}

/// A walk copies its reads twice (into its list, out to the caller's): a read is 8 bytes, its table 4.
#[test]
fn a_read_takes_eight_bytes() {
    assert_eq!(
        (size_of::<Table>(), size_of::<Read>()),
        (4, 8),
        "a row holds 16 bits"
    );
}

#[test]
fn a_walk_in_a_walk_hands_its_reads_to_its_own_list_only() {
    let (mut outer, mut inner) = (Vec::new(), Vec::new());
    walk(slot(9), &mut outer, || {
        read(ROW.place(1));
        walk(slot(4), &mut inner, || read(ROW.place(2)));
        read(ROW.place(3));
    });
    let raw = |p: Place| p.raw();
    assert_eq!(
        (outer, inner),
        (
            vec![
                Read {
                    table: slot(9),
                    cell: raw(ROW.place(1))
                },
                Read {
                    table: slot(9),
                    cell: raw(ROW.place(3))
                }
            ],
            vec![Read {
                table: slot(4),
                cell: raw(ROW.place(2))
            }]
        )
    );
}

#[test]
fn a_take_by_another_owner_than_the_mirror_s_leaves_the_mirror() {
    install(OWNER - 1, (0, fresh_tag()), ROW, all());
    let none = [&[0_u64; 4][..], &[0; 4][..]];
    let mark = enter();
    write(ROW.place(1));
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &mark, none, &mut log);
    assert_eq!(log, []);
    write(ROW.place(1));
    assert!(listed_since(&mark), "the mirror kept its bit");
    let _ = take(OWNER - 1, ROW, &mark, none, &mut log);
    write(ROW.place(1));
    assert!(
        !listed_since(&mark),
        "the take of its own owner narrowed it"
    );
    leave(mark);
}

/// Nested frames, each opened over the words its outer frame read (each moves them aside), warmed: their spills
/// allocate nothing (coding-guidelines.md "Runtime hygiene").
#[test]
fn warmed_nested_frames_that_spill_allocate_nothing() {
    let round = |words: &mut [Words; 3]| {
        words.iter_mut().for_each(Vec::clear);
        let [outer, middle, inner] = words;
        let _ = frame(ROW, outer, || {
            read(ROW.place(1));
            read(ROW.place(70));
            let _ = frame(ROW, middle, || {
                read(ROW.place(2));
                let _ = frame(OTHER, inner, || read(OTHER.place(3)));
            });
        });
    };
    let mut words: [Words; 3] = Default::default();
    round(&mut words);
    assert_eq!(
        words.each_ref().map(|w| ids(w)),
        [vec![1, 70], vec![2], vec![3]],
        "the outer frame's words came back"
    );
    let info = allocation_counter::measure(|| round(&mut words));
    assert_eq!(info.count_total, 0);
}

/// A route walk inside a memo's frame, warmed: its list of reads and the frame allocate nothing.
#[test]
fn a_warmed_walk_inside_a_frame_allocates_nothing() {
    let (mut walked, mut reads) = (Vec::new(), Words::new());
    let mut round = || {
        walked.clear();
        reads.clear();
        let _ = frame(ROW, &mut reads, || {
            read(ROW.place(1));
            walk(slot(9), &mut walked, || {
                read(ROW.place(2));
                read_in(Table::Machine, 3);
            });
        });
        (walked.len(), reads.len())
    };
    assert_eq!(round(), (2, 1));
    let _ = round();
    let info = allocation_counter::measure(|| {
        let _ = round();
    });
    assert_eq!(info.count_total, 0);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a second thread: the recorder is per thread"
)]
fn a_growth_of_the_buffer_keeps_the_dirty_bits_and_the_mirror_of_an_installed_row() {
    std::thread::spawn(|| {
        install(OWNER, (0, fresh_tag()), ROW, all());
        let mark = enter();
        write(ROW.place(1));
        let far = RowPlace::new(nz(5000), 64);
        install(OWNER, (1, fresh_tag()), far, all());
        write(ROW.place(64));
        let mut log = Words::new();
        let _ = take(OWNER, ROW, &mark, all(), &mut log);
        leave(mark);
        assert_eq!(
            ids(&log),
            [1, 64],
            "the dirty word and the mirror of the next word came along"
        );
    })
    .join()
    .unwrap();
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a second thread: the recorder is per thread"
)]
fn a_dirty_word_written_again_while_the_list_is_full_is_listed_once() {
    std::thread::spawn(|| {
        let wide = RowPlace::new(nz(1), 64 * 64);
        install(OWNER, (0, fresh_tag()), wide, all());
        let mark = enter();
        for w in 0..64 {
            write(wide.place(w * 64));
        }
        assert_eq!(listed(), 64, "the list of the fresh thread is full");
        write(wide.place(1));
        assert_eq!(listed(), 64, "the word was dirty");
        let mut log = Words::new();
        let _ = take(OWNER, wide, &mark, all(), &mut log);
        leave(mark);
        assert_eq!(log.len(), 64);
    })
    .join()
    .unwrap();
}

#[test]
fn the_last_install_says_which_watch_the_mirror_holds() {
    let (first, second) = (fresh_tag(), fresh_tag());
    install(OWNER, (0, first), ROW, all());
    assert!(installed(first));
    install(OWNER, (1, second), OTHER, all());
    assert!(!installed(first) && installed(second));
    install(OWNER, (0, first), ROW, all());
    assert!(
        installed(first),
        "an install of the watch the mirror holds still makes it the last"
    );
}

/// The expiry a frame over `ROW` recorded while `f` ran.
fn frame_expiry(f: impl FnOnce()) -> Option<Instant> {
    frame(ROW, &mut Words::new(), f).2.expiry.instant()
}

const fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

#[test]
fn a_frame_keeps_the_earliest_expiry_recorded_in_it() {
    assert_eq!(frame_expiry(|| read(ROW.place(1))), None, "none recorded");
    let earliest = frame_expiry(|| {
        expire(ps(30));
        expire(ps(10));
        expire(ps(20));
    });
    assert_eq!(earliest, Some(ps(10)));
    assert_eq!(
        frame_expiry(|| expire(Instant::MAX)),
        None,
        "an instant that never comes is no expiry"
    );
}

#[test]
fn expire_with_evaluates_its_instant_only_inside_a_frame() {
    let mut called = false;
    expire_with(|| {
        called = true;
        Some(ps(5))
    });
    assert!(!called, "outside every frame the instant is not computed");
    assert_eq!(frame_expiry(|| expire_with(|| Some(ps(15)))), Some(ps(15)));
    assert_eq!(
        frame_expiry(|| expire_with(|| None)),
        None,
        "no change: no expiry"
    );
}

#[test]
fn an_inner_frame_s_expiry_folds_into_the_outer_one_and_not_back() {
    let outer = frame_expiry(|| {
        expire(ps(50));
        assert_eq!(frame_expiry(|| expire(ps(40))), Some(ps(40)));
        assert_eq!(
            frame_expiry(|| expire(ps(60))),
            Some(ps(60)),
            "an inner frame opens without the outer one's expiry"
        );
    });
    assert_eq!(outer, Some(ps(40)), "the earlier inner expiry folds in");
    let outer = frame_expiry(|| {
        assert_eq!(frame_expiry(|| expire(ps(70))), Some(ps(70)));
    });
    assert_eq!(
        outer,
        Some(ps(70)),
        "an outer frame with none takes the inner one"
    );
}

#[test]
fn a_walk_s_expiry_folds_into_the_enclosing_frame() {
    let outer = frame_expiry(|| {
        let mut reads = Vec::new();
        walk(slot(2), &mut reads, || {
            expire(ps(25));
            assert_eq!(
                frame_expiry(|| expire(ps(15))),
                Some(ps(15)),
                "a frame in the walk"
            );
        });
    });
    assert_eq!(
        outer,
        Some(ps(15)),
        "the frame in the walk, through the walk"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a second thread: the recorder is per thread"
)]
fn an_expiry_outside_every_frame_reaches_no_later_frame() {
    expire(ps(5));
    assert_eq!(frame_expiry(|| read(ROW.place(1))), None);
    let outer = frame_expiry(|| {
        std::thread::spawn(|| {
            expire(ps(6));
            assert_eq!(
                frame_expiry(|| ()),
                None,
                "an expiry on a thread without a frame, while another thread has one"
            );
        })
        .join()
        .unwrap();
    });
    assert_eq!(outer, None, "another thread's expiry");
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a fresh thread: the recorder is per thread"
)]
fn the_instant_and_the_order_are_set_and_restored_by_each_entry() {
    let outside = || (instant(), order());
    assert_eq!(
        std::thread::spawn(outside).join().ok(),
        Some((Instant::ZERO, 0)),
        "outside every entry"
    );
    let seen = at(ps(100), 3, || {
        let outer = outside();
        let inner = at(ps(200), 7, outside);
        (outer, inner, outside())
    });
    assert_eq!(
        seen,
        ((ps(100), 3), (ps(200), 7), (ps(100), 3)),
        "an entry, a nested one, restored after it"
    );
    assert_eq!(outside(), (Instant::ZERO, 0), "restored after the entry");
}

#[test]
fn an_evaluation_sets_and_restores_the_served_memos() {
    let row = RowPlace::new(std::num::NonZeroU32::MIN, 64);
    let served = || DIRTY.with(|d| d.served.get());
    let seen = serving(Served::new(row, 0b10), || {
        let inner = serving(Served::new(row, 0b100), served);
        (inner, served())
    });
    assert_eq!(
        seen,
        (Served::new(row, 0b100), Served::new(row, 0b10)),
        "nested, then restored"
    );
    assert_eq!(served(), Served::NONE, "restored after the evaluation");
}

#[test]
fn a_span_lane_names_the_cells_of_a_run_from_a_cell_of_the_span() {
    let span = ROW.span(0, 256);
    assert_eq!(span.lane(32, 0x1), ROW.place(32));
    assert_eq!(
        RowPlace::new(nz(1), 64).span(70, 1).lane(0, 1),
        Place::NONE,
        "no place"
    );
    let (cells, _) = frame_reads(ROW, || read(span.lane(96, 0x11)));
    assert_eq!(
        cells,
        [96, 100],
        "the cells at bits 0 and 4 of the run at 96"
    );
    let mut reads = Vec::new();
    walk(slot(2), &mut reads, || read(span.lane(32, 0x5)));
    let cells: Vec<_> = reads.iter().filter_map(|r| ROW.local(r.cell)).collect();
    assert_eq!(cells, [32, 34], "a walk names each cell of a run read");
}

/// The word-level fast path of a register store: with no watched field cell in the word, `write_lane` lists
/// nothing and never asks which fields changed; with one, it asks once and lists the watched cells of the answer.
#[test]
fn a_lane_write_asks_for_the_changed_fields_only_when_a_field_of_the_word_is_watched() {
    let span = ROW.span(0, 256);
    let lookups = &Cell::new(0);
    let changed = |k: u32, bits: u32| {
        move || {
            lookups.set(lookups.get() + 1);
            span.lane(k, bits)
        }
    };
    let watch: [&[u64]; 2] = [&[0, 1 << 36, 0, 0], &[0; 4]];
    install(OWNER, (0, fresh_tag()), ROW, watch);
    let mark = enter();
    write_lane(span.lane(64, 0x11), changed(64, 0x11));
    assert_eq!(
        (lookups.get(), listed()),
        (0, 0),
        "no watched field: no lookup"
    );
    write_lane(span.lane(96, 0x11), changed(96, 0x1));
    assert_eq!(
        (lookups.get(), listed()),
        (1, 0),
        "a watched field, another changed"
    );
    let wrote = frame_wrote(|| write_lane(span.lane(96, 0x11), changed(96, 0x11)));
    assert_eq!(wrote, Wrote::Cells);
    let mut log = Words::new();
    let _ = take(OWNER, ROW, &mark, watch, &mut log);
    leave(mark);
    assert_eq!(
        (lookups.get(), ids(&log)),
        (2, vec![100]),
        "the watched one listed"
    );
    let mark = enter();
    let far = RowPlace::new(nz(1 << 12), 64).span(0, 1);
    write_lane(far.lane(0, 1), || far.lane(0, 1));
    leave(mark);
    assert_eq!(lookups.get(), 2, "past the buffer: grown, nothing watched");
}

/// Each register store's record counts once, watched or not; a single cell's write is no register store.
#[test]
fn every_register_store_record_counts_once() {
    let span = ROW.span(0, 256);
    install(OWNER, (0, fresh_tag()), ROW, [&[0, 1 << 36, 0, 0], &[0; 4]]);
    let mark = enter();
    let before = lane_writes();
    write_lane(span.lane(64, 0x1), || span.lane(64, 0x1));
    write_lane(span.lane(96, 0x11), || span.lane(96, 0x11));
    write(span.lane(96, 0x1));
    assert_eq!(lane_writes().wrapping_sub(before), 2);
    let _ = take(
        OWNER,
        ROW,
        &mark,
        [&[u64::MAX; 4], &[0; 4]],
        &mut Words::new(),
    );
    leave(mark);
}

#[test]
fn a_peek_reads_its_values_by_key_and_nests() {
    assert_eq!(peeked(7), None, "outside every peek");
    let seen = peeking(vec![(7, 1), (9, 2)], || {
        let inner = peeking(vec![(7, 3)], || (peeked(7), peeked(9)));
        (peeked(7), peeked(9), peeked(8), inner)
    });
    assert_eq!(seen, (Some(1), Some(2), None, (Some(3), None)));
    assert_eq!(peeked(7), None, "restored after the peek");
}

/// A span reaches every word of its row, past 2^16 words from its first as well: its mask keeps every word bit.
#[test]
fn a_span_places_a_cell_past_two_to_the_sixteen_words_from_its_first() {
    let words = (1 << 16) + 2;
    let row = RowPlace::new(nz(1), words * 64);
    let span = row.span(0, words * 64);
    let far = ((1 << 16) + 1) * 64 + 3;
    assert_eq!(span.place(far), row.place(far));
    assert_eq!(span.lane(far, 0x1).pos(), row.place(far).pos());
}

/// The timed slot holds the last timed answer handed over until the master takes it, once.
#[test]
fn a_timed_answer_waits_in_its_slot_until_taken_once() {
    let at = |ps| Completion::At(Some(Instant::from_ps(ps)));
    assert_eq!(take_timed(), None, "nothing handed over");
    let first = put_timed(Ok(1), at(5));
    assert_eq!(first, BusError::Timed(TimedMark(())), "the marker");
    let last = Timed {
        answer: Err(BusError::Denied),
        completion: Completion::Repeat(None),
    };
    let _ = put_timed(last.answer, last.completion);
    assert_eq!(
        take_timed(),
        Some(last),
        "the last one replaces one never taken"
    );
    assert_eq!(take_timed(), None, "taken once");
}

/// One access's parts join: a repeat wins over a completion and repeats at the earliest known instant; completions
/// end at the later one, never if one never completes.
#[test]
fn the_parts_of_one_access_join_their_completions() {
    let (early, late) = (Some(Instant::from_ps(1)), Some(Instant::from_ps(2)));
    let (at, repeat) = (Completion::At, Completion::Repeat);
    let cases = [
        (at(early), at(late), at(late)),
        (at(late), at(early), at(late)),
        (at(early), at(None), at(None)),
        (at(None), at(early), at(None)),
        (repeat(late), repeat(early), repeat(early)),
        (repeat(early), repeat(late), repeat(early)),
        (repeat(None), repeat(late), repeat(late)),
        (repeat(late), repeat(None), repeat(late)),
        (repeat(None), repeat(None), repeat(None)),
        (at(late), repeat(None), repeat(None)),
        (repeat(early), at(late), repeat(early)),
    ];
    for (a, b, joined) in cases {
        assert_eq!(a.join(b), joined, "{a:?} with {b:?}");
    }
}

/// An attempt records its reads as a walk does, under its table, and takes the words of each frame that closes right
/// inside it (a memo the access evaluates): placed cells as reads of their places, and a frame that read outside its
/// row as a read no row holds; a frame nested deeper hands its words to its own parent only.
#[test]
fn an_attempt_takes_the_words_of_each_frame_that_closes_right_inside_it() {
    let at = |cell| Read {
        table: slot(2),
        cell,
    };
    let raw = |p: Place| p.raw();
    let mut reads = Vec::new();
    let (r, expiry) = attempt(slot(2), &mut reads, || {
        read(ROW.place(1));
        let memo = frame_reads(ROW, || {
            read(ROW.place(70));
            let inner = frame_reads(ROW, || read(ROW.place(9)));
            assert_eq!(inner, (vec![9], false), "the inner frame's own word");
        });
        assert_eq!(memo, (vec![70], false), "the memo keeps its words too");
        let outside = frame_reads(ROW, || read(Place::NONE));
        assert_eq!(outside, (vec![], true));
        "attempted"
    });
    assert_eq!(r, "attempted");
    assert_eq!(expiry, Expiry::NONE, "no timeline value read");
    assert_eq!(
        reads,
        [at(raw(ROW.place(1))), at(raw(ROW.place(70))), at(u32::MAX)]
    );
    assert_eq!(ROW.local(reads[1].cell), Some(70));
}

/// An attempt gives its expiry: the earliest recorded in it or in a level nested in it, and only its own (the
/// level it opened over keeps its own expiry, and takes the attempt's).
#[test]
fn an_attempt_gives_the_earliest_expiry_recorded_in_it() {
    let mut reads = Vec::new();
    let outer = frame_expiry(|| {
        expire(ps(90));
        let ((), expiry) = attempt(slot(2), &mut reads, || {
            expire(ps(50));
            assert_eq!(frame_expiry(|| expire(ps(30))), Some(ps(30)));
            walk(slot(3), &mut Vec::new(), || expire(ps(20)));
        });
        assert_eq!(
            expiry.instant(),
            Some(ps(20)),
            "the earliest, a nested level's"
        );
        let ((), own) = attempt(slot(2), &mut reads, || expire(ps(60)));
        assert_eq!(own.instant(), Some(ps(60)), "not the expiry around it");
    });
    assert_eq!(
        outer,
        Some(ps(20)),
        "the attempt's expiry folds into the level around it"
    );
}

/// A walk that closes inside an attempt hands its reads to its own list: an attempt takes no words from it.
#[test]
fn a_walk_inside_an_attempt_hands_the_attempt_nothing() {
    let (mut reads, mut walked) = (Vec::new(), Vec::new());
    attempt(slot(2), &mut reads, || {
        walk(slot(3), &mut walked, || read(ROW.place(4)));
    });
    let read_4 = Read {
        table: slot(3),
        cell: ROW.place(4).raw(),
    };
    assert_eq!((reads, walked), (vec![], vec![read_4]));
}

/// The framework's mark of an unmemoizable result: a frame reports itself unmemoizable but reads no word, a route
/// walk records a read of the machine's reserved mark cell, whatever table it records for (no table holds it, and a
/// place and a held step's reads skip it), and an attempt records nothing, nor for a frame that
/// closes right inside it; outside every level it does nothing.
#[test]
fn the_mark_makes_a_frame_unmemoizable_and_an_attempt_reads_nothing() {
    unmemoizable();
    assert_eq!(frame_reads(ROW, unmemoizable), (vec![], true));
    let mut walked = Vec::new();
    walk(slot(3), &mut walked, unmemoizable);
    let mark = Read {
        table: Table::Machine,
        cell: MARK_CELL,
    };
    assert_eq!(walked, [mark]);
    let mut reads = Vec::new();
    attempt(slot(2), &mut reads, || {
        unmemoizable();
        let memo = frame_reads(ROW, || {
            unmemoizable();
            read(ROW.place(5));
        });
        assert_eq!(memo, (vec![5], true), "the memo stays unmemoizable");
    });
    let read_5 = Read {
        table: slot(2),
        cell: ROW.place(5).raw(),
    };
    assert_eq!(reads, [read_5], "the mark is no read of the attempt");
    let outer = frame_reads(ROW, || {
        let inner = frame_reads(ROW, unmemoizable);
        assert!(inner.1);
    });
    assert_eq!(outer, (vec![], false), "a mark stays in its own frame");
}

/// A step of a call records its reads as a walk does, under the table it was told until [`record_for`] says
/// another, and hands them, with its own expiry, only where its answer is kept; else they go, and the list of an
/// enclosing walk keeps only its own reads.
#[test]
fn a_call_step_hands_its_reads_only_where_its_answer_is_kept() {
    let at = |table, p: Place| Read {
        table,
        cell: p.raw(),
    };
    let (mut kept, mut walked) = (Vec::new(), Vec::new());
    walk(slot(3), &mut walked, || {
        read(ROW.place(1));
        let step = || {
            read(ROW.place(2));
            expire(ps(20));
        };
        let (r, handed) = call_step(Table::Machine, &mut kept, step, |()| false);
        assert_eq!((r, handed), ((), None), "no expiry for an answer not kept");
        let (r, handed) = call_step(
            Table::Machine,
            &mut kept,
            || {
                let old = record_for(slot(2));
                read(ROW.place(4));
                expire(ps(40));
                let _told = record_for(old);
                old
            },
            |&old| old == Table::Machine,
        );
        let handed = handed.map(Expiry::instant);
        assert_eq!(
            (r, handed),
            (Table::Machine, Some(Some(ps(40)))),
            "the kept step's expiry"
        );
        read(ROW.place(5));
    });
    assert_eq!(
        kept,
        [at(slot(2), ROW.place(4))],
        "the kept step's own reads"
    );
    let outer = [at(slot(3), ROW.place(1)), at(slot(3), ROW.place(5))];
    assert_eq!(walked, outer, "the walk keeps only its own reads");
}

/// A step's write, its expiry, and the words of the frame it opened over: a write in it reaches the level it opened
/// over, as its expiry does (the level keeps an earlier expiry of its own), and the words that frame read before the
/// step are its own again after it.
#[test]
fn a_call_step_leaves_its_write_and_its_expiry_to_the_level_it_opened_over() {
    watch_rows();
    let mark = enter();
    let mut reads = Words::new();
    let ((), wrote, recorded) = frame(ROW, &mut reads, || {
        read(ROW.place(1));
        let ((), _) = call_step(
            Table::Machine,
            &mut Vec::new(),
            || {
                write(ROW.place(4));
                expire(ps(30));
                assert_eq!(frame_reads(ROW, || read(ROW.place(7))), (vec![7], false));
            },
            |()| false,
        );
        read(ROW.place(2));
    });
    assert_eq!(
        ids(&reads),
        [1, 2],
        "the frame's words, moved aside over the step"
    );
    assert_eq!(wrote, Wrote::Cells, "the step's write");
    assert_eq!(recorded.expiry.instant(), Some(ps(30)), "the step's expiry");
    let ((), _, earlier) = frame(ROW, &mut Words::new(), || {
        expire(ps(10));
        let ((), _) = call_step(
            Table::Machine,
            &mut Vec::new(),
            || expire(ps(30)),
            |()| false,
        );
    });
    let earlier = earlier.expiry.instant();
    assert_eq!(
        earlier,
        Some(ps(10)),
        "the level's own earlier expiry over the step's"
    );
    let _ = take(OWNER, ROW, &mark, all(), &mut Words::new());
    leave(mark);
}

/// The same frame gives its words to an attempt only where it closes right inside one: closed inside a walk, it
/// hands the walk nothing; closed inside an attempt, its reads are the attempt's.
#[test]
fn a_frame_gives_its_words_only_to_an_attempt_it_closes_right_inside() {
    let memo = || frame_reads(ROW, || read(ROW.place(3)));
    let (mut walked, mut attempted) = (Vec::new(), Vec::new());
    walk(slot(3), &mut walked, || {
        assert_eq!(memo(), (vec![3], false));
    });
    let ((), _) = attempt(slot(2), &mut attempted, || {
        assert_eq!(memo(), (vec![3], false));
    });
    let read_3 = Read {
        table: slot(2),
        cell: ROW.place(3).raw(),
    };
    assert_eq!((walked, attempted), (vec![], vec![read_3]));
}

/// A timed answer that is a stall repeats at the expiry at the latest; a latency's completion stays; with no timed
/// answer handed over, nothing is.
#[test]
fn a_timed_stall_repeats_at_the_expiry_at_the_latest() {
    repeat_timed_by(ps(5));
    assert_eq!(take_timed(), None, "nothing handed over");
    for (completion, repeated) in [
        (Completion::Repeat(None), Completion::Repeat(Some(ps(50)))),
        (
            Completion::Repeat(Some(ps(30))),
            Completion::Repeat(Some(ps(30))),
        ),
        (
            Completion::Repeat(Some(ps(80))),
            Completion::Repeat(Some(ps(50))),
        ),
        (Completion::At(Some(ps(90))), Completion::At(Some(ps(90)))),
    ] {
        let _marker = put_timed(Ok(1), completion);
        repeat_timed_by(ps(50));
        let timed = take_timed().map(|t| (t.answer, t.completion));
        assert_eq!(timed, Some((Ok(1), repeated)), "{completion:?}");
    }
}
