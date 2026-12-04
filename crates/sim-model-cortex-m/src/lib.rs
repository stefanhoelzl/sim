//! The Cortex-M33: the options of the U585's core, reset, the cost of each instruction class, and a core that runs
//! until an instant and stops as the architecture says (specs/planned/cortex-m-core/cortex-m-model.md).
//!
//! With the cargo feature `testing`, [`testing`] holds the test machines: the CPU-only machine, and the builder that
//! `sim-model-bench`'s bench machine reuses.

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

#[cfg(test)]
mod breakpoints;
pub mod costs;
#[cfg(feature = "testing")]
pub mod testing;
pub mod unpredictable;

/// What only the profile uses (specs/planned/vectors-and-speed/overhead-profile.md, "Public API").
#[doc(hidden)]
pub mod __private {
    use sim::memory::Chip;
    use sim_engine::Translator;
    use sim_isa_armv8m::Armv8m;

    use crate::CortexM;

    /// The translator that runs `core`: the profile's seam to its block map.
    #[must_use]
    pub const fn translator<C: Chip>(core: &CortexM<C>) -> &Translator<Armv8m, C> {
        &core.translator
    }

    /// The CPU-only machine of `elf` run by `translator`: the test seam of the host's error.
    ///
    /// # Errors
    /// As `testing::machine`'s, the host's that of `translator`.
    #[cfg(feature = "testing")]
    pub fn cpu_only_on(
        elf: &[u8],
        translator: std::io::Result<Translator<Armv8m, crate::testing::CpuOnly>>,
    ) -> Result<(CortexM<crate::testing::CpuOnly>, sim::elf::Image), crate::testing::MachineError>
    {
        crate::testing::machine_on::<crate::testing::CpuOnly>(elf, translator)
    }
}

use sim::memory::{Chip, Soc};
use sim::time::{Clock, CycleAt, Freq, Instant, PeriodNotWhole};
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, Exception, ExecutionState, PriorityBits};

/// The options of a Cortex-M33.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CortexMConfig {
    /// The core clock.
    pub clock: Freq,
    /// The vector table's address at reset, VTOR; only its bits 31:7, TBLOFF, count.
    pub vtor: u32,
    /// Whether a debugger has enabled halting debug, `DHCSR.C_DEBUGEN`: BKPT halts only then.
    pub halting_debug: bool,
}

/// Why a core stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StopReason {
    /// Halted in Debug state by BKPT.
    Halted,
    /// Sleeping after WFI or WFE; nothing can wake the core in this milestone.
    Sleeping,
    /// Locked up: a vector read at reset faulted.
    Lockup,
    /// An exception this milestone can't take, as raised, before escalation.
    Exception(Exception),
}

/// A resume of a core that isn't halted: its stop, `None` for a running core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
#[error("the core isn't halted: {0:?}")]
pub struct NotHalted(pub Option<Stop>);

/// A core's stop: its reason, and the instant of the edge after the stopping instruction's cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stop {
    /// Why the core stopped.
    pub reason: StopReason,
    /// When.
    pub at: Instant,
}

/// A Cortex-M33 core: the `Core` of the Armv8-M ISA, with its clock, the translator that runs it, and its stop.
///
/// ```
/// use sim::memory::{Chip, ExecutableMemory, Flash, MemoryMapped, Ram, Soc, Target};
/// use sim::time::{Freq, Instant};
/// use sim_engine::Translator;
/// use sim_model_cortex_m::{CortexM, CortexMConfig, StopReason};
///
/// #[derive(Clone, Debug, PartialEq)]
/// struct MyChip {
///     flash: Flash,
///     ram: Ram,
/// }
///
/// impl Chip for MyChip {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[
///         Target {
///             base: 0,
///             size: 12,
///             peek: Some(|c, offset, width| c.flash.peek(offset, width)),
///             read: |c, access| c.flash.read(access),
///             write: |c, access, value| c.flash.write(access, value),
///         },
///         Target {
///             base: 0x2000_0000,
///             size: 0x400,
///             peek: None,
///             read: |c, access| c.ram.read(access),
///             write: |c, access, value| c.ram.write(access, value),
///         },
///     ];
/// }
///
/// // The vector table: the stack, then the reset handler at 8, Thumb; movs r0, #42; bkpt.
/// let mut flash: Vec<u8> = [0x2000_0400_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
/// flash.extend([0x2A, 0x20, 0x00, 0xBE]);
/// let soc = Soc::<MyChip>::new(MyChip { flash: Flash::new(flash), ram: Ram::new(vec![0; 0x400]) });
/// let config = CortexMConfig { clock: Freq::from_hz(160_000_000)?, vtor: 0, halting_debug: true };
/// let mut core = CortexM::new(config, soc, Translator::new()?)?;
/// core.run_until(Instant::from_ps(1_000_000));
/// let stop = core.stop().ok_or("stopped")?;
/// assert_eq!((stop.reason, stop.at), (StopReason::Halted, Instant::from_ps(12_500)));
/// assert_eq!(core.state().r[0], 42);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct CortexM<C: Chip> {
    core: Core<Armv8m, Soc<C>>,
    translator: Translator<Armv8m, C>,
    stop: Option<Stop>,
}

