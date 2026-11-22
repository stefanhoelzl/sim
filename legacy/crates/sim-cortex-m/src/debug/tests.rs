//! Halting debug, debug events and the DCB register transfer on the core bench. The probe's accesses are
//! debugger accesses (`debug_store`, `debug_load`).

use sim_isa_thumb::{Trap, UsageFault};
use sim_periph::{Instant, RunEnd};
use sim_types::{CoreEvent, CoreModel, Freq, RunMode, WaitFor};

use super::*;
use crate::core::cortex_m::exception::FaultStatus;
use crate::core::cortex_m::tests::{
    Bench, PROCESSOR, STACK_TOP, System, VTOR, bench, handler, ipsr, no_fpu, pend_irq, regs, setup,
    setup_with, vectors,
};

const DHCSR: u32 = 0xE000_EDF0;
const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;
const DEMCR: u32 = 0xE000_EDFC;
const DFSR: u32 = 0xE000_ED30;
const HFSR: u32 = 0xE000_ED2C;
const KEY: u32 = 0xA05F_0000;
const S_HALT: u32 = 1 << 17;
const S_REGRDY: u32 = 1 << 16;

/// A core halted by a BKPT with halting debug enabled (a probe attached).
fn halted() -> System {
    let mut sys = setup();
    sys.debug_store(DHCSR, KEY | 1);
    assert_eq!(
        sys.event(CoreEvent::Trap(Trap::Bkpt(0xAB))),
        RunMode::Halted
    );
    sys
}

/// A register read through DCRSR/DCRDR: the transfer completes with the `DCRSR` write (`S_REGRDY` reads 1 at
/// once, debug.md §1.2).
fn read_register(sys: &mut System, regsel: u32) -> u32 {
    sys.debug_store(DCRSR, regsel);
    assert_ne!(
        sys.debug_load(DHCSR) & S_REGRDY,
        0,
        "the transfer completed"
    );
    sys.debug_load(DCRDR)
}

/// A register write through DCRDR/DCRSR.
fn write_register(sys: &mut System, regsel: u32, value: u32) {
    sys.debug_store(DCRDR, value);
    sys.debug_store(DCRSR, 1 << 16 | regsel);
}

#[test]
fn bkpt_without_a_debugger_escalates_to_hardfault_with_debugevt() {
    let mut sys = setup();
    sys.pe(|c| c.regs.r[15] = 0x0800_0200);
    assert_eq!(
        sys.event(CoreEvent::Trap(Trap::Bkpt(0xAB))),
        RunMode::Running
    );
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(
        (sys.load(HFSR), sys.load(DFSR)),
        (1 << 31, 0b10),
        "DEBUGEVT, BKPT"
    );
    assert_eq!(
        sys.memory().word(STACK_TOP - 0x20 + 0x18),
        0x0800_0200,
        "returns to the BKPT"
    );
    assert_eq!(
        sys.event(CoreEvent::Trap(Trap::Bkpt(0))),
        RunMode::LockedUp,
        "a BKPT in HardFault locks up"
    );
}

#[test]
fn bkpt_takes_the_debug_monitor_when_enabled_and_preempting() {
    let mut sys = setup();
    sys.store(DEMCR, 1 << 16);
    sys.store(0xE000_ED20, 0x40);
    sys.event(CoreEvent::Trap(Trap::Bkpt(1)));
    assert_eq!((ipsr(&sys), sys.load(HFSR)), (12, 0));
    assert_eq!(sys.load(DEMCR) >> 17 & 1, 0, "MON_PEND cleared when taken");
    sys.event(CoreEvent::Trap(Trap::Bkpt(2)));
    assert_eq!(ipsr(&sys), 3, "at the monitor's own priority: escalated");
    assert_eq!(sys.load(HFSR), 1 << 31);
}

#[test]
fn bkpt_with_a_debugger_halts_before_the_instruction() {
    let mut sys = halted();
    let pc = regs(&sys).r[15];
    let dhcsr = sys.load(DHCSR);
    assert_eq!(
        dhcsr & 0x000F_FFFF,
        S_HALT | S_REGRDY | 0b11,
        "C_HALT, C_DEBUGEN"
    );
    assert_ne!(
        dhcsr & 1 << 25,
        0,
        "S_RESET_ST after the reset, cleared by the read"
    );
    assert_eq!(sys.load(DHCSR) & 1 << 25, 0);
    assert_eq!(sys.load(DFSR), 0b10, "DFSR.BKPT");
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::Halted,
        "nothing runs"
    );
    pend_irq(&mut sys, 1, 0x40);
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::Halted,
        "halted: nothing to take"
    );
    assert_eq!(
        (regs(&sys).r[15], ipsr(&sys)),
        (pc, 0),
        "no exception taken while halted"
    );
}

/// The DCB is part of the core: a debugger's `DCRSR` write completes the transfer at once, so `S_REGRDY`
/// reads 1 and `DCRDR` holds the register on the next access, with no `on_event` and no time in between
/// (debug.md "Run control"; debug.md §1.2: no latency is architected).
#[test]
fn a_register_transfer_completes_with_the_dcrsr_write() {
    let mut sys = halted();
    sys.pe(|c| c.regs.r[3] = 0x33);
    sys.debug_store(DCRSR, 3);
    assert_eq!(sys.debug_load(DHCSR) & S_REGRDY, S_REGRDY);
    assert_eq!(sys.debug_load(DCRDR), 0x33);
    sys.debug_store(DCRDR, 0x44);
    sys.debug_store(DCRSR, 1 << 16 | 3);
    assert_eq!(regs(&sys).r[3], 0x44, "written at once");
}

/// Debug-checks sweep #10 path 2: the transfer is a handler of the core, booked like any other (it changes the
/// core: `DCRDR` or a guest register), not a change behind the framework's back; outside Debug state the
/// `DCRSR` write is the only handler.
#[test]
fn a_register_transfer_is_booked_as_a_handler_of_the_core() {
    let mut sys = setup();
    let before = sys.booked();
    sys.debug_store(DCRSR, 3);
    assert_eq!(sys.booked() - before, 1, "not halted: the write only");
    let mut sys = halted();
    let before = sys.booked();
    sys.debug_store(DCRSR, 3);
    assert_eq!(sys.booked() - before, 2, "the write and the transfer");
}

#[test]
fn registers_are_read_through_dcrsr_and_dcrdr() {
    let mut sys = halted();
    sys.pe(|c| {
        c.regs.r[3] = 0x33;
        c.regs.set_n(true);
        c.regs.s[2] = 0x4000_0000;
        c.regs.fpscr = 7;
    });
    assert_eq!(read_register(&mut sys, 3), 0x33);
    assert_eq!(read_register(&mut sys, 13), STACK_TOP, "current SP");
    assert_eq!(read_register(&mut sys, 0x10) >> 24, 0x81, "XPSR: N, T");
    assert_eq!(read_register(&mut sys, 0x11), STACK_TOP, "MSP");
    assert_eq!(
        (read_register(&mut sys, 0x21), read_register(&mut sys, 0x42)),
        (7, 0x4000_0000)
    );
    assert_eq!(read_register(&mut sys, 0x13), 0, "reserved");
}

