//! The halt on `BKPT` that the benchmark runners `bench` and `profile` decode: the benchmark's triggers and its end.

use sim::memory::{Align, Width};
use sim_model_cortex_m::{CortexM, StopReason};

/// `BKPT #imm8` [DDI0553 rB.z §C2.4.25 p.579]: 0xBE00 | imm8.
const BKPT: u32 = 0xBE00;

/// The immediate of the `BKPT` the core halted at, else `None`.
pub(crate) fn halted_at(core: &CortexM) -> Option<u32> {
    let halted = core
        .stop()
        .is_some_and(|stop| stop.reason == StopReason::Halted);
    let insn = core
        .address_space()
        .read(core.state().pc, Width::W16, Align::Natural);
    match insn {
        Ok(insn) if halted && insn & 0xFF00 == BKPT => Some(insn & 0xFF),
        _ => None,
    }
}
