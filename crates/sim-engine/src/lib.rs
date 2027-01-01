//! The translator (specs/architecture/translator.md): an architecture's blocks compiled into x86-64 at their first
//! execution, kept in a fixed arena of executable memory, chained, and run against a core's state and memory in place.
//! It knows no instruction: the architecture writes each block's code through [`sim::Translate`].
//!
//! ```text
//!  run ──► key of the state ──► block cache ──miss──► Translate::translate ──► arena
//!   ▲                              │ hit
//!   │                              ▼
//!   └── exit reason ◄── entry stub ──► block ──► chained blocks ──► exit stub
//! ```
//!
//! A run enters the generated code from Rust and returns at a stop, a fault, an access that ended the run early or a
//! store of one of the core's own registers that asks for the engine, after which the run goes on (the cold copy of the
//! instruction leaves at the boundary after it, [`sim::ExitReason::Ended`]), or an exit only Rust can take:
//! a direct exit or a raise at its first use, which Rust patches to its target, an indirect exit the table misses, which
//! Rust fills, or a block whose most expensive exit doesn't fit the budget, which Rust runs on in the block's stepping
//! version, compiled there and chained to by a patch of the partial exit's NOP: the version leaves at the instruction
//! boundary where the deadline falls, and a run that starts at a boundary enters it there, by a table of the boundaries
//! (specs/architecture/exceptions.md, "The stepping version"). A full arena flushes the cache. The code reaches memory
//! only through the engine's access, which the core's alignment and its bus lead (specs/architecture/access-site.md,
//! "The helper's call").
//!
//! A run takes a [`sim::Budget`], the core's clock, the core's cycle on it at the run's start, and the cycles it may
//! spend, counts its own cycles from 0, and gives its [`sim::Progress`]: the cycles it spent and the core's state after it
//! (specs/architecture/exceptions.md, "The run"). At its start and after each exit that may have changed the core's
//! state, a fault or a changed state, the engine asks the architecture ([`sim::Translate::execution`]):
//! a running core goes on, a sleeping one spends the rest of the budget, a stopped one ends the run. The budget ends at
//! the architecture's own next event at the latest ([`Translate::event`]).
//!
//! A run takes a [`Core`] and the [`TrackedBus`] it runs on, so that the cores of a chip run on its bus in turns. The
//! tracked bus owns the bus and keeps the code tracking: per target of the chip the range of the bytes a translator
//! fetched, and the key of the code. The bus answers each write of a core with what it changed of a target's bytes; a
//! change in the target's range takes a fresh key, whether or not the bytes' values changed
//! (specs/architecture/memory.md, "Code tracking"). The cache holds the code of one key: every return to Rust compares
//! the bus's key with it and flushes the cache where they differ: another bus, a clone, a change through
//! [`TrackedBus::bus_mut`], or a store into translated code, which leaves the block at the next instruction
//! (specs/architecture/access-site.md, "The patched exit").
//!
//! ```
//! use sim::memory::{Bus, Chip, Shape, Target};
//! use sim_model_bench::memory::Flash;
//! use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Cycles1, Freq, Instant};
//! use sim::{Budget, CoreState, Progress};
//! use sim_engine::{Core, TrackedBus, Translator};
//! use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits, Stop};
//!
//! let priority_bits = PriorityBits::Four;
//! let mut arch = Armv8m::new(Armv8mConfig { priority_bits, dsp: true }, |_| Cycles1::ONE)?;
//! // The vector table: the stack, then the reset handler at 8, Thumb; MOVS r0, #42; ADDS r0, #1; BKPT.
//! let mut flash: Vec<u8> = [0x100_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
//! flash.extend([0x202A_u16, 0x3001, 0xBE00, 0].iter().flat_map(|h| h.to_le_bytes()));
//! // A chip of one flash at 0 that holds them.
//! struct OneFlash;
//! impl Chip for OneFlash {
//!     type State = Flash<16>;
//!     const TARGETS: &'static [Target<Flash<16>>] = &[Target {
//!         base: 0,
//!         shape: Shape::of::<Flash<16>>(),
//!         read: sim::memory::read,
//!         write: sim::memory::write,
//!     }];
//! }
//! let mut bus = Bus::<OneFlash>::new(Flash);
//! bus.view_mut(0).expect("the flash has a view").copy_from_slice(&flash);
//! arch.reset(&bus, 0, true);
//! let mut core = Core::new(arch);
//! let mut bus = TrackedBus::new(bus);
//! let mut translator = Translator::new()?;
//! let clock = Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0));
//! let budget = |clock, cycles| Budget { clock: CoreClock::new(clock), first: CycleAt::ZERO, cycles: CycleCount::new(cycles) };
//! // Two cycles from the machine's start: MOVS and ADDS.
//! let first = translator.run(&mut core, &mut bus, budget(clock, 2));
//! assert_eq!(first, Progress { cycles: CycleCount::new(2), core: CoreState::Running });
//! // The next run's clock is the same, numbered from those cycles; it stops at the BKPT, halted.
//! let halted = CoreState::Stopped { stop: Stop::Halted, pc: 12 };
//! let second = translator.run(&mut core, &mut bus, budget(clock.renumbered(CycleAt::ZERO + first.cycles), 100));
//! assert_eq!(second, Progress { cycles: CycleCount::new(1), core: halted });
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod arena;
mod boundaries;
mod cache;
mod code;
mod copies;
mod map;
mod native;
mod routine;
#[cfg(test)]
mod steps;
mod stubs;
#[cfg(test)]
mod words;

use core::marker::PhantomData;
use std::io;

use sim::Fault;
use sim::memory::{Bus, Chip, Code as BusCode, WakeUntil};
use sim::time::CycleCount;
use sim::{
    BlockCycles, BlockKey, BlockOut, Budget, CoreState, Execution, ExitReason, FpForm, Layout,
    Moved, Progress, RoutineSlots, Translate,
};

use __private::Stats;
use arena::Arena;
use boundaries::Boundaries;
use cache::TranslationCache;
use code::{Code, CodeKey, Fetching};
use copies::{Copies, CopyKey};
use map::Map;
use native::{Chipset, CodeStack, Entry};
use stubs::Stubs;

/// The bytes of the default arena.
const ARENA: usize = 64 << 20;

/// A core: the architecture's value, which holds the core's state.
///
/// It holds no bus, no clock, and no budget: a run takes them ([`Translator::run`]). It knows nothing of the code
/// translated for it: the bus it runs on keeps that ([`TrackedBus`]).
#[derive(Clone, Debug)]
pub struct Core<I: Translate> {
    /// The architecture's value: its options, the cost of its classes, and the state.
    arch: I,
}

impl<I: Translate> Core<I> {
    /// The core of `arch`, with its state.
    #[must_use]
    pub const fn new(arch: I) -> Self {
        Self { arch }
    }

    /// Leaves the stop the core is in, as a debugger does ([`Translate::resume`]): it runs on from `return_address`.
    pub fn resume(&mut self, return_address: u32) {
        self.arch.resume(return_address);
    }

    /// Hands the core's inputs that moved since it last ran to the architecture: `take` drains their record from the
    /// state of the chip of `bus` and names each, with how it moved, to its second argument, which passes it on
    /// ([`Translate::input`]). Between runs. The bus's tracking keeps what was translated: `take` changes no byte that a
    /// fetch reads. The record holds changes, not levels: after a reset of the architecture's state, or on another bus,
    /// an input that is high already is not named.
    pub fn hand_over<C: Chip>(
        &mut self,
        bus: &mut TrackedBus<C>,
        take: impl FnOnce(&mut C::State, &mut dyn FnMut(u32, Moved)),
    ) {
        let arch = &mut self.arch;
        take(bus.tracked.bus.state_mut(), &mut |n, moved| {
            arch.input(n, moved);
        });
    }

    /// How the core sleeps; `None` where it doesn't. It asks the architecture as a run's start does
    /// ([`Translate::execution`]), so a sleeping core whose wake-up holds is awake after it, and the run asks again.
    pub fn asleep(&mut self) -> Option<Asleep> {
        matches!(self.arch.execution(), Execution::Sleeping).then(|| Asleep {
            event: self.arch.event(),
        })
    }

    /// The architecture's value, with its state: the tests' seam, until the debug interface deletes it
    /// (specs/architecture/exceptions.md, "Concepts").
    #[cfg(feature = "testing")]
    #[must_use]
    pub const fn arch(&self) -> &I {
        &self.arch
    }

    /// The architecture's value, to set its state: the tests' seam, as [`Core::arch`].
    #[cfg(feature = "testing")]
    pub const fn arch_mut(&mut self) -> &mut I {
        &mut self.arch
    }
}

/// How a core sleeps ([`Core::asleep`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asleep {
    /// The cycles from now to its own next event, such as the wrap of its timer; `None` where only an input wakes it.
    pub event: Option<CycleCount>,
}

/// The bus of a chip, with the tracking of the code that was translated from its bytes.
///
/// It is the bus's one owner. A run borrows it for its time, so the cores of a chip use it in turns. Every change of
/// the bus's bytes reaches the tracking: a core's store, a wake-up's, and host code's, which changes the bus between
/// runs through [`TrackedBus::bus_mut`]. After a change of translated code, every translator discards what it holds
/// before it next runs a core on this bus.
pub struct TrackedBus<C: Chip> {
    /// The bus and its tracking, which a run hands to the engine without the chip's type.
    tracked: Tracked<Bus<C>>,
}

