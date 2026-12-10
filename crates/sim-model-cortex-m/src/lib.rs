//! The Cortex-M33: the options of the U585's core, reset, the cost of each instruction class, and a core that runs
//! until an instant and stops as the architecture says (specs/planned/cortex-m-core/cortex-m-model.md). The test
//! machines built on it, the CPU-only machine among them, are `sim-model-bench`'s.

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

#[cfg(test)]
mod breakpoints;
pub mod costs;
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
}

use sim::memory::{Bus, Chip};
use sim::time::{Clock, CycleAt, Freq, Instant, PeriodNotWhole};
use sim::{Budget, CoreState, Execution, Translate};
use sim_engine::{Core, Translator};
#[cfg(feature = "testing")]
use sim_isa_armv8m::Armv8mState;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, PriorityBits};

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

/// A resume of a core that isn't halted: its stop, `None` for a running core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
#[error("the core isn't halted: {0:?}")]
pub struct NotHalted(pub Option<Stop>);

/// A core's stop: its reason, the pc where it stopped, and the instant of the edge after the stopping instruction's
/// cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stop {
    /// Why the core stopped, its ISA's reason.
    pub reason: sim_isa_armv8m::Stop,
    /// The pc where it stopped: for a halt, the debug return address a debugger learns there.
    pub pc: u32,
    /// When.
    pub at: Instant,
}

/// A Cortex-M33 core: the `Core` of the Armv8-M ISA, with its clock and the cycles it used, the translator that runs
/// it, and its stop.
///
/// ```
/// use sim::memory::{Bus, Chip, Shape, Target};
/// use sim_model_bench::memory::{Flash, Ram};
/// use sim::time::{Freq, Instant};
/// use sim_engine::Translator;
/// use sim_isa_armv8m::Stop;
/// use sim_model_cortex_m::{CortexM, CortexMConfig};
///
/// #[derive(Clone, Debug, PartialEq)]
/// struct MyChip {
///     flash: Flash<12>,
///     ram: Ram<0x400>,
/// }
///
/// impl Chip for MyChip {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[
///         Target {
///             base: 0,
///             shape: Shape::of::<Flash<12>>(),
///             read: |c, view, access| sim::memory::read(&mut c.flash, view, access),
///             write: |c, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
///         },
///         Target {
///             base: 0x2000_0000,
///             shape: Shape::of::<Ram<0x400>>(),
///             read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
///             write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
///         },
///     ];
/// }
///
/// // The vector table: the stack, then the reset handler at 8, Thumb; movs r0, #42; bkpt.
/// let mut flash: Vec<u8> = [0x2000_0400_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
/// flash.extend([0x2A, 0x20, 0x00, 0xBE]);
/// let mut bus = Bus::<MyChip>::new(MyChip { flash: Flash, ram: Ram });
/// bus.view_mut(0).expect("the flash has a view").copy_from_slice(&flash);
/// let config = CortexMConfig { clock: Freq::from_hz(160_000_000)?, vtor: 0, halting_debug: true };
/// let mut core = CortexM::new(config, bus, Translator::new()?)?;
/// core.run_until(Instant::from_ps(1_000_000));
/// let stop = core.stop().ok_or("stopped")?;
/// assert_eq!((stop.reason, stop.pc, stop.at), (Stop::Halted, 10, Instant::from_ps(12_500)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct CortexM<C: Chip> {
    core: Core<Armv8m, Bus<C>>,
    translator: Translator<Armv8m, C>,
    /// The core clock.
    clock: Clock,
    /// The cycles the core used since the machine's start: now is the clock's instant of them.
    cycles: CycleAt,
    stop: Option<Stop>,
}

/// The core, its translator, its clock and cycles, and its stop.
impl<C: Chip> core::fmt::Debug for CortexM<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CortexM")
            .field("core", &self.core)
            .field("translator", &self.translator)
            .field("clock", &self.clock)
            .field("cycles", &self.cycles)
            .field("stop", &self.stop)
            .finish()
    }
}

