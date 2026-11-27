//! BKPT on the translator (specs/planned/handler-tier/benchmark-instructions.md, "Public API"): the run ends with
//! `RunEnd::Breakpoint` at its address, and the core resolves it as the interpreter's lowering does: a halt with
//! halting debug enabled [DDI0553 rB.z §B13.4.4 p.334], else `DebugEvent` [DDI0553 rB.z §B13.4.1 p.322 RDVCR]. BKPT
//! is unconditional [DDI0553 rB.z §C2.4.25 p.579]. Cycles from the M4 table (costs.rs): MOV, ADD, IT, and BKPT 1
//! each.

use sim::memory::{Access, AddressSpaceBuilder};
use sim::time::{CycleAt, Freq, Instant};
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mSlot as S, Exception, ExecutionState};

use crate::{CortexM, CortexMConfig, Stop, StopReason};

const FLASH: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;
/// The reset handler: right after the two words of the vector table.
const ENTRY: u32 = FLASH + 8;
/// `BKPT #0`.
const BKPT: u16 = 0xBE00;

/// The instant of the edge of cycle `n` at 160 MHz: 6 250 ps a cycle.
const fn at(n: u64) -> Instant {
    Instant::from_ps(n * 6_250)
}

/// A core on the translator with `code` at `ENTRY`, halting debug as given.
fn core(code: &[u16], halting_debug: bool) -> CortexM<Translator<Armv8m>> {
    let mut flash: Vec<u8> = [RAM + 0x400, ENTRY | 1]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    flash.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    flash.resize(0x1000, 0);
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(FLASH, Access::ReadOnly, flash)
        .and_then(|b| b.region(RAM, Access::ReadWrite, vec![0; 0x800]))
        .unwrap();
    let config = CortexMConfig {
        clock: Freq::from_hz(160_000_000).unwrap(),
        vtor: FLASH,
        halting_debug,
    };
    CortexM::new(config, builder.build(), Translator::new().unwrap())
}

/// `movs r0, #1`, `bkpt`, `movs r0, #2`, `adds r0, #1`, `bkpt`.
const TWO_HALTS: [u16; 5] = [0x2001, BKPT, 0x2002, 0x3001, BKPT];

/// A halt at the edge of cycle `cycles`.
const fn halted(cycles: u64) -> Stop {
    Stop {
        reason: StopReason::Halted,
        at: at(cycles),
    }
}

/// With halting debug the core halts at the BKPT, its cycle charged; a resume past it runs on to the next.
#[test]
fn a_bkpt_halts_the_core_and_a_resume_runs_on() {
    let mut core = core(&TWO_HALTS, true);
    assert_eq!(core.run_until(at(100)), at(100));
    assert_eq!(
        (core.stop(), core.state().pc()),
        (Some(halted(2)), ENTRY + 2)
    );
    let state = core.state();
    assert_eq!(
        (state[S::ExecutionState], state[S::Exception]),
        (ExecutionState::Halted.into(), Exception::None.into())
    );
    assert_eq!(core.resume(ENTRY + 4), Ok(()));
    core.run_until(at(100));
    assert_eq!(
        (core.stop(), core.state().pc()),
        (Some(halted(5)), ENTRY + 8)
    );
    assert_eq!(core.state()[S::R0], 3);
    assert_eq!(core.cycles(), CycleAt::new(5));
}

/// Without halting debug the BKPT escalates to `DebugEvent`, the core running, stopped at the BKPT.
#[test]
fn a_bkpt_without_halting_debug_raises_a_debug_event() {
    let mut core = core(&TWO_HALTS, false);
    core.run_until(at(100));
    let stop = Some(Stop {
        reason: StopReason::Exception(Exception::DebugEvent),
        at: at(2),
    });
    assert_eq!((core.stop(), core.state().pc()), (stop, ENTRY + 2));
    let execution = core.state()[S::ExecutionState];
    assert_eq!(execution, u32::from(ExecutionState::Running));
}

/// BKPT in an IT block whose condition fails halts all the same: `IT EQ` with Z clear after reset, then `bkpt`.
#[test]
fn a_bkpt_whose_condition_fails_halts() {
    let mut core = core(&[0xBF08, BKPT, BKPT], true);
    core.run_until(at(100));
    assert_eq!(
        (core.stop(), core.state().pc()),
        (Some(halted(2)), ENTRY + 2)
    );
}

/// A run that ends otherwise stops the core with no breakpoint resolved: `UDF #0` [DDI0553 rB.z §C2.4.259 p.971]
/// stops it at the UDF with UNDEFINSTR, halting debug enabled and the core running.
#[test]
fn a_raise_is_no_breakpoint() {
    let mut core = core(&[0x2001, 0xDE00, BKPT], true);
    core.run_until(at(100));
    let reason = core.stop().map(|stop| stop.reason);
    assert_eq!(reason, Some(StopReason::Exception(Exception::UndefInstr)));
    assert_eq!(core.state().pc(), ENTRY + 2);
    let execution = core.state()[S::ExecutionState];
    assert_eq!(execution, u32::from(ExecutionState::Running));
}