/// A bus `B` and the tracking of the code translated from it: per target the range of the bytes the translators
/// fetched, and the key of the code.
///
/// The bus changes only through [`TrackedBus::bus_mut`], which forgets what was translated, or through a core's writes
/// and the wake-ups, whose answers and record are tested against the ranges. It is the last field, so that a tracked bus
/// coerces to one of `dyn` [`Code`](sim::memory::Code), as the engine runs it.
#[derive(Debug)]
struct Tracked<B: ?Sized> {
    /// The translated range of each target, and the key of the code.
    code: Code,
    /// The bus: its memory and its peripherals.
    bus: B,
}

impl<C: Chip> TrackedBus<C> {
    /// `bus`, from which nothing is translated yet.
    #[must_use]
    pub fn new(bus: Bus<C>) -> Self {
        Self {
            tracked: Tracked {
                code: Code::of(Bus::<C>::INTERCEPTS),
                bus,
            },
        }
    }

    /// The bus.
    #[must_use]
    pub const fn bus(&self) -> &Bus<C> {
        &self.tracked.bus
    }

    /// The bus, to change it outside a run. The tracking forgets what was translated, since it sees no change made
    /// through the reference: the next run on this bus, of any core, translates anew.
    pub fn bus_mut(&mut self) -> &mut Bus<C> {
        self.tracked.code.changed();
        &mut self.tracked.bus
    }

    /// Wakes the models and the masters of the chip due at or before `through` ([`Bus::wake`]) and sets the end of the
    /// next run to the earlier of the agenda's head after it and `t` ([`Bus::end_run_at`]), which it returns. Where a
    /// wake-up stored into translated code, that code is discarded, as after a core's store; it is kept otherwise. While
    /// code that was fetched from the output of a transfer moved late is translated, the run that follows is one
    /// instruction long. A crate interface.
    // Measured: in the line of the core's loop, its registers cost each turn up to 10 host instructions.
    #[inline(never)]
    pub fn wake(
        &mut self,
        through: sim::time::Instant,
        t: sim::time::Instant,
    ) -> sim::time::Instant {
        self.woken(through, WakeUntil::Due);
        let Tracked { code, bus } = &mut self.tracked;
        let mut end = bus.head().map_or(t, |head| head.min(t));
        // #[gamma::skip(logical.and_remove_left, reason = "a chip that lists no interceptor sets no output and translates code from none, so the other operand is false where INTERCEPTS is")]
        // #[gamma::skip(logical.and_remove_right, reason = "with no output set and no code of one, nothing is to be discarded and no run to be bounded: it only costs")]
        // #[gamma::skip(logical.and_to_or, reason = "with no output set and no code of one, nothing is to be discarded and no run to be bounded: it only costs")]
        // #[gamma::skip(cond.always_true, reason = "with no output set and no code of one, nothing is to be discarded and no run to be bounded: it only costs")]
        if Bus::<C>::INTERCEPTS && (code.in_output() | bus.has_outputs()) {
            end = end.min(self.follow_outputs(through));
        }
        self.tracked.bus.end_run_at(end);
        end
    }

    /// The code that a transfer moved late writes, before a run from `through` on: what was translated from an output
    /// that was set since is discarded; where code was fetched from one that stands, the units due move first, and it is
    /// discarded where a catch-up stored into it, since those stores pass no other test. The latest end of the run: one
    /// instruction on while such code is translated, else none.
    #[cold]
    #[inline(never)]
    fn follow_outputs(&mut self, through: sim::time::Instant) -> sim::time::Instant {
        let Tracked { code, bus } = &mut self.tracked;
        let inside = code.in_output();
        if inside {
            bus.settle(through);
        }
        let [outputs, late] = bus.take_outputs();
        if code.stored(&outputs) || inside && code.stored(&late) {
            code.changed();
        }
        code.settled(bus.has_ranges());
        if code.in_output() {
            through + sim::time::SimDuration::from_ps(1)
        } else {
            sim::time::Instant::MAX
        }
    }

    /// [`TrackedBus::wake`] for a core that sleeps: wakes the models and the masters due at or before `through`, up
    /// to the first instant that changed an input of the core, and sets the run's end to the instant it reached, that
    /// one or `through`, which it returns. A crate interface.
    pub fn wake_asleep(&mut self, through: sim::time::Instant) -> sim::time::Instant {
        let end = self.woken(through, WakeUntil::CoreInput);
        self.tracked.bus.end_run_at(end);
        end
    }

    /// Before host code looks at the bus at `at`, the instant that the core reached: the catch-up of each interceptor
    /// with a range ([`Bus::settle`]). What was translated is kept. A crate interface.
    pub fn settle(&mut self, at: sim::time::Instant) {
        self.tracked.bus.settle(at);
    }

    /// The wake-ups due at or before `through`, up to where `until` ends them: the instant they reached
    /// ([`Bus::wake_each`]). Where one stored into translated code, a change of the code.
    #[expect(
        clippy::inline_always,
        reason = "measured: called, on a chip that lists an interceptor, its call costs irqbench-systick-wfi 0.7 % more"
    )]
    #[inline(always)]
    fn woken(&mut self, through: sim::time::Instant, until: WakeUntil) -> sim::time::Instant {
        let Tracked { code, bus } = &mut self.tracked;
        let mut touched = false;
        let reached = bus.wake_each(through, until, |stored| touched |= code.stored(&stored));
        if touched {
            code.changed();
        }
        reached
    }
}

/// A clone of the bus, from which nothing is translated yet: a fresh key, and every range empty.
impl<C: Chip> Clone for TrackedBus<C> {
    fn clone(&self) -> Self {
        Self::new(self.tracked.bus.clone())
    }
}

/// By hand, with no bound on `C`, as [`Bus`]'s.
impl<C: Chip> core::fmt::Debug for TrackedBus<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TrackedBus")
            .field("code", &self.tracked.code)
            .field("bus", &self.tracked.bus)
            .finish()
    }
}

/// The core being run, as the engine sees it: what a run borrows of the [`Core`] and of the [`TrackedBus`], apart from
/// each other, the bus without its chip's type.
struct Running<'a, I: Translate> {
    /// The core's architecture's value, with its state.
    arch: &'a mut I,
    /// The bus the core runs on, with its tracking.
    tracked: &'a mut Tracked<dyn BusCode>,
}

/// What only the engine's tests and the translator's profile use: the profile reads the block map, `blocks`.
#[doc(hidden)]
pub mod __private {
    use core::ops::Range;
    use std::io;

    use sim::memory::{BusFault, Chip, Transfer};
    use sim::time::Instant;
    use sim::{FpForm, Translate};

    use crate::{TrackedBus, Translator, code};

    /// Whether the byte at `addr` lies inside a translated range of `bus`: the read-only seam of the code tracking.
    #[must_use]
    pub fn marked<C: Chip>(bus: &TrackedBus<C>, addr: u32) -> bool {
        bus.tracked.code.marked(addr)
    }

    /// A core's write of `value` in `transfer` on `bus` from Rust, the function the helpers call.
    ///
    /// The bus's write at the instant `at`, then the test of the target's range. An accepted write into translated
    /// code takes a fresh key, which the next run sees.
    ///
    /// # Errors
    /// The [`BusFault`] of the bus's write.
    pub fn write<C: Chip>(
        bus: &mut TrackedBus<C>,
        transfer: Transfer,
        value: u32,
        at: Instant,
    ) -> Result<(), BusFault> {
        let mut changed = 0;
        code::write(
            (&mut bus.tracked.code, &mut bus.tracked.bus),
            (transfer, value),
            || at.into(),
            &mut changed,
        )
    }

