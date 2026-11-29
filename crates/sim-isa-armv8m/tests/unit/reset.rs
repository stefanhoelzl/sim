//! `Armv8m::reset`: `TakeReset()` [DDI0553 rB.z §E2.1.402 p.2080-2081], each value cited.

use sim::RunEnd;
use sim::memory::{Access, AddressSpace, AddressSpaceBuilder};
use sim_isa_armv8m::{Armv8m, Armv8mState, Exception, ExecutionState};

use crate::{CODE, RAM, RAM_SIZE, raised, step};

/// A vector table at `CODE`: `SP_main` `0x2000_8003`, the reset vector `start`; then `code` from `CODE + 8` on.
fn space(start: u32, code: &[u16]) -> AddressSpace {
    let mut bytes: Vec<u8> = [0x2000_8003, start]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    bytes.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, vec![0; RAM_SIZE as usize]))
        .unwrap();
    builder.build()
}

/// A state with every field 0x5A, as a run leaves it, and halting debug enabled.
fn used() -> Armv8mState {
    let w = 0x5A;
    Armv8mState {
        r: [w; 13],
        sp: w,
        other_sp: w,
        lr: w,
        n: w,
        z: w,
        c: w,
        v: w,
        q: w,
        ge: w,
        itstate: w,
        t: w,
        ipsr: w,
        primask: w,
        basepri: w,
        faultmask: w,
        control: w,
        msplim: w,
        psplim: w,
        exclusive: w,
        event: w,
        execution_state: w,
        exception: w,
        halting_debug: 1,
        pc: 0x1234,
    }
}

/// `SP_main` from vector word 0 with bits 1:0 clear [DDI0553 rB.z §E2.1.12 p.1931]; the pc from word 1 with bit 0
/// clear, EPSR.T its bit 0 (lines 49-64); LR all ones and ITSTATE 0 (lines 13-15); the monitor open and the event
/// register clear (lines 33-34); the limits 0 (lines 40-42); not halted, not locked up (lines 23-24); CONTROL,
/// the masks, IPSR 0 (`ResetRegs`). R0 to R12, PSP, and the flags are UNKNOWN (lines 36-37, 62; §D1.2.4 p.1463):
/// the simulator's choice is 0. Halting debug stays: a warm reset leaves `DHCSR.C_DEBUGEN` [§D1.2.39 p.1537].
#[test]
fn reset_takes_the_stack_and_the_entry_from_the_vector_table() {
    let mut state = used();
    Armv8m::reset(&mut state, &space(CODE + 9, &[]), CODE);
    assert_eq!((state.pc, state.t), (CODE + 8, 1));
    assert_eq!((state.sp, state.lr), (0x2000_8000, u32::MAX));
    let zeros = Armv8mState {
        pc: state.pc,
        t: state.t,
        sp: state.sp,
        lr: state.lr,
        execution_state: state.execution_state,
        exception: state.exception,
        halting_debug: state.halting_debug,
        ..Armv8mState::default()
    };
    assert_eq!(state, zeros);
    assert_eq!(state.execution_state, u32::from(ExecutionState::Running));
    assert_eq!(state.exception, u32::from(Exception::None));
    assert_eq!(state.halting_debug, 1);
}

/// `Vector[]` uses only VTOR.TBLOFF, bits 31:7 [DDI0553 rB.z §E2.1.426 p.2091 line 7].
#[test]
fn reset_uses_only_the_tbloff_bits_of_vtor() {
    let mut state = used();
    Armv8m::reset(&mut state, &space(CODE + 9, &[]), CODE + 0x7F);
    assert_eq!(state.pc, CODE + 8);
}

/// A reset vector with bit 0 clear sets EPSR.T 0, and the first instruction raises INVSTATE
/// [DDI0553 rB.z §B3.5.2 p.75].
#[test]
fn a_reset_vector_with_bit_0_clear_gives_t_0_and_inv_state() {
    let mut core = crate::core(&[0]);
    core.address_space = space(CODE + 8, &[0x2001]);
    Armv8m::reset(&mut core.state, &core.address_space, CODE);
    assert_eq!((core.state.pc, core.state.t), (CODE + 8, 0));
    assert_eq!(step(&mut core), RunEnd::Sync);
    assert!(raised(&core, Exception::InvState));
    assert_eq!(core.state.pc, CODE + 8);
}

/// A vector read that faults locks the PE up (lines 51-53), its pc 0xEFFFFFFE [DDI0553 rB.z §B3.33 p.146 RMBTM].
#[test]
fn a_faulting_vector_read_locks_up() {
    let mut state = used();
    Armv8m::reset(&mut state, &space(CODE + 9, &[]), RAM + RAM_SIZE);
    assert_eq!(state.execution_state, u32::from(ExecutionState::Lockup));
    assert_eq!(state.pc, 0xEFFF_FFFE);
}
