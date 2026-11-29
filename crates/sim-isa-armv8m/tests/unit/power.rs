//! Halting, waiting, and exceptions: WFI, WFE, SEV, BKPT, SVC, UDF, EPSR.T 0, and the coprocessors, each with the
//! sync, the pc, and the ITSTATE of the note's table (armv8m-isa.md, "Halting, waiting, exceptions").

use sim::RunEnd;
use sim_isa_armv8m::{Armv8mSlot as S, CostClass, Exception, ExecutionState};

use crate::{BKPT, CODE, core, cycles, now, raised, run, state_is, step};

const WFI: [&[u16]; 2] = [&[0xBF30], &[0xF3AF, 0x8003]];
const WFE: [&[u16]; 2] = [&[0xBF20], &[0xF3AF, 0x8002]];
const SEV: [&[u16]; 2] = [&[0xBF40], &[0xF3AF, 0x8004]];

fn len(code: &[u16]) -> u32 {
    2 * u32::try_from(code.len()).unwrap()
}

/// WFI suspends execution [DDI0553 rB.z §B2.1.2 p.64]: the core sleeps, and the instruction syncs at the next one.
#[test]
fn wfi_sleeps_and_syncs_at_the_next_instruction() {
    for wfi in WFI {
        let mut core = core(wfi);
        assert_eq!(step(&mut core), RunEnd::Sync);
        assert_eq!(core.state.pc(), CODE + len(wfi));
        assert!(state_is(&core, ExecutionState::Sleeping));
        assert_eq!(now(&core), cycles(CostClass::Wait));
    }
}

/// WFE with the event register clear suspends execution [DDI0553 rB.z §B2.1.1 p.63 RDCMH].
#[test]
fn wfe_with_the_event_clear_sleeps() {
    for wfe in WFE {
        let mut core = core(wfe);
        assert_eq!(step(&mut core), RunEnd::Sync);
        assert_eq!(core.state.pc(), CODE + len(wfe));
        assert!(state_is(&core, ExecutionState::Sleeping));
        assert_eq!(core.state[S::Event], 0);
    }
}

/// WFE with the event register set clears it and completes at once [DDI0553 rB.z §B2.1.1 p.63 RHDXV].
#[test]
fn wfe_with_the_event_set_clears_it_and_runs() {
    for wfe in WFE {
        let mut core = core(wfe);
        core.state[S::Event] = 1;
        assert_eq!(step(&mut core), RunEnd::Sync);
        assert_eq!(core.state.pc(), CODE + len(wfe));
        assert!(state_is(&core, ExecutionState::Running));
        assert_eq!(core.state[S::Event], 0);
    }
}

/// SEV sets the event register (`SendEvent`, a WFE wakeup event [DDI0553 rB.z §B2.1.1 p.63]).
#[test]
fn sev_sets_the_event() {
    for sev in SEV {
        let mut core = core(sev);
        assert_eq!(step(&mut core), RunEnd::Sync);
        assert_eq!(core.state.pc(), CODE + len(sev));
        assert!(state_is(&core, ExecutionState::Running));
        assert_eq!(core.state[S::Event], 1);
        assert_eq!(now(&core), cycles(CostClass::Hint));
    }
}

/// BKPT ends the run at its own address: a BKPT exception's return address is the BKPT [DDI0553 rB.z §B3.18
/// p.105]; the core model halts or escalates (sim-model-cortex-m breakpoints.rs, L9).
#[test]
fn bkpt_ends_the_run_with_a_breakpoint_at_its_own_address() {
    let mut core = core(&[0xBE07]);
    assert_eq!(step(&mut core), RunEnd::Breakpoint { pc: CODE });
    assert_eq!(core.state.pc(), CODE);
    assert!(state_is(&core, ExecutionState::Running));
    assert_eq!(now(&core), cycles(CostClass::Exception));
}

/// BKPT is unconditional, also inside an IT block [DDI0553 rB.z §C2.4.25 p.579]: it halts whatever the condition,
/// and leaves ITSTATE.
#[test]
fn bkpt_is_unconditional_in_an_it_block() {
    let mut core = core(&[0xBF18, BKPT]); // it ne; bkpt
    core.state[S::Z] = 1;
    assert_eq!(run(&mut core, 100_000), RunEnd::Breakpoint { pc: CODE + 2 });
    assert_eq!(core.state.pc(), CODE + 2);
    assert_eq!(core.state[S::ItState], 0x18);
}

/// A wait in an IT block that passes its condition completes normally, so ITSTATE advances
/// [DDI0553 rB.z §C1.3.5 p.464]: `ITT EQ` writes 0x04, and the shift of IT\[4:0\] gives 0x08
/// [DDI0553 rB.z §E2.1.268 p.2034].
#[test]
fn a_wait_in_an_it_block_advances_itstate() {
    let mut core = core(&[0xBF04, 0xBF30, 0xBF00]); // itt eq; wfieq; nopeq
    core.state[S::Z] = 1;
    assert_eq!(run(&mut core, 100_000), RunEnd::Sync);
    assert_eq!(core.state.pc(), CODE + 4);
    assert!(state_is(&core, ExecutionState::Sleeping));
    assert_eq!(core.state[S::ItState], 0x08);
}