/// The core, its translator, and its stop.
impl<C: Chip> core::fmt::Debug for CortexM<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CortexM")
            .field("core", &self.core)
            .field("translator", &self.translator)
            .field("stop", &self.stop)
            .finish()
    }
}

impl<C: Chip> CortexM<C> {
    /// The core of `config` on `soc`, run by `translator`, after a reset (`Armv8m::reset`, `TakeReset`) that then sets
    /// halting debug. A faulting vector read leaves the core locked up, stopped at instant 0. The translator runs the
    /// core with its ISA's costs, `costs::m4`, and the M33's resolutions of the UNPREDICTABLE cases.
    ///
    /// # Errors
    /// [`PeriodNotWhole`] for a core clock whose period isn't a whole number of picoseconds.
    ///
    /// # Panics
    /// Never: the cost table's refill fits a block exit's charge (invariant-not-enforced: m4-refill-fits).
    pub fn new(
        config: CortexMConfig,
        soc: Soc<C>,
        translator: Translator<Armv8m, C>,
    ) -> Result<Self, PeriodNotWhole> {
        let clock = Clock::new(config.clock)?;
        let isa_config = Armv8mConfig {
            priority_bits: PRIORITY_BITS,
            // The U585's M33 has the DSP extension [100230 r1p0-08 §C.1 p.121]
            // (specs/hardware/cortex-m33/ref/u585-core-config.md).
            dsp: true,
        };
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: m4-refill-fits (the table's refill, P = 2, fits the u32 charge of a block's exit)"
        )]
        let isa = Armv8m::new(isa_config, costs::m4)
            .expect("the m4 refill fits a u32")
            .with_unpredictable(unpredictable::m33);
        let mut state = Armv8mState::default();
        Armv8m::reset(&mut state, &soc, config.vtor);
        state.halting_debug = u32::from(config.halting_debug);
        let mut cortex = Self {
            core: Core {
                isa,
                state,
                soc,
                clock,
                budget: CycleBudget::new(CycleAt::ZERO),
            },
            translator,
            stop: None,
        };
        cortex.stop_if(reason(&cortex.core.state));
        Ok(cortex)
    }

    /// Runs the core until `t`: returns the instant it reached, the edge of its cycle count at or after `t` (the
    /// overshoot of the last instruction), or `t` for a stopped core, also one that stops in this run.
    pub fn run_until(&mut self, t: Instant) -> Instant {
        if self.stop.is_some() {
            return t;
        }
        self.core
            .budget
            .set_deadline(self.core.clock.cycle_at_or_after(t));
        loop {
            let end = self.translator.run(&mut self.core);
            if end == RunEnd::BudgetSpent {
                return self.now();
            }
            let reason = resolved(end, &mut self.core.state);
            if self.stop_if(reason) {
                return t;
            }
        }
    }

    /// Leaves Debug state, as a debugger that has set the return address and cleared `DHCSR.C_HALT` does
    /// [DDI0553 rB.z §B13.6 p.341 RBFGT, RGGMJ]: the core runs on from `return_address`, its bit 0 ignored, EPSR.T as
    /// it was (RXCCB). The stop is cleared and the cycles stay: leaving Debug state takes no time.
    ///
    /// # Errors
    /// [`NotHalted`], with the core's stop, if the core isn't halted; the core is left as it was.
    pub fn resume(&mut self, return_address: u32) -> Result<(), NotHalted> {
        match self.stop {
            Some(Stop {
                reason: StopReason::Halted,
                ..
            }) => {
                self.core.state.pc = return_address & !1;
                self.core.state.execution_state = ExecutionState::Running.into();
                self.stop = None;
                Ok(())
            }
            stop => Err(NotHalted(stop)),
        }
    }

    /// The core's stop, if it stopped.
    #[must_use]
    pub const fn stop(&self) -> Option<Stop> {
        self.stop
    }

    /// The core's cycle count: the cycle of its last instruction boundary.
    #[must_use]
    pub const fn cycles(&self) -> CycleAt {
        self.core.budget.now()
    }

    /// The core's registers and state.
    #[must_use]
    pub const fn state(&self) -> &Armv8mState {
        &self.core.state
    }

    /// The chip the core runs on: its memory and its peripherals.
    #[must_use]
    pub const fn soc(&self) -> &Soc<C> {
        &self.core.soc
    }

    /// The edge of the core's cycle count; past the instants' range, the last instant.
    fn now(&self) -> Instant {
        edge_or_last(self.core.clock, self.core.budget.now())
    }

    /// Stops the core now with `reason`, if there is one; whether it stopped.
    fn stop_if(&mut self, reason: Option<StopReason>) -> bool {
        let at = self.now();
        self.stop = reason.map(|reason| Stop { reason, at });
        self.stop.is_some()
    }
}

