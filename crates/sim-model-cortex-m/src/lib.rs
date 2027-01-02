//! The Cortex-M33: the options of the U585's core, reset, the cost of each instruction class, its interrupt lines, and
//! a core that runs until an instant and stops as Armv8-M says. The test machines built on it, the CPU-only machine
//! among them, are `sim-model-bench`'s.

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

#[cfg(test)]
mod breakpoints;
pub mod costs;
mod lines;
pub mod unpredictable;

pub use lines::{Line, Lines};

/// What only the profile runner of `sim-model-bench` uses: hidden, outside the public API (the human's decision).
#[doc(hidden)]
pub mod __private {
    use sim_arch_armv8m::Armv8m;
    use sim_engine::Translator;

    use crate::{CortexM, CortexMChip};

    /// The translator that runs `core`: the profile's seam to its block map.
    #[must_use]
    pub const fn translator<C: CortexMChip>(core: &CortexM<C>) -> &Translator<Armv8m, C> {
        &core.translator
    }
}

use sim::memory::{Board, Bus, Chip};
use sim::signal::{Digital, Input, Rises};
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Freq, Instant};
use sim::{Budget, CoreState, Execution, Translate};
#[cfg(feature = "testing")]
use sim_arch_armv8m::Armv8mState;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Fpu, PriorityBits};
use sim_engine::{Asleep, Core, TrackedBus, Translator};

/// The options of a Cortex-M33; its clock is an input in the chip's state ([`CortexMChip::CLOCK`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CortexMConfig {
    /// The vector table's address at reset, VTOR; only its bits 31:7, TBLOFF, count.
    pub vtor: u32,
    /// Whether a debugger has enabled halting debug, `DHCSR.C_DEBUGEN`: BKPT halts only then.
    pub halting_debug: bool,
}

/// A chip a Cortex-M33 runs on: its state holds the core's inputs, which the chip's connections reach as any model's
/// ([`Consumer`](sim::memory::Consumer)). A [`Board`] of such a chip is one too.
///
/// A temporary crate interface, until the public API for building machines.
pub trait CortexMChip: Chip {
    /// The core's clock input in the chip's state: the core uses a cycle at each rise of the signal it holds, and none
    /// while that has none ahead, on a level or after the last period of one that ends. A signal whose rises are no
    /// clock's, the bits of a word, is no core's clock: the core panics on it.
    const CLOCK: fn(&Self::State) -> &Input<Digital>;
    /// The core's count of interrupts, which the chip gives, as the real chip fixes it: none by default.
    ///
    /// A core of a chip with more than 480, the Cortex-M33's most [100230 r1p0-08 §1.3 p.11], doesn't compile:
    /// [`CortexM::new`] fails with "the Cortex-M33 has at most 480 interrupts". A build shows the error; `cargo check`
    /// doesn't.
    const INTERRUPTS: u16 = 0;
    /// The core's FPU, which the chip gives, as the real chip fixes it: [`Fpu::NONE`] for a core without one. Each chip
    /// names it, so that none runs FP firmware by a default that its real chip doesn't have.
    const FPU: Fpu;
    /// The core's interrupt lines in the chip's state, which connections to a [`Line`] drive. A chip without
    /// lines leaves it out; firmware can still pend its interrupts.
    const LINES: Option<fn(&mut Self::State) -> &mut Lines> = None;
}

/// A chip runs on a board as alone: the core's clock, FPU, and lines are the chip's.
impl<B: Board<Chip: CortexMChip>> CortexMChip for B {
    const CLOCK: fn(&<B as Board>::State) -> &Input<Digital> =
        |state| (<B::Chip as CortexMChip>::CLOCK)(B::chip(state));
    const INTERRUPTS: u16 = <B::Chip as CortexMChip>::INTERRUPTS;
    const FPU: Fpu = <B::Chip as CortexMChip>::FPU;
    const LINES: Option<fn(&mut <B as Board>::State) -> &mut Lines> =
        match <B::Chip as CortexMChip>::LINES {
            Some(_) => Some(lines::lines_on::<B>),
            None => None,
        };
}

/// A resume of a core that isn't halted: its stop, `None` for a running core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
#[error("the core isn't halted: {0:?}")]
pub struct NotHalted(pub Option<Stop>);

