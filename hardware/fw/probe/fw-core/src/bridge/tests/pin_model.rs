//! The pin ops against a model of which block holds each pin (README "Pins" and "The PIO bridge"): the fixed pins never
//! change, a pin has at most one block, a block's pins fit its window, and its GPIOBASE is 16 exactly when it holds a
//! pin of 32 or above. One op from empty, two ops over the pin classes, named scenarios, and long histories over a
//! covering of every pair of op slots.

use super::cover::{hash, pairs};
use super::fake::{Clock, Event};
use super::{Rig, pins};
use crate::bridge::WriteReg;
use fw_protocol::{Block, GpioBase, Op, OpResult};
use std::vec::Vec;

const BLOCKS: [Block; 3] = [Block::Pio0, Block::Pio1, Block::Pio2];
const FIXED: [u8; 3] = [2, 3, 25];

/// An op of the cases: assign `pins` to the block of that index, or release them.
#[derive(Debug, Clone)]
enum PinOp {
    Assign(usize, Vec<u8>),
    Release(Vec<u8>),
}

use PinOp::{Assign, Release};

impl PinOp {
    fn pins(&self) -> &[u8] {
        match self {
            Assign(_, ns) | Release(ns) => ns,
        }
    }

    fn wire(&self) -> Op<'static> {
        match self {
            Assign(b, ns) => Op::PinAssign {
                pins: pins(ns),
                block: BLOCKS[*b],
            },
            Release(ns) => Op::PinRelease { pins: pins(ns) },
        }
    }
}

/// The pins each block holds, one bit per pin.
#[derive(Debug, Default)]
struct Model([u64; 3]);

impl Model {
    fn answer(&mut self, op: &PinOp) -> OpResult<'static> {
        let bits = op.pins().iter().fold(0_u64, |m, &n| m | 1 << n);
        if op.pins().iter().any(|n| FIXED.contains(n)) {
            return OpResult::FixedPin;
        }
        match op {
            Assign(b, _) => self.assign(*b, bits),
            Release(_) => {
                self.0.iter_mut().for_each(|held| *held &= !bits);
                OpResult::Done
            }
        }
    }

    fn assign(&mut self, b: usize, bits: u64) -> OpResult<'static> {
        if (0..3).any(|other| other != b && self.0[other] & bits != 0) {
            return OpResult::PinTaken;
        }
        let after = self.0[b] | bits;
        if after & 0xFFFF != 0 && after >> 32 != 0 {
            return OpResult::WindowConflict;
        }
        self.0[b] = after;
        OpResult::GpioBase(if after >> 32 == 0 {
            GpioBase::Gpio0
        } else {
            GpioBase::Gpio16
        })
    }

    fn base(&self, b: usize) -> u32 {
        if self.0[b] >> 32 == 0 { 0 } else { 16 }
    }
}

/// The answers to `ops` on a fresh session, each checked against the model, and after them no pad or function write
/// to a fixed pin and each block's last GPIOBASE write as the model's holdings give it (0 if none).
fn check(ops: &[PinOp]) -> Vec<OpResult<'static>> {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let mut model = Model::default();
    let mut answers = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let expected = model.answer(op);
        assert_eq!(rig.one(op.wire()), expected, "op {i} of {ops:?}");
        answers.push(expected);
    }
    let events = rig.hw.take();
    let fixed_changed = events
        .iter()
        .any(|e| matches!(e, Event::Pad(n, _) | Event::Funcsel(n, _) if FIXED.contains(n)));
    assert!(!fixed_changed, "a fixed pin changed in {ops:?}");
    for (b, block) in BLOCKS.into_iter().enumerate() {
        let last = events.iter().rev().find_map(|e| match e {
            Event::Write(WriteReg::PioGpioBase(written), value) if *written == block => {
                Some(*value)
            }
            _ => None,
        });
        assert_eq!(
            last.unwrap_or(0),
            model.base(b),
            "GPIOBASE of {block:?} after {ops:?}"
        );
    }
    answers
}

/// A pin of each class at both ends: low (below 16), middle (16 to 31), and high (32 and above), and the fixed pins.
const EDGE_PINS: [u8; 9] = [0, 15, 16, 31, 32, 47, 2, 3, 25];

#[test]
fn one_assign_from_empty_follows_the_model_for_each_block_and_edge_pin() {
    for b in 0..3 {
        for n in EDGE_PINS {
            check(&[Assign(b, std::vec![n])]);
        }
    }
}

#[test]
fn one_release_from_empty_follows_the_model_for_each_edge_pin() {
    for n in EDGE_PINS {
        check(&[Release(std::vec![n])]);
    }
}

/// Pio0 holds a low, a middle, or a high pin; then `second` with each edge pin of the free classes.
fn after_one_held(second: impl Fn(u8) -> PinOp) {
    for first in [0, 16, 47] {
        for n in [0, 15, 16, 31, 32, 47] {
            check(&[Assign(0, std::vec![first]), second(n)]);
        }
    }
}

