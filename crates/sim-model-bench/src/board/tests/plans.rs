//! What `BenchDma` tells the framework of its transfers, and the wake-ups that it plans
//! (specs/architecture/bench-board.md, "`BenchDma` in sim"): which bytes a plan names, seen by whether a block beside them
//! is lazy or eager; that an eager transfer is told too, and one that is over no longer; and the master's transfers of one
//! wake-up, answered by hand.
//!
//! A plan that names a byte too many makes a block eager that conflicts with nothing; one that names a byte too few makes a
//! block lazy whose units would then lie in no order with the other's.

use sim::memory::{Board, Chip, Step, Transfer, View, Width};
use sim::time::Instant;

use super::at;
use super::cases::Op::{M, R, S, W};
use super::cases::{END, OWN, Op, RAM, RAM4, counts, descriptor, run_on, start_at};
use crate::board::BenchCycle;
use crate::board::dma::BenchDma;
use crate::board::dma_2d::Unit;
use crate::machine::Eager;
use crate::{BenchChip, BenchMachine};

/// The channels 0 to 2, and the 2D unit.
const D: u32 = 0xB000;
const D1: u32 = D + 0x20;
const D2: u32 = D + 0x40;
const UNIT: u32 = D + 0x100;
// A channel's registers.
const DST: u32 = 0x08;
const COUNT: u32 = 0x0C;
const STATUS: u32 = 0x10;
const NEXT: u32 = 0x14;
const MARK: u32 = 0x18;
/// `BenchFifo` 0's `CTRL`, and its `DMAEN`.
const FIFO_CTRL: u32 = 0x2000;
const DMAEN: u32 = 1 << 2;

/// A software block of words, and of bytes, both addresses advancing.
const WORDS: u32 = 0x581;
const BYTES: u32 = 0x181;

/// Whether a lazy transfer stands after `parts`, whose values are the expected ones on the bench machine and where every
/// transfer is eager.
fn is_lazy(name: &str, parts: &[&[Op]]) -> bool {
    run_on::<Eager>(name, parts);
    run_on::<BenchMachine>(name, parts).has_ranges()
}

/// The writes at 0 that start the list at the offset `a` of the RAM on `channel`.
const fn list(channel: u32, a: u32) -> [Op; 2] {
    [W(0, channel + NEXT, RAM + a), W(0, channel, 0x5C1)]
}

/// `REQ` 3 while `BenchFifo` 0 has a free place: the level is high at the start, so the beats come at 4, 8, and 12 as a
/// software block's would, but the fall at 10 ends them. The beat at 12, whose request was that of 8, stays.
#[test]
fn a_block_at_a_high_level_is_eager() {
    let start = start_at(0, D, 0x3000 | WORDS, (RAM, RAM + 0x100, 8));
    let parts = [&[W(0, FIFO_CTRL, DMAEN)][..], &start];
    assert!(!is_lazy("at a level", &parts));
    let falls = [
        R(8, D + COUNT, 6),
        W(10, FIFO_CTRL, 0),
        R(12, D + COUNT, 5),
        R(60, D + COUNT, 5),
    ];
    is_lazy("a level that falls", &[parts[0], parts[1], &falls]);
}

/// An address that stands still is one beat's bytes: a block over the word after it conflicts with nothing, one over the
/// word itself does.
#[test]
fn a_fixed_address_is_one_beat_s_bytes() {
    let to_one = start_at(0, D, 0x481, (RAM, RAM + 0x100, 8));
    let from_one = start_at(0, D, 0x501, (RAM + 0x100, RAM, 8));
    for (name, fixed) in [("to one address", to_one), ("from one address", from_one)] {
        let onto = |a, n| start_at(0, D1, WORDS, (RAM + 0x200, RAM + a, n));
        assert!(is_lazy(name, &[&fixed, &onto(0x104, 7)]), "{name}");
        assert!(!is_lazy(name, &[&fixed, &onto(0x100, 1)]), "{name}");
    }
}

