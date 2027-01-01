//! The bench board: every bench peripheral, a module each, and what they share: the window, the bench clock, and the
//! fixed clocks (specs/architecture/bench-board.md; each peripheral's registers and rules:
//! specs/architecture/bench-peripherals.md). The competitors' C model (`tools/bench/peripherals/bench_board.h`) keeps
//! the same rules; each lives at the function that keeps it, and the unit tests run its hand-worked cases.
//!
//! # A peripheral
//! Each is a [`MemoryView`] with a target of its own in the bench machine, no bytes, and one callback range over its
//! slot, [`WHOLE_SLOT`]: every access runs its callback, which takes a word access only ([`register`]), a narrower one
//! a `BusFault`, and calls the peripheral's register function with the offset in the slot. The fields are the one
//! source of truth: a read computes its value from them, and the reset values are the fields' initial values. No
//! callback, wake-up, or reaction stores a byte, so `Bus::<BenchMachine>::READS_CHANGE` stays false.
//!
//! What the C model has as `next` and `fire` is a peripheral's slot in the agenda, [`View::wake_at`], and its wake-up;
//! what one does to another is a line of its `Outputs`, a connection of the bench machine, and a reaction. `BenchFlag`
//! and `BenchPort` have neither, so their targets keep the bus's plain leaf (specs/architecture/agenda.md). `BenchDma`
//! is a master of the bus: its wake-ups make its transfers.
//!
//! # The clock
//! - **The bench grid.** Every instant a model keeps is a [`BenchCycle`], the bench cycles since reset, whose instant
//!   is its count × 6 250 ps; a model sets a slot only from one, so every instant a model wakes at is a bench edge
//!   (`on-the-bench-grid`, carried by the type). An access of the 160 MHz core is a bench edge, and
//!   [`BenchCycle::of`] takes its instant exactly; a read of `CNT` counts at the access itself. So the two agree only
//!   while the core runs on the bench clock, as every ELF that reaches a timer has it: on another core clock `CNT`
//!   counts to the access, not to the bench edge after it. A model event at a source's edge takes effect at the bench clock's
//!   first edge at or after it. A count of a clock at a bench edge is the C model's count: `sim::time`'s
//!   `edges_through` equals floor(t × p / q) at every bench instant, which `sim`'s exact-clock test checks.
//! - **The fixed clocks**, the bench clock, 32.768 kHz, 48 MHz, and 120 MHz, are `const` `Clock`s anchored at 0
//!   ([`BENCH`], [`KHZ32`], [`MHZ48`], [`MHZ120`]), never signals.
//! - **`BenchFlag` and `BenchCounter`** each hold an [`Edges`] of the bench clock from reset, which their callback
//!   asks, `edges.count(access.instant())`, before the register function. `Chip::COUNTS` lists the two counts, so an
//!   access answers from the core's cycle. The core of every kernel runs on the bench clock, one to one with the
//!   counts, so their accesses stay on the bus's quick path (specs/architecture/signals.md, "A count at an access"); on
//!   another core clock they are right and slower. `BenchFlag` keeps its flags as set or pending until a cycle
//!   (`Flags::Pending`), and `BenchCounter` its counting as held or running since a restart's cycle with the reloads a
//!   `STATUS` read returned (`Counting::Running`). Nothing of `BenchPort` depends on time, nor of a `BenchFifo` while
//!   `READY`.
//! - **The `BenchFifo`s and `BenchDma`** convert an instant into its cycle themselves, once for all the reactions and
//!   accesses of the instant ([`LastCycle`]).
//!
//! # The timers, the converter, and the clock block
//! - **A timer** keeps one `Edges` of its source from its start, so `CNT` at `t` is the count less the period's base
//!   over `PSC`+1. Its next event, the match at `CCR` or the update at `ARR`+1, is the bench edge of its tick, in its
//!   slot; the wake-up fires the events due and sets the next. A switch of the bus clock reaches a timer on it as a
//!   `Change<Digital>` (`Timer::on_bus`). `CMPOK` is the one event with no wake-up: only `SR`'s read sees it, so the
//!   timer keeps up to four instants, each the source's third edge after a compare write, computed at the write with
//!   the clock then (`FAILED_APPROACHES.md`, "A lazy value converted at read time with the current clock"), and settles
//!   them at that read. While `ENR`'s bit of a timer is clear, its `gate` input is low, and its callbacks answer 0 and
//!   act on nothing.
//! - **The converter** wakes at each conversion's end, 3 721 bench edges after its start, pushes the code, and starts
//!   the next one back to back; its input's time τ counts from `TIM0`'s start, the change of its `origin` input (mode
//!   1), or the `EN` write.
//! - **The clock block** holds the bus clock as a line, a `Digital` clock: the 48 MHz or 120 MHz source `divided` by
//!   `DIV`+1 at phase 0, so its edges are every (`DIV`+1)-th source edge from reset. Its switch is its reaction to
//!   `TIM3`'s update.
//! - **A UART** holds a transmitter, which puts each frame onto its line as one signal and wakes at its end, and the
//!   decoder of its receive line ([`uart::Receiver`]), which wakes at each byte's stop sample. Their lines go through
//!   port A of [`crate::gpio`] and the bench machine's nets.
//! - **The events:** the models count each kind as the C model's `bench_board_events` does ([`BoardEvents`]).
//!
//! The window is Device memory in the default memory map, so the core refuses an unaligned access as UNALIGNED before
//! the bus; a narrower aligned one reaches the peripheral and faults there. An offset in an empty slot is no target's,
//! so the route answers it with a bus fault.
//!
//! # The `BenchFifo`s, the counters' wraps, and `BenchDma`
//! `BenchDma` ([`dma`], [`dma_2d`]) takes its requests by lines, never by another model's state: a `BenchFifo` drives
//! two levels, a `BenchCounter` a pulse per wrap, and `BenchDma` tells each counter whether a channel listens. Each
//! operation of a `BenchFifo` ends in the one function that sets its lines and its slot (`Fifos::update`).
//!
//! What a model keeps so as not to compute it again, the cycle of the last instant and the cycle before which no item
//! arrives, is no state ([`Kept`]): two machines that differ in it are equal.
//!
//! # Performance
//! What is built into the word accesses is chosen by `./x bench`: a callback that the compiler calls instead brings a
//! frame that every access pays. `BenchFlag`'s and `BenchCounter`'s reads and `BenchFlag`'s write are
//! `#[inline(always)]`, at the view or at the target or both, each with its measurement; the other callbacks are built
//! in, or cost nothing called, without an attribute.
//!
//! # Tests
//! - **The hand-worked cases:** a module of `board/tests/` per peripheral, each case a unit test through a
//!   `Bus<BenchMachine>` that wakes to each row's instant before its access, as `TrackedBus::wake` does; those of the
//!   window in `board/tests.rs`. "time backwards" has no bus form, since sim's time never runs back.
//! - **The order-free rules:** each case on `BenchMachine` and on a test board of the same state, targets, and models
//!   with the connections in the reverse order (`Swapped`), every read equal.
//! - **The narrow accesses and the empty slots:** each a bus fault that changes nothing; the port alone answers a
//!   narrow read.
//! - **No allocation:** a small Thumb program on a `CortexM<BenchMachine>` that does each `sigbench` kernel's work in a
//!   loop, run once to warm, then counted at 0. The benchmark binary can't count: it doesn't link the counting
//!   allocator.
//!
//! # Invariants not enforced by types
//! - **`reactions-are-local`** (specs/architecture/signals.md, "Invariants not enforced by types"), at the two
//!   consumers that take two changes in one wave (specs/architecture/bench-board.md, "Two changes in one wave").
//!   Exit: a breach makes a wave's result depend on the list's order. Tests: each rule's case on `Swapped`.
//! - **`wake-not-before-now`** (specs/architecture/agenda.md, "Invariants not enforced by types"): a callback's
//!   start, compare, or conversion sets its slot after the callback's instant, since each falls a bench edge or more
//!   after it; a trigger's reaction sets its slot at its instant. A list's start in `BenchDma`'s callback sets it at
//!   the callback's own instant, as a master's may. Exit: sim's debug assertion in the leaf after each callback.
//! - **`steps-end`** (specs/architecture/masters.md, "Invariants not enforced by types"): `BenchDma`'s bound is that a
//!   block has at least one beat, 4 cycles after its load, so in one wake-up each channel moves at most one beat and
//!   loads at most one descriptor, also where a list loops, and the 2D unit makes at most one pixel. Exit: a hang at
//!   one instant. Tests: `a_list_of_one_descriptor_that_names_itself`, `a_block_s_number_past_8_bits`.
//! - **`reactions-are-local`** at `BenchDma` too: a wave can bring it several requests. Each channel has one `REQ`,
//!   so two lines never meet in one channel, and arming the slot takes the earlier of two instants. Tests: every
//!   hand-worked case of the DMA on `Swapped`, but those of a refusal by a target's state, which run on `Refusing`.
//! - **The loops settle** (specs/architecture/signals.md, "Limits"): `BenchDma` drives `LISTENS` into a counter, whose
//!   `WRAP` comes back, and the `BenchFifo`s drive each other by `SENDS`. The reaction to `LISTENS` moves only the
//!   counter's slot, the reactions to a request set no output, and the reaction to `SENDS` sets request lines and a
//!   slot and never pulses `SENDS`. Exit: a wave that never ends, a hang at one instant. Tests: the traces, all lines
//!   at once.
//!
//! The type [`BenchCycle`] carries `on-the-bench-grid`, and an access's instant comes in order by `changes-in-order`
//! (specs/architecture/signals.md, "Invariants not enforced by types"); the models add no debug assertion of their
//! own.
//!
//! # Decisions
//! - Every register a callback, the fields the one source of truth, in place of mirror bytes. Why: mirror bytes turned
//!   `READS_CHANGE` on for the machine, changing `membench`'s generated code, wrote each fact twice, and left the reset
//!   bytes out of the view.
//! - The fixed clocks as `const`s, not signals. Why: they never change, and 12 connections more would carry nothing.
//! - The cycle only where time acts. Why: an unused argument of `BenchFifo`'s and `BenchPort`'s functions would be
//!   dead weight.
//! - The count asked once in the view's callback, not in the register functions. Why: the compiler then drops the call
//!   for a count that isn't one to one with the core's clock, which the bus's quick path has excluded; asked in
//!   `BenchFlag`'s functions, out of the callback's line, the call stays and brings a frame (`membench-registers`' mix
//!   +32 % in place of +8 %, `./x bench`).
//! - An `Edges` each in `BenchFlag` and `BenchCounter`. Why: a peripheral's clock is its own, and the two list their
//!   counts apart.
//!
//! [`Edges`]: sim::signal::Edges
//! [`MemoryView`]: sim::memory::MemoryView
//! [`View::wake_at`]: sim::memory::View::wake_at

