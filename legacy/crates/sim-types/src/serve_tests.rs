//! Serving a memo's stored result: only a served memo of the served row, only while none of the cells its
//! recorded evaluation read was written since the last take, and its words then read in the innermost frame.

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

/// The words a memo's evaluation read: cells 1 and 4 (word 0) and cell 200 (word 3) of [`ROW`].
const READ: [(u32, u64); 2] = [(0, 0b1_0010), (3, 1 << 8)];

/// The owner of the tests' rows: no fresh tag is ever this one.
const OWNER: u64 = u64::MAX - 2;
const ONES: [u64; 4] = [u64::MAX; 4];

/// `f` with memos `bits` of [`ROW`] served.
fn served<R>(bits: u64, f: impl FnOnce() -> R) -> R {
    serving(Served::new(ROW, bits), f)
}

/// The words a frame over `row` recorded while `f` ran, and its result.
fn in_frame_over<R>(row: RowPlace, f: impl FnOnce() -> R) -> (R, Words) {
    let mut reads = Words::new();
    let (result, _, _) = frame(row, &mut reads, f);
    (result, reads)
}

#[test]
fn a_served_memo_answers_and_its_words_go_to_the_frame() {
    let (answered, reads) = in_frame_over(ROW, || served(0b10, || serve(1, ROW, &READ)));
    assert!(answered);
    assert_eq!(
        reads, READ,
        "the frame records the words its evaluation read"
    );
    assert!(served(0b10, || serve(1, ROW, &READ)), "outside every frame");
}

#[test]
fn a_served_word_past_the_frames_row_makes_its_result_unknown() {
    let mut reads = Words::new();
    let (answered, _, recorded) = frame(ROW, &mut reads, || {
        served(0b10, || serve(1, ROW, &[(0, 0b10), (4, 1)]))
    });
    assert!(answered);
    assert_eq!(reads, [(0, 0b10)], "the word of the row");
    assert!(recorded.unknown, "word 4 is past the row's 4 words");
}

#[test]
fn only_a_served_memo_of_the_served_row_answers() {
    assert!(
        !served(0b10, || serve(0, ROW, &READ)),
        "memo 0 isn't served"
    );
    assert!(
        !served(u64::MAX, || serve(64, ROW, &READ)),
        "past the first 64"
    );
    assert!(
        !served(0b10, || serve(1, OTHER, &READ)),
        "recorded over another row"
    );
    assert!(
        !serve(1, ROW, &READ),
        "outside every evaluation that serves"
    );
}

#[test]
fn a_memo_whose_cell_was_written_since_the_take_does_not_answer() {
    install(OWNER, (0, fresh_tag()), ROW, [&ONES, &ONES]);
    let mark = enter();
    write(ROW.place(4));
    assert!(!served(0b10, || serve(1, ROW, &READ)), "cell 4 was written");
    assert!(
        served(0b10, || serve(1, ROW, &[(3, 1 << 8)])),
        "a memo that read no written cell"
    );
    let _ = take(OWNER, ROW, &mark, [&ONES, &ONES], &mut Words::new());
    leave(mark);
    assert!(served(0b10, || serve(1, ROW, &READ)), "taken");
}

#[test]
fn a_walk_or_a_frame_over_another_row_records_otherwise() {
    let mut reads = Vec::new();
    let answered = walk(Table::Machine, &mut reads, || {
        served(0b10, || serve(1, ROW, &READ))
    });
    assert!(!answered, "a walk records cells, not words");
    let (answered, words) = in_frame_over(OTHER, || served(0b10, || serve(1, ROW, &READ)));
    assert_eq!((answered, words), (false, vec![]));
}

#[test]
fn a_serving_frame_serves_until_it_closes_and_a_plain_frame_in_it_serves_nothing() {
    let mut reads = Words::new();
    let ((inside, nested), _, _) = frame_serving((ROW, Served::new(ROW, 0b10)), &mut reads, || {
        let nested = frame(ROW, &mut Words::new(), || serve(1, ROW, &READ)).0;
        (serve(1, ROW, &READ), nested)
    });
    assert_eq!((inside, nested), (true, false));
    assert_eq!(reads, READ);
    assert!(!serve(1, ROW, &READ), "closed");
}