/// A core's stop: its reason, the pc where it stopped, and the instant of the edge after the stopping instruction's
/// cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stop {
    /// Why the core stopped, its architecture's reason.
    pub reason: sim_arch_armv8m::Stop,
    /// The pc where it stopped: for a halt, the debug return address a debugger learns there.
    pub pc: u32,
    /// When.
    pub at: Instant,
}

/// A Cortex-M33 core: the `Core` of the Armv8-M architecture, the bus it runs on, its clock and the cycles it used, the
/// translator that runs it, and its stop.
///
/// ```
/// use sim::memory::{Bus, Chip, Shape, Target};
/// use sim::signal::{Digital, Input};
/// use sim::time::{Clock, Freq, Instant};
/// use sim_engine::Translator;
/// use sim_arch_armv8m::{Fpu, Stop};
/// use sim_model_bench::memory::{Flash, Ram};
/// use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};
///
/// #[derive(Clone, Debug, PartialEq)]
/// struct MyChip {
///     flash: Flash<12>,
///     ram: Ram<0x400>,
///     clock: Input<Digital>,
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
/// impl CortexMChip for MyChip {
///     const CLOCK: fn(&Self) -> &Input<Digital> = |c| &c.clock;
///     const FPU: Fpu = Fpu::NONE;
/// }
///
/// // The vector table: the stack, then the reset handler at 8, Thumb; movs r0, #42; bkpt.
/// let mut flash: Vec<u8> = [0x2000_0400_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
/// flash.extend([0x2A, 0x20, 0x00, 0xBE]);
/// // The core's clock, 160 MHz from instant 0, an input that no connection reaches.
/// let clock = Input::new(Digital::clock(Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0))));
/// let mut bus = Bus::<MyChip>::new(MyChip { flash: Flash, ram: Ram, clock });
/// bus.view_mut(0).expect("the flash has a view").copy_from_slice(&flash);
/// let config = CortexMConfig { vtor: 0, halting_debug: true };
/// let mut core = CortexM::new(config, bus, Translator::new()?);
/// core.run_until(Instant::from_ps(1_000_000));
/// let stop = core.stop().ok_or("stopped")?;
/// assert_eq!((stop.reason, stop.pc, stop.at), (Stop::Halted, 10, Instant::from_ps(12_500)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct CortexM<C: CortexMChip> {
    core: Core<Armv8m>,
    bus: TrackedBus<C>,
    translator: Translator<Armv8m, C>,
    /// The signal of the core's clock input at the start of the segment, the runs since the last change.
    clock: Digital,
    /// The clock of its rises, numbered from the segment's first one, the segment's first cycle.
    segment: CoreClock,
    /// How many rises the segment has, each a cycle that an instruction may start at: 0 on a level.
    edges: u64,
    /// The core's now while no rise is left, which the chip's time moves; `None` while one is.
    still: Option<Instant>,
    /// The cycles the core used before the segment.
    start: CycleAt,
    /// The cycles the core used since the machine's start: now is the segment's edge of those since its start.
    cycles: CycleAt,
    stop: Option<Stop>,
}

/// The core, its bus, its translator, its clock, the segment's clock, rises, and first cycle, its cycles, and its stop.
impl<C: CortexMChip> core::fmt::Debug for CortexM<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CortexM")
            .field("core", &self.core)
            .field("bus", &self.bus)
            .field("translator", &self.translator)
            .field("clock", &self.clock)
            .field("segment", &self.segment)
            .field("edges", &self.edges)
            .field("still", &self.still)
            .field("start", &self.start)
            .field("cycles", &self.cycles)
            .field("stop", &self.stop)
            .finish()
    }
}