pub(crate) mod clock_block;
mod converter;
pub(crate) mod counter;
pub(crate) mod dma;
mod dma_2d;
pub(crate) mod fifo;
mod flag;
mod port;
#[cfg(test)]
mod tests;
pub(crate) mod timer;
pub(crate) mod uart;

use core::num::NonZeroU64;

use sim::memory::{Access, BusFault, CallbackRange, Width};
use sim::signal::{Digital, Level, Outputs};
use sim::time::{Clock, CycleAt, Freq, Instant};

pub(crate) use clock_block::ClockBlock;
pub(crate) use converter::Converter;
pub(crate) use counter::BenchCounter;
pub(crate) use dma::BenchDma;
pub(crate) use fifo::{FifoEnd, Fifos};
pub(crate) use flag::BenchFlag;
pub(crate) use port::BenchPort;
pub(crate) use timer::Timer;
pub(crate) use uart::Uart;

/// The bench window's base, the fixed base of every platform, which `bench/firmware/common/bench_regs.h` names too.
pub(crate) const BENCH_PERIPHERALS: u32 = 0x4040_0000;
/// The bytes of a slot.
const SLOT: u32 = 0x1000;
// The peripherals' slots, offsets from the base (specs/architecture/bench-board.md, "Concepts").
pub(crate) const FLAG: u32 = 0x0000;
pub(crate) const COUNTER: [u32; 3] = [0x1000, 0xD000, 0xE000];
pub(crate) const FIFO: [u32; 2] = [0x2000, 0xC000];
pub(crate) const PORT: [u32; 2] = [0x3000, 0x4000];
pub(crate) const TIM: [u32; 4] = [0x5000, 0x6000, 0x7000, 0x8000];
pub(crate) const ADC: u32 = 0x9000;
pub(crate) const CLK: u32 = 0xA000;
pub(crate) const DMA: u32 = 0xB000;
pub(crate) const UART: [u32; 2] = [0xF000, 0x1_0000];
/// Port A of the bench GPIO ([`crate::gpio`]), whose pins the UARTs' lines go through.
pub(crate) const PORTA: u32 = 0x1_1000;
/// The slots that hold a peripheral, from the first on; the window's 32 end with empty ones.
pub(crate) const FILLED_SLOTS: u32 = 18;

