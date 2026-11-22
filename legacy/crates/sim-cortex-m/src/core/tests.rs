//! Core tests on the core bench ([`CoreBench`]): exception entry and return, tail chaining, faults and their
//! escalation, sleep, `SysTick` and interrupt lines end to end, FP context, special registers, helpers, the
//! translation configuration and the entry state.
//!
//! The setup section is the shared helpers of the crate's tests: the bench of a configured core ([`bench`],
//! [`setup`]), and [`Bench`], the bench's calls in the shapes the tests use (a call on [`Pe`], the reset sequence,
//! the clocks and lines, bus accesses that never fail).

use sim_machine::CoreBench;
use sim_periph::{Attrs, BusError, Freq, Power, Reset, RunEnd, Size, Warning};
use sim_types::{AccessKind, Addr, BusFault, BusFaultKind, Instant, SimDuration};

use super::*;
use crate::registers::SPSEL;
use crate::spec::CortexMConfig;

// ---------------------------------------------------------------- setup

/// The bench of the core: a machine around it, its window and the bench memory on its bus.
pub(crate) type System = CoreBench<CortexM>;

/// The processor clock and `SysTick`'s reference clock ([`Bench::clock`]).
pub(crate) const PROCESSOR: usize = 0;
pub(crate) const REFERENCE: usize = 1;

pub(crate) const VTOR: u32 = 0x0800_0000;
/// The addresses of `CFSR` and `HFSR`, which the fault tests read.
pub(crate) const CFSR: u32 = 0xE000_ED28;
pub(crate) const HFSR: u32 = 0xE000_ED2C;
pub(crate) const STACK_TOP: u32 = 0x2000_8000;
pub(crate) const PSP_TOP: u32 = 0x2000_4000;
pub(crate) const RETURN_PC: u32 = 0x0800_0400;
/// The interrupt lines of [`setup`]'s core.
const IRQS: u16 = CortexMSpec::CORTEX_M33.irqs();

/// The handler address of exception `n` (Thumb bit clear).
pub(crate) const fn handler(n: u16) -> u32 {
    0x0800_1000 + 0x10 * n as u32
}

/// The bench of a core with `spec` after power-on, its reset sequence pending; its outputs recorded
/// ([`CoreBench::history`]).
pub(crate) fn bench(spec: CortexMSpec) -> System {
    let cpu = CortexM::builder().spec(spec).build();
    let _recorded = (cpu.txev(), cpu.sysresetreq(), cpu.lockup());
    CoreBench::new(cpu).expect("the bench builds")
}

/// The vector table at [`VTOR`] for `vectors` entries: the stack pointer and each handler.
pub(crate) fn vectors(sys: &System, vectors: u16) {
    sys.memory().preload(VTOR, &[STACK_TOP]);
    for n in 1..vectors {
        sys.memory()
            .preload(VTOR + 4 * u32::from(n), &[handler(n) | 1]);
    }
}

/// A core with `spec` (`VTOR` resetting to [`VTOR`]) after its reset sequence, with a vector table for
/// `vectors` entries; the bench memory's log empty.
pub(crate) fn setup_with(spec: CortexMSpec, n: u16) -> System {
    let mut sys = bench(spec);
    vectors(&sys, n);
    sys.take_reset();
    sys.memory().clear_log();
    sys
}

/// A core without FPU, with 3 priority bits and 32 interrupts.
pub(crate) fn no_fpu() -> CortexMSpec {
    let config = CortexMConfig {
        irqs: 32,
        priority_bits: 3,
        fpu: false,
        ..CortexMSpec::CORTEX_M33.config()
    };
    CortexMSpec::new(config).unwrap()
}

/// A U585-configured core after reset.
pub(crate) fn setup() -> System {
    setup_with(CortexMSpec::CORTEX_M33, 16 + 126)
}

/// Enables and pends interrupt `irq` with `priority` through the NVIC registers.
pub(crate) fn pend_irq(sys: &mut System, irq: u16, priority: u8) {
    sys.store_sized(
        0xE000_E400 + u32::from(irq),
        Size::Byte,
        u32::from(priority),
    );
    let (word, bit) = (u32::from(irq / 32) * 4, 1 << (irq % 32));
    sys.store(0xE000_E100 + word, bit);
    sys.store(0xE000_E200 + word, bit);
}

pub(crate) fn ipsr(sys: &System) -> u16 {
    sys.core().mode().ipsr()
}

pub(crate) fn regs(sys: &System) -> &CortexMRegisters {
    sys.regs()
}

/// The bench's calls in the shapes of the core's tests.
pub(crate) trait Bench {
    /// `f` on the core with its guest registers ([`Pe`]), lent for one call of the machine.
    fn pe<R>(&mut self, f: impl FnOnce(&mut Pe<'_>) -> R) -> R;

    /// The core's reset sequence: the first `on_event` after power-on or a reset.
    fn take_reset(&mut self);

    /// `MRS` of `sysm` (a helper of translated code).
    fn mrs(&mut self, sysm: u8) -> u32;

    /// Drives interrupt line `irq` of the core.
    fn irq(&mut self, irq: u16, high: bool);

    /// Drives the core's clock `line` ([`PROCESSOR`], [`REFERENCE`]) with `freq` (off for `None`).
    fn clock(&mut self, line: usize, freq: Option<Freq>);

    /// The reset line takes `value`, then the time moves to its sampling 1 ps later (root-sampled, `k = 1`).
    fn set_reset(&mut self, value: Reset);

    /// The supply takes `value`, then the time moves to its sampling 1 ps later (root-sampled, `k = 1`).
    fn set_power(&mut self, value: Power);

    /// A system reset through the reset line: asserted, then released, each sampled 1 ps later.
    fn reset_system(&mut self);

    /// Power off and on again (a Cold reset), with the reset line held meanwhile, each step sampled 1 ps later.
    fn cycle_power(&mut self);

    /// A word read by privileged software at `addr`, which never fails.
    fn load(&mut self, addr: u32) -> u32;

    /// A word write by privileged software at `addr`, which never fails.
    fn store(&mut self, addr: u32, value: u32);

    /// A write of `size` by privileged software at `addr`, which never fails.
    fn store_sized(&mut self, addr: u32, size: Size, value: u32);

    /// A word read by the debugger at `addr`, which never fails.
    fn debug_load(&mut self, addr: u32) -> u32;

    /// A word write by the debugger at `addr`, which never fails.
    fn debug_store(&mut self, addr: u32, value: u32);

    /// How many items the core's `txev` and `sysresetreq` sent.
    fn pulses(&self) -> (usize, usize);
}

impl Bench for System {
    fn pe<R>(&mut self, f: impl FnOnce(&mut Pe<'_>) -> R) -> R {
        self.with_core(|core, _, regs| f(&mut Pe::new(core, regs)))
    }

    fn take_reset(&mut self) {
        assert!(*self.core().reset_pending, "a reset sequence is pending");
        self.event(CoreEvent::Pending);
        assert!(!*self.core().reset_pending, "it ran");
    }

    fn mrs(&mut self, sysm: u8) -> u32 {
        self.pe(|c| c.mrs(sysm))
    }

    fn irq(&mut self, irq: u16, high: bool) {
        let line = self.description().irq(irq.into());
        self.drive(&line, Level::from(high));
    }

    fn clock(&mut self, line: usize, freq: Option<Freq>) {
        let clocks = [
            self.description().processor_clock(),
            self.description().reference_clock(),
        ];
        self.drive_clock(&clocks[line], freq);
    }

    fn set_reset(&mut self, value: Reset) {
        let reset = self.description().reset();
        self.drive(&reset, value);
        self.advance(SimDuration::from_ps(1));
    }

    fn set_power(&mut self, value: Power) {
        let power = self.description().power();
        self.drive(&power, value);
        self.advance(SimDuration::from_ps(1));
    }

    fn reset_system(&mut self) {
        let reset = self.description().reset();
        self.system_reset(&reset);
    }

    fn cycle_power(&mut self) {
        let (reset, power) = (self.description().reset(), self.description().power());
        self.power_cycle(&reset, &power);
    }

    fn load(&mut self, addr: u32) -> u32 {
        self.read(addr).expect("privileged reads are never refused")
    }

    fn store(&mut self, addr: u32, value: u32) {
        assert_eq!(
            self.write(addr, value),
            Ok(()),
            "privileged writes are never refused"
        );
    }

    fn store_sized(&mut self, addr: u32, size: Size, value: u32) {
        let r = self.write_sized(addr, size, value);
        assert_eq!(r, Ok(()), "privileged writes are never refused");
    }

    fn debug_load(&mut self, addr: u32) -> u32 {
        self.debug_read(addr)
            .expect("debugger reads are never refused")
    }

    fn debug_store(&mut self, addr: u32, value: u32) {
        let r = self.debug_write(addr, value);
        assert_eq!(r, Ok(()), "debugger writes are never refused");
    }

    fn pulses(&self) -> (usize, usize) {
        let cpu = self.description();
        let (txev, sysresetreq) = (cpu.txev(), cpu.sysresetreq());
        (self.history(&txev).len(), self.history(&sysresetreq).len())
    }
}

/// The 8-word basic frame at `sp` in the bench memory.
fn frame(sys: &System, sp: u32) -> Vec<u32> {
    (0..8).map(|i| sys.memory().word(sp + 4 * i)).collect()
}

/// Sets distinct values in R0-R3, R12, LR, PC and the flags.
fn fill_regs(sys: &mut System) {
    sys.pe(|c| {
        for (v, r) in (0x1000..).zip([0, 1, 2, 3, 12, 14]) {
            c.regs.r[r] = v;
        }
        c.regs.r[15] = RETURN_PC;
        c.regs.set_n(true);
        (c.regs.c, c.regs.ge) = (1, 0b0101);
    });
}

fn bus_fault(addr: u32, kind: BusFaultKind) -> CoreEvent<Trap> {
    CoreEvent::BusFault(BusFault {
        addr: Addr::new(addr),
        kind,
    })
}

fn locked_up(sys: &System) -> bool {
    *sys.core().run == Run::LockedUp && sys.core().lockup() == Level::High
}

// ---------------------------------------------------------------- reset

#[test]
fn reset_loads_the_stack_pointer_and_entry_point() {
    let sys = setup();
    let s = regs(&sys);
    assert_eq!(
        (s.r[13], s.r[15], s.t, s.r[14]),
        (STACK_TOP, handler(1), 1, 0xFFFF_FFFF)
    );
    assert_eq!((ipsr(&sys), *sys.core().run), (0, Run::Running));
    assert_eq!(CortexM::LAYOUT.find("pc").map(|r| r.0), Some(15));
}

#[test]
fn a_faulting_reset_vector_locks_up_with_hardfault_active() {
    let mut sys = bench(CortexMSpec::CORTEX_M33);
    sys.memory().fault(VTOR + 4..VTOR + 8);
    sys.take_reset();
    assert!(locked_up(&sys));
    assert_eq!(regs(&sys).r[15], super::exception::LOCKUP_PC);
    assert!(sys.core().exc.is_active(ExcNum::HARD_FAULT));
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::LockedUp);
}

/// `run_ended` runs in an operation of the core's instance without a handler: the DCB's run
/// bookkeeping it writes is read by no output, so `lockup` (it reads `run`) keeps its value and nothing is booked,
/// for a running and for a locked-up core. (The framework side, a run hook that writes what the framework acts
/// on: `sim-periph` `src/core_model_tests.rs` `a_run_hook_is_booked_only_when_it_writes_what_the_framework_acts_on`.)
#[test]
fn the_run_hook_leaves_no_output_stale() {
    let running = setup();
    let mut locked = bench(CortexMSpec::CORTEX_M33);
    locked.memory().fault(VTOR + 4..VTOR + 8);
    locked.take_reset();
    let mut seen = Vec::new();
    // Boxed: two cores on the stack exceed the bound of `large_stack_arrays`.
    for mut sys in [Box::new(running), Box::new(locked)] {
        let before = (sys.core().lockup(), *sys.core().run, sys.booked());
        sys.run_ended(7, RunEnd::Stopped);
        assert_eq!((sys.core().lockup(), *sys.core().run, sys.booked()), before);
        seen.push(before.0);
    }
    assert_eq!(seen, [Level::Low, Level::High], "both levels covered");
}

/// IPSR stays 0 when the reset sequence locks up (its vector read faults): the core locks up in Thread mode, with
/// IPSR as a running core in Thread mode has it.
#[test]
fn a_lockup_in_the_reset_sequence_leaves_the_core_in_thread_mode() {
    let sys = setup();
    assert_eq!((ipsr(&sys), locked_up(&sys)), (0, false));
    let mut sys = bench(CortexMSpec::CORTEX_M33);
    sys.memory().fault(VTOR + 4..VTOR + 8);
    sys.take_reset();
    assert_eq!((ipsr(&sys), locked_up(&sys)), (0, true));
}

#[test]
fn a_fresh_core_starts_with_its_reset_sequence_pending() {
    let mut sys = bench(CortexMSpec::CORTEX_M33);
    vectors(&sys, 2);
    assert!(*sys.core().reset_pending);
    assert_eq!(sys.core().run_mode(), RunMode::Running);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Running);
    assert_eq!(
        (regs(&sys).r[13], regs(&sys).r[15]),
        (STACK_TOP, handler(1))
    );
    sys.pe(|c| c.regs.r[15] = handler(1) + 2);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    assert_eq!(regs(&sys).r[15], handler(1) + 2, "taken once: not again");
}

/// What is due after the reset sequence is taken in the same `on_event` (before, the machine called again);
/// the event itself is from before the reset and is dropped.
#[test]
fn an_interrupt_pending_before_the_reset_sequence_preempts_the_reset_handler() {
    let mut sys = bench(CortexMSpec::CORTEX_M33);
    vectors(&sys, 18);
    pend_irq(&mut sys, 1, 0x40);
    assert_eq!(sys.event(CoreEvent::Trap(Trap::Svc)), RunMode::Running);
    assert_eq!((ipsr(&sys), regs(&sys).r[15]), (17, handler(17)));
    assert_eq!(
        sys.memory().word(regs(&sys).r[13] + 0x18),
        handler(1),
        "returns to the reset handler's first instruction"
    );
    assert!(
        !sys.core().exc.is_pending(ExcNum::SVCALL),
        "the SVC from before the reset is dropped"
    );
}

#[test]
fn an_asserted_reset_holds_the_core_off_until_its_release() {
    let mut sys = setup();
    sys.pe(|c| c.regs.r[0] = 0x1234);
    sys.set_reset(Reset::Asserted);
    assert_eq!(sys.core().run_mode(), RunMode::Off);
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::Off,
        "nothing happens while held in reset"
    );
    sys.set_reset(Reset::Released);
    assert_eq!(sys.core().run_mode(), RunMode::Running);
    sys.take_reset();
    let s = regs(&sys);
    assert_eq!(
        (s.r[13], s.r[15], s.r[0]),
        (STACK_TOP, handler(1), 0x1234),
        "R0 is UNKNOWN: kept"
    );
    assert_eq!(
        (sys.event(CoreEvent::Pending), ipsr(&sys), regs(&sys).r[15]),
        (RunMode::Running, 0, handler(1)),
        "nothing more to take"
    );
}