#[test]
fn registers_are_written_through_dcrdr_and_dcrsr() {
    let mut sys = halted();
    write_register(&mut sys, 15, 0x0800_0301);
    write_register(&mut sys, 0x12, 0x2000_3003);
    write_register(&mut sys, 0x14, 0x0201_0001);
    write_register(&mut sys, 0x1E, 0x2000_0107);
    write_register(&mut sys, 0x1F, 0x2000_0207);
    write_register(&mut sys, 0x10, 0x2100_0000);
    write_register(&mut sys, 0x40, 9);
    write_register(&mut sys, 0x21, 3);
    write_register(&mut sys, 0x13, 1);
    write_register(&mut sys, 13, 0x2000_7FF2);
    write_register(&mut sys, 14, 0xFFFF_FFFF);
    write_register(&mut sys, 0x11, 0x2000_7F00);
    let s = regs(&sys);
    assert_eq!(
        (s.r[15], s.t, s.r[14]),
        (0x0800_0300, 1, 0xFFFF_FFFF),
        "bit 0 ignored"
    );
    assert_eq!(
        (
            s.masks().primask,
            s.masks().basepri,
            s.masks().faultmask,
            s.control()
        ),
        (true, 0, true, 2),
        "SPSEL set"
    );
    assert_eq!(
        (s.r[13], s.sp_inactive),
        (0x2000_7FF0, 0x2000_7F00),
        "the PSP is current, MSP banked"
    );
    assert_eq!(
        (s.msplim(), s.psplim(), s.c, s.n()),
        (0x2000_0100, 0x2000_0200, 1, 0)
    );
    assert_eq!((s.s[0], s.fpscr), (9, 3));
    assert_eq!(read_register(&mut sys, 0x14), 0x0201_0001);
    assert_eq!(read_register(&mut sys, 0x12), 0x2000_7FF0);
    assert_eq!(
        (read_register(&mut sys, 0x1E), read_register(&mut sys, 0x1F)),
        (0x2000_0100, 0x2000_0200)
    );
}

#[test]
fn a_core_without_fpu_has_no_fp_registers_to_transfer() {
    let mut sys = setup_with(no_fpu(), 48);
    sys.debug_store(DHCSR, KEY | 1 | 1 << 1);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Halted);
    write_register(&mut sys, 0x40, 9);
    write_register(&mut sys, 0x21, 9);
    write_register(&mut sys, 0x14, 0x0400_0000);
    assert_eq!(
        (read_register(&mut sys, 0x40), read_register(&mut sys, 0x21)),
        (0, 0)
    );
    assert_eq!(regs(&sys).control(), 0, "no FPCA");
}

#[test]
fn a_limit_write_through_dcrsr_sets_the_sticky_bit_and_the_limit_of_the_active_stack() {
    let mut sys = halted();
    let config = |sys: &System| sys.core().translation_config(sys.regs());
    write_register(&mut sys, 0x1F, 0x2000_0200);
    assert!(config(&sys).stack_limits, "PSPLIM, not the active stack");
    assert_eq!((regs(&sys).psplim(), regs(&sys).splim()), (0x2000_0200, 0));
    write_register(&mut sys, 0x1E, 0x2000_0107);
    assert_eq!(
        (regs(&sys).msplim(), regs(&sys).splim()),
        (0x2000_0100, 0x2000_0100),
        "MSPLIM, the active stack; bits [2:0] RES0"
    );
    write_register(&mut sys, 0x14, 0x0200_0000);
    assert_eq!(regs(&sys).splim(), 0x2000_0200, "CONTROL.SPSEL selects PSP");
    write_register(&mut sys, 0x1F, 0);
    assert_eq!(regs(&sys).splim(), 0);
    assert!(config(&sys).stack_limits, "sticky");
}

#[test]
fn a_zero_limit_write_through_dcrsr_does_not_set_the_sticky_bit() {
    let mut sys = halted();
    write_register(&mut sys, 0x1E, 0x7);
    write_register(&mut sys, 0x1F, 0);
    assert!(!sys.core().translation_config(sys.regs()).stack_limits);
}

#[test]
fn dcrsr_writes_outside_debug_state_are_ignored() {
    let mut sys = setup();
    sys.debug_store(DHCSR, KEY | 1);
    sys.store(DCRDR, 0x1234);
    sys.debug_store(DCRSR, 1 << 16);
    assert_eq!(regs(&sys).r[0], 0);
    assert_eq!(sys.load(DCRDR), 0x1234, "DCRDR is a message buffer too");
}

/// `DCRSR` is debugger-only: software writes do nothing, also in Debug state (debug.md §1.2).
#[test]
fn software_cannot_transfer_registers() {
    let mut sys = halted();
    sys.store(DCRDR, 0x55);
    sys.store(DCRSR, 1 << 16);
    assert_eq!(regs(&sys).r[0], 0, "no write transfer");
    sys.pe(|c| c.regs.r[1] = 7);
    sys.store(DCRSR, 1);
    assert_eq!(sys.load(DCRDR), 0x55, "no read transfer");
}

/// `C_DEBUGEN` is debugger read/write: software writes leave it alone; the other control bits are software
/// writable (debug.md §1.1).
#[test]
fn software_cannot_enable_halting_debug() {
    let mut sys = setup();
    sys.store(DHCSR, KEY | 0b1011);
    assert_eq!(sys.load(DHCSR) & 0b1011, 0b1010, "C_DEBUGEN stays 0");
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Running, "no halt");
    sys.debug_store(DHCSR, KEY | 1);
    sys.store(DHCSR, KEY | 0b10);
    assert_eq!(
        sys.load(DHCSR) & 0b11,
        0b11,
        "a software write cannot clear it either"
    );
    assert_eq!(
        sys.event(CoreEvent::Ran),
        RunMode::Halted,
        "software halt request"
    );
}

#[test]
fn clearing_c_halt_resumes_and_sets_restart() {
    let mut sys = halted();
    sys.debug_store(DHCSR, KEY | 1);
    assert_eq!(
        sys.load(DHCSR) & (S_HALT | 1 << 26 | 0b10),
        1 << 26,
        "S_RESTART_ST, running"
    );
    assert_eq!(sys.load(DHCSR) & 1 << 26, 0, "cleared by the read");
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Running, "no step");
}