/// The callback ranges of every bench peripheral: one over its slot, both ways.
const WHOLE_SLOT: &[CallbackRange] = &[CallbackRange {
    start: 0,
    end: SLOT,
    read: true,
    write: true,
}];

/// The bench clock, the test machines' core clock of 160 MHz ([`crate::cpu_only`]), anchored at reset: an edge every
/// 6 250 ps.
pub(crate) const BENCH: Clock = Clock::new(crate::cpu_only::CLOCK, Instant::from_ps(0));
/// The slow clock, 32.768 kHz, anchored at reset.
// compile-time: 32.768 kHz is in 1 Hz to 10^12 Hz.
const KHZ32: Clock = match Freq::from_hz(32_768) {
    Ok(freq) => Clock::new(freq, Instant::from_ps(0)),
    Err(_) => panic!("32.768 kHz is a frequency"),
};
/// The 48 MHz clock, anchored at reset: the bus clock's source at reset.
// compile-time: 48 MHz is in 1 Hz to 10^12 Hz.
const MHZ48: Clock = match Freq::from_hz(48_000_000) {
    Ok(freq) => Clock::new(freq, Instant::from_ps(0)),
    Err(_) => panic!("48 MHz is a frequency"),
};
/// The 120 MHz clock, anchored at reset.
// compile-time: 120 MHz is in 1 Hz to 10^12 Hz.
const MHZ120: Clock = match Freq::from_hz(120_000_000) {
    Ok(freq) => Clock::new(freq, Instant::from_ps(0)),
    Err(_) => panic!("120 MHz is a frequency"),
};

