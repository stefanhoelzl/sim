//! Leaving Debug state, `CortexM::resume` [DDI0553 rB.z §B13.6 p.341]: the core runs on from the return address the
//! debugger set, bit 0 ignored; a later BKPT halts it again; the halt and the resume take no time.

use sim::time::{CycleAt, Instant};
use sim_isa_armv8m::{ExecutionState, Stop as Reason};
use sim_model_cortex_m::{NotHalted, Stop};

use crate::{BKPT, ENTRY, FLASH, Flash, at, config, core, core_on};

/// `movs r0, #1` (MOV 1, p.3-30), `bkpt` (the stated 1), `movs r0, #2`, `adds r0, #1` (ADD 1, p.3-31), `bkpt`: the
/// first halt at cycle 2, at ENTRY + 2.
const TWO_HALTS: [u16; 5] = [0x2001, BKPT, 0x2002, 0x3001, BKPT];

fn halted(cycles: u64, pc: u32) -> Stop {
    Stop {
        reason: Reason::Halted,
        pc,
        at: at(cycles),
    }
}

/// Resuming past the BKPT, at ENTRY + 4 (RGGMJ: the return address is the debugger's), runs `movs`, `adds`, and the
/// second BKPT, which halts again (RWKSD): 1 + 1 + 1 = 3 cycles between the halts, the halt and the resume none.
#[test]
fn a_resume_past_a_bkpt_runs_on_to_the_next_halt() {
    let mut core = core(&TWO_HALTS);
    core.run_until(at(100));
    assert_eq!(
        (core.stop(), core.state().pc),
        (Some(halted(2, ENTRY + 2)), ENTRY + 2)
    );
    assert_eq!(core.resume(ENTRY + 4), Ok(()));
    assert_eq!(core.stop(), None);
    assert_eq!(core.state().pc, ENTRY + 4);
    assert_eq!(
        core.state().execution_state,
        u32::from(ExecutionState::Running)
    );
    assert_eq!(core.cycles(), CycleAt::new(2));
    assert_eq!(core.run_until(at(100)), at(100));
    assert_eq!(
        (core.stop(), core.state().pc),
        (Some(halted(5, ENTRY + 8)), ENTRY + 8)
    );
    assert_eq!(core.state().r[0], 3);
}

/// Bit 0 of a return address is RAZ/SBZ and doesn't change EPSR.T [DDI0553 rB.z §B13.6 p.341 RXCCB].
#[test]
fn bit_0_of_the_return_address_is_ignored() {
    let mut core = core(&TWO_HALTS);
    core.run_until(at(100));
    assert_eq!(core.resume((ENTRY + 4) | 1), Ok(()));
    assert_eq!((core.state().pc, core.state().t), (ENTRY + 4, 1));
    core.run_until(at(100));
    assert_eq!(core.stop(), Some(halted(5, ENTRY + 8)));
}

/// Resuming at the BKPT itself halts at it again, one BKPT later.
#[test]
fn a_resume_at_the_bkpt_halts_again() {
    let mut core = core(&TWO_HALTS);
    core.run_until(at(100));
    assert_eq!(core.resume(ENTRY + 2), Ok(()));
    core.run_until(at(100));
    assert_eq!(
        (core.stop(), core.state().pc),
        (Some(halted(3, ENTRY + 2)), ENTRY + 2)
    );
}

/// Only a halted core leaves Debug state: a running core, one stopped by a fault of an exception's frame, and a
/// locked-up one say so and stay as they were.
#[test]
fn a_core_that_is_not_halted_does_not_resume() {
    let mut running = core(&TWO_HALTS);
    assert_eq!(running.resume(ENTRY + 4), Err(NotHalted(None)));
    assert_eq!(running.state().pc, ENTRY);

    // svc #0; bkpt, the stack where nothing answers: the frame's store faults, which stops the core until derived
    // exceptions (synchronous-exceptions.md, "Out"), at the SVC's return address, the next instruction's
    // [DDI0553 rB.z §B3.18 p.105], the SVC's cycle charged and none of the entry's.
    let flash = Flash::table().word(FLASH, 0x1000_0000);
    let mut svc = core_on(flash.code(ENTRY, &[0xDF00, BKPT]), config(FLASH, true));
    svc.run_until(at(100));
    let stop = Some(Stop {
        reason: Reason::Derived,
        pc: ENTRY + 2,
        at: at(1),
    });
    assert_eq!(svc.resume(ENTRY + 2), Err(NotHalted(stop)));
    assert_eq!((svc.stop(), svc.state().pc), (stop, ENTRY + 2));

    let mut locked = core_on(Flash::table(), config(0x1000_0000, true));
    let lockup = Some(Stop {
        reason: Reason::Lockup,
        pc: 0xEFFF_FFFE,
        at: Instant::from_ps(0),
    });
    assert_eq!(locked.resume(FLASH), Err(NotHalted(lockup)));
    assert_eq!(locked.stop(), lockup);
}

#[test]
fn not_halted_says_the_stop() {
    assert_eq!(NotHalted(None).to_string(), "the core isn't halted: None");
}
