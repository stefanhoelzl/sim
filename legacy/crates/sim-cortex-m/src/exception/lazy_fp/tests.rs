//! The FP check: NOCP, a new FP context, lazy preservation and its faults (fp-and-stack-limit.md "First FP
//! instruction of a block", "Guarantees").

use sim_isa_thumb::Helper;
use sim_periph::{HelperCall, Size, Warning};
use sim_types::CoreEvent;

use super::*;
use crate::core::cortex_m::Run;
use crate::core::cortex_m::exception::LOCKUP_PC;
use crate::core::cortex_m::exceptions::Mode;
use crate::core::cortex_m::tests::{
    Bench, CFSR, HFSR, STACK_TOP, System, ipsr, no_fpu, pend_irq, regs, setup, setup_with,
};
use crate::registers::NPRIV;

const CPACR: u32 = 0xE000_ED88;
const SHCSR: u32 = 0xE000_ED24;
const FPCCR: u32 = 0xE000_EF34;
const FPCAR: u32 = 0xE000_EF38;
const FPDSCR: u32 = 0xE000_EF3C;
const NOCP: Trap = Trap::Usage(UsageFault::NoCp);
/// FPCAR of an exception entry from Thread mode with SP at [`STACK_TOP`] and an FP frame.
const FRAME_FP: u32 = STACK_TOP - 0x68 + 0x20;

/// The `FpCheck` helper of `kind`, its stores to the bench memory.
fn check(sys: &mut System, kind: FpCheckKind) -> Result<u64, Trap> {
    let call = HelperCall {
        id: Helper::FpCheck,
        args: &[kind.arg()],
    };
    sys.lend(|core, fx, regs, bus| Pe::new(core, regs).helper(fx, call, bus))
}

fn fpca(sys: &mut System) -> bool {
    sys.mrs(20) & 4 != 0
}

/// CP10/CP11 full access, S0-S15 = 0x100 + i, FPSCR = `0x0300_0000`, an active FP context in Thread mode, then
/// an interrupt (priority 0x40) whose entry reserves the FP frame lazily.
fn in_handler_with_lazy_frame(sys: &mut System) {
    sys.store(CPACR, 0xF << 20);
    sys.pe(|c| {
        c.msr(20, 0, 4);
        for (i, s) in (0u32..).zip(c.regs.s.iter_mut()) {
            *s = 0x100 + i;
        }
        c.regs.fpscr = 0x0300_0000;
    });
    pend_irq(sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(sys), sys.load(FPCAR)), (17, FRAME_FP));
    assert_eq!(sys.load(FPCCR) & 1, 1, "LSPACT");
}

#[test]
fn a_disabled_cp10_raises_nocp_before_anything_else() {
    let mut sys = setup();
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Err(NOCP));
    assert_eq!(check(&mut sys, FpCheckKind::CpOnly), Err(NOCP));
    assert!(!fpca(&mut sys));
    sys.event(CoreEvent::Trap(NOCP));
    assert_eq!(sys.load(CFSR), 1 << 19, "UFSR.NOCP");
    assert_eq!(ipsr(&sys), 3, "escalated: UsageFault disabled");
}

#[test]
fn privileged_only_cp10_access_denies_unprivileged_thread_mode() {
    let mut sys = setup();
    sys.store(CPACR, 0x5 << 20);
    sys.event(CoreEvent::Pending);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    sys.pe(|c| c.msr(20, 0, 5));
    assert_eq!(
        u8::from(regs(&sys).fp_ready()),
        0,
        "a CONTROL change clears fp_ready"
    );
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Err(NOCP));
}

#[test]
fn the_first_fp_instruction_creates_a_new_fp_context() {
    let mut sys = setup();
    sys.store(CPACR, 0xF << 20);
    sys.store(FPDSCR, 0x0340_0000);
    sys.event(CoreEvent::Pending);
    sys.pe(|c| c.regs.fpscr = 0x9000_0001);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    assert!(fpca(&mut sys));
    assert_eq!(
        (regs(&sys).fpscr, u8::from(regs(&sys).fp_ready())),
        (0x0340_0000, 1)
    );
    sys.pe(|c| c.regs.fpscr = 5);
    sys.pe(|c| c.regs.clear_fp_ready());
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    assert_eq!(regs(&sys).fpscr, 5, "an active context is kept");
}

