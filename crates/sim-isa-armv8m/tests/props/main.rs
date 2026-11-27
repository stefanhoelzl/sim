//! Property tests of the decoder and the lowering (specs/architecture/testing.md "L0, unit"): one binary, built only
//! in the props profile and not counted for coverage. Every 16-bit pattern, and random 32-bit ones under random
//! ITSTATE, translate to a unit, and the unit runs one instruction to a run end, without a panic.
//!
//! The property test of the ALU and flag semantics is the L1 vector replay: 7 900 integer instructions from random
//! and edge states whose outcomes two oracles agree on (tests/l1).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a fixture that fails to build fails its test"
)]

use proptest::prelude::*;
use sim::memory::{Access, AddressSpaceBuilder};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CoreState, CycleBudget, Executor, Isa};
use sim_engine_interpreter::Interpreter;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mSlot as S, PriorityBits};

const CODE: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;

/// ITSTATE values: outside a block, and inside blocks of each length and position.
const ITSTATES: [u32; 8] = [0x00, 0x08, 0x04, 0x0C, 0x18, 0x14, 0xA2, 0xE1];

/// The core with `hw1`, `hw2` at `CODE` under `itstate`, its registers pointing into the RAM.
fn core(hw1: u16, hw2: u16, itstate: u32) -> Core<Armv8m> {
    let bytes = [hw1, hw2].iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, vec![0; 0x1000]))
        .unwrap();
    let address_space = builder.build();
    let mut state = CoreState::new();
    for slot in [
        S::R0,
        S::R1,
        S::R2,
        S::R3,
        S::R4,
        S::R5,
        S::R6,
        S::R7,
        S::Sp,
        S::Lr,
    ] {
        state[slot] = RAM + 0x800;
    }
    state[S::T] = 1;
    state[S::ItState] = itstate;
    state.set_pc(CODE);
    let priority_bits = PriorityBits::new(4).unwrap();
    Core {
        isa: Armv8m::new(
            Armv8mConfig {
                priority_bits,
                dsp: true,
            },
            |_| Cycles1::ONE,
        )
        .unwrap(),
        state,
        address_space,
        budget: CycleBudget::new(CycleAt::new(1)),
    }
}

/// Translates and runs the instruction: the first fetch is mapped, so the translation succeeds, and the run ends.
fn translate_and_run(hw1: u16, hw2: u16, itstate: u32) {
    let mut core = core(hw1, hw2, itstate);
    let key = Armv8m::translation_key(&core.state);
    core.isa.translate(&core.address_space, key).unwrap();
    Interpreter::new().run(&mut core);
}

#[test]
fn every_16_bit_pattern_decodes_and_runs() {
    for hw1 in 0..=u16::MAX {
        translate_and_run(hw1, 0, 0);
    }
}

proptest! {
    #[test]
    fn random_patterns_decode_and_run(
        hw1 in any::<u16>(),
        hw2 in any::<u16>(),
        itstate in prop::sample::select(ITSTATES.to_vec()),
    ) {
        translate_and_run(hw1 | 0xE800, hw2, itstate);
        translate_and_run(hw1, hw2, itstate);
    }
}
