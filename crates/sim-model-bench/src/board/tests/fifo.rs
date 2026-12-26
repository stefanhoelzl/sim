//! `BenchFifo`'s hand-worked cases (specs/architecture/bench-peripherals.md, "`BenchFifo`"), each read the C model's
//! (`tools/bench/peripherals/test_fifo.c`), and the bits that each register keeps.

use super::Op::{R, W};
use super::{FIFO, FIFO_CTRL, FIFO_RX, run, unchanged_at_reset};

const FIFO_PERIOD: u32 = FIFO + 0x04;
const FIFO_STATUS: u32 = FIFO + 0x0C;
const FIFO_TX: u32 = FIFO + 0x10;

/// 0 each.
#[test]
fn reset() {
    unchanged_at_reset(&[
        (FIFO_CTRL, 0),
        (FIFO_PERIOD, 0),
        (FIFO_RX, 0),
        (FIFO_STATUS, 0),
        (FIFO_TX, 0),
    ]);
}

#[test]
fn ready_and_the_sequence() {
    run(
        "READY and the sequence",
        &[
            R(0, FIFO_RX, 0),
            R(1, FIFO_STATUS, 0),
            W(2, FIFO_CTRL, 0x10),
            R(3, FIFO_STATUS, 0x101),
            R(4, FIFO_RX, 0),
            R(5, FIFO_RX, 1),
            W(6, FIFO_CTRL, 0x10),
            R(7, FIFO_RX, 2),
            W(8, FIFO_CTRL, 0),
            R(9, FIFO_RX, 0),
            R(10, FIFO_STATUS, 0),
            W(11, FIFO_CTRL, 0x10),
            R(12, FIFO_RX, 3),
        ],
    );
}

#[test]
fn bench_fifo_s_bits() {
    run(
        "BenchFifo's bits",
        &[
            W(0, FIFO_CTRL, 0xFFFF_FFFF),
            R(1, FIFO_CTRL, 0x1F),
            W(2, FIFO_PERIOD, 0xFFFF_FFFF),
            R(3, FIFO_PERIOD, 0xFFFF_FFFF),
            W(4, FIFO_TX, 7),
            W(5, FIFO_STATUS, 0xFFFF_FFFF),
            R(6, FIFO_STATUS, 0x101),
            R(7, FIFO_RX, 0),
        ],
    );
}

/// Each storing register keeps its bits; `TX` and `STATUS` ignore a write, their rules are the cases above.
#[test]
fn each_storing_register_keeps_its_bits() {
    super::keeps(&[(FIFO_CTRL, 0x1F), (FIFO_PERIOD, 0xFFFF_FFFF)]);
}