/// A reset ends Debug state (power-and-reset.md "The core"), and the reset sequence reads the vectors through `VTOR`
/// at its reset value (a bootloader's `VTOR` does not survive `SYSRESETREQ`).
#[test]
fn a_reset_ends_debug_state_and_restarts_from_the_boot_vectors() {
    let mut sys = setup();
    sys.debug_store(0xE000_EDF0, 0xA05F_0003);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Halted);
    sys.store(0xE000_ED08, 0x2000_0000);
    sys.reset_system();
    assert_eq!(sys.load(0xE000_ED08), VTOR);
    sys.take_reset();
    assert_eq!(sys.core().run_mode(), RunMode::Running, "C_HALT resets");
    assert_eq!(regs(&sys).r[15], handler(1));
}

/// A reset keeps the core's copy of the mask registers, as the guest registers keep their masks until the reset
/// sequence clears both.
#[test]
fn the_copy_of_the_masks_follows_the_registers_over_a_reset() {
    let mut sys = setup();
    sys.pe(|c| c.cps(true, true, false));
    let copy_is_the_registers = |sys: &System| {
        assert_eq!(sys.core().masks.get(), regs(sys).masks());
        regs(sys).masks().primask
    };
    sys.set_reset(Reset::Asserted);
    assert!(copy_is_the_registers(&sys), "a Warm reset keeps PRIMASK");
    sys.set_power(Power::Off);
    sys.set_power(Power::On);
    assert!(copy_is_the_registers(&sys), "and a Cold reset too");
    sys.set_reset(Reset::Released);
    sys.take_reset();
    assert!(
        !copy_is_the_registers(&sys),
        "the reset sequence clears both"
    );
}

#[test]
fn power_off_holds_the_core_off_and_power_on_is_a_cold_reset() {
    let mut sys = setup();
    sys.set_power(Power::Off);
    assert_eq!(sys.core().run_mode(), RunMode::Off);
    sys.set_reset(Reset::Asserted);
    sys.set_reset(Reset::Released);
    assert_eq!(sys.core().run_mode(), RunMode::Off, "no power: still off");
    sys.pe(|c| (c.regs.r[0], c.regs.s[3]) = (5, 7));
    sys.set_power(Power::On);
    assert_eq!(sys.core().run_mode(), RunMode::Running);
    sys.reset_system();
    sys.take_reset();
    assert_eq!(
        (regs(&sys).r[0], regs(&sys).s[3]),
        (0, 0),
        "power-on, then a warm reset before the reset sequence: the registers are new"
    );
    assert_eq!(regs(&sys).n(), 0, "the power-on flags");
    sys.set_reset(Reset::Asserted);
    sys.set_power(Power::Off);
    sys.set_power(Power::On);
    assert_eq!(
        sys.core().run_mode(),
        RunMode::Off,
        "power-on with the reset line asserted"
    );
}

/// A reset holds a core in Debug state or asleep off until its release, and the release leaves it running with its
/// reset sequence pending (power-and-reset.md "The core").
#[test]
fn a_reset_holds_a_halted_or_sleeping_core_off_until_its_release() {
    for halted in [true, false] {
        let mut sys = setup();
        if halted {
            sys.debug_store(0xE000_EDF0, 0xA05F_0003);
            assert_eq!(sys.event(CoreEvent::Ran), RunMode::Halted);
        } else {
            let wfi = CoreEvent::Wait(WaitFor::Interrupt);
            assert_eq!(sys.event(wfi), RunMode::Sleeping(WaitFor::Interrupt));
        }
        sys.set_reset(Reset::Asserted);
        assert_eq!(sys.core().run_mode(), RunMode::Off, "halted: {halted}");
        assert_eq!(sys.event(CoreEvent::Pending), RunMode::Off, "held");
        sys.set_reset(Reset::Released);
        assert_eq!(sys.core().run_mode(), RunMode::Running, "halted: {halted}");
        assert!(*sys.core().reset_pending);
    }
}

#[test]
fn interrupt_lines_held_high_pend_again_after_a_reset() {
    let mut sys = setup();
    sys.irq(3, true);
    sys.reset_system();
    sys.take_reset();
    assert_eq!(sys.load(0xE000_E200), 1 << 3, "pending again");
}

#[test]
fn a_warm_reset_keeps_dfsr_and_a_cold_one_clears_it() {
    let mut sys = setup();
    sys.event(CoreEvent::Trap(Trap::Bkpt(0)));
    assert_eq!(sys.load(0xE000_ED30), 0b10, "DFSR.BKPT");
    sys.reset_system();
    assert_eq!(sys.load(0xE000_ED30), 0b10, "Cold reset only");
    assert_eq!(sys.load(0xE000_ED2C), 0, "HFSR resets");
    sys.cycle_power();
    assert_eq!(sys.load(0xE000_ED30), 0);
}

/// Both reset kinds return the registers without a Cold-reset-only value to their reset values: `VTOR` to the
/// boot address, `CCR`, `CPACR`, `SHPR`, `SHCSR`, the NVIC enables and priorities, and `SysTick` and the MPU
/// control [DDI0553 rB.z §B1.1 p.61] (a Cold reset includes a Warm one, debug.md §7).
#[test]
fn either_reset_kind_returns_the_system_registers_to_their_reset_values() {
    const REGS: [u32; 9] = [
        0xE000_ED08, // VTOR
        0xE000_ED14, // CCR
        0xE000_ED88, // CPACR
        0xE000_ED20, // SHPR3
        0xE000_ED24, // SHCSR
        0xE000_E100, // NVIC_ISER0
        0xE000_E400, // NVIC_IPR0
        0xE000_E014, // SYST_RVR
        0xE000_ED94, // MPU_CTRL
    ];
    for cold in [false, true] {
        let mut sys = setup();
        let reset: Vec<u32> = REGS.iter().map(|&a| sys.load(a)).collect();
        sys.store(0xE000_ED08, 0x2000_0000);
        sys.store(0xE000_ED14, 0x10);
        sys.store(0xE000_ED88, 0x00F0_0000);
        sys.store(0xE000_ED20, 0xE000_0000);
        sys.store(0xE000_ED24, 1 << 16);
        sys.store(0xE000_E100, 0b1000);
        sys.store(0xE000_E400, 0x40);
        sys.store(0xE000_E014, 0x1234);
        sys.store(0xE000_ED94, 0b111);
        assert!(REGS.iter().zip(&reset).any(|(&a, &v)| sys.load(a) != v));
        if cold {
            sys.cycle_power();
        } else {
            sys.reset_system();
        }
        let after: Vec<u32> = REGS.iter().map(|&a| sys.load(a)).collect();
        assert_eq!(after, reset, "cold: {cold}");
    }
}

// ---------------------------------------------------------------- entry and return

#[test]
fn an_interrupt_stacks_the_basic_frame_and_enters_its_handler() {
    let mut sys = setup();
    fill_regs(&mut sys);
    sys.pe(|c| c.regs.excl_valid = 1);
    pend_irq(&mut sys, 3, 0x40);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    let sp = STACK_TOP - 0x20;
    let xpsr = 0xA000_0000 | 1 << 24 | 0b0101 << 16;
    assert_eq!(
        frame(&sys, sp),
        [
            0x1000, 0x1001, 0x1002, 0x1003, 0x1004, 0x1005, RETURN_PC, xpsr
        ]
    );
    let s = regs(&sys);
    assert_eq!((s.r[13], s.r[14], s.r[15]), (sp, 0xFFFF_FFB8, handler(19)));
    assert_eq!(ipsr(&sys), 19);
    let exc = &sys.core().exc;
    assert!(exc.is_active(ExcNum(19)) && !exc.is_pending(ExcNum(19)));
    assert_eq!(s.excl_valid, 0, "entry clears the exclusive monitor");
    assert!(
        sys.memory()
            .log()
            .iter()
            .all(|(k, ..)| *k != AccessKind::Data)
    );
}

#[test]
fn the_exception_return_unstacks_and_resumes() {
    let mut sys = setup();
    fill_regs(&mut sys);
    pend_irq(&mut sys, 3, 0x40);
    sys.event(CoreEvent::Pending);
    sys.pe(|c| {
        c.regs.set_n(false);
        (c.regs.r[0], c.regs.excl_valid) = (0xDEAD, 1);
    });
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    let s = regs(&sys);
    assert_eq!(
        (s.r[0], s.r[14], s.r[15], s.r[13]),
        (0x1000, 0x1005, RETURN_PC, STACK_TOP)
    );
    assert_eq!((s.n(), s.c, s.ge, s.t, s.excl_valid), (1, 1, 0b0101, 1, 0));
    assert_eq!(ipsr(&sys), 0);
    assert!(!sys.core().exc.is_active(ExcNum(19)));
}

#[test]
fn stacking_has_the_privilege_of_the_stacked_context_and_vector_fetches_are_privileged() {
    // PushStack and PopStack pass the mode of the stacked context to Stack() [DDI0553 rB.z §E2.1.335
    // p.2061-2062, §E2.1.330 p.2056, §E2.1.394 p.2077]; Vector[] reads privileged [DDI0553 rB.z §E2.1.426
    // p.2091].
    for npriv in [false, true] {
        let mut sys = setup();
        sys.pe(|c| c.msr(20, 0, u32::from(npriv)));
        pend_irq(&mut sys, 0, 0);
        sys.event(CoreEvent::Ran);
        sys.event(CoreEvent::IndirectBranch {
            target: 0xFFFF_FFF9,
            stop_cycles: 0,
        });
        assert_eq!(ipsr(&sys), 0, "returned to Thread mode");
        let log = sys.memory().log();
        let by_kind = |kind, write: bool| -> Vec<bool> {
            let log = log.iter().filter(|e| e.0 == kind && e.2.is_some() == write);
            log.map(|e| e.3).collect()
        };
        let stacked = !npriv;
        assert_eq!(by_kind(AccessKind::Stack, true), [stacked; 8], "push");
        assert_eq!(by_kind(AccessKind::VectorFetch, false), [true], "vector");
        assert_eq!(by_kind(AccessKind::Stack, false), [stacked; 8], "pop");
    }
}

#[test]
fn thread_code_on_the_process_stack_returns_with_spsel() {
    let mut sys = setup();
    sys.pe(|c| {
        c.msr(9, 0, PSP_TOP);
        c.msr(20, 0, 2);
    });
    assert_eq!(
        (regs(&sys).r[13], regs(&sys).sp_inactive),
        (PSP_TOP, STACK_TOP)
    );
    let c = &mut sys;
    assert_eq!((c.mrs(8), c.mrs(9), c.mrs(20)), (STACK_TOP, PSP_TOP, 2));
    pend_irq(&mut sys, 0, 0);
    sys.event(CoreEvent::Ran);
    assert_eq!(regs(&sys).r[14], 0xFFFF_FFBC);
    assert_eq!(
        (regs(&sys).r[13], regs(&sys).sp_inactive),
        (STACK_TOP, PSP_TOP - 0x20)
    );
    assert_eq!(sys.mrs(20), 0, "SPSEL cleared in Handler mode");
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFBC,
        stop_cycles: 0,
    });
    assert_eq!(
        (regs(&sys).r[13], regs(&sys).sp_inactive),
        (PSP_TOP, STACK_TOP)
    );
    assert_eq!(sys.mrs(20), 2);
}

#[test]
fn a_misaligned_stack_is_realigned_and_restored() {
    let mut sys = setup();
    sys.pe(|c| c.regs.r[13] = STACK_TOP - 4);
    pend_irq(&mut sys, 0, 0);
    sys.event(CoreEvent::Ran);
    let sp = STACK_TOP - 0x28;
    assert_eq!(regs(&sys).r[13], sp);
    assert_eq!(sys.memory().word(sp + 0x1C) >> 9 & 1, 1, "RETPSR.SPREALIGN");
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!(regs(&sys).r[13], STACK_TOP - 4);
}

#[test]
fn a_higher_priority_interrupt_preempts_a_handler() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x80);
    sys.event(CoreEvent::Ran);
    pend_irq(&mut sys, 2, 0x80);
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 17, "same priority does not preempt");
    pend_irq(&mut sys, 4, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(&sys), regs(&sys).r[14]), (20, 0xFFFF_FFB0));
    assert_eq!(regs(&sys).r[13], STACK_TOP - 0x40);
    assert_eq!(sys.load(0xE000_ED04) >> 11 & 1, 0, "RETTOBASE: two active");
}

#[test]
fn returns_tail_chain_into_pending_exceptions() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    pend_irq(&mut sys, 2, 0x80);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 17);
    sys.memory().clear_log();
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!(ipsr(&sys), 18);
    assert_eq!(regs(&sys).r[13], STACK_TOP - 0x20, "frame kept");
    assert_eq!(regs(&sys).r[14], 0xFFFF_FFB8);
    let kinds: Vec<AccessKind> = sys.memory().log().iter().map(|(k, ..)| *k).collect();
    assert_eq!(
        kinds,
        [AccessKind::VectorFetch],
        "no unstacking, no stacking"
    );
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!((ipsr(&sys), regs(&sys).r[13]), (0, STACK_TOP));
}

#[test]
fn exception_entry_tail_chain_and_return_take_their_cycles() {
    let mut fresh = bench(CortexMSpec::CORTEX_M33);
    assert_eq!(
        fresh.event_cycles(CoreEvent::Pending),
        0,
        "the reset sequence counts none"
    );
    let mut sys = setup();
    assert_eq!(sys.event_cycles(CoreEvent::Ran), 0, "nothing taken");
    pend_irq(&mut sys, 1, 0x40);
    pend_irq(&mut sys, 2, 0x80);
    assert_eq!(sys.event_cycles(CoreEvent::Ran), 12, "entry");
    let ret = CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    };
    assert_eq!(sys.event_cycles(ret), 6, "tail chain");
    assert_eq!(sys.event_cycles(ret), 10, "return");
    sys.set_reset(Reset::Asserted);
    assert_eq!(sys.event_cycles(CoreEvent::Ran), 0, "held in reset");
}

#[test]
fn prigroup_decides_preemption_by_group_priority() {
    let mut sys = setup();
    sys.store(0xE000_ED0C, 0x05FA_0600);
    assert_eq!(sys.load(0xE000_ED0C), 0xFA05_2600);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    pend_irq(&mut sys, 2, 0x00);
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 17, "PRIGROUP 6: 0x00 and 0x40 share group 0");
    sys.store(0xE000_ED0C, 0x05FA_0500);
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 18, "PRIGROUP 5: groups 0x00 and 0x40");
    sys.store(0xE000_ED0C, 0x1234_0700);
    assert_eq!(
        sys.load(0xE000_ED0C) >> 8 & 7,
        5,
        "a write without VECTKEY is ignored"
    );
}

