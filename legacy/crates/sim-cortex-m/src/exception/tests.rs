//! Pseudocode-level tests of the exception model: function contracts and the rarer fault paths.

use sim_types::{CoreEvent, RunMode};

use super::*;
use crate::core::cortex_m::tests::{
    Bench, CFSR, STACK_TOP, System, VTOR, ipsr, no_fpu, pend_irq, regs, setup, setup_with,
};

/// A core without FPU (3 priority bits, 32 interrupts) after reset.
fn setup_no_fpu() -> System {
    setup_with(no_fpu(), 48)
}

fn fetch_fault() -> CoreEvent<sim_isa_thumb::Trap> {
    CoreEvent::BusFault(BusFault {
        addr: Addr::new(0),
        kind: BusFaultKind::Fetch,
    })
}

fn locked_up(sys: &System) -> bool {
    *sys.core().run == Run::LockedUp
}

#[test]
fn exception_details_follow_the_enables_and_priorities() {
    let mut sys = setup();
    sys.pe(|core| {
        let create = |c: &Model, n, sync| c.create_exception(n, sync);
        assert_eq!(
            create(core, ExcNum::MEM_MANAGE, true).fault,
            Some(ExcNum::HARD_FAULT)
        );
        core.exc.set_fault_enable(ExcNum::MEM_MANAGE, true);
        core.exc.set_fault_enable(ExcNum::BUS_FAULT, true);
        assert_eq!(
            create(core, ExcNum::MEM_MANAGE, true).fault,
            Some(ExcNum::MEM_MANAGE)
        );
        let async_bus = create(core, ExcNum::BUS_FAULT, false);
        assert_eq!(
            (async_bus.fault, async_bus.term_inst),
            (Some(ExcNum::BUS_FAULT), false)
        );
        core.cps(true, false, true);
        let masked = create(core, ExcNum::BUS_FAULT, false);
        assert_eq!(
            masked.fault,
            Some(ExcNum::BUS_FAULT),
            "enabled async BusFaults never escalate"
        );
        let nmi = create(core, ExcNum::NMI, true);
        assert_eq!(
            (nmi.fault, nmi.lockup, nmi.term_inst),
            (Some(ExcNum::NMI), false, false)
        );
    });
}

#[test]
fn handling_no_fault_does_nothing() {
    let mut sys = setup();
    sys.pe(|core| core.handle_exception(NO_FAULT));
    let core = sys.core();
    let maskints = core.debug_can_mask_ints();
    assert_eq!(core.exc.vectpending(core.spec.irqs(), maskints), 0);
}

#[test]
fn merge_prefers_terminal_then_higher_priority_faults() {
    let sys = setup();
    let core = sys.core();
    let f = |n, terminal| ExcInfo {
        fault: Some(n),
        is_terminal: terminal,
        ..NO_FAULT
    };
    let (hf, uf, bf) = (ExcNum::HARD_FAULT, ExcNum::USAGE_FAULT, ExcNum::BUS_FAULT);
    assert_eq!(core.merge(NO_FAULT, f(uf, false)), f(uf, false));
    assert_eq!(core.merge(f(uf, false), NO_FAULT), f(uf, false));
    assert_eq!(core.merge(f(uf, false), f(hf, true)), f(hf, true));
    assert_eq!(core.merge(f(hf, true), f(uf, false)), f(hf, true));
    assert_eq!(core.merge(f(uf, false), f(hf, false)), f(hf, false));
    assert_eq!(
        core.merge(f(uf, false), f(bf, false)),
        f(bf, false),
        "same priority: lower number"
    );
    assert_eq!(core.merge(f(bf, false), f(uf, false)), f(bf, false));
}

#[test]
fn a_derived_arrival_without_a_fault_does_nothing() {
    let mut sys = setup();
    sys.lend(|core, _, regs, bus| {
        let (de, oe, exc_return) = (NO_FAULT, ExcNum(16), ExcReturn(0xFFFF_FFB8));
        Pe::new(core, regs).derived_late_arrival(de, oe, exc_return, bus);
    });
    assert_eq!((ipsr(&sys), sys.memory().log().len()), (0, 0));
}

#[test]
fn a_fault_on_the_derived_exceptions_vector_locks_up() {
    let mut sys = setup();
    sys.memory().fault(STACK_TOP - 0x20..STACK_TOP);
    sys.memory().fault(VTOR + 12..VTOR + 16);
    pend_irq(&mut sys, 1, 0x40);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::LockedUp);
    assert!(locked_up(&sys));
    assert!(
        sys.core().exc.is_active(ExcNum::HARD_FAULT),
        "locked up in the derived HardFault"
    );
    assert!(sys.core().exc.is_pending(ExcNum(17)));
}

#[test]
fn a_tail_chain_vector_fault_takes_hardfault_without_unstacking() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    pend_irq(&mut sys, 2, 0x80);
    sys.memory().fault(VTOR + 4 * 18..VTOR + 4 * 19);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(
        (regs(&sys).r[13], regs(&sys).r[14]),
        (STACK_TOP - 0x20, 0xFFFF_FFB8)
    );
}

