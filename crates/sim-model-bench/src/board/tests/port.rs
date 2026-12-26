//! `BenchPort`'s hand-worked cases (specs/architecture/bench-peripherals.md, "`BenchPort`"), each read the C model's
//! (`tools/bench/peripherals/test_port.c`), and what the table leaves untried.

use super::Op::{R, W};
use super::{PORT, PORT2, run, unchanged_at_reset};

const PORT_OUT: u32 = PORT;
const PORT_SETCLR: u32 = PORT + 0x04;
const PORT_CFG5: u32 = PORT + 0x1C;
const PORT2_OUT: u32 = PORT2;

/// Every register of a `BenchPort` at `base`: `OUT`, `SETCLR`, `CFG0` to `CFG5`.
fn port_registers(base: u32) -> impl Iterator<Item = u32> {
    (0..8).map(move |k| base + 4 * k)
}

/// 0 each, of both.
#[test]
fn reset() {
    let registers: Vec<(u32, u32)> = port_registers(PORT)
        .chain(port_registers(PORT2))
        .map(|r| (r, 0))
        .collect();
    assert_eq!(registers.len(), 16);
    unchanged_at_reset(&registers);
}

#[test]
fn bench_port() {
    run(
        "BenchPort",
        &[
            W(0, PORT_OUT, 0xFFFF_00F0),
            R(1, PORT_OUT, 0xF0),
            W(2, PORT_SETCLR, 0x0001_0003),
            R(3, PORT_OUT, 0xF2),
            R(4, PORT_SETCLR, 0),
            W(5, PORT_CFG5, 0xFFFF_FFFF),
            R(6, PORT_CFG5, 0xFFFF_FFFF),
            R(7, PORT2_OUT, 0),
        ],
    );
}

/// Each storing register keeps its bits; `SETCLR` acts instead, its rule is the case above.
#[test]
fn each_storing_register_keeps_its_bits() {
    let cfgs = |base| {
        port_registers(base)
            .skip(2)
            .map(|register| (register, 0xFFFF_FFFF))
    };
    let kept: Vec<(u32, u32)> = [(PORT_OUT, 0xFFFF), (PORT2_OUT, 0xFFFF)]
        .into_iter()
        .chain(cfgs(PORT))
        .chain(cfgs(PORT2))
        .collect();
    super::keeps(&kept);
}

/// The two ports are two instances: a write to one leaves the other.
#[test]
fn the_two_ports_are_apart() {
    let mut ops = Vec::new();
    ops.extend(
        (0..)
            .zip(port_registers(PORT))
            .map(|(c, r)| W(c, r, 0xFFFF_FFFF)),
    );
    ops.extend((8..).zip(port_registers(PORT2)).map(|(c, r)| R(c, r, 0)));
    run("two ports", &ops);
}

/// Each of `CFG0` to `CFG5` of both ports holds its own value: six values written, each read back from its register.
#[test]
fn each_port_s_cfg_registers_hold_their_own_values() {
    let cfgs = || {
        [PORT, PORT2]
            .into_iter()
            .flat_map(|base| (0..6u32).map(move |k| (base + 0x08 + 4 * k, 0x1000 * (k + 1) + base)))
    };
    let mut ops = Vec::new();
    ops.extend((0..).zip(cfgs()).map(|(c, (r, value))| W(c, r, value)));
    ops.extend((20..).zip(cfgs()).map(|(c, (r, value))| R(c, r, value)));
    run("CFG", &ops);
}

/// `SETCLR` sets the pins of its bits 15:0 whether or not they're set: a pin set twice stays set, beside one set once.
#[test]
fn setclr_keeps_a_pin_that_is_set_already_set() {
    run(
        "SETCLR",
        &[
            W(0, PORT_SETCLR, 0b01),
            W(1, PORT_SETCLR, 0b11),
            R(2, PORT_OUT, 0b11),
        ],
    );
}