#[test]
fn masks_hold_off_interrupts() {
    let mut sys = setup();
    sys.pe(|c| c.cps(true, true, false));
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 0, "PRIMASK");
    sys.pe(|c| {
        c.cps(false, true, false);
        c.msr(17, 0, 0x4F);
    });
    assert_eq!(sys.mrs(17), 0x40, "low priority bits are RAZ/WI");
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 0, "BASEPRI 0x40 masks priority 0x40");
    sys.pe(|c| {
        c.msr(17, 0, 0);
        c.msr(19, 0, 1);
    });
    assert_eq!(sys.mrs(19), 1);
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 0, "FAULTMASK");
    sys.pe(|c| c.cps(false, false, true));
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 17);
}

#[test]
fn basepri_max_only_raises_the_priority() {
    let mut sys = setup();
    sys.pe(|c| {
        c.msr(17, 0, 0x40);
        c.msr(18, 0, 0x80);
        assert_eq!(c.mrs(18), 0x40, "BASEPRI_MAX only raises the priority");
        c.msr(18, 0, 0x20);
        assert_eq!(c.mrs(17), 0x20);
        c.msr(17, 0, 0);
        c.msr(18, 0, 0x60);
        assert_eq!(c.mrs(17), 0x60, "BASEPRI_MAX from 0");
        c.msr(18, 0, 0);
        assert_eq!(c.mrs(17), 0x60, "BASEPRI_MAX ignores 0");
    });
}

#[test]
fn faultmask_is_cleared_on_return_and_cannot_be_set_at_priority_minus_one() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.pe(|c| c.msr(19, 0, 1));
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert!(
        !regs(&sys).masks().faultmask,
        "cleared on return from priority >= 0"
    );
    sys.pe(|c| {
        c.cps(true, false, true);
        assert!(c.regs.masks().faultmask);
        c.msr(19, 0, 0);
        c.exc.set_active(ExcNum::HARD_FAULT, true, IRQS);
        c.cps(true, false, true);
        c.msr(19, 0, 1);
        assert!(!c.regs.masks().faultmask, "execution priority -1");
    });
}

// ---------------------------------------------------------------- SVC, faults, lockup

#[test]
fn svc_enters_svcall_with_the_next_instruction_as_return_address() {
    let mut sys = setup();
    fill_regs(&mut sys);
    sys.event(CoreEvent::Trap(Trap::Svc));
    assert_eq!(
        (ipsr(&sys), sys.memory().word(STACK_TOP - 0x20 + 0x18)),
        (11, RETURN_PC)
    );
}

#[test]
fn svc_without_sufficient_priority_escalates_to_hardfault() {
    let mut sys = setup();
    sys.pe(|c| c.cps(true, true, false));
    sys.event(CoreEvent::Trap(Trap::Svc));
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(sys.load(0xE000_ED2C), 1 << 30, "FORCED");
}

#[test]
fn usage_faults_escalate_when_disabled_and_lock_up_in_hardfault() {
    let mut sys = setup();
    let undef = CoreEvent::Trap(Trap::Undefined);
    sys.event(undef);
    assert_eq!(ipsr(&sys), 3, "UsageFault disabled: HardFault");
    assert_eq!(sys.load(0xE000_ED28), 1 << 16, "UFSR.UNDEFINSTR");
    assert_eq!(sys.event(undef), RunMode::LockedUp, "fault in HardFault");
    assert!(locked_up(&sys));
}

#[test]
fn nmi_leaves_lockup() {
    let mut sys = setup();
    let undef = CoreEvent::Trap(Trap::Undefined);
    sys.event(undef);
    sys.event(undef);
    assert_eq!(regs(&sys).r[15], 0xEFFF_FFFE);
    assert_eq!(sys.load(0xE000_EDF0) >> 19 & 1, 1, "DHCSR.S_LOCKUP");
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::LockedUp);
    sys.store(0xE000_ED04, 1 << 31);
    assert_eq!(
        sys.event(CoreEvent::Ran),
        RunMode::Running,
        "NMI leaves lockup"
    );
    assert_eq!((ipsr(&sys), regs(&sys).r[15]), (2, handler(2)));
    assert_eq!(sys.core().lockup(), Level::Low);
    assert_eq!(
        sys.memory().word(regs(&sys).r[13] + 0x18),
        0xEFFF_FFFE,
        "return address"
    );
}

#[test]
fn enabled_faults_are_taken_with_their_status() {
    let mut sys = setup();
    sys.store(0xE000_ED24, 0x7 << 16);
    assert_eq!(sys.load(0xE000_ED24), 0x7 << 16);
    let faults = [
        (
            CoreEvent::Trap(Trap::Usage(UsageFault::DivByZero)),
            6,
            1 << 25,
        ),
        (
            CoreEvent::Trap(Trap::Usage(UsageFault::Unaligned)),
            6,
            1 << 24,
        ),
        (
            CoreEvent::Trap(Trap::Usage(UsageFault::InvState)),
            6,
            1 << 17,
        ),
        (CoreEvent::Trap(Trap::Usage(UsageFault::NoCp)), 6, 1 << 19),
        (CoreEvent::Trap(Trap::Usage(UsageFault::InvPc)), 6, 1 << 18),
        (
            CoreEvent::Trap(Trap::Usage(UsageFault::StackOverflow)),
            6,
            1 << 20,
        ),
        (
            bus_fault(0x6000_0000, BusFaultKind::Data),
            5,
            1 << 15 | 1 << 9,
        ),
        (bus_fault(0x0800_0000, BusFaultKind::Fetch), 5, 1 << 8),
        (bus_fault(0x2000_0000, BusFaultKind::Stack), 5, 1 << 12),
    ];
    for (f, n, cfsr) in faults {
        sys.event(f);
        assert_eq!(ipsr(&sys), n, "{f:?}");
        assert_eq!(sys.load(0xE000_ED28) & cfsr, cfsr, "{f:?}");
        sys.store(0xE000_ED28, u32::MAX);
        assert_eq!(sys.load(0xE000_ED28), 0, "CFSR is write-1-to-clear");
        sys.pe(|c| {
            c.exc.set_active(ExcNum(n), false, IRQS);
            c.set_mode(super::exceptions::Mode::Thread);
        });
    }
    assert_eq!(sys.load(0xE000_ED38), 0x6000_0000, "BFAR");
}

#[test]
fn a_vector_fetch_bus_fault_is_a_hardfault_with_vecttbl() {
    let mut sys = setup();
    sys.event(bus_fault(VTOR, BusFaultKind::VectorFetch));
    assert_eq!((ipsr(&sys), sys.load(0xE000_ED2C)), (3, 1 << 1));
}

#[test]
fn bfhfnmign_ignores_data_bus_faults_at_negative_priority() {
    let mut sys = setup();
    sys.store(0xE000_ED14, 1 << 8);
    sys.pe(|c| c.cps(true, false, true));
    let r = sys.event(bus_fault(4, BusFaultKind::Data));
    assert_eq!((r, ipsr(&sys)), (RunMode::Running, 0));
    assert_eq!(sys.load(0xE000_ED28), 1 << 15 | 1 << 9);
}

/// Runs an ignored data fault of the instruction (`first` halfword, then `second`) at `pc` with `it` as ITSTATE.
fn ignored_fault_at(pc: u32, it: u8, words: &[(u32, u32)]) -> System {
    let mut sys = setup();
    for &(addr, word) in words {
        sys.memory().preload(addr, &[word]);
    }
    sys.store(0xE000_ED14, 1 << 8);
    sys.pe(|c| {
        c.cps(true, false, true);
        c.regs.r[15] = pc;
        c.regs.it = it;
    });
    sys.event(bus_fault(0x6000_0000, BusFaultKind::Data));
    sys
}

#[test]
fn an_ignored_bus_fault_resumes_after_a_16_bit_instruction() {
    let sys = ignored_fault_at(0x0800_0102, 0, &[(0x0800_0100, 0x6800_0000)]);
    assert_eq!(regs(&sys).r[15], 0x0800_0104);
}

#[test]
fn an_ignored_bus_fault_resumes_after_a_32_bit_instruction() {
    let sys = ignored_fault_at(0x0800_0100, 0, &[(0x0800_0100, 0x0000_F8D0)]);
    assert_eq!(regs(&sys).r[15], 0x0800_0104);
    let sys = ignored_fault_at(0x0800_0102, 0, &[(0x0800_0100, 0xE892_0000)]);
    assert_eq!(regs(&sys).r[15], 0x0800_0106, "upper halfword, 0b11101");
}

#[test]
fn an_ignored_bus_fault_advances_itstate() {
    let sys = ignored_fault_at(0x0800_0100, 0b0000_1000, &[(0x0800_0100, 0x6800)]);
    assert_eq!(regs(&sys).it, 0, "last instruction of the block");
}

#[test]
fn an_ignored_bus_fault_whose_instruction_cannot_be_read_is_taken() {
    let mut sys = setup();
    sys.memory().fault(0x0800_0100..0x0800_0104);
    sys.store(0xE000_ED14, 1 << 8);
    sys.pe(|c| {
        c.cps(true, false, true);
        c.regs.r[15] = 0x0800_0100;
    });
    sys.event(bus_fault(0x6000_0000, BusFaultKind::Data));
    assert!(
        locked_up(&sys),
        "not ignored: a fault at priority -1 locks up"
    );
}

#[test]
fn sysresetreq_is_a_pulse_to_the_machine() {
    let mut sys = setup();
    sys.store(0xE000_ED0C, 0x05FA_0004);
    assert_eq!(sys.pulses().1, 1);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    sys.store(0xE000_ED0C, 0x0000_0004);
    assert_eq!(sys.pulses().1, 1, "no VECTKEY: ignored");
}

// ---------------------------------------------------------------- stacking faults and limits

#[test]
fn a_stacking_fault_is_a_derived_hardfault() {
    let mut sys = setup();
    sys.memory().fault(STACK_TOP - 0x20..STACK_TOP);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(
        ipsr(&sys),
        3,
        "BusFault disabled: escalated, beats the interrupt"
    );
    assert!(
        sys.core().exc.is_pending(ExcNum(17)),
        "the interrupt stays pending"
    );
    assert_eq!(sys.load(CFSR), 1 << 12, "STKERR");
    assert_eq!(sys.load(HFSR), 1 << 30);
    assert_eq!(regs(&sys).r[14], 0xFFFF_FFB8);
}

#[test]
fn a_derived_fault_of_lower_priority_is_pended_behind_the_original() {
    let mut sys = setup();
    sys.store(0xE000_ED24, 1 << 17);
    sys.store(0xE000_ED18, 0x0000_C000);
    sys.memory().fault(STACK_TOP - 0x20..STACK_TOP);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 17, "the interrupt is entered");
    assert!(sys.core().exc.is_pending(ExcNum::BUS_FAULT));
}

#[test]
fn a_vector_fetch_fault_is_terminal() {
    let mut sys = setup();
    sys.memory().fault(VTOR + 4 * 17..VTOR + 4 * 18);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(sys.load(HFSR), 1 << 1, "VECTTBL");
    assert!(sys.core().exc.is_pending(ExcNum(17)));
}

#[test]
fn a_vector_fetch_fault_in_hardfault_locks_up() {
    let mut sys = setup();
    sys.memory().fault(VTOR + 12..VTOR + 16);
    let r = sys.event(bus_fault(0, BusFaultKind::Fetch));
    assert!(r == RunMode::LockedUp && locked_up(&sys));
    assert!(sys.core().exc.is_active(ExcNum::HARD_FAULT));
}

#[test]
fn stack_limit_violation_on_entry_raises_stkof() {
    let mut sys = setup();
    sys.pe(|c| c.msr(10, 0, STACK_TOP - 0x10));
    assert_eq!(sys.mrs(10), STACK_TOP - 0x10);
    sys.store(0xE000_ED24, 1 << 18);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 6, "UsageFault STKOF beats the interrupt");
    assert_eq!(sys.load(CFSR), 1 << 20);
    assert_eq!(regs(&sys).r[13], STACK_TOP - 0x10, "SP set to the limit");
    assert!(
        sys.memory()
            .log()
            .iter()
            .all(|&(_, a, w, _)| w.is_none() || a >= STACK_TOP - 0x10)
    );
}

#[test]
fn a_frame_whose_pointer_violates_the_limit_stores_nothing() {
    // "Push non-violating locations" is IMPLEMENTATION DEFINED; simulator choice: no stores, not even of the
    // words at or above the limit [DDI0553 rB.z §E2.1.394 p.2077].
    let mut sys = setup();
    sys.pe(|c| c.msr(10, 0, STACK_TOP - 0x10));
    sys.store(0xE000_ED24, 1 << 18);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(
        sys.load(CFSR),
        1 << 20,
        "the frame pointer STACK_TOP - 0x20 violates the limit"
    );
    assert!(
        sys.memory().log().iter().all(|e| e.2.is_none()),
        "no store, not even of the four words above the limit"
    );
}

#[test]
fn stores_of_a_frame_that_wraps_below_the_limit_are_skipped() {
    let mut sys = setup();
    sys.pe(|c| c.regs.r[13] = 0x10);
    sys.pe(|c| c.msr(10, 0, 0x8));
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(
        regs(&sys).r[13],
        0xFFFF_FFF0,
        "the frame pointer itself is above the limit"
    );
    let written: Vec<u32> = sys
        .memory()
        .log()
        .iter()
        .filter(|e| e.2.is_some())
        .map(|e| e.1)
        .collect();
    let expected = [0xFFFF_FFF0, 0xFFFF_FFF4, 0xFFFF_FFF8, 0xFFFF_FFFC, 0x8, 0xC];
    assert_eq!(
        written, expected,
        "R12 and LR wrap to 0x0 and 0x4, below the limit"
    );
}

#[test]
fn stkofhfnmign_lifts_the_limit_at_negative_priority() {
    let mut sys = setup();
    sys.pe(|c| c.msr(10, 0, STACK_TOP));
    assert!(sys.pe(|c| c.violates_limit(Stack::Main, STACK_TOP - 8)));
    sys.pe(|c| c.cps(true, false, true));
    sys.store(0xE000_ED14, 1 << 10);
    assert!(!sys.pe(|c| c.violates_limit(Stack::Main, STACK_TOP - 8)));
}

// ---------------------------------------------------------------- the register list

/// The core's model as its description creates it, for a Cortex-M33.
fn created() -> <CortexM as sim_periph::model::Description>::Model {
    use sim_periph::model::Description;
    CortexM::builder()
        .spec(CortexMSpec::CORTEX_M33)
        .build()
        .create()
}