/// Every exit from Debug state counts (the resume token, debug.md "Run control"); a `C_HALT` write outside Debug
/// state and instructions running do not.
#[test]
fn leaving_debug_state_counts_a_restart() {
    use sim_periph::Cpu;
    let mut sys = halted();
    let before = sys.core().debug_restarts();
    sys.debug_store(DHCSR, KEY | 1);
    assert_eq!(sys.core().debug_restarts(), before.wrapping_add(1));
    sys.event(CoreEvent::Ran);
    sys.debug_store(DHCSR, KEY | 1);
    assert_eq!(
        sys.core().debug_restarts(),
        before.wrapping_add(1),
        "not halted"
    );
}

/// Resets keep the count of Debug-state exits (the machine compares it with the count it saw run instructions,
/// debug.md "Breakpoints"); a Warm reset keeps the breakpoint set, a power-on clears it with the comparators.
#[test]
fn resets_keep_the_restart_count_and_a_power_on_clears_the_breakpoint_set() {
    use sim_periph::Cpu;
    let mut sys = halted();
    sys.debug_store(DHCSR, KEY | 1);
    breakpoint(&mut sys, 0x0800_0100);
    let count = sys.core().debug_restarts();
    sys.reset_system();
    assert_eq!(sys.core().debug_restarts(), count, "Warm reset");
    assert_eq!(
        sys.core().breakpoints().collect::<Vec<_>>(),
        [0x0800_0100],
        "Warm reset"
    );
    sys.cycle_power();
    assert_eq!(sys.core().debug_restarts(), count, "Cold reset");
    assert_eq!(sys.core().breakpoints().count(), 0, "Cold reset");
}

#[test]
fn a_halt_request_halts_at_the_next_exit_also_from_sleep() {
    let mut sys = setup();
    assert_eq!(
        sys.event(CoreEvent::Wait(WaitFor::Interrupt)),
        RunMode::Sleeping(WaitFor::Interrupt)
    );
    sys.debug_store(DHCSR, KEY | 0b11);
    assert_eq!(sys.load(DFSR), 0, "reported when it halts");
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Halted);
    assert_eq!(sys.load(DFSR), 1, "DFSR.HALTED");
    assert_eq!(
        sys.load(DHCSR) & (S_HALT | 1 << 18),
        S_HALT,
        "no longer sleeping"
    );
    sys.debug_store(DHCSR, KEY | 0b11);
    assert_eq!(sys.load(DFSR), 1, "a repeated request is no new event");
}

/// A halt request made before the reset sequence ran (for example a debugger connecting under reset) halts in the
/// same `on_event`, before the reset handler's first instruction.
#[test]
fn a_halt_request_pending_at_reset_halts_before_the_first_instruction() {
    let mut sys = bench(crate::CortexMSpec::CORTEX_M33);
    vectors(&sys, 2);
    sys.debug_store(DHCSR, KEY | 0b11);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Halted);
    assert_eq!(regs(&sys).r[15], handler(1), "at the reset handler");
    assert_eq!(sys.load(DFSR), 1, "DFSR.HALTED");
}

#[test]
fn halting_without_c_debugen_is_ignored() {
    let mut sys = setup();
    sys.store(DHCSR, KEY | 0b10);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Running);
    assert_eq!(sys.load(DFSR), 0);
    sys.store(DHCSR, 0x1234_0003);
    assert_eq!(sys.load(DHCSR) & 0b11, 0b10, "no DBGKEY: ignored");
}

#[test]
fn a_step_runs_one_instruction_then_halts() {
    let mut sys = halted();
    sys.store(DFSR, u32::MAX);
    sys.debug_store(DHCSR, KEY | 0b101);
    assert_eq!(sys.core().run_mode(), RunMode::Stepping);
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::Stepping,
        "resume: no step yet"
    );
    assert_eq!(
        sys.event(CoreEvent::Ran),
        RunMode::Halted,
        "after one instruction"
    );
    assert_eq!(sys.load(DFSR), 1, "DFSR.HALTED");
    pend_irq(&mut sys, 1, 0x40);
    sys.debug_store(DHCSR, KEY | 0b101);
    sys.event(CoreEvent::Pending);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Halted);
    assert_eq!(
        (ipsr(&sys), regs(&sys).r[15]),
        (17, handler(17)),
        "stepped into the handler"
    );
}

#[test]
fn a_pending_event_between_steps_completes_no_step() {
    let mut sys = halted();
    sys.store(DFSR, u32::MAX);
    sys.debug_store(DHCSR, KEY | 0b1101);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Stepping, "resume");
    pend_irq(&mut sys, 1, 0x40);
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::Stepping,
        "an interrupt pended (C_MASKINTS) between steps: no instruction ran, so no step completed"
    );
    assert_eq!(sys.load(DFSR), 0);
    assert_eq!(
        sys.event(CoreEvent::Ran),
        RunMode::Halted,
        "after one instruction"
    );
    assert_eq!(sys.load(DFSR), 1, "DFSR.HALTED");
}

#[test]
fn maskints_holds_off_interrupts_while_debugging() {
    let mut sys = setup();
    sys.debug_store(DHCSR, KEY | 0b1001);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 0, "C_MASKINTS");
    sys.store(0xE000_ED04, 1 << 31);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 2, "NMI is not masked");
}

/// Sets FPB comparator 0 to `addr` and enables the FPB.
fn breakpoint(sys: &mut System, addr: u32) {
    sys.store(0xE000_2008, addr | 1);
    sys.store(0xE000_2000, 0b11);
}

#[test]
fn an_fpb_match_halts_before_the_instruction() {
    let mut sys = setup();
    let pc = regs(&sys).r[15];
    breakpoint(&mut sys, pc);
    assert_eq!(
        sim_periph::Cpu::breakpoints(sys.core()).collect::<Vec<_>>(),
        [pc]
    );
    assert_eq!(
        sys.event(CoreEvent::Breakpoint(pc)),
        RunMode::Running,
        "no debugger: ignored"
    );
    assert_eq!(sys.load(DFSR), 0);
    sys.debug_store(DHCSR, KEY | 1);
    assert_eq!(sys.event(CoreEvent::Breakpoint(pc)), RunMode::Halted);
    assert_eq!((sys.load(DFSR), regs(&sys).r[15]), (0b10, pc));
}

#[test]
fn an_fpb_match_pends_the_debug_monitor_without_a_debugger() {
    let mut sys = setup();
    sys.store(DEMCR, 1 << 16);
    let pc = regs(&sys).r[15];
    breakpoint(&mut sys, pc);
    assert_eq!(sys.event(CoreEvent::Breakpoint(pc)), RunMode::Running);
    assert_eq!((ipsr(&sys), sys.load(DFSR)), (12, 0b10));
}

