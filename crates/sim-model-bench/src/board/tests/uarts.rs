//! The UARTs on the bench machine and on the board whose connections are in the reverse order: the hand-worked cases of
//! specs/architecture/bench-peripherals.md, the C model's too; the same byte by the other UART and by writes of the
//! port; and a receiver turned off, or its bit changed, around each instant of a frame.
//!
//! With `BRR` 16, the frame that starts at e has its samples at e + 8, e + 24, .., its stop sample at e + 152, or
//! e + 168 with parity, and ends at e + 160 or e + 176; the line is idle at e + 312 or e + 344.

use sim::memory::{Board, Bus, BusFault, Chip, Transfer, Width};
use sim_test_support::allocations;

use super::Op::{self, R, W};
use super::{BENCH_PERIPHERALS, PORTA, PS, SR, UART0, UART1, at, bus, events, read, run_on, write};
use crate::BenchMachine;
use crate::gpio::{IDR, MODE, SETCLR};
use crate::machine::Swapped;

// A UART's registers (SR as a timer's).
const CR: u32 = 0x00;
const BRR: u32 = 0x04;
const TDR: u32 = 0x08;
const RDR: u32 = 0x0C;
const RXCNT: u32 = 0x14;
const TXCNT: u32 = 0x18;

/// `MODE` that gives the four pins to the UARTs, and the same with PA0, the line to UART1, as an output.
const JOINED: u32 = 0xAA;
const BY_HAND: u32 = 0xA9;

/// The setup of a case: the pins joined, each UART's `BRR`, and each one's `CR`.
fn on(brr: [u32; 2], cr: [u32; 2]) -> Vec<Op> {
    vec![
        W(0, PORTA + MODE, JOINED),
        W(0, UART0 + BRR, brr[0]),
        W(0, UART1 + BRR, brr[1]),
        W(0, UART0 + CR, cr[0]),
        W(0, UART1 + CR, cr[1]),
    ]
}

/// The accesses `ops` after `setup`, on the bench machine and on the board of the reverse order, whose chips end in one
/// state; the events.
fn case(name: &str, mut setup: Vec<Op>, ops: &[Op]) -> [u64; 16] {
    setup.extend(ops);
    let machine = run_on::<BenchMachine>(name, &setup);
    let swapped = run_on::<Swapped>(name, &setup);
    assert_eq!(
        Swapped::chip(swapped.state()),
        BenchMachine::chip(machine.state()),
        "{name}"
    );
    events(&machine)
}

/// No access of the bench machine answers a change of its callbacks' bytes: a load of it ends no block.
#[test]
fn no_read_of_the_bench_machine_changes_code() {
    const { assert!(!Bus::<BenchMachine>::READS_CHANGE) };
}

/// The stop sample at 1000 + floor(1389 × 19 / 2), the idle line a frame, 13 890, after it.
#[test]
fn a_byte_at_a_matching_baud() {
    let events = case(
        "a byte at a matching baud",
        on([1389; 2], [1, 1]),
        &[
            W(1000, UART0 + TDR, 0x55),
            R(14194, UART1 + RXCNT, 0),
            R(14195, UART1 + RXCNT, 1),
            R(14195, UART1 + RDR, 0x55),
            R(28084, UART1 + SR, 3),
            R(28085, UART1 + SR, 7),
        ],
    );
    assert_eq!(events[14..], [0, 1]);
}

/// The line rises at 1000 + 9 × 1389 = 13 501, after the stop sample, and is idle 3 200 later.
#[test]
fn a_byte_at_a_faster_receiver() {
    case(
        "a byte at a faster receiver",
        on([1389, 320], [1, 1]),
        &[
            W(1000, UART0 + TDR, 0x00),
            R(4039, UART1 + RXCNT, 0),
            R(4040, UART1 + RXCNT, 1),
            R(4040, UART1 + RDR, 0x100),
            R(16700, UART1 + SR, 3),
            R(16701, UART1 + SR, 7),
        ],
    );
}

/// The seventeenth stop sample at 16 × 160 + 152: no event, since its byte is dropped. A read makes room again.
#[test]
fn a_full_receive_fifo() {
    let mut ops: Vec<Op> = (1..=17).map(|byte| W(0, UART0 + TDR, byte)).collect();
    ops.extend([R(2712, UART1 + SR, 0x103), R(2712, UART1 + RXCNT, 16)]);
    ops.extend((1..=16).map(|byte| R(2712, UART1 + RDR, byte)));
    ops.extend([R(2712, UART1 + RDR, 0), R(2712, UART1 + SR, 3)]);
    let events = case("a full receive FIFO", on([16; 2], [1, 1]), &ops);
    assert_eq!(events[14..], [0, 16]);
}