#[test]
fn a_tail_chain_vector_fault_above_hardfault_locks_up_with_the_target_active() {
    let mut sys = setup();
    sys.event(fetch_fault());
    sys.store(0xE000_ED04, 1 << 31);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 2);
    sys.store(0xE000_ED04, 1 << 31);
    sys.memory().fault(VTOR + 8..VTOR + 12);
    let r = sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB0,
        stop_cycles: 0,
    });
    assert!(r == RunMode::LockedUp && locked_up(&sys));
    assert!(sys.core().exc.is_active(ExcNum::NMI) && !sys.core().exc.is_pending(ExcNum::NMI));
}

#[test]
fn an_fp_stacking_after_an_integer_fault_is_skipped() {
    let mut sys = setup();
    sys.store(0xE000_EF34, 0);
    sys.pe(|c| c.msr(20, 0, 4));
    sys.memory().fault(STACK_TOP - 0x68..STACK_TOP - 0x60);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(sys.load(CFSR), 1 << 12, "STKERR only, no NOCP check");
}

#[test]
fn an_fp_unstacking_fault_is_unstkerr() {
    let mut sys = setup();
    sys.store(0xE000_ED88, 0xF << 20);
    sys.store(0xE000_EF34, 0);
    sys.pe(|c| c.msr(20, 0, 4));
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.memory().fault(STACK_TOP - 0x40..STACK_TOP - 0x3C);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFA8,
        stop_cycles: 0,
    });
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(sys.load(CFSR), 1 << 11);
}

#[test]
fn lazy_preservation_records_which_faults_could_be_pended() {
    let mut sys = setup();
    sys.store(0xE000_ED24, 0x7 << 16);
    sys.store(0xE000_ED18, 0x00E0_E0E0);
    sys.pe(|c| c.msr(20, 0, 4));
    sys.pe(|c| c.msr(10, 0, STACK_TOP - 0x40));
    sys.pe(|c| c.msr(10, 0, 0));
    pend_irq(&mut sys, 1, 0xF0);
    sys.event(CoreEvent::Ran);
    let core = sys.core();
    for ready in [
        FpccrFlag::Bfrdy,
        FpccrFlag::Mmrdy,
        FpccrFlag::Ufrdy,
        FpccrFlag::Hfrdy,
    ] {
        assert!(
            core.fpccr_flag(ready),
            "Thread mode: every enabled fault could preempt, {ready:?}"
        );
    }
    for clear in [FpccrFlag::User, FpccrFlag::Splimviol, FpccrFlag::Monrdy] {
        assert!(!core.fpccr_flag(clear), "{clear:?}");
    }
}

#[test]
fn without_fpu_exc_return_has_ftype_set() {
    let mut sys = setup_no_fpu();
    sys.pe(|c| c.msr(20, 0, 4));
    assert_eq!(sys.mrs(20), 0, "no FPCA without the FPU");
    pend_irq(&mut sys, 1, 0x40);
    pend_irq(&mut sys, 2, 0x80);
    sys.event(CoreEvent::Ran);
    assert_eq!(regs(&sys).r[14], 0xFFFF_FFB8);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFA8,
        stop_cycles: 0,
    });
    assert_eq!(
        (ipsr(&sys), regs(&sys).r[14]),
        (18, 0xFFFF_FFB8),
        "FType forced to 1"
    );
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFA8,
        stop_cycles: 0,
    });
    assert_eq!((ipsr(&sys), regs(&sys).r[13]), (0, STACK_TOP));
}

#[test]
fn without_fpu_a_return_lockup_leaves_control_alone() {
    let mut sys = setup_no_fpu();
    sys.event(fetch_fault());
    sys.store(0xE000_ED04, 1 << 31);
    sys.event(CoreEvent::Ran);
    sys.memory().fault(STACK_TOP - 0x40..STACK_TOP - 0x20);
    let r = sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB0,
        stop_cycles: 0,
    });
    assert_eq!((r, regs(&sys).control()), (RunMode::LockedUp, 0));
    assert!(locked_up(&sys));
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::LockedUp,
        "nothing preempts the lockup"
    );
}

#[test]
fn the_process_stack_limit_applies_on_entry_from_thread_psp() {
    let mut sys = setup();
    sys.pe(|c| c.msr(9, 0, 0x2000_4000));
    sys.pe(|c| c.msr(11, 0, 0x2000_3FF0));
    assert_eq!(sys.mrs(11), 0x2000_3FF0);
    sys.pe(|c| c.msr(20, 0, 2));
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(sys.mrs(9), 0x2000_3FF0, "PSP set to PSPLIM");
    assert_eq!(ipsr(&sys), 3);
}

#[test]
fn lazy_preservation_records_whether_the_debug_monitor_could_be_pended() {
    let mut sys = setup();
    sys.store(0xE000_EDFC, 1 << 16);
    sys.store(0xE000_ED20, 0x40);
    sys.pe(|c| c.msr(20, 0, 4));
    pend_irq(&mut sys, 1, 0xF0);
    sys.event(CoreEvent::Ran);
    assert!(sys.core().fpccr_flag(FpccrFlag::Monrdy));
}