/// A pending exception that is taken comes before the FPB match [DDI0553 rB.z §B13.4.1 p.323]: the handler
/// is entered and the breakpoint is reached again on the return.
#[test]
fn a_pending_interrupt_comes_before_an_fpb_match() {
    let mut sys = halted();
    let pc = regs(&sys).r[15];
    breakpoint(&mut sys, pc);
    pend_irq(&mut sys, 1, 0x40);
    sys.debug_store(DHCSR, KEY | 1);
    assert_eq!(sys.event(CoreEvent::Breakpoint(pc)), RunMode::Running);
    assert_eq!((ipsr(&sys), regs(&sys).r[15]), (17, handler(17)));
    let lr = regs(&sys).r[14];
    sys.event(CoreEvent::IndirectBranch {
        target: lr,
        stop_cycles: 0,
    });
    assert_eq!(
        sys.event(CoreEvent::Breakpoint(pc)),
        RunMode::Halted,
        "back at the breakpoint"
    );
}

#[test]
fn monitor_stepping_pends_the_debug_monitor_after_each_instruction() {
    let mut sys = setup();
    sys.store(DEMCR, 1 << 16 | 1 << 18);
    assert_eq!(sys.core().run_mode(), RunMode::Stepping);
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(&sys), sys.load(DFSR)), (12, 1));
}

/// A core with `DebugMonitor` stepping (priority 0x40) that took the `DebugMonitor` after one Thread
/// instruction; returns the Thread return address.
fn in_monitor_step() -> (System, u32) {
    let mut sys = setup();
    sys.store(0xE000_ED20, 0x40);
    sys.store(DEMCR, 1 << 16 | 1 << 18);
    let thread_pc = regs(&sys).r[15];
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(&sys), regs(&sys).r[15]), (12, handler(12)));
    sys.store(DFSR, u32::MAX);
    (sys, thread_pc)
}

#[test]
fn a_monitor_step_runs_one_thread_instruction_after_the_return() {
    let (mut sys, thread_pc) = in_monitor_step();
    let lr = regs(&sys).r[14];
    sys.event(CoreEvent::IndirectBranch {
        target: lr,
        stop_cycles: 0,
    });
    assert_eq!(
        (ipsr(&sys), regs(&sys).r[15], sys.load(DFSR)),
        (0, thread_pc, 0),
        "back in Thread mode before the next instruction: no step event yet"
    );
    assert!(!sys.core().exc.is_pending(ExcNum::DEBUG_MONITOR));
    sys.event(CoreEvent::Ran);
    assert_eq!(
        (ipsr(&sys), sys.load(DFSR)),
        (12, 1),
        "the step after one Thread instruction"
    );
}

#[test]
fn a_pending_event_after_the_monitor_returned_does_not_pend_it_again() {
    let (mut sys, thread_pc) = in_monitor_step();
    let lr = regs(&sys).r[14];
    sys.event(CoreEvent::IndirectBranch {
        target: lr,
        stop_cycles: 0,
    });
    sys.event(CoreEvent::Pending);
    assert_eq!(
        (ipsr(&sys), regs(&sys).r[15], sys.load(DFSR)),
        (0, thread_pc, 0),
        "no Thread instruction ran since the return: no step event"
    );
    assert!(!sys.core().exc.is_pending(ExcNum::DEBUG_MONITOR));
    sys.event(CoreEvent::Ran);
    assert_eq!(
        (ipsr(&sys), sys.load(DFSR)),
        (12, 1),
        "the step after one Thread instruction"
    );
}

#[test]
fn a_monitor_step_preempts_a_tail_chained_handler_before_its_first_instruction() {
    let (mut sys, _) = in_monitor_step();
    pend_irq(&mut sys, 1, 0x80);
    let lr = regs(&sys).r[14];
    sys.event(CoreEvent::IndirectBranch {
        target: lr,
        stop_cycles: 0,
    });
    assert_eq!(
        (ipsr(&sys), sys.load(DFSR)),
        (12, 1),
        "the step request is processed when the exception is taken"
    );
    assert!(sys.core().exc.is_active(ExcNum(17)));
    assert_eq!(
        sys.memory().word(regs(&sys).r[13] + 0x18),
        handler(17),
        "returns to the handler's first instruction"
    );
}

#[test]
fn a_halting_step_from_a_resume_halts_before_a_taken_handler() {
    let mut sys = halted();
    sys.store(DFSR, u32::MAX);
    pend_irq(&mut sys, 1, 0x40);
    sys.debug_store(DHCSR, KEY | 0b101);
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::Halted,
        "the exception taken on resume is a step"
    );
    assert_eq!(
        (ipsr(&sys), regs(&sys).r[15], sys.load(DFSR)),
        (17, handler(17), 1),
        "before the handler's first instruction"
    );
}

#[test]
fn mon_pend_pends_and_shows_the_debug_monitor() {
    let mut sys = setup();
    sys.pe(|c| c.cps(true, true, false));
    sys.store(DEMCR, 1 << 17);
    assert_eq!(sys.load(DEMCR), 1 << 17);
    sys.store(DEMCR, 0);
    assert_eq!(sys.load(DEMCR), 0);
    sys.pe(|c| c.cps(false, true, false));
    sys.store_sized(DEMCR + 2, sim_periph::Size::Byte, 0b10);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 12);
}

#[test]
fn vector_catch_halts_on_the_handler_of_a_caught_fault() {
    let mut sys = setup();
    sys.debug_store(DHCSR, KEY | 1);
    sys.store(DEMCR, 1 << 10);
    assert_eq!(sys.event(CoreEvent::Trap(Trap::Undefined)), RunMode::Halted);
    assert_eq!(
        (ipsr(&sys), regs(&sys).r[15]),
        (3, handler(3)),
        "on the first handler instruction"
    );
    assert_eq!(sys.load(DFSR), 0b1000, "DFSR.VCATCH");
    sys.debug_store(DHCSR, KEY | 1);
    sys.store(0xE000_ED04, 1 << 31);
    sys.event(CoreEvent::Pending);
    assert_eq!(
        sys.event(CoreEvent::Ran),
        RunMode::Running,
        "NMI is never caught"
    );
}

#[test]
fn a_reset_vector_catch_halts_before_the_reset_handler() {
    let mut sys = setup();
    sys.debug_store(DHCSR, KEY | 1);
    sys.store(DEMCR, 1 | 1 << 24);
    sys.reset_system();
    sys.take_reset();
    assert_eq!(sys.core().run_mode(), RunMode::Halted);
    assert_eq!((regs(&sys).r[15], sys.load(DFSR)), (handler(1), 0b1000));
    assert_eq!(sys.load(DEMCR), 1 | 1 << 24, "Cold-reset fields survive");
    sys.cycle_power();
    assert_eq!((sys.load(DEMCR), sys.load(DHCSR) & 1), (0, 0));
}