    /// What the translator did: the read-only inspection seam of its tests.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Stats {
        /// Blocks compiled.
        pub blocks: u64,
        /// Entries from Rust into generated code.
        pub entries: u64,
        /// Direct exits patched to their targets.
        pub patches: u64,
        /// Indirect exits that missed the table.
        pub misses: u64,
        /// Flushes of the cache: a full arena, or another key of the code.
        pub flushes: u64,
    }

    /// A translator whose arena holds `bytes`, at least 512 KiB and less than 2 GiB: the test seam of a full arena.
    ///
    /// # Errors
    /// [`io::ErrorKind::InvalidInput`] for an arena outside those bounds; as [`Translator::new`].
    pub fn with_arena<I: Translate, C: Chip>(bytes: usize) -> io::Result<Translator<I, C>> {
        Translator::with_arena(bytes)
    }

    /// A translator as [`Translator::new`]'s whose code calls the helper for every access: the fast path off, the
    /// oracle of the fast path's tests (specs/architecture/access-site.md, "Decisions").
    ///
    /// # Errors
    /// As [`Translator::new`].
    pub fn without_fast_path<I: Translate, C: Chip>() -> io::Result<Translator<I, C>> {
        Translator::with_chipset(crate::ARENA, false)
    }

    /// `translator`, which hasn't run yet, with the FP operations in the form `form`, or the host's if it can't run it.
    ///
    /// The seam of the tests of the native FP paths, whose oracle is [`FpForm::Soft`]
    /// (specs/architecture/floating-point.md).
    #[must_use]
    pub fn with_fp_form<I: Translate, C: Chip>(
        mut translator: Translator<I, C>,
        form: FpForm,
    ) -> Translator<I, C> {
        translator.engine.fp = form.max(translator.engine.fp);
        translator
    }

    /// The form of the FP operations on a host with FMA if `fma` and with F16C if `f16c`.
    #[must_use]
    pub const fn fp_form(fma: bool, f16c: bool) -> FpForm {
        if fma && f16c {
            FpForm::Fma
        } else {
            FpForm::NoFma
        }
    }

    /// Flushes `translator`: it forgets every block, so that a test may run other code at the same addresses on it.
    pub fn flush<I: Translate, C: Chip>(translator: &mut Translator<I, C>) {
        translator.engine.flush();
    }

    /// What `translator` did so far.
    #[must_use]
    pub const fn stats<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Stats {
        translator.engine.stats
    }

    /// The host addresses of the arena's code: the test seam of its protection.
    #[must_use]
    pub fn code_range<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Range<usize> {
        translator.engine.arena.base()..translator.engine.arena.next()
    }

    /// The host addresses of the translation cache's slots, a mapping: the test seam of the pages it costs.
    #[must_use]
    pub fn cache_range<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Range<usize> {
        translator.engine.cache.host_range()
    }

    /// The host addresses of the code's stack, from its guard's first byte to the context above it: the test seam of
    /// its mapping.
    #[must_use]
    pub fn code_stack<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Range<usize> {
        translator.engine.stack.range()
    }

    /// A block of the arena, cached, or the stepping version of one: its code's host addresses, its guest pc, and a copy
    /// of its code bytes.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BlockInfo {
        /// The host addresses from the block's start to the next block's, the last block's to the end of the code.
        pub range: Range<usize>,
        /// The guest address of the block's first instruction.
        pub pc: u32,
        /// The bytes at `range`.
        pub code: Vec<u8>,
    }

    /// Each block `translator` holds, and each stepping version as a block of its own, sorted by address: the profile's
    /// block map.
    #[must_use]
    pub fn blocks<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Vec<BlockInfo> {
        let (base, code) = (
            translator.engine.arena.base(),
            translator.engine.arena.code(),
        );
        let versions = translator
            .engine
            .boundaries
            .versions()
            .map(|(start, pc)| (base + start, pc));
        let mut starts: Vec<(usize, u32)> = translator
            .engine
            .cache
            .iter()
            .map(|(key, at)| (at, key.pc))
            .chain(versions)
            .collect();
        starts.sort_unstable();
        let ends = starts
            .iter()
            .skip(1)
            .map(|&(at, _)| at)
            .chain([base + code.len()]);
        starts
            .iter()
            .zip(ends)
            .map(|(&(start, pc), end)| BlockInfo {
                range: start..end,
                pc,
                code: code[start - base..end - base].to_vec(),
            })
            .collect()
    }

    /// The check [`Translator::new`] makes of the host, which has BMI2 and SSE4.1 if `both`: the generated code uses the
    /// shifts and `mulx` of the first and `roundss` of the second, which every CPU with BMI2 has.
    ///
    /// # Errors
    /// [`io::ErrorKind::Unsupported`] without them.
    pub fn require_features(both: bool) -> io::Result<()> {
        if both {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the translator needs an x86-64 host with BMI2 and SSE4.1",
            ))
        }
    }
}

/// The translator of the architecture `I` for the chip type `C`: its engine, whose code calls the access of `C`.
///
/// One translator runs the cores of one value of the architecture and one chip type: its blocks are compiled for the
/// `Translate` value of the core it first runs (its costs, its block cap, its resolutions of the UNPREDICTABLE cases),
/// and it runs another core's code with them. A core of another value of the architecture needs a translator of its
/// own; nothing checks it. A bus of another chip type doesn't compile. It runs code from any bus of its chip type: a bus
/// whose code has another key than its blocks flushes them.
pub struct Translator<I: Translate, C: Chip> {
    engine: Engine<I>,
    /// The chip type, invariant: no coercion makes a translator of one chip type one of another.
    chip: PhantomData<fn(C) -> C>,
}

impl<I: Translate, C: Chip> Translator<I, C> {
    /// A translator with an empty arena of the default size, 64 MiB.
    ///
    /// A chip whose description has a window over an address that the core's architecture answers itself
    /// ([`Translate::OWN`]) doesn't compile with that core: this function fails at compile time with "a window of the
    /// chip lies over the core's own registers". For `Armv8m` these addresses are the System Control Space,
    /// `0xE000_E000..0xE000_F000`. A build shows the error; `cargo check` doesn't.
    ///
    /// # Errors
    /// [`io::ErrorKind::Unsupported`] on a host without BMI2 or SSE4.1; the error of the mapping of the arena, of the translation
    /// cache's tables, or of the code's stack.
    pub fn new() -> io::Result<Self> {
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): the engine's code calls the access
        // of `I` and `C` alone.
        Self::with_arena(ARENA)
    }

    /// A translator whose arena holds `bytes`, its tables in proportion.
    fn with_arena(bytes: usize) -> io::Result<Self> {
        Self::with_chipset(bytes, true)
    }

    /// A translator as [`Translator::with_arena`]'s, its map the chip's where `map` is true, else empty: the fast path
    /// off.
    fn with_chipset(bytes: usize, map: bool) -> io::Result<Self> {
        // compile-time: no target of the chip lies over an address that the architecture answers itself, so that every
        // access there ends at no target and turns to the architecture (`native::refused`). It sits where the two types
        // meet: a chip's description knows no architecture.
        const {
            assert!(
                sim::memory::apart_from::<C>(&I::OWN),
                "a window of the chip lies over the core's own registers"
            );
        }
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): the engine gets the helpers of `I`
        // and `C`, and only this translator, whose runs take a `Core<I>` and a `TrackedBus<C>`, runs it.
        native::chipset::<I, C>(map)
            .and_then(|chipset| Engine::with_arena(bytes, chipset))
            .map(|engine| Self {
                engine,
                chip: PhantomData,
            })
    }

    /// Runs `core` on `bus` from its pc with `budget`: until its cycles are spent, or those to the architecture's own
    /// next event ([`Translate::event`]) where they are fewer, at the first instruction boundary at or after them, the
    /// core then running, also where it sleeps, which spends them; until an access ends the run early, at the boundary
    /// after its instruction, the exception's entry where the instruction faulted, the core running
    /// ([`Bus::ENDS_RUNS`](sim::memory::Bus::ENDS_RUNS)); or until the core stops, as its architecture answers
    /// ([`Translate::execution`]), at its start too. Each access gets its instruction's first cycle on the
    /// budget's clock: the budget's first cycle and the cycles the run spent before it. A bus whose code has another key
    /// than the cache flushes the cache first.
    pub fn run(
        &mut self,
        core: &mut Core<I>,
        bus: &mut TrackedBus<C>,
        budget: Budget,
    ) -> Progress<I::Stop> {
        self.engine.follow(&bus.tracked);
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): the bus is a `Tracked<Bus<C>>`, of
        // the chip type of the helpers the engine's code calls.
        self.engine.run(
            &mut Running {
                arch: &mut core.arch,
                tracked: &mut bus.tracked,
            },
            budget,
        )
    }
}

/// The engine.
impl<I: Translate + core::fmt::Debug, C: Chip> core::fmt::Debug for Translator<I, C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Translator")
            .field("engine", &self.engine)
            .finish_non_exhaustive()
    }
}

/// The translator of the architecture `I` without the chip's type: its arena, its blocks, the code's stack with its
/// context, and the access its code calls, of one chip type. One instance per architecture: the chip's type stops at
/// [`Translator`].
#[derive(Debug)]
struct Engine<I: Translate> {
    arena: Arena,
    stack: CodeStack,
    /// The key of the code the cache holds, from the first run on.
    code: Option<CodeKey>,
    stubs: Option<Stubs>,
    /// The block every block is written into, outside a run; boxed, so that no run moves it.
    out: Option<Box<BlockOut>>,
    cache: TranslationCache,
    /// The boundaries of the stepping versions, where a run that starts inside a block enters.
    boundaries: Boundaries,
    /// The cold copies compiled so far, by their instruction's key, its block's cycles before it, and its max: the
    /// offsets of their entries, one after each access.
    copies: Copies,
    stats: Stats,
    /// The access of each form the code calls, the helpers of the translator's chip type, and its map.
    chipset: Chipset,
    /// The key of the code and the bus's address at the last refresh of the map's words: no two buses hold one key, and
    /// a bus changed through [`TrackedBus::bus_mut`] has a fresh one.
    refreshed: Option<(CodeKey, usize)>,
    /// The key of the code and the number of changes of the interceptors' ranges that the map's free bytes are of, on a
    /// chip that lists an interceptor.
    followed: Option<(CodeKey, u64)>,
    /// The offset in the arena of the routines' table, once the stubs and the routines are written.
    table: usize,
    /// The write limits the translator's code holds, and where they lie in the routines.
    limits: Limits,
    /// How the code writes an FP operation, by the host's CPU.
    fp: FpForm,
    /// The offset in the arena of the stub that the run being made enters through, by its thread's MXCSR.
    entry: usize,
    /// The cycles of the run being made.
    spend: Spend,
    arch: PhantomData<fn() -> I>,
}