/// 0x00 without parity into a receiver with it, whose parity sample, 1 of the stop bit, differs; the stop sample at
/// 1000 + floor(1389 × 21 / 2) is the idle line's 1.
#[test]
fn a_parity_error() {
    case(
        "a parity error",
        on([1389; 2], [1, 3]),
        &[
            W(1000, UART0 + TDR, 0x00),
            R(15583, UART1 + RXCNT, 0),
            R(15584, UART1 + RXCNT, 1),
            R(15584, UART1 + RDR, 0x200),
        ],
    );
}

#[test]
fn a_full_transmit_fifo() {
    let mut ops = vec![W(0, UART0 + TDR, 0); 17];
    ops.extend([
        R(0, UART0 + SR, 0),
        W(0, UART0 + TDR, 0),
        R(0, UART0 + SR, 0x100),
        R(0, UART0 + TXCNT, 16),
    ]);
    case("a full transmit FIFO", on([16; 2], [1, 0]), &ops);
}

/// The start sample at 1 050 sees the line high again.
#[test]
fn a_start_sample_of_1() {
    case(
        "a start sample of 1",
        on([16, 100], [1, 1]),
        &[W(1000, UART0 + TDR, 0xFF), R(3000, UART1 + RXCNT, 0)],
    );
}

#[test]
fn brr_below_16() {
    case(
        "BRR below 16",
        on([1; 2], [1, 1]),
        &[
            W(0, UART0 + TDR, 0x55),
            R(151, UART1 + RXCNT, 0),
            R(152, UART1 + RXCNT, 1),
            R(152, UART1 + RDR, 0x55),
        ],
    );
}

#[test]
fn writes_during_a_frame() {
    case(
        "writes during a frame",
        on([16; 2], [1, 1]),
        &[
            W(0, UART0 + TDR, 0x00),
            W(10, UART0 + BRR, 1000),
            W(10, UART0 + CR, 3),
            W(10, UART1 + BRR, 1000),
            R(152, UART1 + RXCNT, 1),
            R(152, UART1 + RDR, 0),
            R(160, UART0 + SR, 3),
            R(5000, UART1 + RXCNT, 0),
        ],
    );
}

/// 0x01 has an odd count of ones, so its parity bit is 1, and 0x03 an even one.
#[test]
fn even_parity() {
    case(
        "even parity",
        on([16; 2], [3, 3]),
        &[
            W(0, UART0 + TDR, 0x01),
            W(0, UART0 + TDR, 0x03),
            R(167, UART1 + RXCNT, 0),
            R(168, UART1 + RXCNT, 1),
            R(351, UART0 + SR, 1),
            R(352, UART0 + SR, 3),
            R(352, UART1 + RDR, 0x01),
            R(352, UART1 + RDR, 0x03),
            R(352, UART1 + RDR, 0),
            R(519, UART1 + SR, 3),
            R(520, UART1 + SR, 7),
        ],
    );
}

/// Two frames of 0x00 without parity: the parity sample is the first's stop bit, the stop sample the second's start
/// bit, which ends at 304: the rise from which the idle line counts, 11 bits.
#[test]
fn both_errors() {
    case(
        "both errors",
        on([16; 2], [1, 3]),
        &[
            W(0, UART0 + TDR, 0),
            W(0, UART0 + TDR, 0),
            R(168, UART1 + RDR, 0x300),
            R(479, UART1 + SR, 3),
            R(480, UART1 + SR, 7),
        ],
    );
}

#[test]
fn the_other_way() {
    let events = case(
        "the other way",
        on([16; 2], [1, 1]),
        &[
            W(0, UART1 + TDR, 0xA5),
            R(151, UART0 + RXCNT, 0),
            R(152, UART0 + RXCNT, 1),
            R(152, UART0 + RDR, 0xA5),
            R(152, UART1 + RXCNT, 0),
        ],
    );
    assert_eq!(events[14..], [1, 0]);
}

