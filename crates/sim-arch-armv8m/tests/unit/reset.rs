//! `Armv8m::reset`: `TakeReset()` [DDI0553 rB.z §E2.1.402 p.2080-2081], each value cited.

use sim::Translate as _;
use sim::memory::{Bus, Transfer, Width};
use sim::time::CycleCount;
use sim_arch_armv8m::{Armv8m, Armv8mState, Exception, ExecutionState, StackLimits};

use crate::{CODE, RAM, RAM_SIZE, chip, raised, step, sync};

/// A vector table at `CODE`: `SP_main` `0x2000_8003`, the reset vector `start`; then `code` from `CODE + 8` on.
fn space(start: u32, code: &[u16]) -> Bus<crate::Memories> {
    let mut bytes: Vec<u8> = [0x2000_8003, start]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    bytes.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    chip(bytes)
}

/// `Armv8m::reset` of a value of the architecture that holds `state`, from `code` with the vector table at `vtor`,
/// halting debug as `state` holds it, the debugger's; `state` becomes the state after it.
fn reset(state: &mut Armv8mState, code: &Bus<crate::Memories>, vtor: u32) {
    let mut arch = crate::arch();
    *arch.state_mut() = *state;
    arch.reset(code, vtor, state.halting_debug == 1);
    *state = *arch.state();
}

/// `SysTick` as a program leaves it: every bit of its control set, its reload, and its count not 0.
fn used_systick() -> sim_arch_armv8m::SysTick {
    let mut arch = crate::arch();
    for (addr, value) in [(0xE000_E014, 0x5A), (0xE000_E010, 0b111)] {
        let word = Transfer::new(addr, Width::W32).expect("an aligned word");
        let stored = Armv8m::write_own(arch.state_mut(), word, value, CycleCount::ZERO);
        stored.expect("a built register");
    }
    arch.spent(CycleCount::new(100));
    arch.state().systick
}

/// A state with every field 0x5A, as a run leaves it, and halting debug enabled.
fn used() -> Armv8mState {
    let w = 0x5A;
    let mut state = Armv8mState {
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
        limits: StackLimits::default(),
        exclusive: w,
        event: w,
        execution_state: w,
        exception: w,
        derived: w,
        halting_debug: 1,
        pc: 0x1234,
        ret: w,
        active: w,
        pending: w,
        cfsr: w,
        hfsr: w,
        bfar: w,
        shpr: [w; 3],
        priority_mask: w,
        shcsr: w,
        vtor: w,
        interrupts: sim_arch_armv8m::Interrupts::default(),
        systick: used_systick(),
        wfe: w,
        fp: sim_arch_armv8m::FpState::default(),
    };
    state.limits.set_msplim(w);
    state.limits.set_psplim(w);
    state
}

/// `SP_main` from vector word 0 with bits 1:0 clear [DDI0553 rB.z §E2.1.12 p.1931]; the pc from word 1 with bit 0
/// clear, EPSR.T its bit 0 (lines 49-64); LR all ones and ITSTATE 0 (lines 13-15); the monitor open and the event
/// register clear (lines 33-34); the limits 0 (lines 40-42); not halted, not locked up (lines 23-24); CONTROL,
/// the masks, IPSR 0 (`ResetRegs`). R0 to R12, PSP, and the flags are UNKNOWN (lines 36-37, 62; §D1.2.4 p.1463):
/// the simulator's choice is 0. Halting debug stays: a warm reset leaves `DHCSR.C_DEBUGEN` [§D1.2.39 p.1537].
#[test]
fn reset_takes_the_stack_and_the_entry_from_the_vector_table() {
    let mut state = used();
    reset(&mut state, &space(CODE + 9, &[]), CODE);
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
        // VTOR the reset's TBLOFF; no exception active or pending, the fault status registers, the priorities, and
        // the enables 0: lines 31-32, and `ResetRegs` (line 12).
        vtor: CODE,
        priority_mask: 0xF0F0_F0F0, // the 4 priority bits of the test's configuration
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
    reset(&mut state, &space(CODE + 9, &[]), CODE + 0x7F);
    assert_eq!(state.pc, CODE + 8);
}

/// A reset vector with bit 0 clear sets EPSR.T 0, and the first instruction raises INVSTATE
/// [DDI0553 rB.z §B3.5.2 p.75].
#[test]
fn a_reset_vector_with_bit_0_clear_gives_t_0_and_inv_state() {
    let mut core = crate::core(&[0]);
    *core.bus_mut() = space(CODE + 8, &[0x2001]);
    let bus = core.bus().clone();
    core.core.arch_mut().reset(&bus, CODE, true);
    assert_eq!((core.state().pc, core.state().t), (CODE + 8, 0));
    assert_eq!(step(&mut core), sync(&core));
    assert!(raised(&core, Exception::InvState));
    assert_eq!(core.state().pc, CODE + 8);
}

/// A vector read that faults locks the PE up (lines 51-53), its pc 0xEFFFFFFE [DDI0553 rB.z §B3.33 p.146 RMBTM].
#[test]
fn a_faulting_vector_read_locks_up() {
    let mut state = used();
    reset(&mut state, &space(CODE + 9, &[]), RAM + RAM_SIZE);
    assert_eq!(state.execution_state, u32::from(ExecutionState::Lockup));
    assert_eq!(state.pc, 0xEFFF_FFFE);
}