/// A list's block names its status word, 4 bytes at 0x210, and the next descriptor, 20 at 0x220: a block on the bytes
/// beside them is lazy, one on the last byte of either is eager.
#[test]
fn a_list_s_block_names_its_status_word_and_the_next_descriptor() {
    let list = [
        &descriptor(0x200, [RAM, RAM + 0x100, 8, RAM + 0x220, OWN])[..],
        &list(D, 0x200),
    ]
    .concat();
    for (name, ctrl, (src, dst, n), lazy) in [
        (
            "out of the word past the status",
            WORDS,
            (0x214, 0x300, 1),
            true,
        ),
        (
            "out of the status' last byte",
            BYTES,
            (0x213, 0x300, 1),
            false,
        ),
        (
            "onto the word past the descriptor",
            WORDS,
            (0x40, 0x234, 1),
            true,
        ),
        (
            "onto the descriptor's last byte",
            BYTES,
            (0x40, 0x233, 1),
            false,
        ),
    ] {
        let block = start_at(0, D1, ctrl, (RAM + src, RAM + dst, n));
        assert_eq!(is_lazy(name, &[&list, &block]), lazy, "{name}");
    }
}

/// A channel that waits at a descriptor is in no block: one onto the output of the block before it is lazy.
#[test]
fn a_list_that_waits_conflicts_with_nothing() {
    let parts = [
        &descriptor(0x200, [RAM, RAM + 0x100, 2, RAM + 0x220, OWN])[..],
        &descriptor(0x220, [RAM, RAM + 0x140, 2, 0, 0]),
        &list(D1, 0x200),
        // The first block ends at 8; `EN` stays, and the next block isn't moved.
        &[R(9, D1, 0x5C1), R(9, D1 + NEXT, RAM + 0x220)],
        &start_at(9, D, WORDS, (RAM, RAM + 0x100, 4)),
    ];
    assert!(is_lazy("beside a list that waits", &parts));
}

/// Each lap by software is a transfer of its own on every channel, not on channel 0 alone: the third lap, 32 to 48.
#[test]
fn a_lap_of_a_higher_channel_s_circle_is_lazy() {
    let circle = start_at(0, D1, 0x5A1, (RAM, RAM + 0x100, 4));
    let third = [R(35, D1 + COUNT, 4), R(36, D1 + COUNT, 3)];
    assert!(is_lazy("the third lap", &[&circle, &third]));
}

/// Channel 0's block, made eager by one word of channel 1 onto its last, is still a transfer that conflicts: channel 2's
/// block onto its last words but one, started once channel 1 is done, is eager. Channel 2 writes the word 0x118 at 13 and
/// channel 0 over it at 28.
#[test]
fn a_block_that_a_conflict_made_eager_still_conflicts() {
    let parts = [
        &RAM4[..],
        &[S(0, 0x18, 7), S(0, 0x80, 9)],
        &start_at(0, D, WORDS, (RAM, RAM + 0x100, 8)),
        &start_at(4, D1, WORDS, (RAM + 0x80, RAM + 0x11C, 1)),
        &start_at(9, D2, WORDS, (RAM + 0x80, RAM + 0x118, 1)),
    ]
    .concat();
    assert!(!is_lazy("a third block", &[&parts]));
    let ends = [M(13, 0x118, 9), M(27, 0x118, 9), M(28, 0x118, 7)];
    is_lazy("its end", &[&parts, &ends]);
}

/// The same of an operation of the 2D unit, a fill of 24 pixels of RGB565 from 0x400 on, one every 2 cycles: channel 1's
/// word onto 0x410 makes it eager, and channel 2's onto 0x42C, its last two pixels at 46 and 48, is eager too.
#[test]
fn an_operation_that_a_conflict_made_eager_still_conflicts() {
    let parts = [
        &[
            S(0, 0x80, 9),
            W(0, UNIT + 0x08, 24 << 16 | 1),
            W(0, UNIT + 0x1C, RAM + 0x400),
            W(0, UNIT + 0x24, 0x1234),
            W(0, UNIT, 0x401),
        ][..],
        &start_at(4, D1, WORDS, (RAM + 0x80, RAM + 0x410, 1)),
        &start_at(9, D2, WORDS, (RAM + 0x80, RAM + 0x42C, 1)),
    ]
    .concat();
    assert!(!is_lazy("a third transfer", &[&parts]));
    let ends = [
        M(13, 0x42C, 9),
        M(46, 0x42C, 0x1234),
        M(48, 0x42C, 0x1234_1234),
    ];
    is_lazy("its end", &[&parts, &ends]);
}