impl<C: CortexMChip> CortexM<C> {
    /// The core of `config` on `bus`, run by `translator`, after a reset (`Armv8m::reset`, `TakeReset`) with halting
    /// debug as `config` says. A faulting vector read leaves the core locked up, stopped at instant 0. The translator
    /// runs the core with the cycles of `costs::m4` and the M33's resolutions of the UNPREDICTABLE cases.
    /// The core starts on the clock its clock input holds, from that clock's first edge at or after instant 0, its
    /// cycle count 0; on a level, it waits for a clock. It has the chip's [`CortexMChip::INTERRUPTS`].
    ///
    /// # Panics
    /// For a clock input that holds the bits of a word (invariant-not-enforced: core-clock-is-periodic). Else never:
    /// the cost table's refill fits a block exit's charge (invariant-not-enforced: m4-refill-fits), and the
    /// architecture takes the Cortex-M33's interrupts (invariant-not-enforced: interrupts-bound).
    pub fn new(config: CortexMConfig, bus: Bus<C>, translator: Translator<Armv8m, C>) -> Self {
        // compile-time: the chip's core is one that a Cortex-M33 can be (specs/architecture/interrupts.md, "The
        // interrupts and their counts").
        const {
            assert!(
                C::INTERRUPTS <= lines::MAX,
                "the Cortex-M33 has at most 480 interrupts"
            );
        }
        let zero = Instant::from_ps(0);
        let clock = (C::CLOCK)(bus.state()).value();
        let (segment, edges) = segment_of(&clock, zero);
        let arch_config = Armv8mConfig {
            priority_bits: PRIORITY_BITS,
            // The U585's M33 has the DSP extension [100230 r1p0-08 §C.1 p.121]
            // (specs/hardware/cortex-m33/ref/u585-core-config.md).
            dsp: true,
        };
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: m4-refill-fits (the table's refill, P = 2, fits the u32 charge of a block's exit)"
        )]
        let arch = Armv8m::new(arch_config, costs::m4)
            .expect("the m4 refill fits a u32")
            .with_unpredictable(unpredictable::m33);
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: interrupts-bound (the constant assertion above holds the count at 480 at \
                      most, below the architecture's 496)"
        )]
        let mut arch = arch
            .with_interrupts(C::INTERRUPTS)
            .expect("at most 496 interrupts")
            .with_fpu(C::FPU);
        arch.reset(&bus, config.vtor, config.halting_debug);
        let stop = stopped_at_reset(&mut arch);
        Self {
            core: Core::new(arch),
            bus: TrackedBus::new(bus),
            translator,
            clock,
            segment,
            edges,
            still: (edges == 0).then_some(zero),
            start: CycleAt::ZERO,
            cycles: CycleAt::ZERO,
            stop,
        }
    }

    /// Runs the core and the chip's models until `t`: returns the instant it reached, the edge of its cycle count at or
    /// after `t` (the overshoot of the last instruction), or `t` for a stopped core, also one that stops in this run:
    /// its [`Stop::at`] lies past `t` where `t` falls inside the stopping instruction. A sleeping core spends the time
    /// until it wakes: at the cycle of `SysTick`'s wrap, or at the first edge of its clock at or after the change of a
    /// line, where the exception that either pends wakes it. With nothing that wakes it, it sleeps to `t`.
    ///
    /// Every model of the chip due at or before the core's now wakes, at its instant, before the core's instructions at
    /// it; then the core runs to the head of the chip's agenda, the earliest wake-up of its models, the first
    /// instruction that starts at or after the head not included, and again. So a model's event at an instant is
    /// visible to the core's accesses at it: an access whose callback finds a model due at or before its instant wakes
    /// it first. An access whose callback moves a wake-up before the run's end, sets a range of an interceptor
    /// ([`View::intercept`](sim::memory::View::intercept)), or changes an input of the core, ends the run at the
    /// boundary after its instruction, the loaded pc for one that loads the pc, and the core runs on from there. A run
    /// is on the clock the core's clock input holds when it starts; on another clock than the last run's, its first
    /// cycle is that clock's first edge at or after the run's start, so a clock changed during a run switches the core
    /// at the boundary after the access that changed it. While the clock input has no rise ahead, on a level or past
    /// the end of a signal that ends, the core uses no cycle, and the chip's time goes on without it, its now with it:
    /// from wake-up to wake-up, until one starts a clock, or to `t`. When it returns, every model due at or before the
    /// core's now has woken, also where the core stopped in this run: its now is then the stop's instant, [`Stop::at`],
    /// so the chip shows what happened up to the halt. A call on a stopped core wakes none and takes no line.
    ///
    /// A master of the chip ([`Master`](sim::memory::Master)) wakes as a model does, after the models due at its
    /// instant, and its transfers run there. One that an access of the core starts at the access's own instant runs
    /// before the next instruction, which is the new one where the master wrote it. Before it returns, each
    /// [`Interceptor`](sim::memory::Interceptor) with a range is caught up through the core's now.
    ///
    /// Before each run and before a call in which the core ran returns, the core takes the lines of
    /// [`CortexMChip::LINES`] that moved since the last time, so an interrupt that they pend is taken at the first
    /// instruction boundary at or after the change where it is due. An edge that a line's signal has ahead ends the run
    /// as a change does, and is taken as one. One that pends at a stop is taken after the resume, and so is one of a
    /// line that host code moves while the core is stopped. A sleeping core wakes where the interrupt they pend wakes
    /// it.
    ///
    /// ```
    /// use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, View, Width};
    /// use sim::signal::{Digital, Input};
    /// use sim::time::{Clock, Freq, Instant, SimDuration};
    /// use sim_arch_armv8m::Fpu;
    /// use sim_engine::Translator;
    /// use sim_model_bench::memory::Flash;
    /// use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};
    ///
    /// /// A one-shot timer: a write of its first word arms it that many picoseconds later; its second word counts firings.
    /// #[derive(Clone, Debug, PartialEq)]
    /// struct OneShot;
    ///
    /// impl MemoryView for OneShot {
    ///     const SIZE: u32 = 8;
    ///     const BACKED: u32 = 8;
    ///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: false, write: true }];
    ///
    ///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
    ///         Err(BusFault::new())
    ///     }
    ///
    ///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
    ///         view.wake_at(Some(access.instant() + SimDuration::from_ps(u64::from(value))));
    ///         Ok(())
    ///     }
    /// }
    ///
    /// #[derive(Clone, Debug, PartialEq)]
    /// struct Board {
    ///     flash: Flash<20>,
    ///     timer: OneShot,
    ///     clock: Input<Digital>,
    /// }
    ///
    /// impl Chip for Board {
    ///     type State = Self;
    ///     const TARGETS: &'static [Target<Self>] = &[
    ///         Target {
    ///             base: 0,
    ///             shape: Shape::of::<Flash<20>>(),
    ///             read: |b, view, access| sim::memory::read(&mut b.flash, view, access),
    ///             write: |b, view, access, value| sim::memory::write(&mut b.flash, view, access, value),
    ///         },
    ///         Target {
    ///             base: 0x4000_0000,
    ///             shape: Shape::of::<OneShot>(),
    ///             read: |b, view, access| sim::memory::read(&mut b.timer, view, access),
    ///             write: |b, view, access, value| sim::memory::write(&mut b.timer, view, access, value),
    ///         },
    ///     ];
    ///     // The wake-up: one more firing in the second word.
    ///     const MODELS: &'static [Model<Self>] = &[Model::at(&[0x4000_0000], |_, view, _| {
    ///         let fired = view.load(4, Width::W32).unwrap_or(0);
    ///         let _ = view.store(4, Width::W32, fired + 1);
    ///     })];
    /// }
    ///
    /// impl CortexMChip for Board {
    ///     const CLOCK: fn(&Self) -> &Input<Digital> = |b| &b.clock;
    ///     const FPU: Fpu = Fpu::NONE;
    /// }
    ///
    /// // The vector table, then at 8: movs r0, #100; ldr r1, [pc, #4]; str r0, [r1]; b .; the timer's address.
    /// let mut flash: Vec<u8> = [0x400_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
    /// flash.extend([0x2064_u16, 0x4901, 0x6008, 0xE7FE].iter().flat_map(|h| h.to_le_bytes()));
    /// flash.extend(0x4000_0000_u32.to_le_bytes());
    /// let clock = Input::new(Digital::clock(Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0))));
    /// let mut bus = Bus::<Board>::new(Board { flash: Flash, timer: OneShot, clock });
    /// bus.view_mut(0).ok_or("the flash has a view")?.copy_from_slice(&flash);
    /// let mut core = CortexM::new(CortexMConfig { vtor: 0, halting_debug: true }, bus, Translator::new()?);
    /// // The store arms the timer 100 ps after it; the core loops on, and the timer fires once, at its instant.
    /// core.run_until(Instant::from_ps(1_000_000));
    /// assert_eq!((core.bus().fetch(0x4000_0004, Width::W32), core.bus().head()), (Ok(1), None));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn run_until(&mut self, t: Instant) -> Instant {
        if self.stop.is_some() {
            return t;
        }
        loop {
            let now = self.now();
            let mut end = self.bus.wake(now, t);
            // The first edge that a line's signal has ahead, before `t`. A constant: no code on a chip without lines.
            let (mut through, lines) = (t, C::LINES.into_iter());
            self.core.hand_over(&mut self.bus, |state, input| {
                lines.for_each(|lines| through = through.min(lines(state).hand_over(now, input)));
            });
            end = end.min(through);
            if self.stop.is_some() {
                self.bus.settle(now);
                return t;
            }
            if now >= t {
                self.bus.settle(now);
                return now;
            }
            // #[gamma::skip(cond.always_true, reason = "the switch to the same clock changes nothing")]
            if *(C::CLOCK)(self.bus.bus().state()).signal() != self.clock {
                self.switch();
            }
            let done = (self.cycles - self.start).get();
            if done >= self.edges {
                self.still = Some(end);
                continue;
            }
            let first = CycleAt::new(done);
            // Asked only where a wake-up or a line's edge is due before `t`: with none, one run spends the time as it is.
            // #[gamma::skip(cond.always_true, reason = "a shortcut: where the end is `t`, the bus wakes at most what is due at `t` itself, which the loop's next turn wakes at the same instant")]
            // #[gamma::skip(relational.lt_to_le, reason = "a shortcut: where the end is `t`, the bus wakes at most what is due at `t` itself, which the loop's next turn wakes at the same instant")]
            if end < t {
                end = self.beside(first, (end, through));
            }
            let last = self.segment.clock().first_at_or_after(end).get();
            let budget = Budget {
                clock: self.segment,
                first,
                cycles: CycleCount::new(last.min(self.edges) - done),
            };
            let progress = self.translator.run(&mut self.core, &mut self.bus, budget);
            self.cycles = self.cycles + progress.cycles;
            if let CoreState::Stopped { stop: reason, pc } = progress.core {
                let at = self.now();
                self.stop = Some(Stop { reason, pc, at });
            }
        }
    }

    /// The end of a run from the segment's cycle `done` that has a wake-up or a line's edge at `end`, before the run's
    /// bound `t`, the first edge that a line has ahead or the call's end: `end` where the core runs. Where it sleeps,
    /// it needs no run per wake-up: the bus makes them up to the first that changes an input of the core, before the
    /// core's own next event, and one run spends the time to the instant they reached. Out of the loop's line, where a
    /// turn with nothing due pays nothing for it (measured: in the line, `irqbench-systick-wfi` rose by 0.18 %).
    #[inline(never)]
    fn beside(&mut self, done: CycleAt, (end, t): (Instant, Instant)) -> Instant {
        match self.core.asleep() {
            None => end,
            Some(asleep) => self.beside_asleep(asleep, done, (end, t)),
        }
    }

    /// [`CortexM::beside`] of a core that sleeps as `asleep` says. Out of its line, so that a running core's turn pays
    /// no frame for it (measured: 8 host instructions a turn). Where the clock ends before the bound, so that the
    /// core's now can't follow the chip's, a run per wake-up: `end`.
    #[inline(never)]
    fn beside_asleep(
        &mut self,
        asleep: Asleep,
        done: CycleAt,
        (end, t): (Instant, Instant),
    ) -> Instant {
        let clock = self.segment.clock();
        let own = (asleep.event).and_then(|event| clock.edge(done + event));
        let through = own.map_or(t, |own| own.min(t));
        if clock.first_at_or_after(through).get() >= self.edges {
            return end;
        }
        self.bus.wake_asleep(through)
    }

    /// Host code's operation on the chip at the core's now, between runs ([`Bus::drive`]): the core advances its bus's
    /// now to its own ([`Bus::advance`]), `drive` sets outputs in the chip's state, and the bus delivers their changes.
    /// The core's next run translates the bus's code anew, as after any change of the bus outside a run
    /// ([`TrackedBus::bus_mut`]), and runs on a clock input changed here.
    pub fn drive(&mut self, drive: impl FnOnce(&mut C::State)) {
        let now = self.now();
        let bus = self.bus.bus_mut();
        bus.advance(now);
        bus.drive(drive);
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
                reason: sim_arch_armv8m::Stop::Halted,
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

    /// The core's cycle count: the cycles of every clock it ran on, through its last instruction boundary.
    #[must_use]
    pub const fn cycles(&self) -> CycleAt {
        self.cycles
    }

    /// The core's registers and state: the tests' seam, until the debug interface deletes it
    /// (specs/architecture/exceptions.md, "Concepts").
    #[cfg(feature = "testing")]
    #[must_use]
    pub const fn state(&self) -> &Armv8mState {
        self.core.arch().state()
    }

    /// The core's registers and state, to set them between runs: the tests' seam, as [`CortexM::state`], until the debug
    /// interface deletes it (specs/architecture/exceptions.md, "Concepts").
    #[cfg(feature = "testing")]
    pub const fn state_mut(&mut self) -> &mut Armv8mState {
        self.core.arch_mut().state_mut()
    }

    /// The bus the core runs on: its memory and its peripherals.
    #[must_use]
    pub const fn bus(&self) -> &Bus<C> {
        self.bus.bus()
    }

    /// The instant of the core's cycle count, the segment's edge of the cycles since its start. Once the last rise is
    /// used, that rise's instant, also where its instruction took more cycles than the clock has: no edge follows.
    /// Then, while no rise is left, the chip's time.
    fn now(&self) -> Instant {
        if let Some(still) = self.still {
            return still;
        }
        let done = (self.cycles - self.start).get();
        let edge = if done < self.edges {
            done
        } else {
            self.edges.saturating_sub(1)
        };
        let clock = self.segment.clock();
        clock.edge(CycleAt::new(edge)).unwrap_or(Instant::MAX)
    }

    /// Starts a segment at the core's now on the signal of its clock input: its first cycle the signal's first rise at
    /// or after now, the wait for it no cycle.
    #[cold]
    #[inline(never)]
    fn switch(&mut self) {
        let now = self.now();
        self.clock = (C::CLOCK)(self.bus.bus().state()).value();
        (self.segment, self.edges) = segment_of(&self.clock, now);
        self.still = (self.edges == 0).then_some(now);
        self.start = self.cycles;
    }
}