impl<I: Translate> Engine<I> {
    /// An engine whose arena holds `bytes`, its tables in proportion, and whose code calls the access of `chipset`.
    fn with_arena(bytes: usize, chipset: Chipset) -> io::Result<Self> {
        let both = is_x86_feature_detected!("bmi2") && is_x86_feature_detected!("sse4.1");
        let (fma, f16c) = (
            is_x86_feature_detected!("fma"),
            is_x86_feature_detected!("f16c"),
        );
        __private::require_features(both)
            .and_then(|()| Arena::new(bytes))
            .and_then(|arena| CodeStack::new(miss(&arena)).map(|stack| (arena, stack)))
            .and_then(|made| tables(bytes).map(|tables| (made, tables)))
            .map(|((arena, stack), (cache, boundaries, copies))| Self {
                limits: Limits::new(chipset.map.len()),
                stack,
                code: None,
                arena,
                stubs: None,
                out: None,
                cache,
                boundaries,
                copies,
                stats: Stats::default(),
                chipset,
                refreshed: None,
                followed: None,
                table: 0,
                fp: __private::fp_form(fma, f16c),
                // #[gamma::skip(literal.int_increment, reason = "the run sets it before the code reads it")]
                entry: 0,
                spend: Spend::default(),
                arch: PhantomData,
            })
    }

    /// The stubs, written for `arch`'s map at the arena's start on the first run.
    fn stubs(&mut self, arch: &I) -> Stubs {
        if let Some(stubs) = self.stubs {
            return stubs;
        }
        let (code, stubs) = stubs::assemble(self.arena.base(), arch.save_map(), arch.load_map());
        self.arena.place(code.into_iter());
        let context = self.stack.context_mut();
        (context.code_run, context.code_write) =
            (self.arena.base(), self.arena.memory().write_base());
        if let Some(routines) = &self.chipset.routines {
            let at = self.arena.place(routines.code.iter().copied());
            let base = self.arena.base() + at;
            self.stack.context_mut().routines = routines.entries.map(|entry| (base + entry) as u64);
            self.table = at + routines.table;
            self.limits.routines = Some(at);
            self.rewrite_routines();
        }
        self.arena.fix();
        self.stubs = Some(stubs);
        stubs
    }

    /// The layout of the context for `arch`: its offsets, the stubs, and the access.
    fn layout_of(&self, arch: &I, stubs: Stubs) -> Layout {
        Layout {
            pc: native::PC,
            reason: native::REASON,
            patch: native::PATCH,
            table: native::TABLE_AT,
            table_mask: native::TABLE_MASK,
            exit: self.arena.base() + stubs.exit,
            access: self.chipset.access.clone(),
            changed_exit: native::EXIT,
            reads_change: self.chipset.reads_change,
            ends_runs: self.chipset.ends_runs,
            word: native::WORD,
            resume: native::RESUME,
            saved: arch
                .save_map()
                .iter()
                .copied()
                .filter(|r| !r.host().callee_saved())
                .collect(),
            map: self.chipset.map.ranges(),
            fp: self.fp,
            routines: self.chipset.routines.as_ref().map(|_| RoutineSlots {
                read: core::array::from_fn(native::routine_at),
                write: core::array::from_fn(|w| native::routine_at(3 + w)),
            }),
            limits: self.chipset.intercepts.then_some(native::LIMITS),
        }
    }

    /// Forgets every block: the arena after the stubs, the cache, the stepping versions with the table of their
    /// boundaries, the indirect table, and the exit in the context, an address in the arena (`patched-exit`).
    fn flush(&mut self) {
        self.arena.reset();
        self.cache.clear();
        self.boundaries.clear();
        self.copies.clear();
        let miss = miss(&self.arena);
        let context = self.stack.context_mut();
        context.empty_table(miss);
        context.exit = 0;
        self.stats.flushes += 1;
    }

    /// The key check, at every return to Rust: the cache takes the key of the code of `core`'s bus, at the first run
    /// without a flush, else after a flush where it held another; with the key it takes the bus's write limits and
    /// patches the routines' immediates ([`Engine::relimit`]), a site of `write-below-code`
    /// (specs/architecture/access-site.md, "Invariants not enforced by types").
    fn check(&mut self, core: &Running<'_, I>) {
        let key = core.tracked.code.key();
        match self.code {
            Some(held) if held == key => return,
            Some(_) => self.flush(),
            None => {}
        }
        self.code = Some(key);
        self.relimit(&core.tracked.code);
    }

    /// Takes the write limits of `code`, the bus's, at a key the cache takes: another translator's lowering, or
    /// another bus, may have moved them (`write-below-code`). Where they changed, the block's are set before the next
    /// translation and the routines' patched. On a chip that lists an interceptor the context's words follow, for the rest
    /// of the run.
    fn relimit(&mut self, code: &Code) {
        if self.limits.take(&self.chipset.map, code) {
            self.rewrite_routines();
        }
        // #[gamma::skip(cond.always_true, reason = "the code of a chip that lists no interceptor reads no limit of the context, and the routines' addresses are the same again: it only costs")]
        if self.chipset.intercepts {
            self.write_words();
        }
    }

    /// At the start of a run on `tracked`, where its chip lists an interceptor: if its ranges changed since the last run,
    /// or it is another bus, takes the free bytes below them, writes the context's words (`limits-below-the-ranges`,
    /// specs/architecture/access-site.md), and takes the bus's page table (`table-is-the-bus-s`).
    #[inline]
    fn follow<C: Chip>(&mut self, tracked: &Tracked<Bus<C>>) {
        let seen = (tracked.code.key(), tracked.bus.range_changes());
        // One condition, so that the instance of one chip takes both ways.
        // #[gamma::skip(logical.and_remove_left, reason = "a chip that lists no interceptor then takes what it has already, its one table and limits that its code doesn't read: it only costs")]
        // #[gamma::skip(logical.and_remove_right, reason = "each run then takes the same free bytes, table, and words again: it only costs")]
        // #[gamma::skip(logical.and_to_or, reason = "each run then takes the same free bytes, table, and words again: it only costs")]
        // #[gamma::skip(cond.always_true, reason = "each run then takes the same free bytes, table, and words again: it only costs")]
        if Bus::<C>::INTERCEPTS && self.followed != Some(seen) {
            // #[gamma::skip(stmt.delete_assign, reason = "each run then takes the same free bytes, table, and words again: it only costs")]
            // #[gamma::skip(option.some_to_none, reason = "each run then takes the same free bytes, table, and words again: it only costs")]
            self.followed = Some(seen);
            self.chipset.map.take_free(&tracked.bus);
            // invariant-not-enforced: table-is-the-bus-s (specs/architecture/access-site.md): the bus's table as the
            // changes since the last run left it, or another bus's.
            self.stack.context_mut().routes = tracked.bus.routes();
            self.write_words();
        }
    }

    /// Writes the words of the context that keep the code below the interceptors' ranges: for each memory the limits of
    /// its free bytes, for writes of the fewer of them and of those below the translated code; and the routines'
    /// addresses, those of a direction with a range in a small range the one that serves nothing.
    #[cold]
    #[inline(never)]
    fn write_words(&mut self) {
        let map = &self.chipset.map;
        let context = self.stack.context_mut();
        let free = map.free_memories().iter().zip(&self.limits.held);
        for (words, (&[read, write], held)) in context.limits.iter_mut().zip(free) {
            // A byte's limit is the bytes themselves.
            *words = [read, write.min(held[0])].map(map::words);
        }
        let (Some(at), Some(routines)) = (self.limits.routines, &self.chipset.routines) else {
            return;
        };
        let touched = map.touched();
        for (k, address) in context.routines.iter_mut().enumerate() {
            let entry = match routines.nothing {
                Some(nothing) if touched[k / 3] => nothing,
                _ => routines.entries[k],
            };
            *address = (self.arena.base() + at + entry) as u64;
        }
    }

    /// Writes the routines' write limits, the immediates of their stores' leaves, from the limits the code holds.
    fn rewrite_routines(&mut self) {
        let (Some(at), Some(routines)) = (self.limits.routines, &self.chipset.routines) else {
            return;
        };
        let memories = self.chipset.map.memories.len();
        for imm in &routines.imms {
            let limit = self.limits.held[memories + imm.range][imm.width];
            self.arena
                .memory()
                .write(at + imm.at, limit.to_le_bytes().into_iter());
        }
    }

    /// Writes the block at `key` into `out` in `form`, with the write limits the code holds, then folds its fetches into
    /// the bus's hulls. Where a hull grew and a limit falls, it lowers it: a fresh code key, whose check flushes the
    /// cache, counted, and takes the new limits; then it writes the block again, whose fetches grow no hull
    /// (specs/architecture/access-site.md, "The write limits and the lowering").
    fn translate(
        &mut self,
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        key: BlockKey,
        form: Form,
    ) -> Result<(), Fault> {
        self.limits.set(out, self.chipset.map.memories.len());
        Self::write(core, out, key, form)?;
        if !core.tracked.code.fold() || !self.limits.falls(&self.chipset.map, &core.tracked.code) {
            return Ok(());
        }
        core.tracked.code.lowered();
        self.check(core);
        self.limits.set(out, self.chipset.map.memories.len());
        Self::write(core, out, key, form)
    }

    /// The block every block is written into, made at the first run.
    fn out(&mut self, arch: &I, stubs: Stubs) -> Box<BlockOut> {
        self.out
            .take()
            .unwrap_or_else(|| Box::new(BlockOut::new(self.layout_of(arch, stubs))))
    }

    /// The code of the block at `key`, written into `out` at its first execution: code that runs at any address.
    fn block(
        &mut self,
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        key: BlockKey,
    ) -> Result<usize, Fault> {
        if let Some(at) = self.cache.get(key) {
            return Ok(at);
        }
        self.compile(core, out, key, Form::Block).inspect(|&at| {
            self.cache.insert(key, at);
        })
    }