#[test]
fn halting_ends_a_lockup() {
    let mut sys = setup();
    sys.event(CoreEvent::Trap(Trap::Undefined));
    sys.event(CoreEvent::Trap(Trap::Undefined));
    assert_eq!(sys.core().run_mode(), RunMode::LockedUp);
    sys.debug_store(DHCSR, KEY | 0b11);
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::Halted,
        "no longer locked up"
    );
    assert_eq!(
        regs(&sys).r[15],
        0xEFFF_FFFE,
        "the return address stays the lockup address"
    );
}

#[test]
fn trcena_starts_the_cycle_counter() {
    let mut sys = setup();
    sys.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    sys.store(0xE000_1000, 1);
    sys.advance_to(Instant::from_ps(3_000_000));
    assert_eq!(sys.load(0xE000_1004), 0, "TRCENA clear");
    sys.store(DEMCR, 1 << 24);
    sys.advance_to(Instant::from_ps(5_000_000));
    assert_eq!(sys.load(0xE000_1004), 2);
    assert_eq!(VTOR, 0x0800_0000);
}

#[test]
fn ldrex_reservations_do_not_survive_an_exception() {
    let mut sys = setup();
    sys.pe(|c| c.regs.excl_valid = 1);
    sys.event(CoreEvent::Trap(Trap::Svc));
    assert_eq!(regs(&sys).excl_valid, 0, "entry");
    sys.pe(|c| c.regs.excl_valid = 1);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!(regs(&sys).excl_valid, 0, "return");
}

#[test]
fn c_step_survives_a_warm_reset_only() {
    let mut sys = setup();
    sys.debug_store(DHCSR, KEY | 0b101);
    sys.reset_system();
    assert_eq!(sys.load(DHCSR) & 0b111, 0b101, "C_STEP and C_DEBUGEN kept");
    sys.cycle_power();
    assert_eq!(sys.load(DHCSR) & 0b111, 0);
}

/// `VC_MMERR` catches the entry of `MemManage` with IACCVIOL set; without the enable the entry runs on.
#[test]
fn vc_mmerr_catches_a_memmanage_entry_with_an_access_violation() {
    for (demcr, mode) in [(0, RunMode::Running), (1 << 4, RunMode::Halted)] {
        let mut sys = setup();
        sys.debug_store(DHCSR, KEY | 1);
        sys.store(DEMCR, demcr);
        sys.store(0xE000_ED24, 1 << 16 | 1 << 13);
        sys.pe(|c| c.set_iaccviol());
        assert_eq!(sys.event(CoreEvent::Pending), mode, "DEMCR {demcr:#x}");
        assert_eq!(ipsr(&sys), 4, "in the MemManage handler");
    }
}

/// Each row of `VectorCatchDebug()` [DDI0553 rB.z §E2.1.427 p.2091-2092]: a fault exception's entry with a
/// status flag of the row's group set halts with its `DEMCR` enable alone [DDI0553 rB.z §D1.2.37 p.1525-1528],
/// and runs on with every other enable set.
#[test]
fn a_vector_catch_still_matches() {
    let every = HARDERR | INTERR | MMERR | BUSERR | STATERR | CHKERR | NOCPERR;
    for (i, &((n, shcsr), enable, flag)) in catch_rows().iter().enumerate() {
        for (demcr, mode) in [
            (enable, RunMode::Halted),
            (every & !enable, RunMode::Running),
        ] {
            let mode = if enable == 0 { RunMode::Running } else { mode };
            let mut sys = setup();
            sys.debug_store(DHCSR, KEY | 1);
            sys.store(DEMCR, demcr);
            sys.store(0xE000_ED24, shcsr);
            sys.pe(|c| match flag {
                Flag::Status(status) => c.set_fault_status(status),
                Flag::IAccViol => c.set_iaccviol(),
                Flag::MStkErr => c.set_mstkerr(),
            });
            assert_eq!(
                sys.event(CoreEvent::Pending),
                mode,
                "row {i}, DEMCR {demcr:#x}"
            );
            assert_eq!(ipsr(&sys), n, "row {i}: in the handler");
        }
    }
}

/// The `DEMCR` vector catch enables [DDI0553 rB.z §D1.2.37 p.1525-1528].
const HARDERR: u32 = 1 << 10;
const INTERR: u32 = 1 << 9;
const BUSERR: u32 = 1 << 8;
const STATERR: u32 = 1 << 7;
const CHKERR: u32 = 1 << 6;
const NOCPERR: u32 = 1 << 5;
const MMERR: u32 = 1 << 4;

/// A fault status flag a test sets: one the core sets, or an `MMFSR` flag only a test sets.
#[derive(Clone, Copy)]
enum Flag {
    Status(FaultStatus),
    IAccViol,
    MStkErr,
}

/// The rows of [`a_vector_catch_still_matches`]: the exception with its `SHCSR` pended and enable bits, the
/// `DEMCR` enable that catches its entry (0 for none), and the flag set.
fn catch_rows() -> [((u16, u32), u32, Flag); 21] {
    let (hard, mem, bus, usage) = (
        (3, 1 << 21),
        (4, 1 << 13 | 1 << 16),
        (5, 1 << 14 | 1 << 17),
        (6, 1 << 12 | 1 << 18),
    );
    let (s, u) = (Flag::Status, |cause| {
        Flag::Status(FaultStatus::Usage(cause))
    });
    [
        (hard, HARDERR, s(FaultStatus::Forced)),
        (hard, HARDERR, s(FaultStatus::DebugEvt)),
        (hard, INTERR, s(FaultStatus::VectTbl)),
        (mem, MMERR, Flag::IAccViol),
        (mem, INTERR, Flag::MStkErr),
        (bus, BUSERR, s(FaultStatus::IBusErr)),
        (bus, BUSERR, s(FaultStatus::PreciseErr)),
        (bus, INTERR, s(FaultStatus::UnstkErr)),
        (bus, INTERR, s(FaultStatus::StkErr)),
        (bus, INTERR, s(FaultStatus::LspErr)),
        (usage, STATERR, s(FaultStatus::UndefInstr)),
        (usage, STATERR, u(UsageFault::InvState)),
        (usage, STATERR, u(UsageFault::InvPc)),
        (usage, CHKERR, u(UsageFault::Unaligned)),
        (usage, CHKERR, u(UsageFault::DivByZero)),
        (usage, INTERR, u(UsageFault::StackOverflow)),
        (usage, NOCPERR, u(UsageFault::NoCp)),
        // A flag of no group, and the groups of other exceptions, catch nothing.
        (bus, 0, s(FaultStatus::BfarValid)),
        (hard, 0, s(FaultStatus::StkErr)),
        (mem, 0, s(FaultStatus::Forced)),
        (usage, 0, Flag::IAccViol),
    ]
}