/// The wake-ups of a lazy block are its flags' alone: of 8 words, from 0, `MARK` at the second beat, the half at the
/// fourth, and the end at the eighth, 4 cycles a beat.
#[test]
fn a_lazy_block_wakes_at_its_flags_alone() {
    let start = start_at(0, D, WORDS, (RAM, RAM + 0x100, 8));
    let mut bus = run_on::<BenchMachine>("a block", &[&[W(0, D + MARK, 2)], &start]);
    assert!(bus.has_ranges());
    for flag in [8, 16, 32] {
        assert_eq!(bus.head(), Some(at(flag)));
        bus.wake(at(flag));
    }
    assert_eq!(bus.head(), None);
}

/// The pixels that the framework moved count in the middle of a lazy operation: 8 pixels of RGB565, a fill, one every 2
/// cycles, so 3 up to 7, of 6 bytes.
#[test]
fn a_lazy_operation_s_pixels_count_before_its_end() {
    let fill = [
        W(0, UNIT + 0x08, 8 << 16 | 1),
        W(0, UNIT + 0x1C, RAM),
        W(0, UNIT, 0x401),
    ];
    let mut bus = run_on::<BenchMachine>("a fill", &[&fill]);
    assert!(bus.has_ranges());
    bus.wake(at(7));
    let events = counts(&bus, 7);
    assert_eq!((events.pixels, events.pixel_bytes), (3, 6));
}

/// A wrap at 20 plans the beat at 24, and no wake-up before it.
#[test]
fn a_wrap_s_first_wake_up_is_its_beat_s() {
    let start = start_at(0, D, 0x5581, (RAM, RAM + 0x100, 2));
    let counter = [W(0, 0x1004, 19), W(0, 0x1000, 1)];
    let mut bus = run_on::<BenchMachine>("at a wrap", &[&start, &counter]);
    assert_eq!(bus.head(), Some(at(20)));
    bus.wake(at(20));
    assert_eq!(bus.head(), Some(at(24)));
}

/// The largest block, 2^32 - 1 beats, counts down from its first beat on.
#[test]
fn a_block_of_the_largest_count_starts() {
    let start = start_at(0, D, WORDS, (RAM, RAM + 0x100, u32::MAX));
    let counted = [R(4, D + COUNT, u32::MAX - 1), R(8, D + COUNT, u32::MAX - 2)];
    assert!(!is_lazy("the largest block", &[&start, &counted]));
}

/// A beat reaches the RAM's last byte: one of a byte with a `DST` that stands still, so the model makes it itself.
#[test]
fn an_eager_beat_reaches_a_memory_s_last_byte() {
    let parts = [
        &[S(0, 0, 0x5A)][..],
        &start_at(0, D, 0x081, (RAM, RAM + END - 1, 1)),
        &[R(4, D + STATUS, 3), R(4, D + DST, RAM + END - 1)],
        &[M(4, END - 4, 0x5A00_0000)],
    ];
    assert!(!is_lazy("the last byte", &parts));
}

/// The word transfer at the offset `a` of the RAM.
fn word(a: u32) -> Transfer {
    Transfer::new(RAM + a, Width::W32).expect("an aligned word")
}

/// The steps of the wake-up of `dma` at `t`, whose transfers the bus answers with `answers`, one after the other: at most
/// one more than those; and the slot after them.
fn steps(dma: &mut BenchDma, t: u64, answers: &[u32]) -> (Vec<Option<Step>>, Option<Instant>) {
    let mut slot = None;
    let mut view = View::with_wake(&mut [], &mut slot);
    let mut steps = vec![dma.wake(&mut view, at(t))];
    for &value in answers {
        steps.push(dma.answer(&mut view, at(t), Ok(value)));
    }
    (steps, slot)
}

/// The DMA of `C` after `parts`, whose last write is at the instant of its wake-up.
fn dma_after<B: Board<State = BenchMachine, Chip: Chip<State = BenchChip>>>(
    parts: &[&[Op]],
) -> BenchDma {
    let bus = run_on::<B>("a wake-up by hand", parts);
    B::chip(bus.state()).board.dma.clone()
}

/// A beat and a pixel due at 4: the beat's read and write, then the pixel's, whose answers are the unit's, and each makes
/// its next at 8.
#[test]
fn a_pixel_after_a_beat_takes_its_own_answers() {
    let mut dma = dma_after::<Eager>(&[
        &start_at(0, D, WORDS, (RAM, RAM + 0x100, 2)),
        &[
            W(0, UNIT + 0x08, 2 << 16 | 1),
            W(0, UNIT + 0x0C, RAM + 0x40),
            W(0, UNIT + 0x1C, RAM + 0x140),
            W(0, UNIT, 0x11),
        ],
    ]);
    let (steps, slot) = steps(&mut dma, 4, &[7, 0, 9, 0]);
    let want = [
        Some(Step::Read(word(0))),
        Some(Step::Write(word(0x100), 7)),
        Some(Step::Read(word(0x40))),
        Some(Step::Write(word(0x140), 9)),
        None,
    ];
    assert_eq!(steps, want);
    assert_eq!(slot, Some(at(8)));
}