    /// The code at `key` in `form`, written into `out` and placed, the boundaries of a stepping version in the table: its
    /// host address, where a version's first boundary is. Where the translation met the output of a transfer moved late, the
    /// run has no time left ([`Code::met`]).
    fn compile(
        &mut self,
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        key: BlockKey,
        form: Form,
    ) -> Result<usize, Fault> {
        self.translate(core, out, key, form)?;
        let start = self.place(out);
        self.boundaries.push(start, out);
        if core.tracked.code.met() {
            self.spend.cut();
        }
        Ok(self.arena.base() + start)
    }

    /// Writes a jump to the code `find` gives for the state over the patch site of the exit the context names, an
    /// unchained or a partial exit's NOP, unless finding it flushed the arena; a fault of its fetch as the architecture
    /// answers.
    fn patch_to(
        &mut self,
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        find: impl FnOnce(&mut Self, &mut Running<'_, I>, &mut BlockOut) -> Result<usize, Fault>,
    ) -> Option<End<I>> {
        // The exit leaves the address past its patch site.
        let (after, flushes) = (self.stack.context().patch, self.stats.flushes);
        match find(self, core, out) {
            Ok(target) if self.stats.flushes == flushes => {
                self.arena.patch(after - arena::JUMP, target);
                self.stats.patches += 1;
                None
            }
            Ok(_) => None,
            Err(fault) => self.unfetched(core, fault),
        }
    }

    /// After the partial exit of the block of the state: compiles the block's stepping version and writes a jump to its
    /// first boundary over the exit's NOP, where the block's check leads, so that the run's next entry, at the block,
    /// goes on in the version.
    #[cold]
    #[inline(never)]
    fn stepped(&mut self, core: &mut Running<'_, I>, out: &mut BlockOut) -> Option<End<I>> {
        self.patch_to(core, out, |engine, core, out| {
            let key = core.arch.key();
            engine.compile(core, out, key, Form::Stepping)
        })
    }

    /// Writes the block at `key` into `out` in `form`; the bus's tracking widens its ranges over what they were fetched
    /// from.
    fn write(
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        key: BlockKey,
        form: Form,
    ) -> Result<(), Fault> {
        out.clear();
        let mut fetch = Fetching {
            code: &mut core.tracked.code,
            bus: &core.tracked.bus,
        };
        let arch = &*core.arch;
        match form {
            Form::Block => arch.translate(&mut fetch, key, out),
            Form::Stepping => arch.translate_stepping(&mut fetch, key, out),
            Form::Copy(cycles, max) => arch.translate_copy(&mut fetch, key, (cycles, max), out),
        }
    }

    /// Places the code written into `out`, after a flush if it or its copy's entries don't fit; its offset in the
    /// arena. Its boundaries always fit where its code does (boundaries.rs, `BYTES`).
    fn place(&mut self, out: &mut BlockOut) -> usize {
        let entries = out.entries().len();
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: block-labels-resolve (every label a block's code jumps to is defined in \
                      it, by the architecture's emitter or by the block's exits)"
        )]
        let bytes = out.finish().expect("the block's labels resolve");
        // #[gamma::skip(logical.or_remove_right, reason = "measured: the arena fills first, a copy's access 81 bytes of the 64 an entry has; the copies' room stays, since an entry past it would allocate")]
        if !self.arena.fits(bytes.len()) || !self.copies.fits(entries) {
            self.flush();
        }
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: block-fits-arena (the smallest arena holds any block of the cap and its \
                      stepping version past the stubs and the routines)"
        )]
        self.arena
            .fits(bytes.len())
            .then_some(())
            .expect("the block fits the emptied arena");
        self.stats.blocks += 1;
        self.arena.place(bytes)
    }

    /// Runs `core` with the code written into `out`, entered through the stub at `entry`: the key check first, at the
    /// run's entry and at each return to Rust; the core's state at the end. Before its first block, the run asks the
    /// architecture what the core does: a sleeping core spends the budget, a stopped one ends the run.
    fn run_with(
        &mut self,
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        entry: *const u8,
    ) -> End<I> {
        self.check(core);
        if let Some(end) = self.settled(core.arch) {
            return end;
        }
        loop {
            self.check(core);
            if !self.spend.has_time() {
                return CoreState::Running;
            }
            let end = match self.code_of(core, entry) {
                Some(at) => self.enter(core, out, at),
                None => self.first(core, out, entry),
            };
            if let Some(end) = end {
                return end;
            }
        }
    }

    /// Where the run goes on from the state of `core`, through the stub at `entry`: the block that starts there, else the
    /// boundary of a stepping version there, with the rest of its block's charge; none where neither is compiled.
    fn code_of(&self, core: &Running<'_, I>, entry: *const u8) -> Option<At> {
        let key = core.arch.key();
        if let Some(block) = self.cache.get(key) {
            // #[gamma::skip(return_value.default, reason = "the run then takes the block from the cache in `first` and enters it alike")]
            // #[gamma::skip(option.some_to_none, reason = "the run then takes the block from the cache in `first` and enters it alike")]
            return Some(At::new(entry, block, 0));
        }
        let inside = self.boundaries.at(key)?;
        let host = self.arena.base() + inside.code;
        Some(At::new(entry, host, inside.charge))
    }

    /// Compiles the block at the state of `core` and runs it, where its translation left time ([`Engine::compile`]).
    fn first(
        &mut self,
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        entry: *const u8,
    ) -> Option<End<I>> {
        let key = core.arch.key();
        match self.block(core, out, key) {
            // #[gamma::skip(match_guard.always_false, reason = "the next turn of the run's loop then finds the block in the cache and enters it alike")]
            Ok(block) if self.spend.has_time() => self.enter(core, out, At::new(entry, block, 0)),
            Ok(_) => None,
            Err(fault) => self.unfetched(core, fault),
        }
    }

    /// Runs the code `at` from Rust until it returns; the end of the run, or `None` to go on.
    fn enter(&mut self, core: &mut Running<'_, I>, out: &mut BlockOut, at: At) -> Option<End<I>> {
        let reason = self.execute(core, at);
        self.exited(core, out, reason)
    }

    /// Runs the code `at` from Rust until it returns; why it returned. An exit after a store that changed translated code
    /// leaves the state as at the boundary of the word in the context.
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: out of line, since the cold copy's resume calls it too, each exit to Rust pays a call \
                  (specs/planned/connections/profile-report.md at caefe55d3)"
    )]
    fn execute(&mut self, core: &mut Running<'_, I>, at: At) -> ExitReason {
        let key = core.tracked.code.key();
        let start = if at.resumed {
            // A copy goes on with the budget its block left with, inside the same run: its end stays.
            self.stack.context().budget
        } else {
            // #[gamma::skip(expr.decrement, reason = "a run of 2^63 cycles or more, which no test reaches: at 160 MHz, 1 800 years")]
            let start = i64::try_from(self.spend.left() - 1).unwrap_or(i64::MAX);
            let context = self.stack.context_mut();
            context.budget = start - i64::from(at.charged);
            // The core's cycle at which the budget is 0: an access's cycle is it less the budget less the access word
            // (specs/architecture/access-site.md, "The instant"), counted from edge 0 of the core's clock.
            let spent = CycleCount::new(self.spend.spent() + start.unsigned_abs());
            context.end = CycleCount::new(context.first.get()) + spent;
            start
        };
        let context = self.stack.context_mut();
        context.ended = false;
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): the address of the bus of a
        // `Tracked<Bus<C>>`, of the chip type of the engine's access, without its type. Both pointers are made anew
        // here, since what the engine did with `core` since the last entry ended the last ones, and nothing uses `core`
        // until the code returns.
        (context.state, context.space) = native::pointers(core);
        let seen = (key, context.space.addr());
        if self.refreshed != Some(seen) {
            let table = (self.arena.memory(), self.table);
            self.chipset.refresh(&mut self.stack, table);
            self.refreshed = Some(seen);
        }
        native::enter(self.arena.memory(), at.stub, &mut self.stack, at.code);
        self.stats.entries += 1;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: exit-reason-word (the exits and the stubs write only ExitReason words)"
        )]
        let reason = ExitReason::try_from(self.stack.context().reason)
            .expect("the exit wrote an exit reason");
        if matches!(reason, ExitReason::CodeChanged | ExitReason::Ended) {
            core.arch.stopped(self.stack.context().word);
        }
        // A copy's exit gives back the cycles its block's exit had charged past its instruction: less than none.
        self.spend.charge(start - self.stack.context().budget);
        core.arch.set_pc(self.stack.context().pc);
        reason
    }

    /// What the run does after an exit for `reason`: one only Rust can take goes on to its target while there is time; a
    /// partial exit, in the block's stepping version.
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: out of line, since the cold copy's resume calls it too, each exit to Rust pays a call \
                  (specs/planned/connections/profile-report.md at caefe55d3)"
    )]
    fn exited(
        &mut self,
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        reason: ExitReason,
    ) -> Option<End<I>> {
        match reason {
            ExitReason::Unchained | ExitReason::Miss | ExitReason::Partial
                if !self.spend.has_time() =>
            {
                Some(CoreState::Running)
            }
            ExitReason::Unchained => self.chain(core, out),
            ExitReason::Partial => self.stepped(core, out),
            ExitReason::Resume => self.resume(core, out),
            ExitReason::Miss => self.fill(core, out, self.stack.context().pc),
            reason => self.ended(core, reason),
        }
    }

    /// How the run goes on after an exit for `reason` that needs no block: a fault and a changed
    /// state as the architecture answers, after it writes the fault; the end of the run, its budget spent, at a
    /// stepping version's boundary; the end of the run where an access ended it, at the boundary after its instruction,
    /// or at the exception's entry where an access that faulted ended it, the core running unless the architecture
    /// answers that it stopped; as the architecture answers at that boundary where no access ended the run, by the
    /// bus's end flag ([`Bus::take_end`]), since then a store of one of the core's own registers asked
    /// ([`Translate::write_own`]); `None` for a lookup and for a change of translated code, after which the run goes
    /// on, to the key check, while there is time.
    fn ended(&mut self, core: &mut Running<'_, I>, reason: ExitReason) -> Option<End<I>> {
        let arch = &mut *core.arch;
        let ends = match reason {
            ExitReason::Fault => {
                arch.fault(self.stack.context().fault);
                self.stack.context().ended
            }
            ExitReason::Ended => core.tracked.bus.take_end(),
            ExitReason::State => false,
            ExitReason::Step => return Some(CoreState::Running),
            ExitReason::Lookup
            | ExitReason::Unchained
            | ExitReason::Miss
            | ExitReason::Partial
            | ExitReason::Resume
            | ExitReason::CodeChanged => return None,
        };
        self.settled(arch)
            .or_else(|| ends.then_some(CoreState::Running))
    }

    /// How the run goes on after the fetch of a block faulted while translating: the architecture writes the fault, and
    /// answers. A translation that met an output raises nothing, since its bytes may be from before a unit that is due:
    /// the run ends, and the next one fetches again ([`Code::met`]).
    fn unfetched(&mut self, core: &mut Running<'_, I>, fault: Fault) -> Option<End<I>> {
        if core.tracked.code.met() {
            self.spend.cut();
            return None;
        }
        core.arch.fault(fault);
        self.settled(core.arch)
    }

    /// How the run goes on by what the architecture answers that the core does: on, for a running core; at the budget's
    /// end, spent, for a sleeping one, which wakes in a later run; ended at its pc for a stopped one.
    ///
    /// First it bounds the run's budget by the architecture's own next event ([`Translate::event`]), at the run's start
    /// and after each exit that may follow a store of one of the core's own registers, which can move the event
    /// (`wrap-bounds-runs`): the code's budget follows at its next entry.
    fn settled(&mut self, arch: &mut I) -> Option<End<I>> {
        // invariant-not-enforced: wrap-bounds-runs (specs/architecture/interrupts.md): no instruction of the run
        // starts at or after the event.
        self.spend.bound(arch.event());
        match arch.execution() {
            Execution::Running => None,
            Execution::Sleeping => {
                self.spend.rest();
                Some(CoreState::Running)
            }
            Execution::Stopped(stop) => Some(CoreState::Stopped {
                stop,
                pc: arch.key().pc,
            }),
        }
    }

    /// Patches the unchained exit the context names to the block of the state, unless finding it flushed the arena.
    fn chain(&mut self, core: &mut Running<'_, I>, out: &mut BlockOut) -> Option<End<I>> {
        self.patch_to(core, out, |engine, core, out| {
            let key = core.arch.key();
            engine.block(core, out, key)
        })
    }

    /// After an access that ended the run or asked for the engine inside a block ([`ExitReason::Resume`]): enters the
    /// cold copy of its instruction after the same access, compiled at its first use, with the budget the block left
    /// with; the copy leaves at the boundary after the instruction ([`Engine::ended`]). Where the copy's fetch faults,
    /// the architecture writes the fault, as a block's.
    #[cold]
    #[inline(never)]
    fn resume(&mut self, core: &mut Running<'_, I>, out: &mut BlockOut) -> Option<End<I>> {
        let context = self.stack.context();
        let (pc, resume) = (context.pc, context.resume);
        let key = (pc, resume.word(), resume.cycles(), resume.max());
        let entry = match self.copies.get(key) {
            Some(entries) => entries.get(resume.access()).copied(),
            None => match self.copy(core, out, key) {
                Ok(entries) => entries.get(resume.access()).copied(),
                // #[gamma::skip(return_value.default, reason = "the run goes on at the instruction's pc, where the fetch of its block faults alike")]
                Err(fault) => return self.unfetched(core, fault),
            },
        };
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: copy-has-the-access (a copy has an entry after each access of its \
                      instruction, which the block's numbers alike)"
        )]
        let after = entry.expect("the copy has an entry after the access");
        let stub = self.arena.at(self.entry);
        let at = self.arena.base() + after as usize;
        let reason = self.execute(core, At::resumed(stub, at));
        self.exited(core, out, reason)
    }

    /// Compiles the cold copy of the instruction `key` names, the pc and the key word of its instruction, its block's
    /// cycles before it and its max: the offsets in the arena of its entries, kept. No allocation: the table's room is
    /// reserved ([`Copies`]).
    fn copy(
        &mut self,
        core: &mut Running<'_, I>,
        out: &mut BlockOut,
        key: CopyKey,
    ) -> Result<&[u32], Fault> {
        let (pc, word, cycles, max) = key;
        let form = Form::Copy(cycles, BlockCycles::new(max));
        let start = self.compile(core, out, BlockKey { pc, word }, form)? - self.arena.base();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an arena's offsets are below 2 GiB (`Arena::new`)"
        )]
        let entries = out.entries().iter().map(|&k| (start + k as usize) as u32);
        Ok(self.copies.insert(key, entries))
    }

    /// Fills the table's entry of `pc` with the block of the state.
    fn fill(&mut self, core: &mut Running<'_, I>, out: &mut BlockOut, pc: u32) -> Option<End<I>> {
        self.stats.misses += 1;
        let key = core.arch.key();
        match self.block(core, out, key) {
            Ok(target) => {
                let slot = (pc >> 1) as usize & (native::TABLE - 1);
                self.stack.context_mut().table[slot] = Entry::new(pc, target);
                None
            }
            Err(fault) => self.unfetched(core, fault),
        }
    }
}