/// The register list ends at `MVFR2` (its image layout's extent); the register table's extent is the window,
/// which is larger (the list's `window 0xF000;`).
#[test]
fn the_register_list_covers_the_window_up_to_the_fp_registers() {
    use sim_periph::model::ModelDef;
    let model = created();
    let table = <<CortexM as sim_periph::model::Description>::Model as ModelDef>::REGISTERS
        .expect("the core has registers");
    let (_, layout) = (table.image)(&model).expect("the block hands its image over");
    assert_eq!(layout.extent_words() * 4, 0xEF4C, "the end of MVFR2");
    assert_eq!(table.extent, CortexM::SIZE, "the window");
    let mut sys = setup();
    assert_eq!(sys.load(0xE000_ED08), 0x0800_0000, "VTOR");
    assert_eq!(
        sys.load(0xE000_ED40),
        0x30,
        "ID_PFR0 from CortexMSpec::features"
    );
    assert_eq!(sys.load(0xE000_ED14), 0x201, "CCR");
    assert_eq!(sys.load(0xE000_E008), 0, "ACTLR is not modeled: RAZ");
    assert!(
        matches!(sys.warnings(), [Warning::Unmapped { .. }]),
        "{:?}",
        sys.warnings()
    );
}

/// The core's block is the one large image of a board: its stored words up to 0xEF4C (the end of `MVFR2`) and its
/// view slots fill 16 pages, and its registers lie at their offsets with their store masks, as the model's register
/// table hands them over. (The access check leaves every register only its view slot apart: the macro's rule,
/// `sim-regs-macro` `module/bus_tests.rs`.)
#[test]
fn the_image_layout_follows_the_descriptors() {
    use sim_periph::model::ModelDef;
    let model = created();
    let table = <<CortexM as sim_periph::model::Description>::Model as ModelDef>::REGISTERS
        .expect("the core has registers");
    let (pages, layout): (_, &'static sim_types::image::ImageLayout) =
        (table.image)(&model).expect("the block hands its image over");
    assert_eq!(pages.len(), 16);
    assert_eq!(layout.extent_words(), 0xEF4C / 4);
    for (i, desc) in (table.descs)(&model).iter().enumerate() {
        let word = desc.offset as usize / 4;
        assert_eq!(layout.register(word), Some(i), "{}", desc.name);
        assert_eq!(layout.mask(i), desc.writable(), "{}", desc.name);
    }
}

/// The identification registers are views of the configuration (`CortexMSpec`): the ID registers, `MVFR0-2`, and
/// `CPUID`.
#[test]
fn the_identification_registers_read_the_spec() {
    let (spec, f) = (CortexMSpec::CORTEX_M33, CortexMSpec::CORTEX_M33.features());
    let mut sys = setup();
    let ids = [f.pfr[0], f.pfr[1], f.dfr0, f.afr0]
        .into_iter()
        .chain(f.mmfr)
        .chain(f.isar);
    for (addr, value) in (0xE000_ED40..).step_by(4).zip(ids) {
        assert_eq!(sys.load(addr), value, "{addr:#X}");
    }
    for (addr, value) in (0xE000_EF40..).step_by(4).zip(f.mvfr) {
        assert_eq!(sys.load(addr), value, "{addr:#X}");
    }
    assert_eq!(sys.load(0xE000_ED00), spec.cpuid(), "CPUID");
}

/// The configuration registers are views of the configuration (`CortexMSpec`): `SYST_CALIB`, `ICTR`, `MPU_TYPE`,
/// and the comparator counts of `DWT_CTRL` and `FP_CTRL`.
#[test]
fn the_configuration_registers_read_the_spec() {
    let (spec, f) = (CortexMSpec::CORTEX_M33, CortexMSpec::CORTEX_M33.features());
    let mut sys = setup();
    assert_eq!(sys.load(0xE000_E01C), f.syst_calib, "SYST_CALIB");
    assert_eq!(
        sys.load(0xE000_E004),
        u32::from((spec.irqs() - 1) / 32),
        "ICTR"
    );
    assert_eq!(
        sys.load(0xE000_ED90),
        u32::from(spec.mpu_regions()) << 8,
        "MPU_TYPE"
    );
    let dwt = sys.load(0xE000_1000);
    assert_eq!(dwt >> 28, u32::from(spec.dwt_comparators()), "NUMCOMP");
    let fp = sys.load(0xE000_2000);
    let num_code = fp >> 4 & 0xF | (fp >> 12 & 7) << 4;
    assert_eq!(
        (fp >> 28, num_code),
        (1, u32::from(spec.fpb_comparators())),
        "REV, NUM_CODE"
    );
}
// ---------------------------------------------------------------- return faults

#[test]
fn an_unstacking_fault_tail_chains_into_the_fault() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.memory().fault(STACK_TOP - 0x20..STACK_TOP);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(sys.load(CFSR), 1 << 11, "UNSTKERR");
    assert_eq!(regs(&sys).r[13], STACK_TOP - 0x20, "frame still present");
    assert_eq!(regs(&sys).r[14], 0xFFFF_FFB8);
}

#[test]
fn returning_from_an_inactive_exception_is_invpc() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.pe(|c| c.exc.set_active(ExcNum(17), false, IRQS));
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(sys.load(CFSR), 1 << 18, "INVPC");
}

#[test]
fn a_return_to_handler_mode_with_a_thread_frame_is_invpc() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.store(0xE000_ED24, 1 << 18);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB0,
        stop_cycles: 0,
    });
    assert_eq!(
        ipsr(&sys),
        6,
        "RETPSR.Exception = 0 for a Handler-mode return"
    );
    assert_eq!(sys.load(CFSR), 1 << 18);
}

#[test]
fn a_return_fault_at_hardfault_priority_locks_up_and_consumes_the_frame() {
    let mut sys = setup();
    sys.event(bus_fault(0, BusFaultKind::Fetch));
    sys.store(0xE000_ED04, 1 << 31);
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(&sys), regs(&sys).r[14]), (2, 0xFFFF_FFB0));
    sys.memory().fault(STACK_TOP - 0x40..STACK_TOP - 0x20);
    let r = sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB0,
        stop_cycles: 0,
    });
    assert!(
        r == RunMode::LockedUp && locked_up(&sys),
        "the escalated fault cannot preempt HardFault"
    );
    assert_eq!((regs(&sys).r[13], ipsr(&sys)), (STACK_TOP - 0x20, 3));
}

#[test]
fn a_return_fault_to_thread_mode_is_taken() {
    let mut sys = setup();
    sys.event(bus_fault(0, BusFaultKind::Fetch));
    sys.memory().fault(STACK_TOP - 0x20..STACK_TOP);
    let r = sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!(
        (r, ipsr(&sys)),
        (RunMode::Running, 3),
        "HardFault deactivated first"
    );
}

#[test]
fn a_tail_chain_vector_fault_at_hardfault_priority_locks_up_active() {
    let mut sys = setup();
    sys.event(bus_fault(0, BusFaultKind::Fetch));
    sys.store(0xE000_ED04, 1 << 31);
    sys.memory().fault(VTOR + 8..VTOR + 12);
    sys.pe(|c| c.exc.set_active(ExcNum::HARD_FAULT, true, IRQS));
    let r = sys.event(CoreEvent::Ran);
    assert!(
        r == RunMode::LockedUp && locked_up(&sys),
        "the NMI vector cannot be fetched"
    );
    assert!(sys.core().exc.is_active(ExcNum::NMI));
}

#[test]
fn branches_in_thread_mode_are_plain_branches() {
    let mut sys = setup();
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!((regs(&sys).r[15], regs(&sys).t), (0xFFFF_FFB8, 0));
    sys.event(CoreEvent::IndirectBranch {
        target: 0x0800_0101,
        stop_cycles: 0,
    });
    assert_eq!((regs(&sys).r[15], regs(&sys).t), (0x0800_0100, 1));
}

// ---------------------------------------------------------------- sleep and events

#[test]
fn wfi_sleeps_until_an_interrupt_would_preempt() {
    let mut sys = setup();
    sys.pe(|c| c.cps(true, true, false));
    assert_eq!(
        sys.event(CoreEvent::Wait(WaitFor::Interrupt)),
        RunMode::Sleeping(WaitFor::Interrupt)
    );
    assert_eq!(sys.load(0xE000_EDF0) >> 18 & 1, 1, "DHCSR.S_SLEEP");
    assert_eq!(
        sys.event(CoreEvent::Pending),
        RunMode::Sleeping(WaitFor::Interrupt)
    );
    pend_irq(&mut sys, 1, 0x40);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    assert_eq!(ipsr(&sys), 0, "PRIMASK: woken, but not taken");
}

#[test]
fn wfe_consumes_the_event_register_or_waits() {
    let mut sys = setup();
    let wfe = CoreEvent::Wait(WaitFor::Event);
    assert_eq!(sys.event(wfe), RunMode::Sleeping(WaitFor::Event));
    let rxev = sys.description().rxev();
    sys.push(&rxev, ());
    sys.advance(SimDuration::from_ps(1));
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running, "RXEV");
    assert!(!*sys.core().event);
    helper(&mut sys, Helper::SendEvent, &[]).unwrap();
    assert_eq!(sys.pulses().0, 1, "SEV signals the event");
    assert_eq!(sys.event(wfe), RunMode::Running, "event already set");
    sys.store(0xE000_ED10, 1 << 4);
    sys.pe(|c| c.cps(true, true, false));
    assert_eq!(sys.event(wfe), RunMode::Sleeping(WaitFor::Event));
    pend_irq(&mut sys, 1, 0x40);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running, "SEVONPEND");
    sys.pe(|c| c.cps(false, true, false));
    assert_eq!(sys.event(wfe), RunMode::Running, "entry set the event");
    assert_eq!(ipsr(&sys), 17);
}

#[test]
fn wfe_wakes_on_a_preempting_interrupt() {
    let mut sys = setup();
    assert_eq!(
        sys.event(CoreEvent::Wait(WaitFor::Event)),
        RunMode::Sleeping(WaitFor::Event)
    );
    pend_irq(&mut sys, 1, 0x40);
    sys.pe(|c| *c.event = false);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    assert_eq!(ipsr(&sys), 17);
}

#[test]
fn sleep_on_exit_sleeps_on_the_return_to_thread_mode() {
    let mut sys = setup();
    sys.store(0xE000_ED10, 1 << 1);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    let r = sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!((r, ipsr(&sys)), (RunMode::Sleeping(WaitFor::Interrupt), 0));
}

// ---------------------------------------------------------------- SysTick, interrupt lines, STIR

#[test]
fn systick_pends_its_exception_every_period() {
    let mut sys = setup();
    sys.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    sys.store(0xE000_E014, 999);
    sys.store(0xE000_E018, 0);
    sys.store(0xE000_E010, 0b111);
    // The trigger follows `reaches(0)`, which also changes at the step out of 0, one edge after each step into 0;
    // only the step into 0 pends.
    assert_eq!(
        sys.next_event(),
        Some(Instant::from_ps(1_000_000)),
        "the step out of 0"
    );
    sys.advance_to(Instant::from_ps(999_999_999));
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 0, "not yet");
    assert_eq!(sys.next_event(), Some(Instant::from_ps(1_000_000_000)));
    sys.advance_to(Instant::from_ps(1_000_000_000));
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 15);
    assert_eq!(sys.next_event(), Some(Instant::from_ps(1_001_000_000)));
    sys.advance_to(Instant::from_ps(1_001_000_000));
    assert_eq!(sys.next_event(), Some(Instant::from_ps(2_000_000_000)));
}

/// A core call through `with_core` (a lend of the core's slot) at the instant of a due `SysTick` trigger that clears
/// COUNTFLAG: the call opens the instant, which decides the trigger on the state before it, so `SysTick` pends once,
/// at the COUNTFLAG instant, and the clear leaves COUNTFLAG 0.
#[test]
fn a_core_call_at_a_due_systick_trigger_that_clears_countflag_pends_once() {
    const ICSR: u32 = 0xE000_ED04;
    let mut sys = setup();
    let us = |n: u64| Instant::from_ps(n * 1_000_000);
    let pending = |sys: &System| sys.core().exc.is_pending(ExcNum::SYSTICK);
    sys.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    sys.store(0xE000_E014, 4);
    sys.store(0xE000_E010, 0b111);
    sys.advance_to(us(4));
    sys.jump_to(us(5));
    let flag = sys.with_core(|core, fx, _| {
        let set = fx.value(&core.countflag());
        u32::from(core.countflag_read(set))
    });
    assert_eq!(flag, 1, "COUNTFLAG set at the step into 0");
    assert!(!pending(&sys), "the trigger runs after the call");
    assert_eq!(sys.next_event(), Some(us(5)), "decided: it fires");
    sys.advance_to(us(5));
    assert!(pending(&sys), "pended at the COUNTFLAG instant");
    assert_eq!(sys.load(0xE000_E010) >> 16 & 1, 0, "the clear holds");
    sys.store(ICSR, 1 << 25);
    sys.advance_to(Instant::from_ps(9_999_999));
    assert!(!pending(&sys), "once");
}

#[test]
fn the_budget_is_counted_in_processor_clock_cycles() {
    use sim_periph::time::Timeline;
    let mut sys = setup();
    let at = Instant::from_ps;
    let clock = |sys: &System| *sys.core().processor_clock;
    assert_eq!(
        clock(&sys).next_change(at(0)),
        None,
        "no clock: no execution"
    );
    sys.clock(PROCESSOR, Freq::hz(160_000_000).ok());
    let cycles = clock(&sys).value_at(at(1_000_000)) - clock(&sys).value_at(at(0));
    assert_eq!(cycles, 160, "1 us at 160 MHz");
}

#[test]
fn a_new_processor_clock_frequency_continues_the_count_and_off_holds_it() {
    use sim_periph::time::Timeline;
    let mut sys = setup();
    let at = Instant::from_ps;
    let clock = |sys: &System| *sys.core().processor_clock;
    sys.clock(PROCESSOR, Freq::hz(160_000_000).ok());
    sys.advance_to(at(1_000_000));
    sys.clock(PROCESSOR, Freq::hz(80_000_000).ok());
    assert_eq!(
        clock(&sys).value_at(at(1_000_000)),
        160,
        "the count goes on"
    );
    assert_eq!(clock(&sys).value_at(at(2_000_000)), 240, "1 us at 80 MHz");
    sys.clock(PROCESSOR, None);
    assert_eq!(clock(&sys).next_change(at(1_000_000)), None, "off");
    assert_eq!(clock(&sys).value_at(at(9_000_000)), 160, "the count held");
}

#[test]
fn interrupt_lines_pend_their_interrupts() {
    let mut sys = setup();
    sys.store(0xE000_E100 + 12, 1 << 29);
    sys.irq(125, true);
    sys.irq(126, true);
    // The lines' notes are taken at the core's step, so the warning of line 126 comes from the step.
    sys.event(CoreEvent::Ran);
    assert_eq!(
        sys.warnings(),
        [Warning::from(CoreWarning::IrqLineBeyondLines)]
    );
    assert_eq!(ipsr(&sys), 16 + 125);
    assert_eq!(
        <Irq as sim_periph::PortIndex>::COUNT,
        480,
        "the architectural maximum"
    );
}