/// A cycle of the bench clock, counted from reset: the instant of every event and access of the bench models.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct BenchCycle(u64);

impl BenchCycle {
    /// The cycle of no event: later than every instant's.
    pub(crate) const NEVER: Self = Self(u64::MAX);

    /// The cycle `n`: a count of [`BENCH`]'s edges from reset.
    pub(crate) const fn new(n: u64) -> Self {
        Self(n)
    }

    /// The bench clock's first edge at or after `t`: an access of the 160 MHz core, which falls on one, exactly; a
    /// source's edge, the edge its event takes effect at.
    pub(crate) fn of(t: Instant) -> Self {
        Self(BENCH.first_at_or_after(t).get())
    }

    /// The instant of the edge; the last instant past the range.
    pub(crate) fn instant(self) -> Instant {
        BENCH.edge(CycleAt::new(self.0)).unwrap_or(Instant::MAX)
    }

    /// A trigger at the edge: high for the bench cycle it starts.
    fn trigger(self) -> Digital {
        Digital::pulse(BENCH, CycleAt::new(self.0))
    }

    /// The slot of an event at the cycle: none for [`Self::NEVER`].
    pub(crate) fn slot(self) -> Option<Instant> {
        (self != Self::NEVER).then(|| self.instant())
    }

    /// The clock whose edge k lies k times `n` cycles after this one.
    fn every(self, n: NonZeroU64) -> Clock {
        BENCH.divided(n, CycleAt::new(self.0))
    }

    /// The cycles since reset.
    pub(crate) const fn get(self) -> u64 {
        self.0
    }

    /// The cycle `n` cycles later.
    pub(crate) const fn after(self, n: u64) -> Self {
        Self(self.0.saturating_add(n))
    }
}

/// What a model keeps only so as not to compute it again: it follows from the model's state or from an operation's
/// instant, so it is no state, and any two are equal.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Kept<T>(T);

impl<T> PartialEq for Kept<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T> Eq for Kept<T> {}

/// The cycle of the last instant asked for: the reactions and the accesses of one instant convert it once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LastCycle(Kept<(Instant, BenchCycle)>);

impl LastCycle {
    /// [`BenchCycle::of`] `at`.
    pub(crate) fn of(&mut self, at: Instant) -> BenchCycle {
        // #[gamma::skip(cond.always_true, reason = "a shortcut: the cycle of the same instant is the same, computed again")]
        if self.0.0.0 != at {
            self.0.0 = (at, BenchCycle::of(at));
        }
        self.0.0.1
    }
}

/// Brings line `line` of `outs` to `high`; a line that is there already isn't set, so that nothing is delivered.
pub(crate) fn drive<const N: usize>(outs: &mut Outputs<Digital, N>, line: usize, high: bool) {
    let level = Digital::hold(Level::from(high));
    // #[gamma::skip(cond.always_true, reason = "a shortcut: an input takes no value that it holds, so a line set to its level delivers nothing")]
    if outs.values()[line] != level {
        outs.set(line, level);
    }
}

/// The register of a word access, its offset in the slot; a byte or a halfword is a bus fault.
fn register(access: &Access) -> Result<u32, BusFault> {
    if access.width() == Width::W32 {
        Ok(access.offset())
    } else {
        Err(BusFault::new())
    }
}