#[test]
fn vector_catch_checks_the_fault_status_of_the_entered_handler() {
    let catch = |sys: &mut System| {
        sys.store(DEMCR, 1 << 7 | 1 << 10);
        sys.store(0xE000_ED24, 1 << 18);
        sys.store(0xE000_ED20, 0x00F0_0000);
    };
    let mut sys = setup();
    catch(&mut sys);
    let undefined = CoreEvent::Trap(Trap::Undefined);
    assert_eq!(sys.event(undefined), RunMode::Running, "no C_DEBUGEN");
    assert_eq!(ipsr(&sys), 6);
    let mut sys = setup();
    catch(&mut sys);
    sys.debug_store(DHCSR, KEY | 1);
    sys.store(0xE000_ED04, 1 << 28);
    assert_eq!(
        sys.event(CoreEvent::Ran),
        RunMode::Running,
        "PendSV is never caught"
    );
    assert_eq!(sys.event(undefined), RunMode::Halted, "VC_STATERR");
    assert_eq!((ipsr(&sys), sys.load(DFSR)), (6, 0b1000));
}

/// `TopLevel()` order [DDI0553 rB.z §E2.1.407 p.2082-2083]: the step that takes an exception halts first
/// (`DFSR.HALTED`), then the vector catch of the entered handler (`DFSR.VCATCH`): both are reported.
#[test]
fn a_step_into_a_caught_fault_reports_the_step_and_the_vector_catch() {
    let mut sys = halted();
    sys.store(DFSR, u32::MAX);
    sys.store(DEMCR, 1 << 10);
    sys.debug_store(DHCSR, KEY | 0b101);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Stepping);
    assert_eq!(sys.event(CoreEvent::Trap(Trap::Undefined)), RunMode::Halted);
    assert_eq!(
        (ipsr(&sys), regs(&sys).r[15], sys.load(DFSR)),
        (3, handler(3), 0b1001),
        "HALTED and VCATCH, on the first handler instruction"
    );
}

#[test]
fn a_lockup_on_entry_is_not_caught() {
    let mut sys = setup();
    sys.debug_store(DHCSR, KEY | 1);
    sys.store(DEMCR, 1 << 9 | 1 << 10);
    sys.memory().fault(VTOR + 12..VTOR + 16);
    assert_eq!(
        sys.event(CoreEvent::Trap(Trap::Undefined)),
        RunMode::LockedUp,
        "the HardFault vector cannot be fetched"
    );
    assert_eq!(sys.load(DFSR) & 0b1000, 0);
}

/// `TopLevel()` [DDI0553 rB.z §E2.1.407 p.2082-2083] with `DEMCR.VC_HARDERR` [DDI0553 rB.z §E2.1.427
/// p.2091-2092]: the first event after leaving Debug state with `C_STEP` is a fault entry; it is a step
/// (`DFSR.HALTED`) and the vector catch reports too (`VCATCH`), halting on the first handler instruction.
#[test]
fn a_fault_entry_right_after_a_resume_with_step_is_stepped_and_caught() {
    let mut sys = halted();
    sys.store(DFSR, u32::MAX);
    sys.store(DEMCR, 1 << 10);
    sys.debug_store(DHCSR, KEY | 0b101);
    assert_eq!(sys.event(CoreEvent::Trap(Trap::Undefined)), RunMode::Halted);
    assert_eq!(
        (ipsr(&sys), regs(&sys).r[15], sys.load(DFSR)),
        (3, handler(3), 0b1001),
        "HALTED and VCATCH"
    );
}

/// The "no step right after leaving Debug state" record is consumed by the first event after the resume
/// [DDI0553 rB.z §E2.1.407 p.2083]: a later `C_STEP` write halts after the first instruction that runs.
#[test]
fn the_resume_record_does_not_outlive_the_first_event() {
    let mut sys = halted();
    sys.store(DFSR, u32::MAX);
    sys.debug_store(DHCSR, KEY | 1);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    sys.debug_store(DHCSR, KEY | 0b101);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Halted);
    assert_eq!(sys.load(DFSR), 1, "DFSR.HALTED");
}

const S_RETIRE_ST: u32 = 1 << 24;

/// A halted core with a 1 MHz processor clock: a run's cycles up to an access are the clock's edges since its
/// instructions resumed.
fn halted_at_1_mhz() -> System {
    let mut sys = halted();
    sys.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    sys
}

/// The core's instructions resume at the current time, as the machine's last call before a run leaves them
/// (`Model::resume_after` of an executing core; the core of these tests is halted, so the tests place it).
fn resume(sys: &mut System) {
    sys.with_core(|core, fx, _| {
        core.dcb.resume = Some(fx.value(&*core.processor_clock));
    });
}

/// Runs `cycles` cycles of instructions starting at the current time (the instructions resume, then the
/// machine's `run_ended` after a JIT run).
fn run_instructions(sys: &mut System, cycles: u64) {
    resume(sys);
    sys.run_ended(cycles, RunEnd::Stopped);
}

/// `S_RETIRE_ST` [DDI0553 rB.z §D1.2.39 p.1532]: set once instructions ran since the last `DHCSR` read, cleared
/// by that read, and 0 when none ran since (debug.md §1.1).
#[test]
fn s_retire_st_is_set_by_instructions_since_the_last_read_and_cleared_by_it() {
    let mut sys = halted_at_1_mhz();
    assert_eq!(sys.debug_load(DHCSR) & S_RETIRE_ST, 0, "nothing ran");
    run_instructions(&mut sys, 3);
    assert_ne!(sys.debug_load(DHCSR) & S_RETIRE_ST, 0, "a run ran");
    assert_eq!(
        sys.debug_load(DHCSR) & S_RETIRE_ST,
        0,
        "cleared by the read"
    );
    run_instructions(&mut sys, 1);
    assert_ne!(sys.debug_load(DHCSR) & S_RETIRE_ST, 0, "a step ran");
}

/// The bit depends on the cycles executed, not on how the runs are split.
#[test]
fn s_retire_st_does_not_depend_on_how_the_instructions_are_split_into_runs() {
    let seen = |runs: &[u64]| {
        let mut sys = halted_at_1_mhz();
        sys.debug_load(DHCSR);
        for &cycles in runs {
            run_instructions(&mut sys, cycles);
        }
        let first = sys.debug_load(DHCSR) & S_RETIRE_ST;
        (first, sys.debug_load(DHCSR) & S_RETIRE_ST)
    };
    assert_eq!(seen(&[5]), seen(&[2, 2, 1]));
    assert_eq!(seen(&[]), seen(&[0]), "a run that executed nothing");
}

