//! Decoder/translator properties: every 16-bit and 32-bit encoding, at every IT position, either translates
//! into a well-formed block or is classified UNDEFINED, without panicking; the translated instruction runs on the
//! evaluator, and the optimized block behaves like the unoptimized one.

use proptest::prelude::*;
use sim_isa_thumb::{ItState, Trap};

use crate::cpu::{Cpu, Outcome, step, translate};

mod fp_native;
mod stack_limit;
mod testfloat;

/// ITSTATE values: outside, first of four, last.
const IT_STATES: [u8; 3] = [0x00, 0x01, 0x08];

/// A CPU with varied register values, data memory around them, and `insn` at the PC.
fn cpu_with(insn: &[u16], it: u8, seed: u32) -> Cpu {
    let mut regs = [0u32; 16];
    for (i, r) in (0u32..).zip(regs.iter_mut()) {
        *r = seed.rotate_left(i * 5) ^ (0x2000_0000 + 0x40 * i);
    }
    regs[13] = 0x2000_8000;
    regs[15] = 0x0800_0100;
    let mut cpu = Cpu::new(regs, 1 << 24 | (seed & 0xF80F_0000));
    cpu.it = it;
    cpu.write_halfwords(regs[15], insn);
    cpu
}

/// Runs one instruction; an UNDEFINED outcome must come from a trap, never from a panic.
fn run_one(insn: &[u16], it: u8, seed: u32) -> Outcome {
    let mut cpu = cpu_with(insn, it, seed);
    step(&mut cpu)
}

#[test]
fn every_16_bit_encoding_translates_and_runs() {
    let mut undefined = 0;
    for hw in 0..=0xE7FFu16 {
        for it in IT_STATES {
            if run_one(&[hw], it, u32::from(hw)) == Outcome::Exception(Trap::Undefined) {
                undefined += 1;
            }
        }
    }
    assert!(undefined > 0 && undefined < 3 * 0xE800 / 4, "{undefined}");
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: crate::cases::cases(20_000),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn every_32_bit_encoding_translates_and_runs(
        hw1 in 0xE800..=0xFFFFu16,
        hw2 in any::<u16>(),
        it in prop::sample::select(IT_STATES.to_vec()),
        seed in any::<u32>(),
    ) {
        run_one(&[hw1, hw2], it, seed);
    }
}

/// Every 32-bit first halfword with second halfwords covering each top nibble and varied fields, at every IT
/// position (translation only; deterministic, unlike the random cases above).
#[test]
fn every_32_bit_first_halfword_translates() {
    const LOW: [u16; 8] = [0x000, 0xFFF, 0x0F0, 0xF0F, 0x5A5, 0xA5A, 0x3C3, 0xC3C];
    for hw1 in 0xE800..=0xFFFFu16 {
        for hw2 in (0..16u16).flat_map(|top| LOW.map(|low| top << 12 | low)) {
            let mut fetch = |a: u32| Some(if a == 0 { hw1 } else { hw2 });
            for it in IT_STATES {
                translate(&mut fetch, 0, ItState::new(it), 1).expect("translates");
            }
        }
    }
}