#[test]
fn without_aspen_no_context_is_created() {
    let mut sys = setup();
    sys.store(CPACR, 0xF << 20);
    sys.store(FPCCR, 1 << 30);
    sys.event(CoreEvent::Pending);
    sys.pe(|c| c.regs.fpscr = 7);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    assert!(!fpca(&mut sys));
    assert_eq!((regs(&sys).fpscr, u8::from(regs(&sys).fp_ready())), (7, 1));
}

#[test]
fn a_cp_only_check_leaves_the_context_alone() {
    let mut sys = setup();
    sys.store(CPACR, 0xF << 20);
    sys.event(CoreEvent::Pending);
    assert_eq!(check(&mut sys, FpCheckKind::CpOnly), Ok(0));
    assert!(!fpca(&mut sys));
    assert_eq!(u8::from(regs(&sys).fp_ready()), 0);
}

#[test]
fn cpacr_and_fpccr_writes_clear_fp_ready_at_the_next_event() {
    let mut sys = setup();
    sys.store(CPACR, 0xF << 20);
    sys.event(CoreEvent::Pending);
    for (addr, value) in [(CPACR, 0xF << 20), (FPCCR, 0xC000_0000)] {
        assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
        assert_eq!(u8::from(regs(&sys).fp_ready()), 1);
        sys.store(addr, value);
        assert!(*sys.core().fp_changed);
        sys.event(CoreEvent::Ran);
        assert_eq!(u8::from(regs(&sys).fp_ready()), 0, "{addr:#x}");
        assert!(!*sys.core().fp_changed);
    }
}

/// Without an FPU a guest `FPCCR` write stores nothing (RAZ/WI, DDI0553 rB.z §D1.2.100 p.1633-1638) and still
/// marks the FP state changed for the next event, as the write with an FPU does.
#[test]
fn a_guest_fpccr_write_without_an_fpu_sets_fp_changed() {
    let mut sys = setup_with(no_fpu(), 48);
    assert!(!*sys.core().fp_changed);
    sys.store(FPCCR, u32::MAX);
    assert!(*sys.core().fp_changed);
    assert_eq!(sys.load(FPCCR), 0, "RAZ/WI");
    sys.event(CoreEvent::Ran);
    assert!(!*sys.core().fp_changed);
}

#[test]
fn exception_entry_and_return_clear_fp_ready() {
    let mut sys = setup();
    sys.store(CPACR, 0xF << 20);
    sys.event(CoreEvent::Pending);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(&sys), u8::from(regs(&sys).fp_ready())), (17, 0));
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0), "preserves");
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFA8,
        stop_cycles: 0,
    });
    assert_eq!((ipsr(&sys), u8::from(regs(&sys).fp_ready())), (0, 0));
}

#[test]
fn lazy_preservation_stores_the_interrupted_context() {
    let mut sys = setup();
    sys.store(FPDSCR, 0x0040_0000);
    in_handler_with_lazy_frame(&mut sys);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    for i in 0..16 {
        assert_eq!(sys.memory().word(FRAME_FP + 4 * i), 0x100 + i, "S{i}");
    }
    assert_eq!(sys.memory().word(FRAME_FP + 0x40), 0x0300_0000, "FPSCR");
    assert_eq!(sys.load(FPCCR) & 1, 0, "LSPACT cleared");
    assert!(fpca(&mut sys), "the handler's own context");
    assert_eq!(
        (regs(&sys).fpscr, u8::from(regs(&sys).fp_ready())),
        (0x0040_0000, 1)
    );
    sys.pe(|c| c.regs.s[3] = 0);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFA8,
        stop_cycles: 0,
    });
    assert_eq!(regs(&sys).s[3], 0x103, "unstacked from the preserved frame");
}