/// The translation cache of an arena of `bytes`, the table of the boundaries of its stepping versions, and that of its
/// cold copies.
fn tables(bytes: usize) -> io::Result<(TranslationCache, Boundaries, Copies)> {
    TranslationCache::with_capacity(bytes / arena::ALIGN)
        .and_then(|cache| Boundaries::with_capacity(bytes).map(|boundaries| (cache, boundaries)))
        .and_then(|(cache, boundaries)| {
            Copies::with_capacity(bytes).map(|copies| (cache, boundaries, copies))
        })
}

/// What the engine writes of a block: the block, or its stepping version.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// The block, through [`Translate::translate`].
    Block,
    /// Its stepping version, through [`Translate::translate_stepping`].
    Stepping,
    /// The cold copy of the instruction at the key, inside a block, its cycles before it and its max, through
    /// [`Translate::translate_copy`].
    Copy(u32, BlockCycles),
}

/// The host address of the miss stub of the stubs at the start of `arena`, where an empty entry of the indirect table
/// leads.
fn miss(arena: &Arena) -> usize {
    arena.base() + stubs::MISS
}

/// Where a run enters the generated code.
#[derive(Clone, Copy, Debug)]
struct At {
    /// The stub it enters through.
    stub: *const u8,
    /// The host address of the code.
    code: usize,
    /// The cycles of the code already taken off its budget.
    charged: u32,
    /// Whether it is a cold copy entered where its block left after an access that ended the run or asked for the
    /// engine, the budget as the block left it.
    resumed: bool,
}

impl At {
    /// The code at the host address `code`, entered through the stub `stub` with `charged` cycles taken off the budget.
    const fn new(stub: *const u8, code: usize, charged: u32) -> Self {
        Self {
            stub,
            code,
            charged,
            resumed: false,
        }
    }

    /// The cold copy's entry at the host address `code`, entered through the stub `stub` with the budget its block left
    /// with.
    const fn resumed(stub: *const u8, code: usize) -> Self {
        Self {
            stub,
            code,
            charged: 0,
            resumed: true,
        }
    }
}

/// The write limits the translator's code holds (`write-below-code`, specs/architecture/access-site.md): per range of
/// the map, the memories then the small ranges, per width; whether the block's are older; and the offset of the
/// routines in the arena, once written. Every vector holds room for every range from the start, so that taking limits
/// allocates nothing.
#[derive(Debug)]
struct Limits {
    held: Vec<[u32; 3]>,
    /// The limits of the bus's code as last computed, compared with `held`.
    next: Vec<[u32; 3]>,
    /// Whether the block's write limits are older than `held`.
    stale: bool,
    routines: Option<usize>,
}

impl Limits {
    /// No write limit, 0 for each of `ranges` ranges, which the code is written with before the first key check.
    fn new(ranges: usize) -> Self {
        Self {
            held: vec![[0; 3]; ranges],
            next: Vec::with_capacity(ranges),
            stale: false,
            routines: None,
        }
    }

    /// Takes the limits of `code` in `map`; whether they changed.
    fn take(&mut self, map: &Map, code: &Code) -> bool {
        map.write_limits(code, &mut self.next);
        let changed = self.next != self.held;
        if changed {
            core::mem::swap(&mut self.held, &mut self.next);
            self.stale = true;
        }
        changed
    }