/// The segment of a core on `signal` from `now` on: the clock of its rises, numbered from the first at or after `now`,
/// and how many there are before the last instant.
fn segment_of(signal: &Digital, now: Instant) -> (CoreClock, u64) {
    let (clock, count) = match signal.rises() {
        // A level: no rise, whatever the clock.
        Rises::None => return (CoreClock::new(Clock::new(Freq::MIN, now)), 0),
        Rises::Clock { clock, count } => (clock, count),
        #[expect(
            clippy::panic,
            reason = "invariant-not-enforced: core-clock-is-periodic (specs/architecture/signals.md): a budget holds one \
                      clock, whose edges the rises of a word's bits are not"
        )]
        Rises::Irregular => panic!("a core's clock is a level or periodic"),
    };
    let first = clock.first_at_or_after(now);
    let edges = clock.first_at_or_after(Instant::MAX).get();
    let edges = count.map_or(edges, |count| edges.min(count.get().into()));
    let segment = CoreClock::new(clock.renumbered(first));
    (segment, edges.saturating_sub(first.get()))
}

/// The stop of `arch` after its reset, at instant 0: locked up where a vector read faulted; `None` for a running core.
fn stopped_at_reset(arch: &mut Armv8m) -> Option<Stop> {
    match arch.execution() {
        Execution::Stopped(reason) => Some(Stop {
            reason,
            pc: arch.key().pc,
            at: Instant::from_ps(0),
        }),
        Execution::Running | Execution::Sleeping => None,
    }
}

/// The U585's M33 implements 4 priority bits (specs/hardware/cortex-m33/ref/u585-core-config.md).
const PRIORITY_BITS: PriorityBits = PriorityBits::Four;

#[cfg(test)]
mod tests {
    use sim_arch_armv8m::{Resolution as R, Unpredictable as U};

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
            // vcvt-between-floating-point-and-fixed-point T1 unpredictable-imm4-*: 16 bits with 32 less `imm4:i`
            // fraction bits [DDI0553 rB.z §C2.4.324 p.1076].
            (U::NegativeFractionBits, R::Execute),
        ] {
            assert_eq!(unpredictable::m33(case), resolution, "{case:?}");
        }
    }
}
