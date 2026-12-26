//! The converter's hand-worked cases (specs/architecture/bench-peripherals.md, "The converter"), each read the C
//! model's (`tools/bench/peripherals/test_converter.c`), and cases beyond the table, each valued by the C model.

use super::Op::{R, W};
use super::{ADC, ARR, COUNT, CTRL, DR, SR, TIM0, events, run, unchanged_at_reset};

const START: u32 = 0x04;
const LVL: u32 = 0x14;

/// 0 each.
#[test]
fn reset() {
    unchanged_at_reset(&[
        (ADC + CTRL, 0),
        (ADC + START, 0),
        (ADC + DR, 0),
        (ADC + COUNT, 0),
        (ADC + SR, 0),
        (ADC + LVL, 0),
    ]);
}

#[test]
fn triggered_codes() {
    run(
        "triggered codes",
        &[
            W(0, ADC + CTRL, 3),
            W(0, TIM0 + ARR, 7999),
            W(0, TIM0 + CTRL, 1),
            R(11720, ADC + COUNT, 0),
            R(19721, ADC + COUNT, 2),
            R(19721, ADC + DR, 3),
            R(19721, ADC + DR, 6),
        ],
    );
}

#[test]
fn back_to_back() {
    let bus = run(
        "back to back",
        &[
            W(0, ADC + CTRL, 5),
            R(11162, ADC + COUNT, 2),
            R(11163, ADC + COUNT, 3),
            R(11163, ADC + DR, 0),
            R(11163, ADC + DR, 1),
            R(11163, ADC + DR, 2),
        ],
    );
    assert_eq!(events(&bus)[12], 3);
}

#[test]
fn a_held_level() {
    run(
        "a held level",
        &[
            W(0, ADC + LVL, 1_650_000),
            W(0, ADC + CTRL, 9),
            W(0, ADC + START, 1),
            R(3721, ADC + DR, 2048),
        ],
    );
}

#[test]
fn a_start_during_a_conversion() {
    run(
        "a start during a conversion",
        &[
            W(0, ADC + CTRL, 1),
            W(0, ADC + START, 1),
            W(100, ADC + START, 1),
            R(100, ADC + SR, 0x100),
            R(3721, ADC + SR, 1),
            R(3721, ADC + COUNT, 1),
        ],
    );
}

/// Codes at 3 721 k: the 16th at 59 536, the 32nd at 119 072, the 33rd dropped.
#[test]
fn a_full_ring() {
    run(
        "a full ring",
        &[
            W(0, ADC + CTRL, 5),
            R(59535, ADC + SR, 1),
            R(59536, ADC + SR, 3),
            R(119_071, ADC + SR, 1),
            R(119_072, ADC + SR, 5),
            R(122_793, ADC + SR, 0x100),
            R(122_793, ADC + COUNT, 32),
        ],
    );
}

#[test]
fn en_falling() {
    run(
        "EN falling",
        &[
            W(0, ADC + CTRL, 5),
            W(100, ADC + CTRL, 0),
            R(3720, ADC + COUNT, 0),
            R(3721, ADC + COUNT, 1),
            R(7442, ADC + COUNT, 1),
        ],
    );
}

#[test]
fn the_clamp() {
    run(
        "the clamp",
        &[
            W(0, ADC + LVL, 3_400_000),
            W(0, ADC + CTRL, 9),
            W(0, ADC + START, 1),
            R(3721, ADC + DR, 4095),
        ],
    );
}

/// τ 32 × 160 000 + 2 420: 1 600 000 + floor(-50 000 × 2 420 / 160 000) = 1 599 243 µV, code 1 984.
#[test]
fn the_falling_half() {
    run(
        "the falling half",
        &[
            W(0, ADC + CTRL, 1),
            W(5_122_420, ADC + START, 1),
            R(5_126_141, ADC + DR, 1984),
        ],
    );
}

/// τ 31 × 160 000 + 2 420, the table's last rising step: 1 550 000 + floor(50 000 × 2 420 / 160 000) µV, code 1 924.
#[test]
fn the_last_rising_step() {
    run(
        "τ 31",
        &[
            W(0, ADC + CTRL, 1),
            W(4_962_420, ADC + START, 1),
            R(4_966_141, ADC + DR, 0x784),
        ],
    );
}

/// Back to back with `EN` cleared: the conversion in flight ends, no other starts; from mode 3, which starts nothing,
/// and from mode 2 without `EN`, a write of mode 2 with `EN` starts one.
#[test]
fn the_back_to_back_mode_s_starts() {
    run(
        "EN clear in mode 2",
        &[
            W(0, ADC + CTRL, 5),
            W(100, ADC + CTRL, 4),
            R(3721, ADC + COUNT, 1),
            R(7442, ADC + COUNT, 1),
        ],
    );
    run(
        "mode 3, then 2",
        &[
            W(0, ADC + CTRL, 7),
            W(0, ADC + CTRL, 5),
            R(3721, ADC + COUNT, 1),
            W(3721, ADC + CTRL, 4),
            W(3800, ADC + CTRL, 5),
            R(7520, ADC + COUNT, 2),
            R(7521, ADC + COUNT, 2),
        ],
    );
}

/// The converter's back-to-back mode started again after `EN` cleared and set with the same mode: a new start.
#[test]
fn back_to_back_again_after_a_stop() {
    run(
        "back-to-back again",
        &[
            W(0, ADC + CTRL, 5),
            W(100, ADC + CTRL, 4),
            W(5000, ADC + CTRL, 5),
            R(8720, ADC + COUNT, 1),
            R(8721, ADC + COUNT, 2),
        ],
    );
}