/// Once per byte; where the next frame starts at the idle line's instant, which is due first; and 160 after the stop
/// sample of a frame that starts a cycle before it.
#[test]
fn the_idle_line() {
    let byte = W(0, UART0 + TDR, 0x55);
    for (name, ops) in [
        (
            "idle once per byte",
            &[
                byte,
                R(311, UART1 + SR, 3),
                R(312, UART1 + SR, 7),
                R(312, UART1 + SR, 3),
                R(9000, UART1 + SR, 3),
            ][..],
        ),
        (
            "a frame at the idle line",
            &[byte, W(312, UART0 + TDR, 0x55), R(312, UART1 + SR, 7)],
        ),
        (
            "a frame before the idle line",
            &[
                byte,
                W(311, UART0 + TDR, 0x55),
                R(622, UART1 + SR, 3),
                R(623, UART1 + SR, 7),
            ],
        ),
    ] {
        case(name, on([16; 2], [1, 1]), ops);
    }
}

/// A low of 16 cycles at 1200, which the start sample at 1250 finds high: the idle line counts from the rise at 1216
/// on, not from the stop sample at 950.
#[test]
fn a_false_start_before_the_idle_line() {
    case(
        "a false start before the idle line",
        on([100; 2], [1, 1]),
        &[
            W(0, UART0 + TDR, 0xFF),
            W(1000, UART0 + BRR, 16),
            W(1200, UART0 + TDR, 0xFF),
            R(2215, UART1 + RXCNT, 1),
            R(2215, UART1 + SR, 3),
            R(2216, UART1 + SR, 7),
        ],
    );
}

/// A read of `SR` past a fall that no wake-up has reached: the sender's bit of 100 cycles puts 0xFA's line low up to
/// 200, high up to 300, low up to 400, and high from there. The byte is in at 152. The fall at 300 takes the format
/// written at 250, its start sample at 800 finds 1, and the idle line is its length, 10 000, after the rise at 400. By
/// the length of the byte, 160, the line would be idle at 560.
#[test]
fn a_read_of_sr_inside_a_false_start() {
    case(
        "a read inside a false start",
        on([100, 16], [1, 1]),
        &[
            W(0, UART0 + TDR, 0xFA),
            W(250, UART1 + BRR, 1000),
            R(600, UART1 + SR, 3),
            R(10_399, UART1 + SR, 3),
            R(10_400, UART1 + SR, 7),
        ],
    );
}

/// The idle line takes its length from the last frame: a new format acts on the next one, here a false start, whose
/// rise is at 216.
#[test]
fn the_idle_line_has_the_last_frame_s_length() {
    case(
        "the idle line of the last frame",
        on([16; 2], [1, 1]),
        &[
            W(0, UART0 + TDR, 0x55),
            W(200, UART1 + BRR, 100),
            W(200, UART1 + CR, 3),
            R(311, UART1 + SR, 3),
            R(312, UART1 + SR, 7),
        ],
    );
    case(
        "the idle line of a false start",
        on([16; 2], [1, 1]),
        &[
            W(0, UART0 + TDR, 0x55),
            W(160, UART1 + BRR, 100),
            W(200, UART0 + TDR, 0xFF),
            R(1215, UART1 + SR, 3),
            R(1216, UART1 + SR, 7),
            R(1216, UART1 + RXCNT, 1),
        ],
    );
}

/// The sender's bit of 19 cycles: bit 7 of 0x7F falls at 152, the first frame's last sample, which sees the 1 before
/// it; the second frame so starts at 152, and its stop sample is at 304.
#[test]
fn a_fall_at_the_last_sample_starts_the_next_frame() {
    case(
        "a fall at the last sample",
        on([19, 16], [1, 1]),
        &[
            W(0, UART0 + TDR, 0x7F),
            R(152, UART1 + RXCNT, 1),
            R(303, UART1 + RXCNT, 1),
            R(304, UART1 + RXCNT, 2),
            R(304, UART1 + RDR, 0xFF),
            R(304, UART1 + RDR, 0xFF),
        ],
    );
}

/// A bit of 64: the start sample at 32 sees bit 0, 1, where the line falls to bit 1; the frame from 32 has its samples
/// at 64, 128, 192, .. 640: 0, 0, and the stop bit's 1 from 144 on.
#[test]
fn a_fall_at_a_false_start_s_sample_starts_a_frame() {
    case(
        "a fall at a false start's sample",
        on([16, 64], [1, 1]),
        &[
            W(0, UART0 + TDR, 0x01),
            R(639, UART1 + RXCNT, 0),
            R(640, UART1 + RXCNT, 1),
            R(640, UART1 + RDR, 0xFE),
        ],
    );
}