/// The edge of cycle `cycles` of `clock`; past the instants' range, the last instant.
fn edge_or_last(clock: Clock, cycles: CycleAt) -> Instant {
    clock.edge(cycles).unwrap_or(Instant::MAX)
}

/// Why a run that ended with `end`, not by the budget, stops the core, a breakpoint resolved first; `None` while it
/// runs on.
fn resolved(end: RunEnd, state: &mut Armv8mState) -> Option<StopReason> {
    if matches!(end, RunEnd::Breakpoint { .. }) {
        breakpoint(state);
    }
    stopped(end, state)
}

/// Why a run that ended with `end`, not by the budget, stops the core; `None` while it runs on.
fn stopped(end: RunEnd, state: &Armv8mState) -> Option<StopReason> {
    match end {
        RunEnd::BudgetSpent | RunEnd::Sync | RunEnd::Breakpoint { .. } => reason(state),
        RunEnd::Fault { fault, .. } => Some(StopReason::Exception(Armv8m::exception_for(fault))),
    }
}

/// The state after a breakpoint instruction, at its address, as the core resolves it: with halting debug enabled the
/// core halts at it [DDI0553 rB.z §B13.4.4 p.334]; without, it can neither halt nor raise `DebugMonitor` (no SCS,
/// `DEMCR.MON_EN` 0 from reset) and escalates to `HardFault`, DEBUGEVT [DDI0553 rB.z §B13.4.1 p.322 RDVCR].
fn breakpoint(state: &mut Armv8mState) {
    if state.halting_debug & 1 == 1 {
        state.execution_state = ExecutionState::Halted.into();
    } else {
        state.exception = Exception::DebugEvent.into();
    }
}

/// Why the state the ISA left stops the core: halted, sleeping, locked up, or an exception raised; `None` while it
/// runs with no exception.
fn reason(state: &Armv8mState) -> Option<StopReason> {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-words (only the ISA writes the field, with an ExecutionState)"
    )]
    let execution = ExecutionState::try_from(state.execution_state).expect("an ExecutionState");
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-words (only the ISA writes the field, with an Exception)"
    )]
    let exception = Exception::try_from(state.exception).expect("an Exception");
    match (execution, exception) {
        (ExecutionState::Running, Exception::None) => None,
        (ExecutionState::Running, exception) => Some(StopReason::Exception(exception)),
        (ExecutionState::Sleeping, _) => Some(StopReason::Sleeping),
        (ExecutionState::Halted, _) => Some(StopReason::Halted),
        (ExecutionState::Lockup, _) => Some(StopReason::Lockup),
    }
}

/// The U585's M33 implements 4 priority bits (specs/hardware/cortex-m33/ref/u585-core-config.md).
const PRIORITY_BITS: PriorityBits = PriorityBits::Four;

#[cfg(test)]
mod tests {
    use sim::memory::{AccessKind, Fault, FaultKind};
    use sim_isa_armv8m::{Resolution as R, Unpredictable as U};

    use super::*;