#[test]
fn stir_pends_an_interrupt() {
    let mut sys = setup();
    sys.store(0xE000_E100, 1);
    sys.store(0xE000_EF00, 0);
    assert_eq!(
        sys.load(0xE000_ED04),
        1 << 23 | 1 << 22 | 16 << 12,
        "ISRPREEMPT, ISRPENDING"
    );
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 16);
    assert_eq!(sys.load(0xE000_E300), 1, "IABR0");
    assert_eq!(sys.load(0xE000_E004), 3, "ICTR");
}

#[test]
fn icsr_and_shcsr_set_and_clear_system_exception_state() {
    let mut sys = setup();
    sys.store(0xE000_ED04, 1 << 28 | 1 << 26);
    assert_eq!(
        sys.load(0xE000_ED04) & 0xFFFF_F000,
        1 << 28 | 1 << 26 | 1 << 23 | 14 << 12
    );
    sys.store(0xE000_ED04, 1 << 27 | 1 << 25);
    assert_eq!(sys.load(0xE000_ED04), 0);
    sys.store(0xE000_ED04, 1 << 31 | 1 << 30);
    assert_eq!(sys.load(0xE000_ED04), 0, "SET then CLR");
    sys.store(0xE000_ED24, u32::MAX);
    let v = sys.load(0xE000_ED24);
    assert_eq!(v & 0x24, 0, "NMIACT and HARDFAULTACT ignore writes");
    assert_eq!(v, 0x0027_FD8B);
    sys.store_sized(0xE000_ED26, Size::Byte, 0);
    assert_eq!(
        sys.load(0xE000_ED24),
        0x0000_FD8B,
        "a byte write keeps the other lanes"
    );
    sys.store(0xE000_ED24, 0);
    assert_eq!(sys.load(0xE000_ED24), 0);
}

#[test]
fn fault_status_and_address_registers_are_the_cores() {
    let mut sys = setup();
    sys.event(bus_fault(0x2000_1234, BusFaultKind::Data));
    sys.store_sized(0xE000_ED29, Size::Byte, 0x02);
    assert_eq!(
        sys.load(0xE000_ED28),
        1 << 15,
        "PRECISERR cleared by a byte write"
    );
    sys.store_sized(0xE000_ED38, Size::Half, 0xABCD);
    assert_eq!(sys.load(0xE000_ED38), 0x2000_ABCD, "BFAR lanes");
    sys.store(0xE000_ED34, 0x1234);
    assert_eq!(sys.load(0xE000_ED34), 0x1234, "MMFAR");
    sys.store(0xE000_ED2C, u32::MAX);
    assert_eq!(sys.load(0xE000_ED2C), 0, "HFSR write-one-to-clear");
}

// ---------------------------------------------------------------- FP context

#[test]
fn an_active_fp_context_is_stacked_without_lazy_preservation() {
    let mut sys = setup();
    sys.store(0xE000_ED88, 0xF << 20);
    sys.store(0xE000_EF34, 0);
    sys.pe(|c| {
        c.msr(20, 0, 4);
        (c.regs.s[3], c.regs.fpscr) = (0x4040_0000, 0x0300_0000);
    });
    pend_irq(&mut sys, 1, 0x40);
    let cycles = sys.event_cycles(CoreEvent::Ran);
    assert_eq!(cycles, 29, "entry with the FP context stacked");
    let sp = STACK_TOP - 0x68;
    assert_eq!((regs(&sys).r[13], regs(&sys).r[14]), (sp, 0xFFFF_FFA8));
    assert_eq!(
        (sys.memory().word(sp + 0x2C), sys.memory().word(sp + 0x60)),
        (0x4040_0000, 0x0300_0000)
    );
    assert_eq!(sys.mrs(20), 0, "FPCA cleared on entry");
    sys.pe(|c| c.regs.s[3] = 0);
    let cycles = sys.event_cycles(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFA8,
        stop_cycles: 0,
    });
    assert_eq!(cycles, 27, "return with the FP frame unstacked");
    assert_eq!(
        (regs(&sys).s[3], regs(&sys).r[13], sys.mrs(20)),
        (0x4040_0000, STACK_TOP, 4)
    );
}

#[test]
fn lazy_fp_preservation_reserves_the_frame() {
    let mut sys = setup();
    sys.pe(|c| c.msr(20, 0, 4));
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    let sp = STACK_TOP - 0x68;
    assert_eq!(sys.load(0xE000_EF38), sp + 0x20, "FPCAR");
    let fpccr = sys.load(0xE000_EF34);
    assert_eq!(fpccr & 0x7FF, 0b000_0001_1001, "LSPACT, THREAD, HFRDY");
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFA8,
        stop_cycles: 0,
    });
    assert_eq!(sys.load(0xE000_EF34) & 1, 0, "LSPACT cleared on return");
}

#[test]
fn fp_stacking_without_cp10_access_is_nocp() {
    let mut sys = setup();
    sys.store(0xE000_EF34, 0);
    sys.pe(|c| c.msr(20, 0, 4));
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 3);
    assert_eq!(sys.load(CFSR), 1 << 19, "NOCP");
}

#[test]
fn clronret_clears_the_fp_registers_on_return() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.store(0xE000_EF34, 1 << 28 | 1 << 30);
    sys.pe(|c| {
        c.msr(20, 0, 4);
        c.regs.s[0] = 1;
    });
    sys.store(0xE000_ED88, 0xF << 20);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!((regs(&sys).s[0], sys.mrs(20)), (0, 0));
}

/// Armv8.0-M: no `CheckCPEnabled(10)` before the CLRONRET clear (only Armv8.1-M checks,
/// [DDI0553 rB.z §E2.1.121 p.1972-1973]).
#[test]
fn clronret_clears_without_a_cp10_check_on_armv8_0() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.store(0xE000_ED88, 0);
    sys.store(0xE000_EF34, 1 << 28 | 1 << 30);
    sys.pe(|c| {
        c.msr(20, 0, 4);
        c.regs.s[0] = 1;
    });
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFB8,
        stop_cycles: 0,
    });
    assert_eq!((ipsr(&sys), regs(&sys).s[0]), (0, 0), "returned, no NOCP");
    assert_eq!(sys.load(CFSR), 0);
}

#[test]
fn unprivileged_fp_unstacking_needs_full_cp10_access() {
    let mut sys = setup();
    sys.store(0xE000_ED88, 0xF << 20);
    sys.store(0xE000_EF34, 0);
    sys.store(0xE000_ED24, 1 << 18);
    sys.pe(|c| c.msr(20, 0, 5));
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.store(0xE000_ED88, 0x5 << 20);
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFA8,
        stop_cycles: 0,
    });
    assert_eq!(ipsr(&sys), 6, "privileged-only CP10, unprivileged Thread");
    assert_eq!(sys.load(CFSR), 1 << 19);
}

#[test]
fn fpcar_and_fpccr_writes_reach_the_core() {
    let mut sys = setup();
    sys.store(0xE000_EF38, 0x2000_0F0F);
    sys.store_sized(0xE000_EF37, Size::Byte, 0x80);
    assert_eq!(
        (sys.load(0xE000_EF38), sys.load(0xE000_EF34)),
        (0x2000_0F08, 0x8000_0000)
    );
}

// ---------------------------------------------------------------- accessors, special registers, helpers

/// The machine's ways into the core: the guest registers, the instruction set with the M33's costs, the core's
/// window, the breakpoints and the run mode.
#[test]
fn the_machine_reaches_registers_instruction_set_window_breakpoints_and_run_mode() {
    let mut sys = setup();
    sys.pe(|c| c.regs.r[0] = 5);
    assert_eq!(sys.regs().r[0], 5);
    let isa = sim_periph::Cpu::instruction_set(sys.core());
    assert_eq!(format!("{isa:?}"), format!("{ISA:?}"), "the M33 cost table");
    assert_eq!(
        sys.load(0xE000_ED90),
        0x800,
        "MPU_TYPE through the MPU's window"
    );
    assert_eq!(sim_periph::Cpu::breakpoints(sys.core()).count(), 0);
    assert_eq!(sys.core().run_mode(), RunMode::Running);
}

#[test]
fn the_translation_config_follows_epsr_t_and_ccr_and_the_entry_state_itstate() {
    let mut sys = setup();
    assert_eq!(sys.core().translation_config(sys.regs()), Config::RESET);
    assert_eq!(Model::entry_state(sys.regs()), ItState::NONE);
    sys.store(0xE000_ED14, 0x201 | 1 << 3 | 1 << 4);
    sys.pe(|c| (c.regs.it, c.regs.t) = (0x08, 0));
    assert_eq!(
        sys.core().translation_config(sys.regs()),
        Config {
            thumb: false,
            unalign_trp: true,
            div_0_trp: true,
            stack_limits: false
        }
    );
    assert_eq!(Model::entry_state(sys.regs()), ItState::new(0x08));
}

// ---------------------------------------------------------------- stack limit checks
// (fp-and-stack-limit.md "Stack limits")

/// The translation configuration's `stack_limits`.
fn stack_limits(sys: &System) -> bool {
    sys.core().translation_config(sys.regs()).stack_limits
}

#[test]
fn a_non_zero_limit_write_sets_the_sticky_bit_and_a_zero_write_does_not_clear_it() {
    let mut sys = setup();
    assert!(!stack_limits(&sys), "after reset");
    sys.pe(|c| c.msr(10, 0, 0));
    sys.pe(|c| c.msr(11, 0, 7));
    assert!(!stack_limits(&sys), "zero, and bits [2:0] are RES0");
    sys.pe(|c| c.msr(11, 0, 0x2000_1000));
    assert!(stack_limits(&sys), "a non-zero PSPLIM");
    sys.pe(|c| c.msr(11, 0, 0));
    assert!(stack_limits(&sys), "sticky: clearing the limit keeps it");
}

#[test]
fn an_unprivileged_limit_write_is_ignored_and_sets_nothing() {
    let mut sys = setup();
    sys.pe(|c| c.set_control(NPRIV, true));
    sys.pe(|c| c.msr(10, 0, 0x2000_1000));
    assert!(!stack_limits(&sys));
    assert_eq!(regs(&sys).splim(), 0);
}

#[test]
fn the_sticky_bit_goes_back_to_0_at_reset() {
    let mut sys = setup();
    sys.pe(|c| c.msr(10, 0, 0x2000_1000));
    assert!(stack_limits(&sys));
    sys.reset_system();
    sys.take_reset();
    assert!(!stack_limits(&sys));
    assert_eq!((regs(&sys).msplim(), regs(&sys).splim()), (0, 0));
    sys.pe(|c| c.msr(11, 0, 0x2000_1000));
    sys.cycle_power();
    sys.take_reset();
    assert!(!stack_limits(&sys), "a Cold reset too");
    assert_eq!(regs(&sys).psplim(), 0);
}

#[test]
fn splim_follows_the_selected_stack() {
    let mut sys = setup();
    sys.pe(|c| c.msr(10, 0, 0x2000_1000));
    sys.pe(|c| c.msr(11, 0, 0x2000_2000));
    assert_eq!(regs(&sys).splim(), 0x2000_1000, "Thread mode on MSP");
    sys.pe(|c| c.msr(20, 0, u32::from(SPSEL)));
    assert_eq!(regs(&sys).splim(), 0x2000_2000, "SPSEL selects PSP");
    sys.store(0xE000_ED24, 0);
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 17);
    assert_eq!(regs(&sys).splim(), 0x2000_1000, "Handler mode uses MSP");
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFFD,
        stop_cycles: 0,
    });
    assert_eq!(ipsr(&sys), 0);
    assert_eq!(
        regs(&sys).splim(),
        0x2000_2000,
        "the return to Thread mode on PSP"
    );
}

#[test]
fn the_sticky_bit_and_the_active_limit_are_part_of_a_snapshot() {
    let mut sys = setup();
    sys.pe(|c| c.msr(10, 0, 0x2000_1000));
    // The core's part of a snapshot is its instance's bytes: a fresh core restored from it shows what it holds.
    let mut back = setup();
    back.restore_core(&sys.core_snapshot().unwrap()).unwrap();
    assert_eq!(back.regs(), sys.regs());
    assert_eq!(back.regs().splim(), 0x2000_1000);
    assert!(stack_limits(&back));
}

/// The helper call `id` with `args` of translated code on the core, as one call of the machine: its warnings and
/// outputs reach the bench, its bus is the bench memory.
fn helper(sys: &mut System, id: Helper, args: &[u64]) -> Result<u64, Trap> {
    sys.lend(|core, fx, regs, bus| Pe::new(core, regs).helper(fx, HelperCall { id, args }, bus))
}

#[test]
fn stack_check_raises_stkof_below_the_active_limit_only() {
    let mut sys = setup();
    sys.pe(|c| c.msr(10, 0, 0x2000_1000));
    let call = |sys: &mut System, value: u64| helper(sys, Helper::StackCheck, &[value]);
    assert_eq!(
        call(&mut sys, 0x2000_0FFC),
        Err(Trap::Usage(UsageFault::StackOverflow))
    );
    assert_eq!(call(&mut sys, 0x2000_1000), Ok(0), "at the limit");
    assert_eq!(
        regs(&sys).r[13],
        STACK_TOP,
        "SP is not written by the check"
    );
}

#[test]
fn stack_check_ignores_the_limit_at_negative_priority_with_stkofhfnmign() {
    let mut sys = setup();
    sys.pe(|c| c.msr(10, 0, 0x2000_1000));
    sys.store(0xE000_ED14, 1 << 10);
    sys.pe(|c| c.cps(true, false, true));
    let r = helper(&mut sys, Helper::StackCheck, &[0x2000_0000]);
    assert_eq!(r, Ok(0), "FAULTMASK and STKOFHFNMIGN");
    sys.store(0xE000_ED14, 0);
    let r = helper(&mut sys, Helper::StackCheck, &[0x2000_0000]);
    assert_eq!(
        r,
        Err(Trap::Usage(UsageFault::StackOverflow)),
        "STKOFHFNMIGN = 0"
    );
}