/// A bit of 32: the start sample at 16 is at the line's rise, and sees the 0 before it.
#[test]
fn a_sample_sees_the_level_before_a_rise_at_it() {
    case(
        "a rise at the start sample",
        on([16, 32], [1, 1]),
        &[
            W(0, UART0 + TDR, 0xFF),
            R(303, UART1 + RXCNT, 0),
            R(304, UART1 + RXCNT, 1),
            R(304, UART1 + RDR, 0xFF),
        ],
    );
}

/// The accesses of one instant in their order: a fall before the receiver is on doesn't count, and a format written
/// after the fall is the next frame's; one written before it has the stop sample at 24 × 19 / 2.
#[test]
fn accesses_at_one_instant_act_in_their_order() {
    case(
        "a receiver on after the fall",
        on([16; 2], [1, 0]),
        &[
            W(0, UART0 + TDR, 0xFF),
            W(0, UART1 + CR, 1),
            R(1000, UART1 + RXCNT, 0),
        ],
    );
    case(
        "a format after the fall",
        on([16; 2], [1, 1]),
        &[
            W(0, UART0 + TDR, 0xFF),
            W(0, UART1 + BRR, 1000),
            R(151, UART1 + RXCNT, 0),
            R(152, UART1 + RXCNT, 1),
        ],
    );
    case(
        "a format before the fall",
        on([16; 2], [1, 1]),
        &[
            W(0, UART1 + BRR, 24),
            W(0, UART0 + TDR, 0xFF),
            R(227, UART1 + RXCNT, 0),
            R(228, UART1 + RXCNT, 1),
        ],
    );
}

/// A line that falls itself at 32, between bits 0 and 1 of 0x01: a receiver on at 32 is too late for it; one on at 31
/// isn't, and samples bits 1 to 7, 0, up to 144.
#[test]
fn a_receiver_on_at_the_line_s_own_fall_is_too_late_for_it() {
    case(
        "a receiver on at the line's fall",
        on([16; 2], [1, 0]),
        &[
            W(0, UART0 + TDR, 0x01),
            W(32, UART1 + CR, 1),
            R(1000, UART1 + RXCNT, 0),
        ],
    );
    case(
        "a receiver on before the line's fall",
        on([16; 2], [1, 0]),
        &[
            W(0, UART0 + TDR, 0x01),
            W(31, UART1 + CR, 1),
            R(183, UART1 + RXCNT, 0),
            R(184, UART1 + RXCNT, 1),
            R(184, UART1 + RDR, 0xC0),
        ],
    );
}

/// Turned off, the receiver drops the frame and the idle line that it hasn't reached, but not one that is due at the
/// instant, nor an `IDLE` already set.
#[test]
fn a_receiver_turned_off() {
    let byte = W(0, UART0 + TDR, 0x55);
    for (name, ops) in [
        (
            "off in a frame",
            &[
                W(0, UART0 + TDR, 0),
                W(151, UART1 + CR, 0),
                W(151, UART1 + CR, 1),
                R(1000, UART1 + RXCNT, 0),
                R(1000, UART1 + SR, 3),
            ][..],
        ),
        (
            "off at the stop sample",
            &[
                W(0, UART0 + TDR, 0),
                W(152, UART1 + CR, 0),
                R(152, UART1 + RXCNT, 1),
                W(152, UART1 + CR, 1),
                R(1000, UART1 + SR, 3),
            ],
        ),
        (
            "off before the idle line",
            &[byte, W(311, UART1 + CR, 0), R(1000, UART1 + SR, 3)],
        ),
        (
            "off at the idle line",
            &[byte, W(312, UART1 + CR, 0), R(1000, UART1 + SR, 7)],
        ),
    ] {
        case(name, on([16; 2], [1, 1]), ops);
    }
}