#[test]
fn a_stack_limit_violation_skips_the_stores() {
    let mut sys = setup();
    in_handler_with_lazy_frame(&mut sys);
    let fpccr = sys.load(FPCCR);
    sys.store(FPCCR, fpccr | 1 << 9);
    sys.event(CoreEvent::Pending);
    sys.memory().clear_log();
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    assert!(sys.memory().log().is_empty(), "SPLIMVIOL: no stores");
    assert_eq!(sys.load(FPCCR) & 1, 0);
}

#[test]
fn a_preempting_preservation_fault_abandons_the_instruction() {
    let mut sys = setup();
    sys.store(SHCSR, 1 << 17);
    in_handler_with_lazy_frame(&mut sys);
    assert_eq!(sys.load(FPCCR) & 1 << 6, 1 << 6, "BFRDY");
    sys.memory().fault(FRAME_FP + 8..FRAME_FP + 12);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Err(Trap::Abandoned));
    assert_eq!(
        sys.memory().word(FRAME_FP + 4),
        0x101,
        "stores up to the fault"
    );
    assert_eq!(sys.memory().word(FRAME_FP + 12), 0, "none after it");
    assert_eq!(sys.load(FPCCR) & 1, 1, "LSPACT stays set");
    assert_eq!(sys.load(CFSR), 1 << 13, "BFSR.LSPERR");
    assert_eq!(u8::from(regs(&sys).fp_ready()), 0);
    assert!(!fpca(&mut sys));
    sys.event(CoreEvent::Trap(Trap::Abandoned));
    assert_eq!(ipsr(&sys), 5, "the BusFault preempts");
}

#[test]
fn a_non_preempting_preservation_fault_pends_and_the_instruction_continues() {
    let mut sys = setup();
    sys.store(SHCSR, 1 << 17);
    sys.store_sized(0xE000_ED19, Size::Byte, 0x80);
    in_handler_with_lazy_frame(&mut sys);
    sys.memory().fault(FRAME_FP..FRAME_FP + 4);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    assert_eq!(sys.load(FPCCR) & 1, 0, "LSPACT cleared");
    assert!(sys.core().exc.is_pending(ExcNum::BUS_FAULT));
    assert_eq!(sys.load(HFSR), 0, "not escalated");
}

#[test]
fn an_unready_fault_escalates_to_a_preempting_hardfault() {
    let mut sys = setup();
    in_handler_with_lazy_frame(&mut sys);
    sys.memory().fault(FRAME_FP..FRAME_FP + 4);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Err(Trap::Abandoned));
    assert_eq!(sys.load(HFSR), 1 << 30, "HFSR.FORCED");
    assert!(sys.core().exc.is_pending(ExcNum::HARD_FAULT));
}

#[test]
fn nocp_of_the_preserved_context_uses_its_recorded_privilege() {
    let mut sys = setup();
    in_handler_with_lazy_frame(&mut sys);
    sys.store(CPACR, 0x5 << 20);
    let fpccr = sys.load(FPCCR);
    sys.store(FPCCR, fpccr | 1 << 1);
    sys.event(CoreEvent::Pending);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Err(Trap::Abandoned));
    assert_eq!(sys.load(CFSR), 1 << 19, "UFSR.NOCP of the preservation");
    assert!(sys.memory().word(FRAME_FP) == 0, "no stores");
}

#[test]
fn an_unready_fault_that_cannot_preempt_locks_up() {
    let mut sys = setup();
    sys.store(CPACR, 0xF << 20);
    sys.store(FPCCR, 0xC000_0001);
    sys.store(FPCAR, 0x3000_0000);
    sys.memory().fault(0x3000_0000..0x3000_0004);
    sys.pe(|c| c.cps(true, false, true));
    sys.event(CoreEvent::Pending);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Err(Trap::Abandoned));
    assert_eq!(*sys.core().run, Run::LockedUp);
    sys.pe(|c| c.regs.r[15] = 0x0800_0200);
    sys.event(CoreEvent::Trap(Trap::Abandoned));
    assert_eq!(
        (*sys.core().run, regs(&sys).r[15]),
        (Run::LockedUp, LOCKUP_PC)
    );
    assert_eq!(sys.warnings(), []);
}

