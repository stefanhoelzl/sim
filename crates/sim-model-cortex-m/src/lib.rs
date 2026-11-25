//! The Cortex-M33: the options of the U585's core, reset, the cost of each instruction class, and a core that runs
//! until an instant and stops as the architecture says (specs/planned/cortex-m-core/cortex-m-model.md).
//!
//! With the cargo feature `testing`, [`testing`] holds the CPU-only test machine.

#![forbid(unsafe_code)]

pub mod costs;
#[cfg(feature = "testing")]
pub mod testing;

use sim::memory::{AddressSpace, Fault};
use sim::time::{Clock, CycleAt, Freq, Instant};
use sim::{Core, CoreState, CycleBudget, Executor, RunEnd};
use sim_isa_armv8m::{
    Armv8m, Armv8mConfig, Armv8mSlot, Armv8mSlot as S, Exception, ExecutionState, PriorityBits,
};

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
    /// A fault at the milestone's limits of plain memory: a write to a read-only region, or a fetch from a
    /// read-write one.
    Unsupported(Fault),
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

/// A Cortex-M33 core: the `Core` of the Armv8-M ISA, its executor, its clock, and its stop.
///
/// ```
/// use sim::memory::{Access, AddressSpaceBuilder};
/// use sim::time::{Freq, Instant};
/// use sim_engine_interpreter::Interpreter;
/// use sim_isa_armv8m::Armv8mSlot;
/// use sim_model_cortex_m::{CortexM, CortexMConfig, StopReason};
///
/// // The vector table: the stack, then the reset handler at 8, Thumb; movs r0, #42; bkpt.
/// let mut flash: Vec<u8> = [0x2000_0400_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
/// flash.extend([0x2A, 0x20, 0x00, 0xBE]);
/// let mut builder = AddressSpaceBuilder::new();
/// builder
///     .region(0, Access::ReadOnly, flash)?
///     .region(0x2000_0000, Access::ReadWrite, vec![0; 0x400])?;
/// let address_space = builder.build();
/// let config = CortexMConfig { clock: Freq::from_hz(160_000_000)?, vtor: 0, halting_debug: true };
/// let mut core = CortexM::new(config, address_space, Interpreter::new());
/// core.run_until(Instant::from_ps(1_000_000));
/// let stop = core.stop().ok_or("stopped")?;
/// assert_eq!((stop.reason, stop.at), (StopReason::Halted, Instant::from_ps(12_500)));
/// assert_eq!(core.state()[Armv8mSlot::R0], 42);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct CortexM<E: Executor<Armv8m>> {
    core: Core<Armv8m>,
    executor: E,
    clock: Clock,
    stop: Option<Stop>,
}

impl<E: Executor<Armv8m>> CortexM<E> {
    /// The core of `config` on `address_space`, run by `executor`, after a reset (`Armv8m::reset`, `TakeReset`) that
    /// then sets halting debug. A faulting vector read leaves the core locked up, stopped at instant 0.
    ///
    /// # Panics
    /// Never: the cost table's refill fits the IR's charge (invariant-not-enforced: m4-refill-fits).
    #[must_use]
    pub fn new(config: CortexMConfig, address_space: AddressSpace, executor: E) -> Self {
        let isa_config = Armv8mConfig {
            priority_bits: PRIORITY_BITS,
        };
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: m4-refill-fits (the table's refill, P = 2, fits the IR's u32 charge)"
        )]
        let isa = Armv8m::new(isa_config, costs::m4).expect("the m4 refill fits a u32");
        let mut state = CoreState::new();
        Armv8m::reset(&mut state, &address_space, config.vtor);
        state[S::HaltingDebug] = u32::from(config.halting_debug);
        let mut cortex = Self {
            core: Core {
                isa,
                state,
                address_space,
                budget: CycleBudget::new(CycleAt::ZERO),
            },
            executor,
            clock: Clock::new(config.clock),
            stop: None,
        };
        cortex.stop_if(cortex.reason());
        cortex
    }

    /// Runs the core until `t`: returns the instant it reached, the edge of its cycle count at or after `t` (the
    /// overshoot of the last instruction), or `t` for a stopped core, also one that stops in this run.
    pub fn run_until(&mut self, t: Instant) -> Instant {
        if self.stop.is_some() {
            return t;
        }
        self.core
            .budget
            .set_deadline(self.clock.cycle_at_or_after(t));
        loop {
            let reason = match self.executor.run(&mut self.core) {
                RunEnd::BudgetSpent => return self.now(),
                RunEnd::Sync => self.reason(),
                RunEnd::Fault { fault, .. } => Some(
                    Armv8m::exception_for(fault)
                        .map_or(StopReason::Unsupported(fault), StopReason::Exception),
                ),
            };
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
                self.core.state.set_pc(return_address & !1);
                self.core.state[S::ExecutionState] = ExecutionState::Running.into();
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
    pub const fn state(&self) -> &CoreState<Armv8mSlot> {
        &self.core.state
    }

    /// The core's memory.
    #[must_use]
    pub const fn address_space(&self) -> &AddressSpace {
        &self.core.address_space
    }

    /// The edge of the core's cycle count; past the instants' range, the last instant.
    fn now(&self) -> Instant {
        self.clock
            .edge(self.core.budget.now())
            .unwrap_or(Instant::MAX)
    }

    /// Stops the core now with `reason`, if there is one; whether it stopped.
    fn stop_if(&mut self, reason: Option<StopReason>) -> bool {
        let at = self.now();
        self.stop = reason.map(|reason| Stop { reason, at });
        self.stop.is_some()
    }

    /// Why the state the ISA left stops the core: halted, sleeping, locked up, or an exception raised; `None` while it
    /// runs with no exception.
    fn reason(&self) -> Option<StopReason> {
        let state = &self.core.state;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-words (only the ISA writes the slot, with an ExecutionState)"
        )]
        let execution =
            ExecutionState::try_from(state[S::ExecutionState]).expect("an ExecutionState");
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-words (only the ISA writes the slot, with an Exception)"
        )]
        let exception = Exception::try_from(state[S::Exception]).expect("an Exception");
        match (execution, exception) {
            (ExecutionState::Running, Exception::None) => None,
            (ExecutionState::Running, exception) => Some(StopReason::Exception(exception)),
            (ExecutionState::Sleeping, _) => Some(StopReason::Sleeping),
            (ExecutionState::Halted, _) => Some(StopReason::Halted),
            (ExecutionState::Lockup, _) => Some(StopReason::Lockup),
        }
    }
}

/// The U585's M33 implements 4 priority bits (specs/hardware/cortex-m33/ref/u585-core-config.md).
const PRIORITY_BITS: PriorityBits = PriorityBits::Four;