/// The frame on the line goes on to its end, 160, where the byte behind it is dropped if the UART is off then. `TDR` of
/// a UART that is off does nothing.
#[test]
fn a_transmitter_turned_off() {
    case(
        "off in a frame",
        on([16; 2], [1, 1]),
        &[
            W(0, UART0 + TDR, 0x55),
            W(0, UART0 + TDR, 0x55),
            W(50, UART0 + CR, 0),
            W(60, UART0 + TDR, 1),
            R(60, UART0 + TXCNT, 1),
            R(159, UART0 + SR, 1),
            R(160, UART0 + SR, 3),
            R(160, UART0 + TXCNT, 0),
            W(160, UART0 + CR, 1),
            R(1000, UART1 + RXCNT, 1),
            R(1000, UART1 + RDR, 0x55),
        ],
    );
    case(
        "on again in the frame",
        on([16; 2], [1, 1]),
        &[
            W(0, UART0 + TDR, 0x55),
            W(0, UART0 + TDR, 0xAA),
            W(50, UART0 + CR, 0),
            W(159, UART0 + CR, 1),
            R(311, UART1 + RXCNT, 1),
            R(312, UART1 + RXCNT, 2),
            R(312, UART1 + RDR, 0x55),
            R(312, UART1 + RDR, 0xAA),
        ],
    );
    case(
        "TDR while off",
        on([16; 2], [0, 0]),
        &[
            W(0, UART0 + TDR, 0x55),
            R(0, UART0 + TXCNT, 0),
            R(0, UART0 + SR, 3),
            W(0, UART0 + CR, 1),
            R(0, UART0 + TXCNT, 0),
            R(0, UART0 + SR, 3),
        ],
    );
}

/// At reset every register reads 0 but `SR`, 3. `CR` keeps its two bits and `BRR` what was written; an offset with no
/// register reads 0 and ignores a write; a narrower access is a bus fault.
#[test]
fn the_registers() {
    let mut ops: Vec<Op> = [UART0, UART1]
        .into_iter()
        .flat_map(|uart| {
            [CR, BRR, TDR, RDR, RXCNT, TXCNT]
                .map(|offset| R(0, uart + offset, 0))
                .into_iter()
                .chain([R(0, uart + SR, 3)])
        })
        .collect();
    ops.extend([
        W(0, UART1 + CR, 0xFFFF_FFFC),
        R(0, UART1 + CR, 0),
        W(0, UART1 + BRR, 5),
        R(0, UART1 + BRR, 5),
        W(0, UART1 + CR, 0xFFFF_FFFF),
        R(0, UART1 + CR, 3),
        R(0, UART0 + CR, 0),
        W(0, UART0 + 0x1C, 7),
        R(0, UART0 + 0x1C, 0),
    ]);
    case("the registers", Vec::new(), &ops);
    let mut bus = bus::<BenchMachine>();
    for width in [Width::W8, Width::W16] {
        for uart in [UART0, UART1] {
            let narrow = Transfer::new(BENCH_PERIPHERALS + uart, width).expect("aligned");
            let refused = bus.read(narrow, || at(0)).map(|(value, _)| value);
            assert_eq!(refused, Err(BusFault::new()));
            let refused = bus.write(narrow, 1, || at(0)).map(|_| ());
            assert_eq!(refused, Err(BusFault::new()));
        }
    }
}

/// The edges of the frame of `byte` at `start`, by hand: its bits, each `bit` cycles, from a high line to a high line.
fn edges(byte: u32, parity: bool, bit: u64, start: u64) -> Vec<(u64, bool)> {
    let mut bits = vec![false];
    bits.extend((0..8).map(|k| byte >> k & 1 == 1));
    if parity {
        bits.push(byte.count_ones() % 2 == 1);
    }
    bits.push(true);
    let mut high = true;
    let mut edges = Vec::new();
    for (k, level) in (0..).zip(bits) {
        if level != high {
            edges.push((start + k * bit, level));
            high = level;
        }
    }
    edges
}

/// The write of the port that puts PA0 at `high`.
fn level(c: u64, high: bool) -> Op {
    W(c, PORTA + SETCLR, if high { 1 } else { 1 << 16 })
}

/// The two bytes of the comparison, whose frames follow each other at 100: each level lasts one to three bits.
const BYTES: [u32; 2] = [0x4D, 0xA3];

