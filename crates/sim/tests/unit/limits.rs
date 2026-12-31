//! Where a block finds the limits of its accesses in the context (`BlockOut::limit_at`, `BlockOut::frame_limit_at`): for
//! each memory, for reads and then for writes, a word for each width and one for a frame, past the depth of an open
//! stage; nowhere on a chip whose limits are immediates.

use sim::memory::Width;
use sim::{AccessTable, BlockOut, Direction, FpForm, Layout};

const AT: i32 = 0x1_0100;

fn block(limits: Option<i32>) -> BlockOut {
    BlockOut::new(Layout {
        limits,
        pc: 8,
        reason: 12,
        patch: 16,
        table: 64,
        table_mask: 0xFF,
        exit: 0x8000,
        access: AccessTable::new([0x9000; 10]),
        changed_exit: 24,
        reads_change: false,
        ends_runs: false,
        word: 28,
        resume: 32,
        saved: vec![],
        map: vec![],
        routines: None,
        fp: FpForm::Fma,
    })
}

/// The displacements of every limit of the 8 memories, in the order of the words.
fn displacements(out: &BlockOut) -> Vec<Option<i32>> {
    let directions = |k| [(k, Direction::Read), (k, Direction::Write)];
    let limits = (0..8).flat_map(directions).flat_map(|(k, direction)| {
        let widths = [Width::W8, Width::W16, Width::W32];
        let [w8, w16, w32] = widths.map(|width| out.limit_at(k, direction, width));
        [w8, w16, w32, out.frame_limit_at(k, direction)]
    });
    limits.collect()
}

#[test]
fn the_limits_lie_by_memory_direction_and_width_with_a_frame_s_after_them() {
    let mut out = block(Some(AT));
    let words =
        |depth: i32| -> Vec<Option<i32>> { (0..64).map(|k| Some(AT + 4 * k + depth)).collect() };
    assert_eq!(displacements(&out), words(0));
    let stage = out.stage();
    assert_eq!(displacements(&out), words(BlockOut::STAGE));
    out.unstage(stage);
    assert_eq!(displacements(&out), words(0));
}

#[test]
fn a_chip_whose_limits_are_immediates_has_none() {
    assert_eq!(displacements(&block(None)), [None; 64]);
}

/// The eight words of a frame [DDI0553 rB.z §B3.19 p.110].
#[test]
fn a_frame_is_eight_words() {
    assert_eq!(BlockOut::FRAME, 8 * Width::W32.bytes());
}