#[test]
fn a_second_assign_to_the_same_block_follows_the_model_over_the_pin_classes() {
    after_one_held(|n| Assign(0, std::vec![n]));
}

#[test]
fn a_second_assign_to_another_block_follows_the_model_over_the_pin_classes() {
    after_one_held(|n| Assign(1, std::vec![n]));
}

#[test]
fn a_release_after_an_assign_follows_the_model_over_the_pin_classes() {
    after_one_held(|n| Release(std::vec![n]));
}

#[test]
fn an_assign_with_a_fixed_pin_holds_none_of_its_pins() {
    let answers = check(&[Assign(0, std::vec![6, 25]), Assign(1, std::vec![6])]);
    assert_eq!(
        answers,
        [OpResult::FixedPin, OpResult::GpioBase(GpioBase::Gpio0)]
    );
}

#[test]
fn a_release_with_a_fixed_pin_frees_none_of_its_pins() {
    let answers = check(&[
        Assign(0, std::vec![6]),
        Release(std::vec![6, 25]),
        Assign(1, std::vec![6]),
    ]);
    assert_eq!(answers[1..], [OpResult::FixedPin, OpResult::PinTaken]);
}

#[test]
fn an_assign_across_the_windows_holds_none_of_its_pins() {
    let answers = check(&[Assign(0, std::vec![15, 32]), Assign(1, std::vec![15])]);
    assert_eq!(
        answers,
        [
            OpResult::WindowConflict,
            OpResult::GpioBase(GpioBase::Gpio0)
        ]
    );
}

#[test]
fn an_assign_with_a_taken_pin_holds_none_of_its_pins() {
    let answers = check(&[
        Assign(0, std::vec![6]),
        Assign(1, std::vec![6, 7]),
        Assign(2, std::vec![7]),
    ]);
    assert_eq!(
        answers[1..],
        [OpResult::PinTaken, OpResult::GpioBase(GpioBase::Gpio0)]
    );
}

#[test]
fn a_release_frees_its_own_pins_and_no_neighbor() {
    let answers = check(&[
        Assign(0, std::vec![15, 16, 17]),
        Release(std::vec![16]),
        Assign(1, std::vec![15]),
        Assign(1, std::vec![17]),
        Assign(1, std::vec![16]),
    ]);
    assert_eq!(
        answers[2..],
        [
            OpResult::PinTaken,
            OpResult::PinTaken,
            OpResult::GpioBase(GpioBase::Gpio0)
        ]
    );
}

#[test]
fn the_gpiobase_returns_to_0_when_the_last_pin_of_32_or_above_goes() {
    let answers = check(&[
        Assign(0, std::vec![31, 47]),
        Release(std::vec![47]),
        Assign(0, std::vec![0]),
    ]);
    assert_eq!(answers[2], OpResult::GpioBase(GpioBase::Gpio0));
}

#[test]
fn one_release_frees_the_pins_of_every_block() {
    check(&[
        Assign(0, std::vec![4]),
        Assign(1, std::vec![20]),
        Assign(2, std::vec![40]),
        Release(std::vec![4, 20, 40]),
        Assign(2, std::vec![4, 20]),
    ]);
}

/// The pins of each class: fixed, low, middle, high.
fn class(c: usize) -> Vec<u8> {
    let range = [0..48, 0..16, 16..32, 32..48][c].clone();
    range.filter(|n| (c == 0) == FIXED.contains(n)).collect()
}

/// The op slots of a long history.
const SLOTS: usize = 19;

/// The histories of the rows `rows` of the covering of every pair of op slots, each slot one of 16 values: an assign
/// to one of three blocks or a release, on one pin of one of four classes, the pin from the hash of its row and slot.
fn histories(rows: core::ops::Range<usize>) {
    let classes: Vec<Vec<u8>> = (0..4).map(class).collect();
    for (r, row) in pairs(&[16; SLOTS])
        .into_iter()
        .enumerate()
        .skip(rows.start)
        .take(rows.len())
    {
        let ops: Vec<PinOp> = row
            .iter()
            .enumerate()
            .map(|(slot, &v)| {
                let pins = &classes[v % 4];
                let pick = hash(&[0x9175, r as u64, slot as u64]) % pins.len() as u64;
                let pick = usize::try_from(pick).expect("the pick fits a usize");
                let n = std::vec![pins[pick]];
                if v / 4 == 3 {
                    Release(n)
                } else {
                    Assign(v / 4, n)
                }
            })
            .collect();
        check(&ops);
    }
}

#[test]
fn long_histories_follow_the_model_over_rows_0_to_89() {
    histories(0..90);
}

#[test]
fn long_histories_follow_the_model_over_rows_90_to_179() {
    histories(90..180);
}

#[test]
fn long_histories_follow_the_model_over_rows_180_to_269() {
    histories(180..270);
}

#[test]
fn long_histories_follow_the_model_over_rows_270_to_360() {
    histories(270..361);
}