#[test]
fn helpers_execute_on_the_core() {
    let mut sys = setup();
    sys.lend(|core, fx, regs, bus| {
        let mut c = Pe::new(core, regs);
        c.regs.set_n(true);
        assert_eq!(
            c.helper(
                fx,
                HelperCall {
                    id: Helper::ReadSpecial,
                    args: &[0]
                },
                bus
            ),
            Ok(0x8000_0000)
        );
        assert_eq!(
            c.helper(
                fx,
                HelperCall {
                    id: Helper::WriteSpecial,
                    args: &[16, 1]
                },
                bus
            ),
            Ok(0)
        );
        assert!(c.regs.masks().primask);
        assert_eq!(
            c.helper(
                fx,
                HelperCall {
                    id: Helper::ChangeProcessorState,
                    args: &[0b010]
                },
                bus
            ),
            Ok(0)
        );
        assert!(!c.regs.masks().primask, "CPSIE i");
        let trap = Trap::Usage(UsageFault::DivByZero);
        let id = u64::from(sim_isa_thumb::Trap::id(trap).0);
        assert_eq!(
            c.helper(
                fx,
                HelperCall {
                    id: Helper::Trap,
                    args: &[id]
                },
                bus
            ),
            Err(trap)
        );
    });
    helper(&mut sys, Helper::ArmStateBranch, &[0x0800_0200]).unwrap();
    assert_eq!(regs(&sys).t, 0);
}

/// A helper reads only its own arguments, as words: `MSR` takes `SYSm` and the mask from the low two bytes of its
/// first argument and the value from the low word of its second, `StackCheck` its value from the low word.
#[test]
fn helpers_read_the_low_bytes_of_their_arguments() {
    let mut sys = setup();
    let sel = 0xFFFF_FFFF_FFFF_0011;
    helper(
        &mut sys,
        Helper::WriteSpecial,
        &[sel, 0xFFFF_FFFF_0000_0040],
    )
    .unwrap();
    assert_eq!(regs(&sys).masks().basepri, 0x40, "MSR BASEPRI");
    sys.pe(|c| c.msr(10, 0, 0x2000_0100));
    let below = 0xFFFF_FFFF_2000_00F0;
    assert_eq!(
        helper(&mut sys, Helper::StackCheck, &[below]),
        Err(Trap::Usage(UsageFault::StackOverflow)),
        "the low word is below the limit"
    );
}

/// A helper call without the arguments its `Helper` variant lists is a bug of the front-end, not a call with
/// zeros (the named exception `helper-arity` of the crate's README).
#[test]
#[should_panic(expected = "an argument the helper's layout lists")]
fn a_helper_call_missing_an_argument_panics() {
    let mut sys = setup();
    let _ = helper(&mut sys, Helper::WriteSpecial, &[16]);
}

#[test]
fn mrs_reads_the_xpsr_views_and_masks_by_privilege() {
    let mut sys = setup();
    sys.pe(|c| {
        c.regs.set_n(true);
        (c.regs.ge, c.regs.t) = (0xF, 1);
    });
    assert_eq!(sys.mrs(0), 0x800F_0000, "APSR");
    assert_eq!(sys.mrs(6), 0, "EPSR reads as zero");
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    sys.pe(|c| c.regs.set_n(true));
    let c = &mut sys;
    assert_eq!(c.mrs(3), 0x800F_0011, "XPSR: APSR + IPSR");
    assert_eq!(c.mrs(5), 0x11, "IPSR");
    assert_eq!((c.mrs(4), c.mrs(12), c.mrs(21)), (0, 0, 0), "reserved");
}

#[test]
fn unprivileged_thread_code_sees_and_changes_little() {
    let mut sys = setup();
    sys.pe(|c| {
        c.regs.set_n(true);
        c.regs.ge = 0xF;
        c.msr(16, 0, 1);
        c.msr(11, 0, 0x2000_0007);
        assert_eq!((c.mrs(16), c.mrs(11)), (1, 0x2000_0000));
        c.msr(20, 0, 1);
        assert_eq!(c.mrs(20), 1, "CONTROL is readable unprivileged");
        assert_eq!(
            (c.mrs(1), c.mrs(8), c.mrs(16)),
            (0x800F_0000, 0, 0),
            "unprivileged: no IPSR"
        );
        c.msr(16, 0, 0);
        c.msr(20, 0, 0);
        assert_eq!(
            (c.regs.masks().primask, c.mrs(20)),
            (true, 1),
            "unprivileged writes are ignored"
        );
        c.cps(false, true, true);
        assert!(c.regs.masks().primask);
    });
}

#[test]
fn msr_writes_apsr_fields_by_mask() {
    let mut sys = setup();
    sys.pe(|c| {
        c.msr(0, 0b10, 0xF800_0000);
        assert_eq!((c.regs.n(), c.regs.q, c.regs.ge), (1, 1, 0));
        c.msr(0, 0b01, 0x000A_0000);
        assert_eq!(c.regs.ge, 0xA);
        c.msr(5, 0b10, 0);
        assert_eq!(c.regs.n(), 1, "IPSR/EPSR writes are ignored");
        c.msr(8, 0, 0x2000_1003);
        assert_eq!(c.regs.r[13], 0x2000_1000);
        c.msr(12, 0, 1);
        c.msr(16 + 5, 0, 1);
        assert_eq!(c.mrs(20), 0);
    });
}

/// The core's registered register image (its 16 pages), as its owner sees it: the image its window maps, which
/// [`CoreBench::image_word`] reads.
fn core_image(sys: &System) -> std::sync::Arc<[sim_types::image::ImagePage]> {
    let instance = sys.instance().instance::<sim_periph::StandInHost>();
    let images = instance.images();
    assert_eq!((images.len(), images[0].len()), (1, 16));
    let (mapped, _) = instance.window_image().unwrap();
    assert!(std::sync::Arc::ptr_eq(&images[0], &mapped));
    std::sync::Arc::clone(&images[0])
}

/// A restore through `CoreInstance::restore_state` takes the saved words into the image the core registered at
/// build (the `#[model]` rule `RegisterBlock::restore`, whose guard is sim-periph `tests/model_image.rs`), and the
/// core's later writes reach that image (`SCR`: a register its image stores, where `VTOR`'s word is a view of a cell).
#[test]
fn a_restore_moves_the_cores_words_into_its_registered_image() {
    const SCR: u32 = 0xE000_ED10;
    let mut sys = setup();
    let image = core_image(&sys);
    sys.store(SCR, 1 << 1);
    assert_eq!(sys.image_word(SCR), Some(1 << 1));
    let json = serde_json::to_string(sys.instance()).unwrap();
    sys.store(SCR, 1 << 2);
    restore_from(&mut sys, &json);
    assert!(std::sync::Arc::ptr_eq(&image, &core_image(&sys)));
    assert_eq!(sys.image_word(SCR), Some(1 << 1), "the restored word");
    sys.store(SCR, 1 << 4);
    assert_eq!(
        sys.image_word(SCR),
        Some(1 << 4),
        "the restored core writes it"
    );
}

#[test]
fn a_restored_core_takes_a_pending_interrupt_at_its_first_event() {
    let mut sys = setup();
    pend_irq(&mut sys, 3, 0x40);
    let json = serde_json::to_string(sys.instance()).unwrap();
    sys.restore_core(&serde_json::from_str(&json).unwrap())
        .unwrap();
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    assert_eq!(ipsr(&sys), 19, "the priorities were derived again");
}

/// Snapshots the core and restores it in place, as `Machine::restore` does.
fn restore_in_place(sys: &mut System) {
    let json = serde_json::to_string(sys.instance()).unwrap();
    restore_from(sys, &json);
}

/// Restores the core in place from snapshot `json`, as `Machine::restore` does.
fn restore_from(sys: &mut System, json: &str) {
    sys.restore_core(&serde_json::from_str(json).unwrap())
        .unwrap();
}

#[test]
fn a_debugger_mask_write_right_after_a_restore_sees_the_derived_priorities() {
    let mut sys = setup();
    // C_DEBUGEN and C_HALT: DCRSR transfers need Debug state, which the next core event enters.
    sys.debug_store(0xE000_EDF0, 0xA05F_0003);
    assert_eq!(sys.event(CoreEvent::Ran), RunMode::Halted);
    pend_irq(&mut sys, 3, 0x40);
    restore_in_place(&mut sys);
    // DCRDR then DCRSR write of regsel 0x14 (`{CONTROL, FAULTMASK, BASEPRI, PRIMASK}`): BASEPRI 0x80 is below
    // the pending priority 0x40, so the pending interrupt would preempt.
    sys.debug_store(0xE000_EDF8, 0x80 << 8);
    sys.debug_store(0xE000_EDF4, 1 << 16 | 0x14);
    assert_eq!(sys.regs().masks().basepri, 0x80, "the transfer happened");
    assert_eq!(sys.load(0xE000_ED04) >> 23 & 1, 1, "ISRPREEMPT");
}

#[test]
fn cps_and_msr_right_after_a_restore_see_the_execution_priority() {
    let mut sys = setup();
    sys.event(CoreEvent::Trap(Trap::Bkpt(0)));
    assert_eq!(ipsr(&sys), 3, "HardFault, execution priority -1");
    restore_in_place(&mut sys);
    sys.pe(|c| c.cps(true, false, true));
    assert!(
        !sys.regs().masks().faultmask,
        "CPSID f is ignored at priority -1"
    );
    sys.pe(|c| c.msr(19, 0, 1));
    assert!(!sys.regs().masks().faultmask, "MSR FAULTMASK likewise");
}

#[test]
fn the_core_is_a_snapshot() {
    let mut sys = setup();
    let snapshot = sys.core_snapshot().unwrap();
    assert_eq!(
        &snapshot.registers,
        sys.regs(),
        "the registers beside the core"
    );
    // The core's part is its instance's bytes: a fresh core restored from it shows what it holds.
    let part = snapshot.core.clone();
    let mut back = bench(CortexMSpec::CORTEX_M33);
    back.restore_core(&snapshot).unwrap();
    let (core, restored) = (sys.core(), back.core());
    assert_eq!(*restored.exc, *core.exc);
    assert_eq!(*restored.masks, *core.masks);
    assert_eq!(*restored.pended, *core.pended);
    assert_eq!(*restored.irq_rise, *core.irq_rise);
    sys.pe(|c| c.regs.sp_inactive ^= 0x10);
    assert_eq!(
        sys.core_snapshot().unwrap().core,
        part,
        "sp_inactive is not part of the core"
    );
}

#[test]
fn systick_counts_the_reference_clock_when_selected() {
    let mut sys = setup();
    sys.clock(REFERENCE, Freq::hz(1_000_000).ok());
    sys.store(0xE000_E014, 9);
    sys.store(0xE000_E010, 0b011);
    sys.advance_to(Instant::from_ps(10_000_000));
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 15);
}

#[test]
fn every_block_answers_reads_and_writes_in_its_window() {
    let mut sys = setup();
    for addr in [
        0xE000_E004,
        0xE000_E010,
        0xE000_E100,
        0xE000_ED00,
        0xE000_ED90,
        0xE000_EDF0,
        0xE000_EF00,
        0xE000_EF3C,
        0xE000_1000,
        0xE000_2000,
    ] {
        let value = sys.load(addr);
        sys.store(addr, value);
    }
    assert_eq!(sys.load(0xE000_E004), 3, "ICTR is read-only");
}

#[test]
fn nvic_bits_cover_only_the_configured_lines() {
    let mut sys = setup();
    sys.store(0xE000_E100 + 4, 0b1010);
    assert_eq!(sys.load(0xE000_E180 + 4), 0b1010, "ICER reads the enables");
    sys.store(0xE000_E180 + 4, 0b10);
    assert_eq!(sys.load(0xE000_E100 + 4), 0b1000);
    sys.store(0xE000_E200, 0b11);
    assert_eq!(sys.load(0xE000_E280), 0b11, "ICPR reads the pending bits");
    sys.store(0xE000_E280, 0b01);
    assert_eq!(sys.load(0xE000_E200), 0b10);
    sys.store(0xE000_E100 + 12, u32::MAX);
    assert_eq!(
        sys.load(0xE000_E100 + 12),
        0x3FFF_FFFF,
        "lines 96..125 exist"
    );
    sys.store(0xE000_E100 + 60, u32::MAX);
    assert_eq!(sys.load(0xE000_E100 + 60), 0);
}

/// `ISER` and `ICER` store nothing, so a byte write's other lanes are their reset word, 0: it sets or clears only
/// the enables of its own lane.
#[test]
fn an_iser_byte_write_enables_only_its_lane() {
    let mut sys = setup();
    sys.store_sized(0xE000_E101, Size::Byte, 0xFF);
    assert_eq!(sys.load(0xE000_E100), 0x0000_FF00, "IRQs 8 to 15");
    sys.store(0xE000_E100, u32::MAX);
    sys.store_sized(0xE000_E181, Size::Byte, 0xFF);
    assert_eq!(
        sys.load(0xE000_E100),
        0xFFFF_00FF,
        "ICER0 disables IRQs 8 to 15"
    );
}

#[test]
fn priorities_are_byte_accessible_with_four_implemented_bits() {
    let mut sys = setup();
    sys.store_sized(0xE000_E400 + 5, Size::Byte, 0xAB);
    assert_eq!(sys.load(0xE000_E404), 0x0000_A000);
    sys.store_sized(0xE000_ED20 + 2, Size::Half, 0xC0D0);
    assert_eq!(sys.load(0xE000_ED20), 0xC0D0_0000, "SHPR3: PRI_14, PRI_15");
    sys.store(0xE000_ED18, u32::MAX);
    assert_eq!(sys.load(0xE000_ED18), 0x00F0_F0F0, "SHPR1: PRI_7 reserved");
    sys.store(0xE000_ED1C, u32::MAX);
    assert_eq!(sys.load(0xE000_ED1C), 0xF000_0000, "SHPR2: PRI_11 only");
    assert_eq!(sys.warnings(), [], "sub-word accesses are silent");
}

#[test]
fn the_ppbs_unmodeled_part_reads_zero_with_a_warning_and_is_refused_to_unprivileged_software() {
    // The register-policy layer in front of the core's window asks the core's access check before it answers
    // an offset without a register (DDI0553 rB.z §B8.2 p.267), then warns and reads 0.
    let mut sys = setup();
    let itm = 0xE000_0000;
    assert_eq!(
        sys.access(itm, Size::Word, None, Attrs::UNPRIVILEGED),
        Err(BusError::Denied)
    );
    assert_eq!(sys.warnings(), [], "a refused access does not warn");
    assert_eq!(sys.load(itm), 0);
    assert_eq!(sys.warnings(), [Warning::Unmapped { offset: 0 }]);
}

/// Pins the deviation of `skip_instruction`: `LDR r0,[r1],#4` faulting leaves r0 (valid: UNKNOWN) and also the
/// base write-back r1 (deviation: the instruction does not complete), and moves past the instruction.
#[test]
fn an_ignored_bus_fault_skips_destination_and_base_writeback() {
    let mut sys = setup();
    sys.memory().preload(0x0800_0100, &[0x0B04_F851]);
    sys.store(0xE000_ED14, 1 << 8);
    sys.pe(|c| {
        c.cps(true, false, true);
        c.regs.r[0] = 0x55;
        c.regs.r[1] = 0x6000_0000;
        c.regs.r[15] = 0x0800_0100;
    });
    sys.event(bus_fault(0x6000_0000, BusFaultKind::Data));
    let r = regs(&sys);
    assert_eq!((r.r[0], r.r[1], r.r[15]), (0x55, 0x6000_0000, 0x0800_0104));
}