/// A read inside a run, as the core's own software makes it, counts the instructions of the run before it,
/// not the one that reads (the resume point is the first instruction's start).
#[test]
fn s_retire_st_in_a_run_counts_the_instructions_before_the_read() {
    let mut sys = halted_at_1_mhz();
    sys.debug_load(DHCSR);
    resume(&mut sys);
    assert_eq!(
        sys.load(DHCSR) & S_RETIRE_ST,
        0,
        "the read is the run's first instruction"
    );
    sys.advance_to(Instant::from_ps(1_000_000));
    assert_ne!(sys.load(DHCSR) & S_RETIRE_ST, 0, "an instruction ran first");
    sys.run_ended(2, RunEnd::Stopped);
    assert_ne!(
        sys.load(DHCSR) & S_RETIRE_ST,
        0,
        "the run's instructions retired after the read"
    );
}

/// Two reads by the core's software in one run: the second sees the instruction that made the first, and the
/// bits are the same when a run boundary lies between the reads.
#[test]
fn s_retire_st_two_reads_in_one_run_and_with_a_run_boundary_between_them_agree() {
    let bits = |split: bool| {
        let mut sys = halted_at_1_mhz();
        sys.debug_load(DHCSR);
        resume(&mut sys);
        let first = sys.load(DHCSR) & S_RETIRE_ST;
        sys.advance_to(Instant::from_ps(1_000_000));
        if split {
            sys.run_ended(1, RunEnd::Stopped);
            resume(&mut sys);
        }
        let second = sys.load(DHCSR) & S_RETIRE_ST;
        (first, second)
    };
    assert_eq!(bits(false), (0, S_RETIRE_ST), "one run");
    assert_eq!(bits(true), bits(false), "split");
}

/// What happens in a run at an instant (in microseconds): a `DHCSR` read by the software, or a run boundary (the
/// run ends after the cycles since its start at 1 MHz, and the next one starts).
#[derive(Clone, Copy, Debug)]
enum InRun {
    Read(u64),
    Split(u64),
}

/// The `S_RETIRE_ST` bit of each read of `events`, in order, inside runs that start at 0.
fn retire_bits(events: &[InRun]) -> Vec<u32> {
    let us = |n: u64| Instant::from_ps(n * 1_000_000);
    let mut sys = halted_at_1_mhz();
    sys.debug_load(DHCSR);
    resume(&mut sys);
    let mut start = 0;
    let mut bits = Vec::new();
    for &event in events {
        match event {
            InRun::Read(t) => {
                sys.advance_to(us(t));
                bits.push(sys.load(DHCSR) & S_RETIRE_ST);
            }
            InRun::Split(t) => {
                sys.advance_to(us(t));
                sys.run_ended(t - start, RunEnd::Stopped);
                resume(&mut sys);
                start = t;
            }
        }
    }
    bits
}

/// Two reads in one run: the second sees `S_RETIRE_ST` only for instructions retired since the first, so a second
/// read in the instant of the first sees none, and one a cycle later sees the instruction that made the first.
#[test]
fn s_retire_st_of_a_second_read_in_a_run_counts_only_since_the_first() {
    use InRun::Read;
    assert_eq!(
        retire_bits(&[Read(2), Read(2), Read(3)]),
        [S_RETIRE_ST, 0, S_RETIRE_ST]
    );
}

/// The same reads give the same bits wherever the run is split between them, also at a read's own instant before
/// it and before the first read. (A run never ends at the instant of a read in it: the reading instruction's cycle
/// ends later.)
#[test]
fn s_retire_st_does_not_depend_on_where_a_run_is_split_between_two_reads() {
    use InRun::{Read, Split};
    let one = retire_bits(&[Read(2), Read(2), Read(5), Read(9)]);
    assert_eq!(one, [S_RETIRE_ST, 0, S_RETIRE_ST, S_RETIRE_ST]);
    let splits: [&[InRun]; 5] = [
        &[Split(1), Read(2), Read(2), Read(5), Read(9)],
        &[Split(2), Read(2), Read(2), Read(5), Read(9)],
        &[Read(2), Read(2), Split(5), Read(5), Read(9)],
        &[Read(2), Read(2), Split(3), Read(5), Split(6), Read(9)],
        &[
            Split(1),
            Read(2),
            Read(2),
            Split(4),
            Read(5),
            Split(7),
            Split(8),
            Read(9),
        ],
    ];
    for events in splits {
        assert_eq!(retire_bits(events), one, "{events:?}");
    }
}

/// A run split just before a `DHCSR` read leaves the same Debug Control Block as one run: the read counts the
/// cycles of the runs before it, booked or not, as the same retired-instruction count.
#[test]
fn a_run_split_just_before_a_dhcsr_read_leaves_the_same_debug_control_block() {
    let us = |n: u64| Instant::from_ps(n * 1_000_000);
    let dcb = |split: bool| {
        let mut sys = halted_at_1_mhz();
        sys.debug_load(DHCSR);
        resume(&mut sys);
        sys.advance_to(us(3));
        let mut start = 0;
        if split {
            sys.run_ended(3, RunEnd::Stopped);
            resume(&mut sys);
            start = 3;
        }
        sys.load(DHCSR);
        sys.advance_to(us(5));
        sys.run_ended(5 - start, RunEnd::Stopped);
        *sys.core().dcb
    };
    assert_eq!(dcb(true), dcb(false));
}

/// A run the JIT refuses ran nothing and ended where it started, and the machine calls no run hook for it: a read at
/// that instant sees nothing retired, and where the instructions resume stays, so the run that tries again from the
/// same point counts its cycles.
#[test]
fn s_retire_st_sees_nothing_of_a_run_that_ended_with_an_error() {
    let us = |n: u64| Instant::from_ps(n * 1_000_000);
    let mut sys = halted_at_1_mhz();
    sys.advance_to(us(1));
    sys.debug_load(DHCSR);
    resume(&mut sys);
    assert_eq!(sys.debug_load(DHCSR) & S_RETIRE_ST, 0, "a failed run");
    sys.advance_to(us(3));
    assert_eq!(
        sys.load(DHCSR) & S_RETIRE_ST,
        S_RETIRE_ST,
        "the run that tries again from the failed run's point"
    );
}

/// A machine restored at a later instant resumes its instructions right there: the resume point is the processor
/// clock's count at the restore's instant, not a time counted from the restore, and the read at that instant sees
/// no instruction retired before it.
#[test]
fn a_run_after_a_restore_starts_at_the_restored_instant() {
    let us = |n: u64| Instant::from_ps(n * 1_000_000);
    let mut sys = halted_at_1_mhz();
    sys.advance_to(us(3));
    sys.debug_load(DHCSR);
    let snapshot = sys.snapshot().unwrap();
    let mut back = halted_at_1_mhz();
    back.restore(&snapshot).unwrap();
    assert_eq!(back.now(), us(3));
    resume(&mut back);
    assert_eq!(
        back.core().dcb.resume,
        Some(3),
        "the processor clock's count at 3 us"
    );
    assert_eq!(back.load(DHCSR) & S_RETIRE_ST, 0, "the run's first read");
    back.advance_to(us(4));
    assert_ne!(back.load(DHCSR) & S_RETIRE_ST, 0, "an instruction ran");
}