#[test]
fn unpredictable_ready_bits_are_followed_with_a_warning() {
    let mut sys = setup();
    sys.store(CPACR, 0xF << 20);
    sys.store(FPCCR, 0xC000_0001 | 1 << 6);
    sys.event(CoreEvent::Pending);
    assert_eq!(check(&mut sys, FpCheckKind::Execute), Ok(0));
    assert_eq!(
        sys.warnings(),
        [Warning::from(CoreWarning::FpccrRdyWithoutHfrdy)]
    );
}

#[test]
fn take_preserve_fp_exception_follows_the_original_fault() {
    let mut sys = setup();
    sys.pe(|c| {
        assert!(!c.take_preserve_fp_exception(NO_FAULT));
        let monitor = c.create_exception(ExcNum::DEBUG_MONITOR, true);
        assert!(
            !c.take_preserve_fp_exception(monitor),
            "MONRDY clear: ignored"
        );
        c.set_fpccr_flag(FpccrUpdate::Hfrdy, true);
        c.set_fpccr_flag(FpccrUpdate::Monrdy, true);
        assert!(
            c.take_preserve_fp_exception(monitor),
            "pends a preempting DebugMonitor"
        );
        let mem = c.create_exception(ExcNum::MEM_MANAGE, true);
        assert!(
            c.take_preserve_fp_exception(mem),
            "MMRDY clear: a HardFault"
        );
        assert!(c.exc.is_pending(ExcNum::HARD_FAULT));
        let nmi = c.create_exception(ExcNum::NMI, true);
        assert!(c.take_preserve_fp_exception(nmi));
    });
}

#[test]
fn abandoning_without_a_lockup_changes_nothing() {
    let mut sys = setup();
    let before = *regs(&sys);
    sys.event(CoreEvent::Trap(Trap::Abandoned));
    assert_eq!(*regs(&sys), before);
    assert_eq!(*sys.core().run, Run::Running);
}

/// Every setter of an input of the `fp_ready` condition clears it (sealed derived state).
#[test]
fn every_writer_of_the_fp_ready_condition_clears_it() {
    let mut sys = setup();
    let writers: [fn(&mut Pe<'_>); 3] = [
        |c| c.set_mode(Mode::Handler(ExcNum(11))),
        |c| c.set_control(NPRIV, true),
        |c| c.set_fpccr_flag(FpccrUpdate::Lspact, false),
    ];
    for write in writers {
        sys.pe(|c| c.regs.set_fp_ready(FpChecked(())));
        assert!(regs(&sys).fp_ready());
        sys.pe(write);
        assert!(!regs(&sys).fp_ready());
    }
}

/// `PreserveFPState` clears `LSPACT` through the sealed writer, so it clears `fp_ready` too.
#[test]
fn preserve_fp_state_clears_fp_ready() {
    let mut sys = setup();
    sys.store(CPACR, 0xF << 20);
    sys.lend(|core, fx, regs, bus| {
        let mut c = Pe::new(core, regs);
        c.set_fpccr_flag(FpccrUpdate::Lspact, true);
        c.regs.set_fp_ready(FpChecked(()));
        assert!(!c.preserve_fp_state(fx, bus));
        assert!(!c.fpccr_flag(FpccrFlag::Lspact));
    });
    assert!(!regs(&sys).fp_ready());
}

#[test]
fn pure_fp_helpers_compute_on_the_core() {
    let mut sys = setup();
    let op = sim_isa_thumb::fp::FpOp::Add;
    let call = HelperCall {
        id: Helper::Fp(op),
        args: &[0x3F80_0000, 0x4000_0000, 0],
    };
    let r = sys.lend(|core, fx, regs, bus| Pe::new(core, regs).helper(fx, call, bus));
    assert_eq!(r, Ok(0x4040_0000));
}