/// The bench peripherals but for the port, each reset to its default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Board {
    pub(crate) flag: BenchFlag,
    pub(crate) counter: [BenchCounter; 3],
    /// The two `BenchFifo`s, on one wire.
    pub(crate) fifo: Fifos,
    pub(crate) port: [BenchPort; 2],
    /// `TIM0` to `TIM3`.
    pub(crate) tim: [Timer; 4],
    /// The converter.
    pub(crate) adc: Converter,
    /// The clock block.
    pub(crate) clk: ClockBlock,
    /// `BenchDma`, its channels and its 2D unit.
    pub(crate) dma: BenchDma,
    /// `UART0` and `UART1`.
    pub(crate) uart: [Uart; 2],
}

/// The events that the bench peripherals counted since reset (specs/architecture/bench-board.md, "Events").
///
/// Each kind as the C model's `bench_board_events` counts it: each timer's updates (not a forced one), its matches, and
/// its captures, the converter's codes into its ring, the clock block's switches, and the bytes that each UART received
/// into its FIFO.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoardEvents {
    /// The updates of `TIM0` to `TIM3`.
    pub wraps: [u64; 4],
    /// Their matches.
    pub matches: [u64; 4],
    /// Their captures into their FIFOs.
    pub captures: [u64; 4],
    /// The converter's codes into its ring.
    pub codes: u64,
    /// The clock block's switches.
    pub switches: u64,
    /// The bytes received by `UART0` and `UART1`.
    pub bytes: [u64; 2],
}

impl BoardEvents {
    /// The counts in the C model's order of its kinds: the wraps, the matches, the captures, the codes, the
    /// switches, the bytes.
    #[must_use]
    pub fn kinds(&self) -> [u64; 16] {
        // #[gamma::skip(literal.int_increment, reason = "every entry is written after")]
        let mut kinds = [0; 16];
        kinds[..4].copy_from_slice(&self.wraps);
        kinds[4..8].copy_from_slice(&self.matches);
        kinds[8..12].copy_from_slice(&self.captures);
        kinds[12] = self.codes;
        kinds[13] = self.switches;
        kinds[14..].copy_from_slice(&self.bytes);
        kinds
    }
}

/// What `BenchDma` and the `BenchFifo`s counted (specs/architecture/bench-board.md, "Events").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaEvents {
    /// The beats of each channel.
    pub beats: [u64; 8],
    /// The bytes of all beats, a beat's `SIZE` once.
    pub beat_bytes: u64,
    /// The 2D unit's pixels.
    pub pixels: u64,
    /// The bytes of their output.
    pub pixel_bytes: u64,
    /// The blocks that ended with `DONE`.
    pub blocks: u64,
    /// The halves of blocks.
    pub halves: u64,
    /// The beats at `MARK`.
    pub marks: u64,
    /// The idle events of both `BenchFifo`s.
    pub idles: u64,
}

impl DmaEvents {
    /// The counts in the C model's order of its kinds from `BENCH_BOARD_BEATS` on: the beats of all channels, their
    /// bytes, the pixels, their bytes, the blocks, the halves, the marks, the idle events, each channel's beats.
    #[must_use]
    pub fn kinds(&self) -> [u64; 16] {
        // #[gamma::skip(literal.int_increment, reason = "every entry is written after")]
        let mut kinds = [0; 16];
        kinds[..8].copy_from_slice(&[
            self.beats.iter().sum(),
            self.beat_bytes,
            self.pixels,
            self.pixel_bytes,
            self.blocks,
            self.halves,
            self.marks,
            self.idles,
        ]);
        kinds[8..].copy_from_slice(&self.beats);
        kinds
    }
}

impl Board {
    /// The events of `BenchDma` and the `BenchFifo`s up to `at`.
    pub(crate) fn dma_events(&self, at: Instant) -> DmaEvents {
        DmaEvents {
            idles: self.fifo.idles(at),
            ..self.dma.events()
        }
    }

    /// The events since reset.
    pub(crate) fn events(&self) -> BoardEvents {
        let mut events = BoardEvents {
            codes: self.adc.codes(),
            switches: self.clk.switches(),
            bytes: self.uart.each_ref().map(Uart::bytes),
            ..BoardEvents::default()
        };
        for (n, timer) in self.tim.iter().enumerate() {
            (events.wraps[n], events.matches[n], events.captures[n]) = timer.events();
        }
        events
    }
}