    /// The M33's resolutions as 100230 r1p0-08 Appendix C states them, where it states them, and as the board gives
    /// them where the TRM is silent [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, the row of
    /// tests/vectors/results/<class>.txt named beside each, each a behavior DDI0553 rB.z permits there].
    #[test]
    fn the_m33_resolves_each_unpredictable_case_as_its_trm_or_the_board_says() {
        for (case, resolution) in [
            (U::Encoding, R::UndefinedAfterCondition), // §C.2, §C.3 p.121
            (U::EmptyList, R::Nop),                    // §C.4 p.122
            (U::OneRegister, R::Execute),              // §C.4 p.122
            (U::BaseInList, R::Execute),               // §C.4 p.122
            (U::BaseIsTransfer, R::Execute),           // §C.11 p.126-127
            (U::PcWriteInItBlock, R::UndefinedFirst),  // §C.7 p.123-124
            (U::ConditionalBranchInItBlock, R::UndefinedFirst), // §C.7 p.123
            (U::NestedIt, R::UndefinedFirst),          // §C.7 p.123
            (U::UnalignedPcLoad, R::Execute),
            // mov-register T2 it-unshifted-mov-run-1: r1 = r0 [DDI0553 rB.z §C2.4.120 p.743].
            (U::UnshiftedMovInItBlock, R::Execute),
            // csdb T1 it-barrier-run-1: completes [DDI0553 rB.z §C2.4.44 p.608].
            (U::BarrierInItBlock, R::Execute),
            // mrs T1 unpredictable-SYSm-4: r0 = 0 [DDI0553 rB.z §C2.4.125 p.757-758].
            (U::ReservedSpecialRegister, R::Execute),
            // msr-register T1 unpredictable-mask-0: MSP written, the mask ignored [DDI0553 rB.z §C2.4.126 p.760].
            (U::MsrMask, R::Execute),
            // it T1 unpredictable-firstcond-f: ITSTATE f1 [DDI0553 rB.z §C2.4.66 p.644].
            (U::ReservedItCondition, R::Execute),
            // cps T1 unpredictable-F-0: no change [DDI0553 rB.z §C2.4.43 p.606].
            (U::CpsNoMask, R::Nop),
            // bfi T1 unpredictable-msb-0: no change [DDI0553 rB.z §C2.4.22 p.573].
            (U::ReversedBitfield, R::Nop),
            // sbfx T1 unpredictable-widthm1-1f: the field cut at bit 31 [DDI0553 rB.z §C2.4.176 p.839].
            (U::WideBitfield, R::Execute),
            // rev T2 unpredictable-Rm2-low: of the second halfword's Rm [DDI0553 rB.z §C2.4.160 p.812].
            (U::SecondRm, R::Execute),
            // cmp-register T2 unpredictable-Rm-low: the flags of the compare [DDI0553 rB.z §C2.4.41 p.602].
            (U::LowCompare, R::Execute),
            // bx-bxns T1 unpredictable-Rm-sp: pc = SP [DDI0553 rB.z §C1.4.4 p.470 RMRNT].
            (U::BranchSpPc, R::Execute),
            // ldm-ldmia-ldmfd T2 unpredictable-M-1: the list loaded [DDI0553 rB.z §C2.4.76 p.661].
            (U::LoadPcAndLr, R::Execute),
            // strex T1 unpredictable-Rd-sameRn: stored, then the status [DDI0553 rB.z §C2.4.230 p.924].
            (U::StatusOverlap, R::Execute),
            // pld-pldw-register T1 unpredictable-Rm-pc: completes [DDI0553 rB.z §C1.4.3 p.468 RWMVJ].
            (U::Preload, R::Execute),
        ] {
            assert_eq!(unpredictable::m33(case), resolution, "{case:?}");
        }
    }

    /// A cycle count whose edge is past the last instant, `u64::MAX` cycles at 6 250 ps each at 160 MHz, gives the
    /// last instant (the note's "past its range, `Instant::MAX`"); cycle 2's edge is at 12 500 ps.
    #[test]
    fn a_cycle_count_past_the_range_of_instants_gives_the_last_instant() {
        let clock = Clock::new(Freq::from_hz(160_000_000).unwrap()).unwrap();
        assert_eq!(edge_or_last(clock, CycleAt::new(u64::MAX)), Instant::MAX);
        assert_eq!(
            edge_or_last(clock, CycleAt::new(2)),
            Instant::from_ps(12_500)
        );
    }

    fn fault(kind: FaultKind, access: AccessKind) -> RunEnd {
        let fault = Fault {
            kind,
            addr: 2,
            access,
        };
        RunEnd::Fault { pc: 0, fault }
    }

    /// Each end of a run that isn't the budget's, and what it stops the core with: the state's reason after a sync;
    /// a fault's exception (an unaligned access: UNALIGNED [DDI0553 rB.z §B3.27 p.130]; a fetch's bus fault, a target
    /// without `peek` among them: IBUSERR [DDI0553 rB.z §D1.2.7 p.1469]); and UNDEFINSTR for an UNPREDICTABLE
    /// instruction, the M33's choice [100230 r1p0-08 §C.2 p.121].
    #[test]
    fn each_end_of_a_run_stops_the_core_as_the_m33_does() {
        let mut state = Armv8mState::default();
        assert_eq!(stopped(RunEnd::Sync, &state), None);
        state.exception = Exception::Svc.into();
        let svc = Some(StopReason::Exception(Exception::Svc));
        assert_eq!(stopped(RunEnd::Sync, &state), svc);
        let unaligned = fault(FaultKind::Unaligned, AccessKind::Read);
        let exception = Some(StopReason::Exception(Exception::Unaligned));
        assert_eq!(stopped(unaligned, &state), exception);
        let fetch = fault(FaultKind::Bus, AccessKind::Fetch);
        let ibuserr = Some(StopReason::Exception(Exception::InstructionBusError));
        assert_eq!(stopped(fetch, &state), ibuserr);
    }
}