/// A wait that fails its condition is a NOP: the run goes on to the BKPT.
#[test]
fn a_wait_that_fails_its_condition_runs_on() {
    let mut core = core(&[0xBF18, 0xBF30, BKPT]); // it ne; wfine; bkpt
    core.state[S::Z] = 1;
    assert_eq!(run(&mut core, 100_000), RunEnd::Breakpoint { pc: CODE + 4 });
    assert_eq!(core.state.pc(), CODE + 4);
    assert!(state_is(&core, ExecutionState::Running));
    assert_eq!(core.state[S::ItState], 0);
    let expected = [CostClass::It, CostClass::Wait, CostClass::Exception].map(cycles);
    assert_eq!(now(&core), expected.iter().sum::<u64>());
}

/// SVC returns to the next instruction and advances ITSTATE [DDI0553 rB.z §C1.3.7 p.465].
#[test]
fn svc_raises_svc_at_the_next_instruction_and_advances_itstate() {
    let mut core = core(&[0xBF04, 0xDF00, 0xBF00]); // itt eq; svceq #0; nopeq
    core.state[S::Z] = 1;
    assert_eq!(run(&mut core, 100_000), RunEnd::Sync);
    assert_eq!(core.state.pc(), CODE + 4);
    assert!(raised(&core, Exception::Svc));
    assert_eq!(core.state[S::ItState], 0x08);
}

/// UDF raises UNDEFINSTR at its own address and leaves ITSTATE (the note's table).
#[test]
fn udf_raises_undef_instr_at_its_own_address_and_keeps_itstate() {
    let mut core = core(&[0xBF04, 0xDE00, 0xBF00]); // itt eq; udfeq #0; nopeq
    core.state[S::Z] = 1;
    assert_eq!(run(&mut core, 100_000), RunEnd::Sync);
    assert_eq!(core.state.pc(), CODE + 2);
    assert!(raised(&core, Exception::UndefInstr));
    assert_eq!(core.state[S::ItState], 0x04);
}

/// An undefined instruction that fails its condition behaves as a NOP [DDI0553 rB.z §C1.3.3 p.463].
#[test]
fn an_undefined_instruction_that_fails_its_condition_is_a_nop() {
    let mut core = core(&[0xBF18, 0xDE00, BKPT]); // it ne; udfne #0; bkpt
    core.state[S::Z] = 1;
    assert_eq!(run(&mut core, 100_000), RunEnd::Breakpoint { pc: CODE + 4 });
    assert_eq!(core.state.pc(), CODE + 4);
    assert!(raised(&core, Exception::None));
}

/// With EPSR.T 0 every instruction raises INVSTATE [DDI0553 rB.z §B3.5.2 p.75], at its own address; the
/// instruction doesn't run.
#[test]
fn an_instruction_under_t_0_raises_inv_state() {
    let mut core = core(&[0x2001]); // movs r0, #1
    core.state[S::T] = 0;
    assert_eq!(step(&mut core), RunEnd::Sync);
    assert_eq!(core.state.pc(), CODE);
    assert!(raised(&core, Exception::InvState));
    assert_eq!(core.state[S::R0], 0);
    assert_eq!(now(&core), cycles(CostClass::Exception));
}

/// An interworking branch to an even address clears EPSR.T [DDI0553 rB.z §C1.4.7 p.471]; the instruction at the
/// target then raises INVSTATE.
#[test]
fn a_branch_to_an_even_address_clears_t_and_the_target_raises_inv_state() {
    let mut core = core(&[0x4700, 0xBF00, 0x2001]); // bx r0; nop; movs r0, #1
    core.state[S::R0] = CODE + 4;
    assert_eq!(run(&mut core, 100_000), RunEnd::Sync);
    assert_eq!(core.state.pc(), CODE + 4);
    assert_eq!(core.state[S::T], 0);
    assert!(raised(&core, Exception::InvState));
    assert_eq!(core.state[S::R0], CODE + 4);
    let expected = [CostClass::Branch, CostClass::Refill, CostClass::Exception].map(cycles);
    assert_eq!(now(&core), expected.iter().sum::<u64>());
}

/// The coprocessors other than CP10 and CP11 are absent and raise NOCP (instruction-set.md §4, the simulator's
/// reading A of the CP-enable check before the extension check [DDI0553 rB.z §E2.1.46 p.1941]).
#[test]
fn a_coprocessor_instruction_raises_no_cp() {
    let encodings = [
        [0xEE00, 0x0010], // mcr p0, 0, r0, c0, c0, 0
        [0xEE02, 0x1303], // cdp p3, 0, c1, c2, c3, 0
    ];
    for encoding in encodings {
        let mut core = core(&encoding);
        assert_eq!(step(&mut core), RunEnd::Sync, "{encoding:x?}");
        assert_eq!(core.state.pc(), CODE, "{encoding:x?}");
        assert!(raised(&core, Exception::NoCp), "{encoding:x?}");
    }
}