/// Instructions that resume after a processor clock change count their cycles from the processor clock's count at
/// the resume point: the cycles up to a read are the new clock's edges since then.
#[test]
fn instructions_that_resume_after_a_clock_change_count_the_new_clocks_edges() {
    let ns = |n: u64| Instant::from_ps(n * 1_000);
    let mut sys = halted_at_1_mhz();
    sys.advance_to(ns(3_000));
    sys.clock(PROCESSOR, Freq::hz(2_000_000).ok());
    sys.advance_to(ns(4_000));
    sys.debug_load(DHCSR);
    resume(&mut sys);
    assert_eq!(
        sys.core().dcb.resume,
        Some(5),
        "3 edges at 1 MHz, then 2 at 2 MHz"
    );
    assert_eq!(sys.load(DHCSR) & S_RETIRE_ST, 0, "the run's first read");
    sys.advance_to(ns(4_500));
    assert_ne!(
        sys.load(DHCSR) & S_RETIRE_ST,
        0,
        "one edge of the 2 MHz clock since the start"
    );
}

/// A run after a power-on reset at a later instant starts after the reset sequence: the reset keeps the processor
/// clock's count, and the `on_event` that takes the reset leaves the instructions to resume its cycles later.
#[test]
fn a_run_after_a_cold_reset_starts_after_the_reset_sequence() {
    let mut sys = halted_at_1_mhz();
    sys.advance_to(Instant::from_ps(3_000_000));
    sys.cycle_power();
    assert_eq!(
        sys.core().dcb.resume,
        None,
        "no run before the reset sequence"
    );
    let cycles = sys.event_cycles(CoreEvent::Pending);
    assert_eq!(sys.core().dcb.resume, Some(3 + cycles));
}

/// A core that doesn't execute after `on_event` (asleep, halted) has no run going, so a read while it waits
/// sees no instruction retire; one that runs again resumes after the call's cycles.
#[test]
fn only_an_executing_core_resumes_its_instructions() {
    let mut sys = halted_at_1_mhz();
    sys.event(CoreEvent::Pending);
    assert_eq!(sys.core().dcb.resume, None, "halted");
    sys.debug_store(DHCSR, KEY | 1);
    let cycles = sys.event_cycles(CoreEvent::Pending);
    assert_eq!(sys.core().dcb.resume, Some(cycles), "running again at 0");
}

/// A branch to a `0xFFxxxxxx` value in Thread mode is a plain branch that completes: its cycles, which the run
/// left out, retire [DDI0553 rB.z §B3.22 p.118, §E2.1.407 p.2082-2083].
#[test]
fn s_retire_st_counts_a_thread_mode_branch_to_an_exc_return_value() {
    let mut sys = setup();
    sys.debug_load(DHCSR);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFF9,
        stop_cycles: 2,
    });
    assert_ne!(sys.debug_load(DHCSR) & S_RETIRE_ST, 0, "the branch retired");
    assert_eq!(sys.debug_load(DHCSR) & S_RETIRE_ST, 0, "and only once");
}

/// In Handler mode the same branch pends an exception return, which advances nothing.
#[test]
fn s_retire_st_ignores_an_exception_return_branch_in_handler_mode() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_ne!(ipsr(&sys), 0, "in the handler");
    sys.debug_load(DHCSR);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFF9,
        stop_cycles: 2,
    });
    assert_eq!(
        sys.debug_load(DHCSR) & S_RETIRE_ST,
        0,
        "no instruction retired"
    );
}

/// `debug-registers-lent` (sim-periph README "Invariants not enforced by types"): the owner hands the lent
/// registers the instance they were lent with, and the transfer runs only while the core is halted.
#[test]
fn the_lent_registers_transfer_only_while_the_core_is_halted() {
    let mut sys = setup();
    assert!(!sys.transfer_lent(), "running: no transfer");
    let mut sys = halted();
    assert!(sys.transfer_lent(), "halted: the transfer handler ran");
}

/// The `ICSR` memo goes red with the core's `masks` cell after a debugger's transfer of PRIMASK while halted
/// (the transfer writes both through `set_masks`): ISRPREEMPT changes, VECTPENDING doesn't, as a mask moves only the
/// execution priority [DDI0553 rB.z §D1.2.126 p.1675-1679].
#[test]
fn the_icsr_read_follows_a_debugger_transfer_of_primask() {
    let mut sys = halted();
    pend_irq(&mut sys, 0, 0x40);
    let icsr = |sys: &mut System| {
        let v = sys.debug_load(0xE000_ED04);
        (v >> 23 & 1, v >> 12 & 0x1FF)
    };
    assert_eq!(icsr(&mut sys), (1, 16), "IRQ0 pending, it preempts");
    write_register(&mut sys, 0b1_0100, 1);
    assert!(sys.regs().masks().primask, "the transfer applied");
    assert_eq!(icsr(&mut sys), (0, 16), "masked, still the pending one");
    write_register(&mut sys, 0b1_0100, 0);
    assert_eq!(icsr(&mut sys), (1, 16));
}

/// Every writer of PRIMASK, FAULTMASK and BASEPRI writes the core's copy `masks` with them (`set_masks`): `MSR`,
/// `CPS`, the deactivation at an exception return, the reset sequence, and a debugger's `DCRSR` transfer.
#[test]
fn every_writer_of_the_mask_registers_keeps_the_mirror() {
    let masks = |sys: &System| {
        let (r, m) = (regs(sys).masks(), sys.core().masks.get());
        assert_eq!(m, r, "the copy is the guest registers");
        (m.primask, m.faultmask, m.basepri)
    };
    let mut sys = setup();
    sys.pe(|c| c.msr(17, 0, 0x40));
    assert_eq!(masks(&sys), (false, false, 0x40), "MSR BASEPRI");
    sys.pe(|c| c.cps(true, true, false));
    assert_eq!(masks(&sys), (true, false, 0x40), "CPSID i");
    sys.pe(|c| {
        c.cps(false, true, false);
        c.msr(17, 0, 0);
    });
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.pe(|c| c.msr(19, 0, 1));
    assert_eq!(
        masks(&sys),
        (false, true, 0),
        "MSR FAULTMASK in the handler"
    );
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!(
        masks(&sys),
        (false, false, 0),
        "the return clears FAULTMASK"
    );
    sys.pe(|c| c.cps(true, true, false));
    sys.reset_system();
    sys.take_reset();
    assert_eq!(masks(&sys), (false, false, 0), "the reset sequence");
    let mut sys = halted();
    write_register(&mut sys, 0b1_0100, 0x0001_2001);
    assert_eq!(masks(&sys), (true, true, 0x20), "a debugger's transfer");
}