/// `ICSR` as (ISRPREEMPT, ISRPENDING, VECTPENDING), read by privileged software [DDI0553 rB.z §D1.2.126
/// p.1675-1679].
fn icsr(sys: &mut System) -> (u32, u32, u32) {
    let v = sys.load(0xE000_ED04);
    (v >> 23 & 1, v >> 22 & 1, v >> 12 & 0x1FF)
}

/// The `ICSR` read method is memoized: it computes its fields from the core's cells (`exc`, `masks`), so its memo
/// goes red with them. `CPSID i` and `MSR PRIMASK` through the core (no register handler) move only the
/// execution priority: ISRPREEMPT changes, VECTPENDING doesn't. An `ISPR` set-pending moves both.
#[test]
fn the_icsr_read_follows_the_derived_priorities_through_the_core_and_a_set_pending() {
    let mut sys = setup();
    sys.store_sized(0xE000_E400, Size::Byte, 0x40);
    sys.store(0xE000_E100, 1);
    assert_eq!(icsr(&mut sys), (0, 0, 0), "nothing pending");
    sys.store(0xE000_E200, 1);
    assert_eq!(icsr(&mut sys), (1, 1, 16), "IRQ0 pending, it preempts");
    sys.pe(|c| c.cps(true, true, false));
    assert_eq!(icsr(&mut sys), (0, 1, 16), "CPSID i: masked");
    sys.pe(|c| c.msr(16, 0, 0));
    assert_eq!(icsr(&mut sys), (1, 1, 16), "MSR PRIMASK, 0: preempts again");
}

/// A snapshot restore turns the `ICSR` memo red, and the priorities are computed from the restored cells:
/// the masks moved through the core after it settle against the restored pending priority.
#[test]
fn the_icsr_read_after_a_restore_gives_the_recomputed_priorities() {
    let mut sys = setup();
    let empty = serde_json::to_string(sys.instance()).unwrap();
    pend_irq(&mut sys, 0, 0x40);
    let pending = serde_json::to_string(sys.instance()).unwrap();
    assert_eq!(icsr(&mut sys), (1, 1, 16), "the memo holds IRQ0 pending");
    restore_from(&mut sys, &empty);
    assert_eq!(icsr(&mut sys), (0, 0, 0), "the restore turned the memo red");
    restore_from(&mut sys, &pending);
    sys.pe(|c| c.cps(true, true, false));
    assert_eq!(icsr(&mut sys), (0, 1, 16), "CPSID i: masked");
    sys.pe(|c| c.msr(16, 0, 0));
    assert_eq!(
        icsr(&mut sys),
        (1, 1, 16),
        "MSR PRIMASK, 0: the recomputed pending priority preempts"
    );
}

/// A restore recomputes (nothing derived is stored): a snapshot taken in the handler of IRQ1 with IRQ0 (lower
/// priority) and IRQ2 (same group) pending restores, into a core that has moved on, to the same `ICSR`, `VECTPENDING`
/// and execution priority.
#[test]
fn a_restore_with_pending_and_active_exceptions_gives_the_same_icsr_and_priorities() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 17, "in the handler of IRQ1");
    pend_irq(&mut sys, 0, 0x80);
    pend_irq(&mut sys, 2, 0x40);
    let seen = |sys: &mut System| {
        let core = sys.core();
        let state = (
            core.exc
                .vectpending(core.spec.irqs(), core.debug_can_mask_ints()),
            core.execution_priority(),
            core.pending_priority(),
        );
        (sys.load(0xE000_ED04), state)
    };
    let before = seen(&mut sys);
    assert_eq!(
        (before.0 >> 12 & 0x1FF, before.0 & 0x1FF, before.1),
        (18, 17, (18, 0x40, 0x40)),
        "IRQ2 pending first by number, IRQ1 active"
    );
    let snapshot = serde_json::to_string(sys.instance()).unwrap();
    sys.pe(|c| c.set_active(ExcNum(17), false));
    sys.store(0xE000_E280, 0b101);
    assert_ne!(seen(&mut sys), before, "the core moved on");
    restore_from(&mut sys, &snapshot);
    assert_eq!(seen(&mut sys), before);
}

// ---------------------------------------------------------------- the ICSR memo at each change

/// The address of `ICSR`.
const ICSR_AT: u32 = 0xE000_ED04;
/// `DHCSR` and its write key `DBGKEY` [DDI0553 rB.z §D1.2.39 p.1531].
const DHCSR_AT: u32 = 0xE000_EDF0;
const DBGKEY: u32 = 0xA05F_0000;

/// `ICSR` read by privileged software before and after `change`. The first read leaves the memo of `ICSR`'s read
/// method green; a change of a cell the method read turns it red, so the second read runs the method again, where a
/// green memo would answer the value from before.
fn icsr_around(sys: &mut System, change: impl FnOnce(&mut System)) -> (u32, u32) {
    let before = sys.load(ICSR_AT);
    change(sys);
    (before, sys.load(ICSR_AT))
}

/// `ICSR.VECTPENDING` of both reads.
fn vectpending((before, after): (u32, u32)) -> (u32, u32) {
    (before >> 12 & 0x1FF, after >> 12 & 0x1FF)
}

/// `ICSR.ISRPREEMPT` of both reads.
fn isrpreempt((before, after): (u32, u32)) -> (u32, u32) {
    (before >> 23 & 1, after >> 23 & 1)
}

#[test]
fn the_icsr_memo_goes_red_at_each_pending_change() {
    let mut sys = setup();
    sys.store_sized(0xE000_E400, Size::Byte, 0x40);
    sys.store(0xE000_E100, 1);
    let set_pending = icsr_around(&mut sys, |s| s.store(0xE000_E200, 1));
    assert_eq!(vectpending(set_pending), (0, 16), "ISPR");
    let clear_pending = icsr_around(&mut sys, |s| s.store(0xE000_E280, 1));
    assert_eq!(vectpending(clear_pending), (16, 0), "ICPR");
    let set = icsr_around(&mut sys, |s| s.pe(|c| c.set_pending(ExcNum(16), true)));
    assert_eq!(vectpending(set), (0, 16), "the core pends");
    let clear = icsr_around(&mut sys, |s| s.pe(|c| c.set_pending(ExcNum(16), false)));
    assert_eq!(vectpending(clear), (16, 0), "the core clears");
    let pendsv = icsr_around(&mut sys, |s| s.store(ICSR_AT, 1 << 28));
    assert_eq!(vectpending(pendsv), (0, 14), "PENDSVSET");
    assert_eq!(pendsv.1 >> 28 & 1, 1);
    let mut lines = lines();
    lines.advance_to(ns(200));
    let rise = icsr_around(&mut lines, |s| s.irq(LINE, true));
    assert_eq!(vectpending(rise), (0, 19), "a line rises");
    assert_eq!(rise.1 >> 22 & 1, 1, "ISRPENDING");
}

#[test]
fn the_icsr_memo_goes_red_when_a_deactivation_pends_a_high_line_again() {
    let mut sys = lines();
    sys.advance_to(ns(200));
    sys.irq(LINE, true);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 19, "in the handler of the line");
    sys.store(0xE000_E280, 1 << LINE);
    let deactivated = icsr_around(&mut sys, |s| s.pe(|c| c.set_active(LINE_EXC, false)));
    assert_eq!(vectpending(deactivated), (0, 19));
}

#[test]
fn the_icsr_memo_goes_red_at_each_active_change() {
    let mut sys = setup();
    pend_irq(&mut sys, 0, 0x40);
    let active = icsr_around(&mut sys, |s| s.pe(|c| c.set_active(ExcNum(17), true)));
    assert_eq!(isrpreempt(active), (1, 0), "IRQ1 at priority 0 active");
    let inactive = icsr_around(&mut sys, |s| s.pe(|c| c.set_active(ExcNum(17), false)));
    assert_eq!(isrpreempt(inactive), (0, 1), "and inactive again");
}

#[test]
fn the_icsr_memo_goes_red_at_a_priority_change() {
    let mut sys = setup();
    pend_irq(&mut sys, 0, 0x40);
    pend_irq(&mut sys, 1, 0x20);
    let priority = icsr_around(&mut sys, |s| {
        s.store_sized(0xE000_E401, Size::Byte, 0xF0);
    });
    assert_eq!(vectpending(priority), (17, 16), "IRQ1 below IRQ0");
}

#[test]
fn the_icsr_memo_goes_red_at_a_priority_grouping_change() {
    let mut sys = setup();
    sys.store_sized(0xE000_E401, Size::Byte, 0x20);
    sys.pe(|c| c.set_active(ExcNum(17), true));
    pend_irq(&mut sys, 0, 0x10);
    let grouping = icsr_around(&mut sys, |s| s.store(0xE000_ED0C, 0x05FA_0000 | 5 << 8));
    assert_eq!(
        isrpreempt(grouping),
        (1, 0),
        "PRIGROUP 5: 0x10 and 0x20 in one group"
    );
}

#[test]
fn the_icsr_memo_goes_red_at_each_mask_change() {
    let mut sys = setup();
    pend_irq(&mut sys, 0, 0x40);
    let faultmask = icsr_around(&mut sys, |s| s.pe(|c| c.cps(true, false, true)));
    assert_eq!(isrpreempt(faultmask), (1, 0), "CPSID f");
    let cleared = icsr_around(&mut sys, |s| s.pe(|c| c.cps(false, false, true)));
    assert_eq!(isrpreempt(cleared), (0, 1), "CPSIE f");
    let basepri = icsr_around(&mut sys, |s| s.pe(|c| c.msr(17, 0, 0x40)));
    assert_eq!(isrpreempt(basepri), (1, 0), "BASEPRI 0x40");
    let unbased = icsr_around(&mut sys, |s| s.pe(|c| c.msr(17, 0, 0)));
    assert_eq!(isrpreempt(unbased), (0, 1), "BASEPRI 0");
}

#[test]
fn the_icsr_memo_goes_red_at_each_enable_change() {
    let mut sys = setup();
    sys.store(0xE000_E200, 1 << 3);
    let enabled = icsr_around(&mut sys, |s| s.store(0xE000_E100, 1 << 3));
    assert_eq!(vectpending(enabled), (0, 19), "ISER");
    let disabled = icsr_around(&mut sys, |s| s.store(0xE000_E180, 1 << 3));
    assert_eq!(vectpending(disabled), (19, 0), "ICER");
    sys.pe(|c| c.set_pending(ExcNum::USAGE_FAULT, true));
    // USGFAULTENA, with USGFAULTPENDED kept
    let fault = icsr_around(&mut sys, |s| s.store(0xE000_ED24, 1 << 18 | 1 << 12));
    assert_eq!(vectpending(fault), (0, 6), "SHCSR.USGFAULTENA");
}

#[test]
fn the_icsr_memo_goes_red_at_each_debug_mask_change() {
    let mut sys = setup();
    pend_irq(&mut sys, 1, 0x40);
    let masked = icsr_around(&mut sys, |s| s.debug_store(DHCSR_AT, DBGKEY | 0b1001));
    assert_eq!(vectpending(masked), (17, 0), "C_MASKINTS");
    let unmasked = icsr_around(&mut sys, |s| s.debug_store(DHCSR_AT, DBGKEY | 0b0001));
    assert_eq!(vectpending(unmasked), (0, 17), "C_MASKINTS clear");
}

// ---------------------------------------------------------------- interrupt lines: the pulse rule

/// The interrupt of the tests of the pulse rule: line 3, exception 19.
const LINE: u16 = 3;
const LINE_EXC: ExcNum = ExcNum(19);

/// Instant `n` ns.
fn ns(n: u64) -> Instant {
    Instant::from_ps(n * 1_000)
}

/// A U585-configured core with interrupt [`LINE`] enabled at priority 0x40 and a 1 MHz processor clock (an edge at
/// every whole microsecond).
fn lines() -> System {
    let mut sys = setup();
    sys.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    enable_line(&mut sys);
    sys
}

/// Interrupt [`LINE`] enabled at priority 0x40.
fn enable_line(sys: &mut System) {
    sys.store_sized(0xE000_E400 + u32::from(LINE), Size::Byte, 0x40);
    sys.store(0xE000_E100, 1 << LINE);
}

/// Line [`LINE`] high at `rise` ns and low again at `fall` ns, the bench moved to each.
fn pulse(sys: &mut System, (rise, fall): (u64, u64)) {
    sys.advance_to(ns(rise));
    sys.irq(LINE, true);
    sys.advance_to(ns(fall));
    sys.irq(LINE, false);
}

/// `ISPR0` as a debugger reads it.
fn ispr0(sys: &mut System) -> u32 {
    sys.debug_load(0xE000_E200)
}

/// Whether [`LINE`]'s interrupt is pending in the core's own state (what its step took).
fn taken_pending(sys: &System) -> bool {
    sys.core().exc.is_pending(LINE_EXC)
}

/// An exception return to Thread mode on the main stack.
fn ret(sys: &mut System) {
    sys.event(CoreEvent::IndirectBranch {
        target: 0xFFFF_FFF9,
        stop_cycles: 0,
    });
}

#[test]
fn a_line_raised_between_steps_pends_at_the_next_step_and_enters() {
    let mut sys = lines();
    sys.advance_to(ns(200));
    sys.irq(LINE, true);
    assert!(!taken_pending(&sys), "the rise only records");
    assert_eq!(
        ispr0(&mut sys),
        1 << LINE,
        "a debugger read sees it pending"
    );
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(&sys), regs(&sys).r[15]), (19, handler(19)));
}

#[test]
fn a_debugger_reads_a_noted_line_in_icsr_before_the_step() {
    const ICSR: u32 = 0xE000_ED04;
    let mut sys = lines();
    assert_eq!(sys.debug_load(ICSR) & (1 << 22 | 0x1FF << 12), 0);
    sys.advance_to(ns(200));
    sys.irq(LINE, true);
    assert_eq!(
        sys.debug_load(ICSR) & (1 << 23 | 1 << 22 | 0x1FF << 12),
        1 << 23 | 1 << 22 | 19 << 12,
        "ISRPREEMPT, ISRPENDING, VECTPENDING"
    );
    assert!(!taken_pending(&sys));
}

/// PM0264 r8 §4.2.10 p.182: a pulse pends if it covers an edge of the processor clock, also inside one
/// instruction (between two steps).
#[test]
fn a_pulse_between_two_steps_pends_only_if_it_covers_a_processor_clock_edge() {
    let mut sys = lines();
    pulse(&mut sys, (200, 300));
    assert_eq!(ispr0(&mut sys), 0, "no edge in (200 ns, 300 ns]");
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 0);
    pulse(&mut sys, (900, 1_100));
    assert_eq!(ispr0(&mut sys), 1 << LINE, "the edge at 1 us");
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 19);
}