impl<C: Chip> CortexM<C> {
    /// The core of `config` on `bus`, run by `translator`, after a reset (`Armv8m::reset`, `TakeReset`) with halting
    /// debug as `config` says. A faulting vector read leaves the core locked up, stopped at instant 0. The translator
    /// runs the core with its ISA's costs, `costs::m4`, and the M33's resolutions of the UNPREDICTABLE cases.
    ///
    /// # Errors
    /// [`PeriodNotWhole`] for a core clock whose period isn't a whole number of picoseconds.
    ///
    /// # Panics
    /// Never: the cost table's refill fits a block exit's charge (invariant-not-enforced: m4-refill-fits).
    pub fn new(
        config: CortexMConfig,
        bus: Bus<C>,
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
        let mut isa = Armv8m::new(isa_config, costs::m4)
            .expect("the m4 refill fits a u32")
            .with_unpredictable(unpredictable::m33);
        isa.reset(&bus, config.vtor, config.halting_debug);
        let stop = stopped_at_reset(&isa);
        Ok(Self {
            core: Core::new(isa, bus),
            translator,
            clock,
            cycles: CycleAt::ZERO,
            stop,
        })
    }

    /// Runs the core until `t`: returns the instant it reached, the edge of its cycle count at or after `t` (the
    /// overshoot of the last instruction), or `t` for a stopped core, also one that stops in this run. A sleeping core
    /// spends the time and stays asleep.
    pub fn run_until(&mut self, t: Instant) -> Instant {
        if self.stop.is_some() {
            return t;
        }
        let budget = Budget {
            start: self.now(),
            clock: self.clock,
            cycles: self.clock.cycle_at_or_after(t) - self.cycles,
        };
        let progress = self.translator.run(&mut self.core, budget);
        self.cycles = self.cycles + progress.cycles;
        match progress.core {
            CoreState::Running => self.now(),
            CoreState::Stopped { stop: reason, pc } => {
                let at = self.now();
                self.stop = Some(Stop { reason, pc, at });
                t
            }
        }
    }

    /// Leaves Debug state, as a debugger that has set the return address and cleared `DHCSR.C_HALT` does
    /// (`Armv8m::resume`): the core runs on from `return_address`. The stop is cleared and the cycles stay: leaving
    /// Debug state takes no time.
    ///
    /// # Errors
    /// [`NotHalted`], with the core's stop, if the core isn't halted; the core is left as it was.
    pub fn resume(&mut self, return_address: u32) -> Result<(), NotHalted> {
        match self.stop {
            Some(Stop {
                reason: sim_isa_armv8m::Stop::Halted,
                ..
            }) => {
                self.core.resume(return_address);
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
        self.cycles
    }

    /// The core's registers and state: the tests' seam, until the debug interface deletes it
    /// (specs/planned/exceptions/run-interface.md, "Public API").
    #[cfg(feature = "testing")]
    #[must_use]
    pub const fn state(&self) -> &Armv8mState {
        self.core.isa().state()
    }

    /// The bus the core runs on: its memory and its peripherals.
    #[must_use]
    pub const fn bus(&self) -> &Bus<C> {
        self.core.bus()
    }

    /// The instant of the core's cycle count from the machine's start; past the instants' range, the last instant.
    fn now(&self) -> Instant {
        self.clock
            .after(Instant::from_ps(0), self.cycles - CycleAt::ZERO)
            .unwrap_or(Instant::MAX)
    }
}

/// The stop of `isa` after its reset, at instant 0: locked up where a vector read faulted; `None` for a running core.
fn stopped_at_reset(isa: &Armv8m) -> Option<Stop> {
    match isa.execution() {
        Execution::Stopped(reason) => Some(Stop {
            reason,
            pc: isa.key().pc,
            at: Instant::from_ps(0),
        }),
        Execution::Running | Execution::Sleeping => None,
    }
}

/// The U585's M33 implements 4 priority bits (specs/hardware/cortex-m33/ref/u585-core-config.md).
const PRIORITY_BITS: PriorityBits = PriorityBits::Four;

#[cfg(test)]
mod tests {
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
            // pld-pldw-register T1 unpredictable-Rm-sameRn: a PLDW completes [DDI0553 rB.z §C1.4.3 p.468 RWMVJ].
            (U::Preload, R::Execute),
        ] {
            assert_eq!(unpredictable::m33(case), resolution, "{case:?}");
        }
    }
}