/// The accesses that send the bytes with `CR` `cr0` at a bit of `bit` to UART1, with `CR` `cr1` and `BRR` `brr1`: by
/// UART0, and by writes of the port at the instants of the same edges.
fn both_ways(bit: u32, cr0: u32, cr1: u32, brr1: u32) -> [Vec<Op>; 2] {
    let setup = on([bit, brr1], [cr0, cr1]);
    let mut by_uart = setup.clone();
    by_uart.extend(BYTES.map(|byte| W(100, UART0 + TDR, byte)));
    let mut by_hand = vec![level(0, true), W(0, PORTA + MODE, BY_HAND)];
    by_hand.extend(&setup[1..]);
    let (parity, bit) = (cr0 == 3, u64::from(bit));
    let mut start = 100;
    for byte in BYTES {
        by_hand.extend(
            edges(byte, parity, bit, start)
                .into_iter()
                .map(|(c, high)| level(c, high)),
        );
        start += bit * if parity { 11 } else { 10 };
    }
    [by_uart, by_hand]
}

/// What UART1 hears of `ops`, in the order of their instants: each word with the cycle it shows at, and each cycle the
/// line goes idle at, as `None`.
fn heard<C: Chip<State = BenchMachine>>(ops: &[Op], end: u64) -> Vec<(u64, Option<u32>)> {
    let mut bus = bus::<C>();
    let mut ops = ops.iter().peekable();
    let mut heard = Vec::new();
    for c in 0..end {
        while let Some(&W(_, offset, value)) = ops.next_if(|op| matches!(op, W(at, ..) if *at == c))
        {
            write(&mut bus, c, offset, value).expect("a register");
        }
        while read(&mut bus, c, UART1 + RXCNT) != Ok(0) {
            heard.push((c, read(&mut bus, c, UART1 + RDR).ok()));
        }
        if read(&mut bus, c, UART1 + SR).is_ok_and(|sr| sr & 4 != 0) {
            heard.push((c, None));
        }
    }
    assert!(ops.next().is_none());
    heard
}

/// UART1 hears the same words, errors, and idle lines at the same cycles from UART0 and from writes of the port.
fn same_bytes((bit, cr0, cr1, brr1): (u32, u32, u32, u32)) {
    let [by_uart, by_hand] = both_ways(bit, cr0, cr1, brr1);
    let end = 1000 + 20 * u64::from(bit.max(brr1));
    let words = heard::<BenchMachine>(&by_uart, end);
    assert!(words.iter().any(|(_, word)| word.is_some()), "{words:?}");
    assert_eq!(heard::<BenchMachine>(&by_hand, end), words);
    assert_eq!(heard::<Swapped>(&by_hand, end), words);
    if (bit, cr0) == (brr1, cr1) {
        // The stop samples, a frame apart, and the idle line a frame after the second.
        let (bits, bit) = (if cr0 == 3 { 11 } else { 10 }, u64::from(bit));
        let stop = 100 + bit * (2 * bits - 1) / 2;
        let by_rule = [
            (stop, Some(BYTES[0])),
            (stop + bits * bit, Some(BYTES[1])),
            (stop + 2 * bits * bit, None),
        ];
        assert_eq!(words, by_rule);
    }
}

mod uart1_hears_uart0_and_writes_of_the_port_alike {
    use super::same_bytes;

    sim_test_support::test_each!(same_bytes; [
        equal = (16, 1, 1, 16),
        equal_with_parity = (17, 3, 3, 17),
        parity_of_the_sender_alone = (16, 3, 1, 16),
        parity_of_the_receiver_alone = (16, 1, 3, 16),
        a_faster_receiver = (40, 1, 1, 16),
        a_faster_receiver_with_parity = (37, 3, 3, 16),
        a_slower_receiver = (16, 1, 1, 27),
        a_slower_receiver_with_parity = (19, 3, 3, 30),
    ]);
}

/// UART0 sends, and firmware reads its bits from `IDR`, at the middle of each: PA0, which drives the line, and PA3 at
/// its other end.
#[test]
fn firmware_reads_a_byte_of_uart0_from_idr() {
    let mut ops = on([16; 2], [1, 0]);
    ops.push(W(100, UART0 + TDR, 0x4D));
    let pins = |high: bool| if high { 0b1001 } else { 0 };
    // PA1 and PA2, on UART1's transmit line, are high.
    let bits = (0..8).map(|k| (100 + 24 + 16 * k, 0x4D >> k & 1 == 1));
    let frame = [(100 + 8, false)]
        .into_iter()
        .chain(bits)
        .chain([(100 + 152, true)]);
    ops.extend(frame.map(|(c, high)| R(c, PORTA + IDR, 0b0110 | pins(high))));
    case("IDR", ops, &[]);
}