/// Channel 1 loads the descriptor at its own `NEXT`: the status word, then the four others in their order, and its first
/// beat is 4 cycles on.
#[test]
fn a_higher_channel_loads_its_own_descriptor() {
    let mut dma = dma_after::<BenchMachine>(&[&list(D1, 0x200)]);
    let (steps, slot) = steps(&mut dma, 0, &[OWN, RAM, RAM + 0x100, 2, 0]);
    let want = [0x210, 0x200, 0x204, 0x208, 0x20C].map(|a| Some(Step::Read(word(a))));
    assert_eq!(steps[..5], want);
    assert_eq!(steps[5], None);
    assert_eq!(slot, Some(at(4)));
}

/// The pixel of a constant's blend by hand, the specification's "a constant over 2 lines, in place": the background's
/// read, and the blend of 0xFF8040 at `ALPHA` 0x80 over 0x07E0.
#[test]
fn a_constant_s_pixel_reads_the_background_then_writes() {
    let mut unit = Unit::default();
    for (register, value) in [
        (0x08, 2 << 16 | 1),
        (0x14, RAM + 0x100),
        (0x1C, RAM + 0x100),
        (0x24, 0xFF_8040),
        (0x28, 0x80),
        (0x00, 0x631),
    ] {
        unit.write(register, value, BenchCycle::new(0));
    }
    let pixel = Transfer::new(RAM + 0x100, Width::W16).expect("an aligned halfword");
    let t = BenchCycle::new(4);
    assert_eq!(unit.pixel(), Some(Step::Read(pixel)));
    assert_eq!(unit.answer(0x07E0, t), Some(Step::Write(pixel, 0x85E4)));
    assert_eq!(unit.answer(0, t), None);
    assert_eq!(unit.at(), BenchCycle::new(8));
}

/// An operation of 2 lines of 40 pixels, more than the transform makes at once, with `ctrl`, over pixels of every kind: made
/// at once after its end, its output is the eager one's.
fn a_long_line(ctrl: u32) {
    let (front, back, out) = (0x1000, 0x2000, 0x3000);
    let words =
        |from: u32| (0..84).map(move |k| S(0, from + 4 * k, (from + k).wrapping_mul(0x9E37_79B9)));
    let pixels: Vec<Op> = words(front).chain(words(back)).collect();
    let start = [
        W(0, UNIT + 0x08, 40 << 16 | 2),
        W(0, UNIT + 0x0C, RAM + front),
        W(0, UNIT + 0x14, RAM + back),
        W(0, UNIT + 0x18, 1),
        W(0, UNIT + 0x1C, RAM + out),
        W(0, UNIT + 0x20, 3),
        W(0, UNIT + 0x24, 0x8012_3456),
        W(0, UNIT + 0x28, 0x90),
        W(0, UNIT, ctrl),
    ];
    assert!(is_lazy("a long line", &[&start]));
    // 80 pixels of 6 cycles at most.
    let end = [R(500, UNIT + 0x04, 1)];
    let parts = [&pixels[..], &start, &end];
    let lazy = run_on::<BenchMachine>("a long line", &parts);
    let eager = run_on::<Eager>("a long line", &parts);
    let outputs = [lazy.view(RAM), eager.view(RAM)]
        .map(|view| &view.expect("the SRAM")[out as usize..out as usize + 0x200]);
    assert_eq!(outputs[0], outputs[1]);
    assert!(outputs[1].iter().any(|&byte| byte != 0));
}

sim_test_support::test_each!(a_long_line; [
    a_long_fill = 0x001,
    a_long_copy = 0x011,
    a_long_copy_of_rgb565 = 0x711,
    a_long_conversion = 0x411,
    a_long_blend = 0x021,
    a_long_blend_into_rgb565 = 0x421,
    a_long_blend_in_rgb565 = 0x721,
    a_long_blend_of_a_constant = 0x031,
    a_long_blend_of_a_constant_into_rgb565 = 0x431,
]);
