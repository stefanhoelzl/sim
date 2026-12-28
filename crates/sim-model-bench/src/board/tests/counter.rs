//! `BenchCounter`'s hand-worked cases (specs/architecture/bench-peripherals.md, "`BenchCounter`"), each read the C
//! model's (`tools/bench/peripherals/test_counter.c`), and what the table leaves untried.

use super::Op::{R, W};
use super::{
    COUNTER2, COUNTER3, CTR_CTRL, CTR_RELOAD, CTR_STATUS, CTR_UP, CTR_VALUE, run,
    unchanged_at_reset,
};

/// The `UP` case's first bench cycle, 2^32 - 1.
const UP_LAST: u64 = (1 << 32) - 1;

/// 0 each, but `UP`, which reads its t.
#[test]
fn reset() {
    unchanged_at_reset(&[
        (CTR_CTRL, 0),
        (CTR_RELOAD, 0),
        (CTR_VALUE, 0),
        (CTR_STATUS, 0),
    ]);
    run("UP", &[R(9, CTR_UP, 9)]);
}

#[test]
fn a_reload_wrap_read_once() {
    run(
        "a reload",
        &[
            W(0, CTR_RELOAD, 2),
            W(1, CTR_CTRL, 1),
            R(2, CTR_VALUE, 1),
            R(3, CTR_VALUE, 0),
            R(4, CTR_VALUE, 2),
            R(5, CTR_STATUS, 1),
            R(6, CTR_STATUS, 0),
        ],
    );
}

#[test]
fn two_reloads_one_wrap_read() {
    run(
        "two reloads",
        &[
            W(0, CTR_RELOAD, 1),
            W(1, CTR_CTRL, 1),
            R(2, CTR_VALUE, 0),
            R(3, CTR_VALUE, 1),
            R(4, CTR_VALUE, 0),
            R(5, CTR_STATUS, 1),
            R(6, CTR_STATUS, 0),
        ],
    );
}

#[test]
fn a_reload_write_restarts_and_clears_wrap() {
    run(
        "a RELOAD write",
        &[
            W(0, CTR_RELOAD, 1),
            W(1, CTR_CTRL, 1),
            R(2, CTR_VALUE, 0),
            R(3, CTR_VALUE, 1),
            W(4, CTR_RELOAD, 5),
            R(5, CTR_STATUS, 0),
            R(6, CTR_VALUE, 3),
        ],
    );
}

#[test]
fn en_held_set_and_other_ctrl_writes() {
    run(
        "EN and other CTRL writes",
        &[
            W(0, CTR_RELOAD, 5),
            W(1, CTR_CTRL, 1),
            R(2, CTR_VALUE, 4),
            W(3, CTR_CTRL, 3),
            R(4, CTR_VALUE, 2),
            W(5, CTR_CTRL, 0),
            R(6, CTR_VALUE, 1),
            R(7, CTR_VALUE, 1),
            W(8, CTR_CTRL, 1),
            R(9, CTR_VALUE, 4),
            R(10, CTR_CTRL, 1),
        ],
    );
}

/// `UP` reads the cycle modulo 2^32, and far past it too.
#[test]
fn up_modulo_2_32() {
    run(
        "UP",
        &[
            R(UP_LAST, CTR_UP, 0xFFFF_FFFF),
            R(UP_LAST + 1, CTR_UP, 0),
            R(5 << 32 | 7, CTR_UP, 7),
        ],
    );
}

/// A `CTRL` write that clears `EN` holds `WRAP` with `VALUE`: a `STATUS` read returns it once, and the count goes on
/// without a reload.
#[test]
fn wrap_is_held_with_value_while_en_is_clear() {
    run(
        "WRAP held",
        &[
            W(0, CTR_RELOAD, 1),
            W(1, CTR_CTRL, 1),
            R(2, CTR_VALUE, 0),
            W(3, CTR_CTRL, 0),
            R(4, CTR_VALUE, 1),
            R(5, CTR_STATUS, 1),
            R(6, CTR_STATUS, 0),
            R(7, CTR_VALUE, 1),
            R(8, CTR_CTRL, 0),
        ],
    );
}

/// Each storing register keeps its bits.
#[test]
fn each_storing_register_keeps_its_bits() {
    super::keeps(&[(CTR_CTRL, 3), (CTR_RELOAD, 0xFFFF_FFFF)]);
}

/// The second and the third are the same, apart.
#[test]
fn three_counters() {
    run(
        "three counters",
        &[
            W(0, COUNTER2 + 0x04, 9),
            W(0, COUNTER2, 1),
            W(5, COUNTER3 + 0x04, 3),
            W(5, COUNTER3, 1),
            R(8, COUNTER2 + 0x08, 1),
            R(8, COUNTER3 + 0x08, 0),
            R(9, COUNTER3 + 0x0C, 1),
            R(10, COUNTER2 + 0x0C, 1),
            R(10, CTR_VALUE, 0),
            R(10, CTR_STATUS, 0),
            R(10, COUNTER2 + 0x10, 10),
        ],
    );
}
