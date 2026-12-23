//! Reset through the core: the vector table at `vtor`, halting debug from the config, and a faulting vector read
//! that leaves the core in lockup, stopped at instant 0.

use sim::time::{CycleAt, Instant};
use sim_arch_armv8m::{Exception, ExecutionState, Stop as Reason};
use sim_model_cortex_m::Stop;

use crate::{
    BKPT, ENTRY, FLASH, Flash, HARD_FAULT, STACK, at, config, core, core_on, core_with, handler,
    ram_word, return_address,
};

/// `TakeReset` reads the table at VTOR.TBLOFF, bits 31:7 [DDI0553 rB.z §E2.1.426 p.2091 line 7]: `SP_main` is word 0
/// with bits 1:0 clear [§E2.1.12 p.1931], the pc word 1 with bit 0 clear and EPSR.T its bit 0, LR all ones
/// [§E2.1.402 p.2080-2081 lines 13-15, 49-64]; the PE neither halted nor locked up (lines 23-24).
#[test]
fn reset_reads_the_vector_table_at_vtor() {
    let table = FLASH + 0x80;
    let flash = Flash::new()
        .word(FLASH, 0x2000_1000)
        .word(FLASH + 4, ENTRY | 1)
        .word(table, STACK | 3)
        .word(table + 4, (ENTRY + 0x20) | 1);
    let core = core_on(flash, config(table + 0x40, true));
    let state = core.state();
    assert_eq!(state.pc, ENTRY + 0x20);
    assert_eq!(state.sp, STACK);
    assert_eq!(state.t, 1);
    assert_eq!(state.lr, u32::MAX);
    assert_eq!(state.execution_state, u32::from(ExecutionState::Running));
    assert_eq!(state.exception, u32::from(Exception::None));
    assert_eq!(core.stop(), None);
    assert_eq!(core.cycles(), CycleAt::ZERO);
}

/// The core passes `DHCSR.C_DEBUGEN` from its config to reset (the note's `CortexM::new`).
#[test]
fn halting_debug_follows_the_config() {
    assert_eq!(core_with(&[BKPT], true).state().halting_debug, 1);
    assert_eq!(core_with(&[BKPT], false).state().halting_debug, 0);
}

/// A vector read that faults locks the PE up, its pc 0xEFFFFFFE [DDI0553 rB.z §E2.1.402 p.2081 lines 51-53]
/// [§B3.33 p.146]: the core stops at instant 0 and stays there.
#[test]
fn a_faulting_vector_read_locks_up_at_instant_0() {
    let mut core = core_on(Flash::table(), config(0x1000_0000, true));
    let lockup = Some(Stop {
        reason: Reason::Lockup,
        pc: 0xEFFF_FFFE,
        at: Instant::from_ps(0),
    });
    assert_eq!(core.stop(), lockup);
    assert_eq!(core.state().pc, 0xEFFF_FFFE);
    assert_eq!(
        core.state().execution_state,
        u32::from(ExecutionState::Lockup)
    );
    assert_eq!(core.run_until(at(100)), at(100));
    assert_eq!(core.run_until(Instant::MAX), Instant::MAX);
    assert_eq!(core.stop(), lockup);
    assert_eq!(core.cycles(), CycleAt::ZERO);
}

/// A reset vector with bit 0 clear sets EPSR.T 0 [DDI0553 rB.z §E2.1.402 p.2081 lines 49-64]; the first instruction
/// then raises INVSTATE at its own address [§B3.5.2 p.75], an exception instruction of 1 cycle (the stated choice),
/// which escalates to `HardFault`, `UsageFault` disabled from reset [§E2.1.117 p.1969-1970]: its frame's return address
/// the first instruction's, RETPSR.T 0 [§E2.1.335 p.2061]; the handler's BKPT halts after the entry's 12 cycles and its
/// own 1.
#[test]
fn a_reset_vector_with_bit_0_clear_stops_at_the_first_instruction_with_invstate() {
    let flash = Flash::new()
        .word(FLASH, STACK)
        .word(FLASH + 4, ENTRY)
        .word(FLASH + 4 * HARD_FAULT, handler(HARD_FAULT) | 1)
        .code(handler(HARD_FAULT), &[BKPT])
        .code(ENTRY, &[BKPT]);
    let mut core = core_on(flash, config(FLASH, true));
    assert_eq!(core.state().t, 0);
    assert_eq!(core.run_until(at(100)), at(100));
    assert_eq!(
        core.stop(),
        Some(Stop {
            reason: Reason::Halted,
            pc: handler(HARD_FAULT),
            at: at(14),
        })
    );
    // CFSR.INVSTATE, UFSR bit 1 [§D1.2.270 p.1899]; HFSR.FORCED [§D1.2.123 p.1671].
    assert_eq!((core.state().cfsr, core.state().hfsr), (1 << 17, 1 << 30));
    assert_eq!(return_address(&core, STACK), ENTRY);
    assert_eq!(ram_word(&core, STACK - 0x20 + 0x1C), 0);
}

/// The core's first run starts at the reset handler.
#[test]
fn the_first_instruction_is_the_reset_handler_s() {
    let mut core = core(&[0x2007, BKPT]); // movs r0, #7; bkpt
    core.run_until(at(100));
    assert_eq!(core.state().r[0], 7);
}
