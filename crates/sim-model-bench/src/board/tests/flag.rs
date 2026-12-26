//! `BenchFlag`'s hand-worked cases (specs/architecture/bench-peripherals.md, "`BenchFlag`"), each read the C model's
//! (`tools/bench/peripherals/test_flag.c`), and the bits that each register keeps.

use super::Op::{R, W};
use super::{FLAG, FLAG_DELAY, FLAG_START, FLAG_STATUS, run, unchanged_at_reset};

const FLAG_CTRL: u32 = FLAG;
const FLAG_DATA: u32 = FLAG + 0x10;

/// 0 each.
#[test]
fn reset() {
    unchanged_at_reset(&[
        (FLAG_CTRL, 0),
        (FLAG_START, 0),
        (FLAG_DELAY, 0),
        (FLAG_STATUS, 0),
        (FLAG_DATA, 0),
    ]);
}

#[test]
fn f_at_start_plus_delay() {
    run(
        "F at START plus DELAY",
        &[
            W(0, FLAG_DELAY, 3),
            W(1, FLAG_START, 0),
            R(2, FLAG_STATUS, 0),
            R(3, FLAG_STATUS, 0),
            R(4, FLAG_STATUS, 0xFF01),
        ],
    );
}

#[test]
fn delay_0() {
    run("DELAY 0", &[W(0, FLAG_START, 0), R(1, FLAG_STATUS, 0xFF01)]);
}

#[test]
fn a_w1c_before_f_sets() {
    run(
        "a W1C before F sets",
        &[
            W(0, FLAG_DELAY, 3),
            W(1, FLAG_START, 0),
            W(2, FLAG_STATUS, 1),
            R(3, FLAG_STATUS, 0),
            R(4, FLAG_STATUS, 0xFF01),
        ],
    );
}

#[test]
fn a_w1c_after_f_sets() {
    run(
        "a W1C after F sets",
        &[
            W(0, FLAG_START, 0),
            W(1, FLAG_STATUS, 0x101),
            R(2, FLAG_STATUS, 0xFE00),
        ],
    );
}

#[test]
fn a_start_while_pending() {
    run(
        "a START while pending",
        &[
            W(0, FLAG_DELAY, 2),
            W(1, FLAG_START, 0),
            W(2, FLAG_START, 0),
            R(3, FLAG_STATUS, 0),
            R(4, FLAG_STATUS, 0xFF01),
        ],
    );
}

#[test]
fn bench_flag_s_bits() {
    run(
        "BenchFlag's bits",
        &[
            W(0, FLAG_CTRL, 0xFFFF_FFFF),
            R(1, FLAG_CTRL, 1),
            W(2, FLAG_DELAY, 0xFFFF_FFFF),
            R(3, FLAG_DELAY, 0x01FF_FFFF),
            W(4, FLAG_DATA, 0x1234_5678),
            R(5, FLAG_DATA, 0x1234_5678),
            R(6, FLAG_START, 0),
        ],
    );
}

/// Each storing register written with every bit set, then with none, and read back each time: what it keeps. `START`
/// and `STATUS` act instead; their rules are the cases above.
#[test]
fn each_storing_register_keeps_its_bits() {
    super::keeps(&[
        (FLAG_CTRL, 1),
        (FLAG_DELAY, 0x01FF_FFFF),
        (FLAG_DATA, 0xFFFF_FFFF),
    ]);
}
