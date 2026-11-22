//! The pin rules over arbitrary sequences of `PinAssign` and `PinRelease` (README "Pins" and "The PIO bridge"), against
//! a model of which block holds each pin: the fixed pins never change, a pin has at most one block, each block's
//! GPIOBASE is 16 exactly when it holds a pin of 32 or above, and its pins fit its window.

use crate::bridge::{Call, open, run};
use fw_core::bridge::WriteReg;
use fw_protocol::{Block, GpioBase, Op, OpResult, Pins};
use proptest::prelude::*;

const BLOCKS: [Block; 3] = [Block::Pio0, Block::Pio1, Block::Pio2];

/// An op on up to three pins: assign to a block, or release.
fn op() -> impl Strategy<Value = (Option<usize>, Vec<u8>)> {
    (
        prop::option::of(0..3_usize),
        prop::collection::vec(0..48_u8, 1..4),
    )
}

fn pin_set(ns: &[u8]) -> Pins {
    ns.iter()
        .map(|&n| fw_protocol::Pin::try_from(n).unwrap())
        .collect()
}

/// The model's answer to assigning `ns` to block `b`, and its holdings after.
fn model_assign(held: &mut [u64; 3], b: usize, ns: &[u8]) -> OpResult<'static> {
    let bits = ns.iter().fold(0_u64, |m, &n| m | 1 << n);
    if bits & (1 << 2 | 1 << 3 | 1 << 25) != 0 {
        return OpResult::FixedPin;
    }
    if (0..3).any(|o| o != b && held[o] & bits != 0) {
        return OpResult::PinTaken;
    }
    let after = held[b] | bits;
    if after & 0xFFFF != 0 && after >> 32 != 0 {
        return OpResult::WindowConflict;
    }
    held[b] = after;
    OpResult::GpioBase(if after >> 32 != 0 {
        GpioBase::Gpio16
    } else {
        GpioBase::Gpio0
    })
}

/// The model's holdings after releasing `ns`, and the answer it expects.
fn model_release(held: &mut [u64; 3], ns: &[u8]) -> OpResult<'static> {
    if ns.iter().any(|n| [2, 3, 25].contains(n)) {
        return OpResult::FixedPin;
    }
    let bits = ns.iter().fold(0_u64, |m, &n| m | 1 << n);
    for h in held.iter_mut() {
        *h &= !bits;
    }
    OpResult::Done
}

/// The last value written to the `GPIOBASE` of `block`, 0 if none.
fn last_base(calls: &[Call], block: Block) -> u32 {
    let last = calls.iter().rev().find_map(|call| match call {
        Call::Write(WriteReg::PioGpioBase(written), value) if *written == block => Some(*value),
        _ => None,
    });
    last.unwrap_or(0)
}

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: proptest::test_runner::RngSeed::Fixed(1), cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn the_pin_ops_follow_the_model_of_holdings_and_windows(ops in prop::collection::vec(op(), 1..20)) {
        let (mut bridge, mut fake, mut tx) = open();
        let mut held = [0_u64; 3];
        for (block, ns) in ops {
            let (op, expected) = match block {
                Some(b) => (Op::PinAssign { pins: pin_set(&ns), block: BLOCKS[b] }, model_assign(&mut held, b, &ns)),
                None => (Op::PinRelease { pins: pin_set(&ns) }, model_release(&mut held, &ns)),
            };
            prop_assert_eq!(run(&mut bridge, &mut fake, &mut tx, op), expected);
        }
        for call in &fake.calls {
            if let Call::Pad(n, _) | Call::Funcsel(n, _) = call {
                prop_assert!(![2, 3, 25].contains(n), "a fixed pin changed");
            }
        }
        for (b, block) in BLOCKS.into_iter().enumerate() {
            let base = if held[b] >> 32 == 0 { 0 } else { 16 };
            prop_assert_eq!(last_base(&fake.calls, block), base, "GPIOBASE of {:?}", block);
        }
    }
}