/// The instants of the sweep: each edge and each sample of the frames of `BYTES` at a bit of 16, and its neighbors.
fn instants() -> Vec<u64> {
    let mut all: Vec<u64> = (0..2)
        .flat_map(|frame| (0..20).map(move |half| 100 + 160 * frame + 8 * half))
        .flat_map(|c| [c - 1, c, c + 1])
        .collect();
    all.dedup();
    all
}

/// UART1 turned off and on again, or its bit changed to 24, at each instant around an edge or a sample: it hears the
/// same words from UART0 and from writes of the port, whose own write at the instant comes first, as an edge of the
/// line does.
fn same_around_each_instant(acts: fn(u64) -> [Op; 2]) {
    let [by_uart, by_hand] = both_ways(16, 1, 1, 16);
    for c in instants() {
        let words = [&by_uart, &by_hand].map(|ops| {
            let mut ops = ops.clone();
            let place = ops.partition_point(|op| matches!(op, W(at, ..) if *at <= c));
            ops.splice(place..place, acts(c));
            let mut bus = run_on::<BenchMachine>("the sweep", &ops);
            let end = [RXCNT, RDR, RDR, RDR, SR].map(|reg| read(&mut bus, 900, UART1 + reg));
            (end, events(&bus))
        });
        assert_eq!(words[0], words[1], "at {c}");
    }
}

mod uart1_hears_them_alike_around_each_instant {
    use super::{BRR, CR, UART1, W, same_around_each_instant};

    sim_test_support::test_each!(same_around_each_instant; [
        off_and_on = |c| [W(c, UART1 + CR, 0), W(c, UART1 + CR, 1)],
        another_bit = |c| [W(c, UART1 + BRR, 24), W(c, UART1 + CR, 1)],
    ]);
}

/// The cycles at which the models of `bus` wake, until none is left.
fn wakes(bus: &mut Bus<BenchMachine>) -> Vec<u64> {
    let mut wakes = Vec::new();
    while let Some(t) = bus.head() {
        bus.wake(t);
        wakes.push(t.as_ps() / PS);
    }
    wakes
}

/// A byte costs its receiver one wake-up, at the stop sample, and its sender one, at the frame's end; the idle line
/// none. From writes of the port, the receiver's alone is left; a false start costs one more.
#[test]
fn a_byte_costs_each_side_one_wake_up() {
    let mut ops = on([16; 2], [1, 1]);
    ops.extend((0..3).map(|byte| W(0, UART0 + TDR, byte)));
    let mut bus = run_on::<BenchMachine>("three bytes", &ops);
    assert_eq!(wakes(&mut bus), [152, 160, 312, 320, 472, 480]);

    let mut by_hand = vec![level(0, true), W(0, PORTA + MODE, BY_HAND)];
    by_hand.extend(on([16; 2], [0, 1]).split_off(1));
    let edges = edges(0x00, false, 16, 0);
    by_hand.extend(edges.into_iter().map(|(c, high)| level(c, high)));
    let mut bus = run_on::<BenchMachine>("a byte by the port", &by_hand);
    assert_eq!(wakes(&mut bus), [152]);

    let mut ops = on([16, 100], [1, 1]);
    ops.push(W(0, UART0 + TDR, 0xFF));
    let mut bus = run_on::<BenchMachine>("a false start", &ops);
    assert_eq!(wakes(&mut bus).len(), 2);
}

/// Bytes both ways, their reads, and a line that firmware toggles allocate nothing once warm (coding-guidelines.md,
/// "Runtime hygiene").
#[test]
fn a_warmed_exchange_allocates_nothing() {
    let mut bus = run_on::<BenchMachine>("the setup", &on([16; 2], [3, 3]));
    let mut exchange = |from: u64| {
        for c in (from..from + 1_000).step_by(50) {
            for uart in [UART0, UART1] {
                write(&mut bus, c, uart + TDR, 0x4D).expect("a register");
                read(&mut bus, c, uart + RDR).expect("a register");
                read(&mut bus, c, uart + SR).expect("a register");
            }
        }
    };
    exchange(0);
    assert_eq!(allocations(|| exchange(1_000)), 0);
    let received = events(&bus);
    assert!(received[14] > 5 && received[15] > 5, "{received:?}");
}