#[test]
fn two_pulses_before_one_step_the_first_across_an_edge_pend_once() {
    let mut sys = lines();
    pulse(&mut sys, (900, 1_100));
    pulse(&mut sys, (1_200, 1_300));
    assert_eq!(ispr0(&mut sys), 1 << LINE);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 19);
    assert_eq!(ispr0(&mut sys), 0, "entered once, nothing pends again");
}

/// A fifth change before the step wakes the core's line logic inside the producer's commit (the overflow wake):
/// the four buffered changes go through the pulse rule there, never through exception entry.
#[test]
fn three_short_pulses_pend_through_the_overflow_wake_only_with_an_edge() {
    let mut sys = lines();
    for p in [(900, 1_100), (1_200, 1_300), (1_400, 1_500)] {
        pulse(&mut sys, p);
    }
    assert!(
        taken_pending(&sys),
        "the wake at 1400 ns took the pulse across 1 us"
    );
    assert_eq!(ipsr(&sys), 0, "a wake enters nothing");
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 19, "entered at the step");
}

#[test]
fn three_short_pulses_without_an_edge_pend_nothing() {
    let mut sys = lines();
    for p in [(100, 200), (300, 400), (500, 600)] {
        pulse(&mut sys, p);
    }
    assert!(
        !taken_pending(&sys),
        "the wake took two pulses without an edge"
    );
    assert_eq!(ispr0(&mut sys), 0);
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(&sys), ispr0(&mut sys)), (0, 0));
}

/// The bench of the wake cases: line [`LINE`] high at the reset, so the first step pends it (the reset notes
/// the level) and, once enabled, enters it; the handler runs, its pending bit clear, the line still high.
fn in_the_handler_of_a_high_line() -> System {
    let mut sys = setup();
    sys.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    sys.irq(LINE, true);
    sys.reset_system();
    sys.take_reset();
    enable_line(&mut sys);
    sys.event(CoreEvent::Pending);
    assert_eq!(ipsr(&sys), 19);
    assert!(!taken_pending(&sys));
    sys
}

/// The line falls (f0), pulses (r1, f1), rises (r2) and falls (f2) at `changes` ns: the first four buffered, the fifth
/// overflowing (the wake takes f0 to r2, the step f2). f0's rise was the step's, so f0 pends nothing.
fn wake_case(changes: [u64; 5]) -> System {
    let mut sys = in_the_handler_of_a_high_line();
    for (i, at) in changes.into_iter().enumerate() {
        sys.advance_to(ns(at));
        sys.irq(LINE, i % 2 == 1);
    }
    sys
}

#[test]
fn a_wake_with_no_edge_in_any_pulse_pends_nothing() {
    let mut sys = wake_case([10_100, 10_200, 10_300, 10_400, 10_500]);
    assert!(!taken_pending(&sys), "not in the wake");
    assert_eq!(ispr0(&mut sys), 0);
    ret(&mut sys);
    assert_eq!(ipsr(&sys), 0, "not at the step");
}

#[test]
fn a_pulse_the_step_takes_after_a_wake_pends_once_at_the_step() {
    let mut sys = wake_case([10_100, 10_200, 10_300, 10_400, 11_100]);
    assert!(!taken_pending(&sys), "the wake took no edge");
    assert_eq!(ispr0(&mut sys), 1 << LINE, "(r2, f2] covers 11 us");
    ret(&mut sys);
    assert_eq!(ipsr(&sys), 19, "pended at the step, taken by tail-chaining");
}

#[test]
fn a_wake_during_a_handler_pends_and_enters_only_at_the_next_step() {
    let mut sys = wake_case([10_100, 10_200, 11_100, 11_200, 11_300]);
    assert!(taken_pending(&sys), "the wake took (r1, f1] across 11 us");
    assert_eq!(
        ipsr(&sys),
        19,
        "still the first handler: no entry in the wake"
    );
    ret(&mut sys);
    assert_eq!(ipsr(&sys), 19, "entered again at the step");
}

#[test]
fn a_line_beyond_the_configured_ones_pends_nothing_and_warns_when_the_core_takes_its_rise() {
    let mut sys = lines();
    sys.irq(126, true);
    assert_eq!(
        sys.debug_load(0xE000_E20C),
        0,
        "ISPR3: the core has 126 lines"
    );
    assert!(sys.warnings().is_empty(), "no step took the rise");
    sys.set_reset(Reset::Asserted);
    assert_eq!(
        sys.warnings(),
        [Warning::from(CoreWarning::IrqLineBeyondLines)],
        "the reset notes the high level, its drain takes it"
    );
}

/// The named limit: the pulse rule counts the edges of the processor clock's current anchor, so a change of the
/// clock between a rise and its fall counts only the edges from the change on.
#[test]
fn a_clock_change_inside_a_pulse_counts_the_edges_from_the_change() {
    let mut sys = lines();
    sys.advance_to(ns(200));
    sys.irq(LINE, true);
    sys.advance_to(ns(1_050));
    sys.clock(PROCESSOR, Freq::hz(10_000_000).ok());
    sys.advance_to(ns(1_080));
    sys.irq(LINE, false);
    assert_eq!(
        ispr0(&mut sys),
        0,
        "the edge at 1 us lies before the change"
    );
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 0);
    pulse(&mut sys, (1_140, 1_260));
    assert_eq!(
        ispr0(&mut sys),
        1 << LINE,
        "the new clock's edge in the pulse"
    );
}

#[test]
fn wfi_wakes_on_a_noted_line() {
    let mut sys = lines();
    let wfi = CoreEvent::Wait(WaitFor::Interrupt);
    assert_eq!(sys.event(wfi), RunMode::Sleeping(WaitFor::Interrupt));
    sys.advance_to(ns(200));
    sys.irq(LINE, true);
    assert_eq!(sys.event(CoreEvent::Pending), RunMode::Running);
    assert_eq!(ipsr(&sys), 19);
}

#[test]
fn a_masked_enabled_line_pends_and_enters_at_unmask() {
    let mut sys = lines();
    sys.pe(|c| c.cps(true, true, false));
    sys.advance_to(ns(200));
    sys.irq(LINE, true);
    sys.event(CoreEvent::Ran);
    assert_eq!((ipsr(&sys), taken_pending(&sys)), (0, true), "PRIMASK");
    sys.pe(|c| c.cps(false, true, false));
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 19);
}

#[test]
fn a_rise_while_the_interrupt_is_active_pends_it() {
    let mut sys = lines();
    sys.store(0xE000_E200, 1 << LINE);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 19);
    sys.advance_to(ns(200));
    sys.irq(LINE, true);
    sys.event(CoreEvent::Ran);
    assert!(taken_pending(&sys), "active and pending");
    assert_eq!(sys.load(0xE000_E300), 1 << LINE, "IABR0");
}

#[test]
fn a_level_held_high_pends_again_when_the_handler_returns() {
    let mut sys = lines();
    sys.advance_to(ns(200));
    sys.irq(LINE, true);
    sys.event(CoreEvent::Ran);
    assert_eq!(ipsr(&sys), 19);
    sys.advance_to(ns(300));
    ret(&mut sys);
    assert_eq!(ipsr(&sys), 19, "the line still high: entered again");
    sys.irq(LINE, false);
    sys.advance_to(ns(400));
    ret(&mut sys);
    assert_eq!(ipsr(&sys), 0, "the line low: back in Thread mode");
}

#[test]
fn a_snapshot_between_a_change_and_the_step_restores_to_the_same_run() {
    let mut sys = lines();
    pulse(&mut sys, (900, 1_100));
    sys.advance_to(ns(1_200));
    sys.irq(LINE, true);
    let snapshot = serde_json::to_string(sys.instance()).unwrap();
    let run = |sys: &mut System| {
        let seen = ispr0(sys);
        sys.event(CoreEvent::Ran);
        (seen, ipsr(sys), sys.core().irq_rise.open().count())
    };
    let first = run(&mut sys);
    assert_eq!(first, (1 << LINE, 19, 0));
    restore_from(&mut sys, &snapshot);
    assert_eq!(run(&mut sys), first);
}

#[test]
fn the_line_logic_allocates_nothing() {
    let mut sys = lines();
    pulse(&mut sys, (900, 1_100));
    let count = sys.lend(|core, _, _, _| {
        let change = |at, high| LineChange {
            n: LINE_EXC,
            at: ns(at),
            high,
        };
        allocation_counter::measure(|| {
            core.line_changed(change(1_200, true));
            let _ = core.pending_view();
            core.line_changed(change(2_100, false));
            core.line_changed(change(2_200, true));
            core.pend_open_lines();
        })
        .count_total
    });
    assert_eq!(count, 0);
}

/// Each fault status flag the core sets is its field of `CFSR`, `HFSR`, or `DFSR`: `BFSR` [DDI0553 rB.z §D1.2.7
/// p.1467-1469], `UFSR` [DDI0553 rB.z §D1.2.270 p.1897-1899], `HFSR` [DDI0553 rB.z §D1.2.123 p.1671-1672],
/// `DFSR` [DDI0553 rB.z §D1.2.38 p.1529-1530].
#[test]
fn each_fault_sets_its_status_fields() {
    let faults = [
        (FaultStatus::IBusErr, CFSR, 1 << 8),
        (FaultStatus::PreciseErr, CFSR, 1 << 9),
        (FaultStatus::UnstkErr, CFSR, 1 << 11),
        (FaultStatus::StkErr, CFSR, 1 << 12),
        (FaultStatus::LspErr, CFSR, 1 << 13),
        (FaultStatus::BfarValid, CFSR, 1 << 15),
        (FaultStatus::UndefInstr, CFSR, 1 << 16),
        (FaultStatus::Usage(UsageFault::InvState), CFSR, 1 << 17),
        (FaultStatus::Usage(UsageFault::InvPc), CFSR, 1 << 18),
        (FaultStatus::Usage(UsageFault::NoCp), CFSR, 1 << 19),
        (FaultStatus::Usage(UsageFault::StackOverflow), CFSR, 1 << 20),
        (FaultStatus::Usage(UsageFault::Unaligned), CFSR, 1 << 24),
        (FaultStatus::Usage(UsageFault::DivByZero), CFSR, 1 << 25),
        (FaultStatus::VectTbl, HFSR, 1 << 1),
        (FaultStatus::Forced, HFSR, 1 << 30),
        (FaultStatus::DebugEvt, HFSR, 1 << 31),
    ];
    for (flag, register, bit) in faults {
        let mut sys = setup();
        sys.pe(|c| c.set_fault_status(flag));
        let status = [CFSR, HFSR].map(|r| sys.load(r));
        let expected = [CFSR, HFSR].map(|r| if r == register { bit } else { 0 });
        assert_eq!(status, expected, "{flag:?}");
    }
    let events = [
        (DebugStatus::Halted, 1 << 0),
        (DebugStatus::Bkpt, 1 << 1),
        (DebugStatus::VCatch, 1 << 3),
    ];
    for (flag, bit) in events {
        let mut sys = setup();
        sys.pe(|c| c.set_debug_status(flag));
        assert_eq!(sys.load(0xE000_ED30), bit, "{flag:?}");
    }
}

/// A byte write to `DWT_CYCCNT` replaces its lane of the live count; the other lanes keep counting from there
/// [DDI0553 rB.z §D1.2.59 p.1566].
#[test]
fn a_cyccnt_byte_write_merges_over_the_live_count() {
    let mut sys = setup();
    sys.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    sys.store(0xE000_EDFC, 1 << 24);
    sys.store(0xE000_1000, 1);
    sys.store(0xE000_1004, 0x1234_5678);
    sys.advance(SimDuration::from_ps(2_000_000));
    assert_eq!(sys.load(0xE000_1004), 0x1234_567A, "counted 2");
    sys.store_sized(0xE000_1005, Size::Byte, 0xAB);
    assert_eq!(sys.load(0xE000_1004), 0x1234_AB7A, "lane 1 replaced");
    sys.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(sys.load(0xE000_1004), 0x1234_AB7B, "counting on");
}

/// A snapshot carries `VTOR` and the fault status registers in the register list's words: a fresh core restored
/// from it reads them back.
#[test]
fn core_snapshot_round_trip() {
    let mut sys = setup();
    sys.store(0xE000_ED08, 0x2000_0080);
    sys.event(CoreEvent::Trap(Trap::Undefined));
    sys.pe(|c| {
        c.set_fault_status(FaultStatus::Forced);
        c.set_debug_status(DebugStatus::Bkpt);
    });
    let registers = [0xE000_ED08, CFSR, HFSR, 0xE000_ED30];
    let before = registers.map(|r| sys.load(r));
    assert_eq!(before, [0x2000_0080, 1 << 16, 1 << 30, 1 << 1]);
    let mut back = bench(CortexMSpec::CORTEX_M33);
    back.restore_core(&sys.core_snapshot().unwrap()).unwrap();
    assert_eq!(registers.map(|r| back.load(r)), before);
}

/// The core's port rule by address: the Code region below `0x2000_0000` on C-AHB, everything at or above it on
/// S-AHB, the internal PPB, `0xE000_0000-0xE004_3FFF`, on no port (the core's private part), and the external
/// PPB, `0xE004_4000-0xE00F_FFFF`, on EPPB [RM0456 r7 Table 1 p.129, Figure 1 p.131, §2.1.1 p.131, §2.1.3 p.132]
/// [PM0264 r8 §2.3.1 p.21] [100230 r1p0-08 §2.4 p.24-25].
#[test]
fn the_core_port_rule_by_address() {
    let (c, s, e) = (
        Some(CorePort::CAhb),
        Some(CorePort::SAhb),
        Some(CorePort::Eppb),
    );
    let cases = [
        (0x0000_0000, c, "the Code region's first byte"),
        (0x1FFF_FFFC, c, "the Code region's last word"),
        (0x1FFF_FFFF, c, "the Code region's last byte"),
        (0x2000_0000, s, "SRAM's first word"),
        (0x4000_0000, s, "the peripheral region"),
        (0xDFFF_FFFF, s, "below the PPB"),
        (0xE000_0000, None, "the PPB's first byte"),
        (0xE000_EDF0, None, "DHCSR, in the PPB"),
        (0xE004_0000, None, "the TPIU, in the internal PPB"),
        (0xE004_3FFF, None, "the internal PPB's last byte"),
        (0xE004_4000, e, "the external PPB's first byte"),
        (0xE004_4004, e, "the U585's DBGMCU_CR, in the external PPB"),
        (0xE00F_FFFF, e, "the PPB's last byte"),
        (0xE010_0000, s, "the vendor-specific region past the PPB"),
        (0xFFFF_FFFF, s, "the last byte"),
    ];
    for (addr, port, what) in cases {
        assert_eq!(<Model as sim_periph::Cpu>::port_of(addr), port, "{what}");
    }
}
