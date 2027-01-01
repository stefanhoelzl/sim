//! The keyboard behind the port's hand-worked cases (specs/architecture/bench-peripherals.md, "The keyboard").

use super::Op::{R, W};
use super::{PORTA, run_on};
use crate::BenchMachine;
use crate::machine::Swapped;

const MODE: u32 = 0x00;
const SETCLR: u32 = 0x10;
const IDR: u32 = 0x14;

/// The keyboard behind the port, `PA4` to `PA7` its rows, `PA14` its play line, and `PA8` to `PA13` its columns: the C
/// test's "the keys of each row" and "play falls and rises", each read of `IDR` a cycle at least after the write before
/// it. An entry for scan n of K5's list lies (2 n - 1) x 80 000 cycles after play's rise.
#[test]
fn the_keys_reach_the_port() {
    let rows = [
        W(0, PORTA + MODE, 0x1000_5500),
        W(1, PORTA + SETCLR, 0x4020),
        R(2, PORTA + IDR, 0x4020),
        // Play high again: no rise.
        W(100_000, PORTA + SETCLR, 0x4000),
        // Scan 2: row 1, column 3 down; a read at its instant comes before it. Scan 4: up.
        R(240_001, PORTA + IDR, 0x4020),
        R(240_002, PORTA + IDR, 0x4820),
        R(560_001, PORTA + IDR, 0x4820),
        R(560_002, PORTA + IDR, 0x4020),
        // Scan 5: row 0, column 5 down.
        W(720_002, PORTA + SETCLR, 0x0020_0010),
        R(720_003, PORTA + IDR, 0x6010),
        // Scan 6: row 1, columns 1 and 4, and row 2, column 0 down.
        W(880_002, PORTA + SETCLR, 0x0010_0020),
        R(880_003, PORTA + IDR, 0x5220),
        W(880_003, PORTA + SETCLR, 0x40),
        R(880_004, PORTA + IDR, 0x5360),
        W(880_004, PORTA + SETCLR, 0x0060_0080),
        R(880_005, PORTA + IDR, 0x4080),
        // Scan 7: row 3, column 4 down; with every row high, columns 0, 1, 4, and 5. Scan 8: every key up.
        R(1_040_001, PORTA + IDR, 0x4080),
        R(1_040_002, PORTA + IDR, 0x5080),
        W(1_040_003, PORTA + SETCLR, 0xF0),
        R(1_040_004, PORTA + IDR, 0x73F0),
        R(1_200_001, PORTA + IDR, 0x73F0),
        R(1_200_002, PORTA + IDR, 0x40F0),
    ];
    let play = [
        W(0, PORTA + MODE, 0x1000_5500),
        W(1, PORTA + SETCLR, 0x4020),
        R(300_000, PORTA + IDR, 0x4820),
        W(300_000, PORTA + SETCLR, 0x4000_0000),
        R(300_001, PORTA + IDR, 0x0020),
        R(900_000, PORTA + IDR, 0x0020),
        W(1_000_000, PORTA + SETCLR, 0x4000),
        R(1_000_001, PORTA + IDR, 0x4020),
        R(1_240_000, PORTA + IDR, 0x4020),
        R(1_240_001, PORTA + IDR, 0x4820),
    ];
    for (name, ops) in [("the keys of each row", &rows[..]), ("play", &play)] {
        run_on::<BenchMachine>(name, ops);
        run_on::<Swapped>(name, ops);
    }
}