    /// Whether a limit of `code` in `map` lies below the one held: the bus's code grew below it.
    fn falls(&mut self, map: &Map, code: &Code) -> bool {
        map.write_limits(code, &mut self.next);
        self.next
            .iter()
            .flatten()
            .zip(self.held.iter().flatten())
            .any(|(next, held)| next < held)
    }

    /// Sets the memories' limits, the first `memories`, into the block `out` where they are newer than its own.
    fn set(&mut self, out: &mut BlockOut, memories: usize) {
        if self.stale {
            out.set_write_limits(&self.held[..memories]);
            self.stale = false;
        }
    }
}

/// The core's state at the end of a run of the architecture `I`.
type End<I> = CoreState<<I as Translate>::Stop>;

/// The cycles of a run, each counted from its start: the caller's budget, the run's, bounded by the architecture's own
/// next event, and what it spent so far.
#[derive(Clone, Copy, Debug, Default)]
struct Spend {
    given: u64,
    budget: u64,
    spent: u64,
}

impl Spend {
    /// A run's spend before its first instruction: nothing of `budget` spent.
    const fn new(budget: CycleCount) -> Self {
        Self {
            given: budget.get(),
            budget: budget.get(),
            spent: 0,
        }
    }

    /// Bounds the budget by the run's cycle `event`, in place of the last bound: the caller's budget where there is
    /// none.
    fn bound(&mut self, event: Option<CycleCount>) {
        self.budget = event.map_or(self.given, |event| self.given.min(event.get()));
    }

    /// The cycles spent so far.
    const fn spent(self) -> u64 {
        self.spent
    }

    /// Whether an instruction may start: the budget isn't spent.
    const fn has_time(self) -> bool {
        self.spent < self.budget
    }

    /// The cycles before the budget is spent, which it isn't.
    const fn left(self) -> u64 {
        self.budget - self.spent
    }

    /// Adds `cycles` to those spent, fewer than none where a copy gives back what its block charged.
    const fn charge(&mut self, cycles: i64) {
        self.spent = self.spent.saturating_add_signed(cycles);
    }

    /// Leaves no time, whatever event bounds the budget later: no more code runs before the next wake-ups.
    const fn cut(&mut self) {
        (self.given, self.budget) = (self.spent, self.spent);
    }

    /// Spends the rest of the budget: a sleeping core's.
    fn rest(&mut self) {
        self.spent = self.spent.max(self.budget);
    }
}

impl<I: Translate> Engine<I> {
    /// Runs `core` as [`Translator::run`] does, its bus of the chip type of the engine's access.
    fn run(&mut self, core: &mut Running<'_, I>, budget: Budget) -> Progress<I::Stop> {
        self.arena.memory().arm();
        let stubs = self.stubs(core.arch);
        let mut out = self.out(core.arch, stubs);
        // #[gamma::skip(cond.always_false, reason = "the holding stub is right under any MXCSR, only slower")]
        self.entry = if native::has_default_mxcsr() {
            stubs.entry
        } else {
            stubs.holding
        };
        let entry = self.arena.at(self.entry);
        self.spend = Spend::new(budget.cycles);
        let context = self.stack.context_mut();
        (context.clock, context.first) = (budget.clock, budget.first);
        let end = self.run_with(core, &mut out, entry);
        self.out = Some(out);
        let cycles = CycleCount::new(self.spend.spent());
        core.arch.spent(cycles);
        Progress { cycles, core: end }
    }
}

