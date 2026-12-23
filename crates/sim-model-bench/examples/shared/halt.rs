//! The halt on `BKPT` that the benchmark runners `bench` and `profile` decode: the benchmark's triggers and its end.

use sim::memory::Width;
use sim_arch_armv8m::Stop;
use sim_model_cortex_m::{CortexM, CortexMChip, NotHalted};

/// `BKPT #imm8` [DDI0553 rB.z §C2.4.25 p.579]: 0xBE00 | imm8.
const BKPT: u32 = 0xBE00;

/// The immediate of the `BKPT` the core halted at, else `None`: at the stop's pc, the debug return address a debugger
/// learns at a halt.
pub(crate) fn halted_at<M: CortexMChip>(core: &CortexM<M>) -> Option<u32> {
    let pc = core.stop().filter(|stop| stop.reason == Stop::Halted)?.pc;
    match core.bus().fetch(pc, Width::W16) {
        Ok(insn) if insn & 0xFF00 == BKPT => Some(insn & 0xFF),
        _ => None,
    }
}

/// Resumes `core` at the instruction after the `BKPT` it halted at.
///
/// # Errors
/// The core's `NotHalted` as text, if it isn't halted.
pub(crate) fn resume_past<M: CortexMChip>(core: &mut CortexM<M>) -> Result<(), String> {
    let Some(stop) = core.stop() else {
        return Err(NotHalted(None).to_string());
    };
    core.resume(stop.pc + 2).map_err(|e| e.to_string())
}