/// The `written` flag through a run's steps (`native::CodeMemory`), and the indirect table after a start and a flush.
#[cfg(test)]
mod tests {
    use sim::memory::{Shape, Target};
    use sim::time::{Clock, CoreClock, CycleAt, Cycles1, Freq, Instant};
    use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};
    use sim_model_bench::memory::Flash;

    use super::*;

    /// The chip of the codes the tests run, one halfword or two: a flash at 0, its window 4 bytes.
    const CHIP: &[Target<Flash<4>>] = &[Target {
        base: 0,
        shape: Shape::of::<Flash<4>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];

    /// The test chip's type.
    struct FlashChip;

    impl Chip for FlashChip {
        type State = Flash<4>;
        const TARGETS: &'static [Target<Flash<4>>] = CHIP;
    }

    /// The target's shape is that of the model its functions reach (`shape-is-the-model-s`): the flash's.
    #[test]
    fn the_target_s_shape_is_its_model_s() {
        assert_eq!(CHIP[0].shape, Shape::of::<Flash<4>>());
    }

    /// Sorted and apart, checked at compile time, of the test chip: one window, its base and size
    /// multiples of 4, and the flash of each code of an even length.
    #[test]
    fn the_test_chip_s_window_and_flashes_have_even_ends() {
        assert_eq!(CHIP.len(), 1);
        assert_eq!((CHIP[0].base % 4, CHIP[0].shape.size() % 4), (0, 0));
        for code in [&[0x4770][..], &[0x3001, 0xE7FD]] {
            let (_, bus) = core(code);
            assert_eq!(
                bus.bus().view(0).expect("the flash has a view").len() % 2,
                0
            );
        }
    }

    // The route of each access around the windows' ends and the 16 MB boundaries
    // (specs/architecture/route.md, "Guarantees").
    sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

    /// A core at the start of `code`, each instruction a cycle.
    fn core(code: &[u16]) -> (Core<Armv8m>, TrackedBus<FlashChip>) {
        let priority_bits = PriorityBits::Four;
        let config = Armv8mConfig {
            priority_bits,
            dsp: true,
        };
        let mut arch =
            Armv8m::new(config, |_| Cycles1::ONE).expect("the Armv8m configuration is valid");
        arch.state_mut().t = 1;
        let bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
        let mut bus = Bus::new(Flash);
        bus.view_mut(0).expect("the flash has a view")[..bytes.len()].copy_from_slice(&bytes);
        (Core::new(arch), TrackedBus::new(bus))
    }

    /// What the engine runs of `core` and `bus`.
    const fn running<'a>(
        core: &'a mut Core<Armv8m>,
        bus: &'a mut TrackedBus<FlashChip>,
    ) -> Running<'a, Armv8m> {
        Running {
            arch: &mut core.arch,
            tracked: &mut bus.tracked,
        }
    }

    /// A budget of `cycles` from the machine's start at 160 MHz.
    fn budget(cycles: u64) -> Budget {
        Budget {
            clock: CoreClock::new(Clock::new(
                Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
                Instant::from_ps(0),
            )),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(cycles),
        }
    }

    /// The core's state at the end of a run of `cycles` of `core` on `translator`.
    fn run(
        translator: &mut Translator<Armv8m, FlashChip>,
        (core, bus): (&mut Core<Armv8m>, &mut TrackedBus<FlashChip>),
        cycles: u64,
    ) -> End<Armv8m> {
        translator.run(core, bus, budget(cycles)).core
    }

    #[test]
    fn the_stubs_and_a_patch_set_the_written_flag_and_an_entry_clears_it() {
        // ADDS r0, #1 (T2, §C2.4.5) and B back to it (T2, §C2.4.19), 1 and 2 cycles: 334 loops.
        let (mut core, mut bus) = core(&[0x3001, 0xE7FD]);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        translator.engine.spend = Spend::new(CycleCount::new(1002));
        let stubs = translator.engine.stubs(&core.arch);
        assert!(translator.engine.arena.written());
        let mut out = translator.engine.out(&core.arch, stubs);
        let key = core.arch.key();
        let block = translator
            .engine
            .block(&mut running(&mut core, &mut bus), &mut out, key)
            .expect("the block at the entry translates");
        let entry = translator.engine.arena.at(stubs.entry);
        let unchained = translator.engine.arena.code().to_vec();
        // The block's back edge leaves at its first use: its patch writes after the entry.
        let end = translator.engine.enter(
            &mut running(&mut core, &mut bus),
            &mut out,
            At::new(entry, block, 0),
        );
        assert_eq!((end, translator.engine.stats.patches), (None, 1));
        assert!(translator.engine.arena.written());
        // The back edge's site, the 5 bytes before the address its exit left, was a NOP and is a jump to the block.
        let after = translator.engine.stack.context().patch - translator.engine.arena.base();
        let site = after - 5;
        assert_eq!(unchained[site..after], [0x0F, 0x1F, 0x44, 0x00, 0x00]);
        let chained = translator.engine.arena.code();
        let rel = i32::from_le_bytes(chained[site + 1..after].try_into().expect("four bytes"));
        assert_eq!(chained[site], 0xE9);
        assert_eq!(
            translator.engine.arena.base()
                + after
                    .checked_add_signed(rel as isize)
                    .expect("the block lies in the arena"),
            block
        );
        // The chained loop runs to the block whose max doesn't fit what is left: its partial exit compiles the block's
        // version and patches the check, which writes after the entry.
        let end = translator.engine.enter(
            &mut running(&mut core, &mut bus),
            &mut out,
            At::new(entry, block, 0),
        );
        assert_eq!((end, translator.engine.stats.patches), (None, 2));
        assert!(translator.engine.arena.written());
    }

    /// The stepping version's patch writes `jmp rel32` (E9) over the partial exit's NOP and leaves the check's `js rel32`
    /// (0F 88), which leads to that NOP, as it was.
    #[test]
    fn a_patch_to_the_version_writes_over_the_partial_exit_s_nop_and_keeps_the_check() {
        // ADDS r0, #1; B back to it, 3 cycles: 333 loops, then a block whose max doesn't fit the cycle left.
        let (mut core, mut bus) = core(&[0x3001, 0xE7FD]);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        translator.engine.spend = Spend::new(CycleCount::new(1000));
        let stubs = translator.engine.stubs(&core.arch);
        let mut out = translator.engine.out(&core.arch, stubs);
        let key = core.arch.key();
        let block = translator
            .engine
            .block(&mut running(&mut core, &mut bus), &mut out, key)
            .expect("the block at the entry translates");
        let entry = translator.engine.arena.at(stubs.entry);
        // The first entry chains the back edge; the second runs the loop to its partial exit.
        let end = translator.engine.enter(
            &mut running(&mut core, &mut bus),
            &mut out,
            At::new(entry, block, 0),
        );
        assert_eq!((end, translator.engine.stats.patches), (None, 1));
        let unpatched = translator.engine.arena.code().to_vec();
        let version = translator.engine.arena.next();
        let end = translator.engine.enter(
            &mut running(&mut core, &mut bus),
            &mut out,
            At::new(entry, block, 0),
        );
        assert_eq!((end, translator.engine.stats.patches), (None, 2));
        let (base, patched) = (
            translator.engine.arena.base(),
            translator.engine.arena.code(),
        );
        let start = block - base;
        let js = start
            + unpatched[start..start + 16]
                .windows(2)
                .position(|w| w == [0x0F, 0x88])
                .expect("the block starts with its check");
        assert_eq!(patched[js..js + 6], unpatched[js..js + 6]);
        let rel = |code: &[u8], at: usize| {
            let bytes = code[at..at + 4].try_into().expect("four bytes");
            isize::try_from(i32::from_le_bytes(bytes)).expect("an i32 fits an isize")
        };
        let after = translator.engine.stack.context().patch - base;
        let site = after - 5;
        assert_eq!(
            (js + 6).checked_add_signed(rel(patched, js + 2)),
            Some(site)
        );
        assert_eq!(unpatched[site..after], [0x0F, 0x1F, 0x44, 0x00, 0x00]);
        assert_eq!(patched[site], 0xE9);
        assert_eq!(
            after
                .checked_add_signed(rel(patched, site + 1))
                .map(|to| base + to),
            Some(version)
        );
    }

    #[test]
    fn a_stop_inside_a_block_writes_no_code_once_the_block_has_its_version() {
        // ADDS r0, #1, a cycle; B back to it, 2: the deadline falls between them. The first stop there compiles the
        // block's version and patches the block's check before the version's entry; the second chains the version's
        // exit; the third writes nothing.
        let (mut core, mut bus) = core(&[0x3001, 0xE7FD]);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        let mut stats = Vec::new();
        // From the stop, B 2 and 332 loops, then ADDS: 999 cycles to the same boundary.
        for cycles in [1000, 999, 999] {
            let progress = translator.run(&mut core, &mut bus, budget(cycles));
            assert_eq!(progress.core, CoreState::Running);
            assert_eq!((progress.cycles.get(), core.arch.key().pc), (cycles, 2));
            assert!(!translator.engine.arena.written());
            let after = translator.engine.stats;
            stats.push((after.blocks, after.patches, after.flushes));
        }
        // The block and its version; the block's back edge and check, then the version's exit.
        assert_eq!(stats, [(2, 2, 0), (2, 3, 0), (2, 3, 0)]);
    }

    #[test]
    fn a_miss_of_a_cached_block_leaves_the_written_flag_clear() {
        // BX lr (§C2.4.29) to itself.
        let (mut core, mut bus) = core(&[0x4770]);
        core.arch.state_mut().lr = 1;
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        translator.engine.spend = Spend::new(CycleCount::new(1000));
        let stubs = translator.engine.stubs(&core.arch);
        let mut out = translator.engine.out(&core.arch, stubs);
        let key = core.arch.key();
        let block = translator
            .engine
            .block(&mut running(&mut core, &mut bus), &mut out, key)
            .expect("the block of BX lr translates");
        let entry = translator.engine.arena.at(stubs.entry);
        let end = translator.engine.enter(
            &mut running(&mut core, &mut bus),
            &mut out,
            At::new(entry, block, 0),
        );
        assert_eq!((end, translator.engine.stats.misses), (None, 1));
        assert!(!translator.engine.arena.written());
        // The next entry of the run follows no write, and the filled table leads it to the block whose max doesn't fit
        // what is left: its partial exit compiles the block's version and patches the check, which write after the
        // entry.
        let end = translator.engine.enter(
            &mut running(&mut core, &mut bus),
            &mut out,
            At::new(entry, block, 0),
        );
        assert_eq!((end, translator.engine.stats.patches), (None, 1));
        assert!(translator.engine.arena.written());
    }

    #[test]
    fn a_run_s_start_arms_the_flag_and_its_first_entry_clears_it() {
        // ADDS r0, #1; B back to it, 3 cycles: 334 loops, the stop at a block's end.
        let (mut core, mut bus) = core(&[0x3001, 0xE7FD]);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        assert_eq!(
            run(&mut translator, (&mut core, &mut bus), 1002),
            CoreState::Running
        );
        assert!(!translator.engine.arena.written());
        // A run whose budget is spent enters nothing: the flag stays as its start left it.
        let warm = translator.engine.stats;
        assert_eq!(
            run(&mut translator, (&mut core, &mut bus), 0),
            CoreState::Running
        );
        assert_eq!(translator.engine.stats, warm);
        assert!(translator.engine.arena.written());
        // A run over the warm cache to the end of loop 3334 writes nothing: its one entry clears the flag and runs the
        // last loop, whose 3 cycles are all that is left, through the block's check, patched to its stepping version by
        // the first run's last loop.
        assert_eq!(
            run(&mut translator, (&mut core, &mut bus), 10_002 - 1002),
            CoreState::Running
        );
        let entries = warm.entries + 1;
        assert_eq!(translator.engine.stats, Stats { entries, ..warm });
        assert!(!translator.engine.arena.written());
    }

    /// Within one run: a run's start arms the flag.
    #[test]
    fn the_steady_state_leaves_the_written_flag_clear() {
        // ADDS r0, #1; B back to it, 3 cycles: 334 loops, the stop at a block's end.
        let (mut core, mut bus) = core(&[0x3001, 0xE7FD]);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        assert_eq!(
            run(&mut translator, (&mut core, &mut bus), 1002),
            CoreState::Running
        );
        let stats = translator.engine.stats;
        // Every step of a run before an entry, over a warm cache, but its arming: none writes.
        let stubs = translator.engine.stubs(&core.arch);
        let mut out = translator.engine.out(&core.arch, stubs);
        let key = core.arch.key();
        translator
            .engine
            .block(&mut running(&mut core, &mut bus), &mut out, key)
            .expect("the block at the entry translates");
        assert!(!translator.engine.arena.written());
        assert_eq!(translator.engine.stats, stats);
    }

    /// Whether every entry of `translator`'s table is the empty one.
    fn table_is_empty(translator: &Translator<Armv8m, FlashChip>) -> bool {
        let empty = translator.engine.arena.base() as u64;
        translator
            .engine
            .stack
            .context()
            .table
            .iter()
            .all(|e| (e.pc, e.code) == (0, empty))
    }

    /// `BX lr` (§C2.4.29) at 0 to itself: an indirect exit to pc 0, the pc of an empty entry.
    fn branch_to_0() -> (Core<Armv8m>, TrackedBus<FlashChip>) {
        let (mut core, bus) = core(&[0x4770]);
        core.arch.state_mut().lr = 1;
        (core, bus)
    }

    #[test]
    fn a_new_table_is_empty_before_and_after_the_stubs_and_a_branch_to_0_misses_it() {
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        assert!(table_is_empty(&translator));
        let (mut core, mut bus) = branch_to_0();
        translator.engine.stubs(&core.arch);
        assert!(table_is_empty(&translator));
        assert_eq!(
            run(&mut translator, (&mut core, &mut bus), 10),
            CoreState::Running
        );
        assert_eq!(translator.engine.stats.misses, 1);
        assert!(!table_is_empty(&translator));
    }

    /// `STR r0, [r1]` (T1, §C2.4.224) to the flash, whose write is a callback, and `B .` (T2, §C2.4.19): the store leaves
    /// its exit in the context, and a flush, which drops the exit's block, forgets it (`patched-exit`).
    #[test]
    fn a_flush_forgets_the_exit_that_a_store_left() {
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        let (mut core, mut bus) = core(&[0x6008, 0xE7FE]);
        assert_eq!(
            run(&mut translator, (&mut core, &mut bus), 10),
            CoreState::Running
        );
        assert_ne!(translator.engine.stack.context().exit, 0);
        translator.engine.flush();
        assert_eq!(translator.engine.stack.context().exit, 0);
    }

    #[test]
    fn a_flush_empties_the_table_and_a_branch_to_0_misses_it_again() {
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        let (mut core, mut bus) = branch_to_0();
        assert_eq!(
            run(&mut translator, (&mut core, &mut bus), 10),
            CoreState::Running
        );
        assert!(!table_is_empty(&translator));
        translator.engine.flush();
        assert!(table_is_empty(&translator));
        let (mut core, mut bus) = branch_to_0();
        assert_eq!(
            run(&mut translator, (&mut core, &mut bus), 10),
            CoreState::Running
        );
        assert_eq!(translator.engine.stats.misses, 2);
    }
}
