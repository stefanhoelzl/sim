//! sigbench's bench blocks (specs/architecture/bench-board.md, "`sigbench`'s bench blocks"): four timers, a converter,
//! and a clock block, each a model with a 4 KB target at its offset from [`SIG_PERIPHERALS`], tied by the chip's
//! connections. Their rules are that section's, the C model's (`tools/bench/peripherals/sig_peripherals.c`); each lives
//! at the function that keeps it.
//!
//! # The models
//! - **The bench grid.** Every instant a model keeps is a [`BenchCycle`], the bench cycles since reset, whose instant
//!   is its count × 6 250 ps; a model sets a slot only from one, so every instant a model wakes at is a bench edge
//!   (`on-the-bench-grid`, carried by the type). An access of the 160 MHz core is a bench edge, and
//!   [`BenchCycle::of`] takes its instant exactly; a read of `CNT` counts at the access itself. So the two agree only
//!   while the core runs on the bench clock, as every ELF that reaches a timer has it: on another core clock `CNT`
//!   counts to the access, not to the bench edge after it. A model event at a source's edge takes effect at the bench clock's
//!   first edge at or after it. A count of a clock at a bench edge is the C model's count: `sim::time`'s
//!   `edges_through` equals floor(t × p / q) at every bench instant, which `sim`'s exact-clock test checks.
//! - **The fixed clocks**, the bench clock, 32.768 kHz, 48 MHz, and 120 MHz, are `const` `Clock`s anchored at 0 in
//!   `sig` ([`BENCH`], [`KHZ32`], [`MHZ48`], [`MHZ120`]), never signals.
//! - **A timer** keeps one `Edges` of its source from its start, so `CNT` at `t` is the count less the period's base
//!   over `PSC`+1. Its next event, the match at `CCR` or the update at `ARR`+1, is the bench edge of its tick, in its
//!   slot; the wake-up fires the events due and sets the next. A switch of the bus clock reaches a timer on it as a
//!   `Change<Clock>` (`Timer::on_bus`). `CMPOK` is the one event with no wake-up: only `SR`'s read sees it, so the
//!   timer keeps up to four instants, each the source's third edge after a compare write, computed at the write with
//!   the clock then (`FAILED_APPROACHES.md`, "A lazy value converted at read time with the current clock"), and
//!   settles them at that read.
//! - **The converter** wakes at each conversion's end, 3 721 bench edges after its start, pushes the code, and starts
//!   the next one back to back; its input's time τ counts from `TIM0`'s start, the change of its `origin` input (mode
//!   1), or the `EN` write.
//! - **The clock block** holds the bus clock as an `Output<Clock>`: the 48 MHz or 120 MHz source `divided` by `DIV`+1
//!   at phase 0, so its edges are every (`DIV`+1)-th source edge from reset. Its switch is its reaction to `TIM3`'s
//!   update.
//! - **The events:** the models count each kind as `sp_events` counts them ([`SigEvents`]).
//!
//! # The registers
//! Every register is a callback, both ways: each `sig` target's view backs no bytes and has one callback range over
//! its 4 KB. The model's fields are the one source of truth: a read computes its value from them at its instant, and
//! the reset values are the fields' initial values. No wake-up or reaction stores a byte, so none answers a recorded
//! change for the core to test, and `Bus::<BenchMachine>::READS_CHANGE` stays false. While `ENR`'s bit of a timer is
//! clear, its `gate` input is low, and its callbacks answer 0 and act on nothing. A byte or a halfword access is a bus
//! fault, as `membench`'s blocks answer and as QEMU's device takes only words.
//!
//! # Tests
//! - **The hand-worked cases:** each a unit test in `sig/tests.rs` through a `Bus<BenchMachine>` that wakes to each
//!   row's instant before its access, as `Core::wake` does. "time backwards" has no bus form, since sim's time never
//!   runs back; "the removed blocks" is the route's bus fault.
//! - **The order-free rules:** each case on `BenchMachine` and on a test chip of the same state, targets, and models
//!   with the connections in the reverse order (`Swapped`), every read equal.
//! - **The narrow accesses:** a byte and a halfword read and write at each block, each a bus fault.
//! - **No allocation:** a small Thumb program on a `CortexM<BenchMachine>` that does each kernel's work in a loop, run
//!   once to warm, then counted at 0. The benchmark binary can't count: it doesn't link the counting allocator.
//!
//! # Invariants not enforced by types
//! - **`reactions-are-local`** (specs/architecture/signals.md, "Invariants not enforced by types"), at the two
//!   consumers that take two changes in one wave (specs/architecture/bench-board.md, "Two changes in one wave").
//!   Exit: a breach makes a wave's result depend on the list's order. Tests: each rule's case on `Swapped`.
//! - **`wake-not-before-now`** (specs/architecture/agenda.md, "Invariants not enforced by types"): a callback's start,
//!   compare, or conversion sets its slot after the callback's instant, since each falls a bench edge or more after
//!   it; a trigger's reaction sets its slot at its instant. Exit: sim's debug assertion in the leaf after each
//!   callback.
//!
//! The type [`BenchCycle`] carries `on-the-bench-grid`, and an access's instant comes in order by `changes-in-order`
//! (specs/architecture/signals.md, "Invariants not enforced by types"); the models add no debug assertion of their
//! own.
//!
//! # Decisions
//! - Every register a callback, the fields the one source of truth, in place of mirror bytes. Why: mirror bytes turned
//!   `READS_CHANGE` on for the shared machine, changing `membench`'s generated code, wrote each fact twice, and left
//!   the reset bytes out of the view.
//! - The fixed clocks as `const`s of `sig`, not signals. Why: they never change, and 12 connections more would carry
//!   nothing.

mod clock_block;
mod converter;
#[cfg(test)]
mod tests;
mod timer;

use sim::memory::{Access, BusFault, Width};
use sim::time::{Clock, CycleAt, Freq, Instant};

pub(crate) use clock_block::ClockBlock;
pub(crate) use converter::Converter;
pub(crate) use timer::Timer;

/// The blocks' fixed base, slot 5 of the bench window, which `bench/firmware/sigbench/sig_regs.h` names too.
pub(crate) const SIG_PERIPHERALS: u32 = 0x4040_5000;
/// The timers' offsets from the base, `TIM0` to `TIM3`.
pub(crate) const TIM: [u32; 4] = [0x0000, 0x1000, 0x2000, 0x3000];
/// The converter's offset.
pub(crate) const ADC: u32 = 0x4000;
/// The clock block's offset.
pub(crate) const CLK: u32 = 0x5000;
/// The bytes of a block.
const BLOCK: u32 = 0x1000;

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

    /// The cycles since reset.
    pub(crate) const fn get(self) -> u64 {
        self.0
    }

    /// The cycle `n` cycles later.
    pub(crate) const fn after(self, n: u64) -> Self {
        Self(self.0.saturating_add(n))
    }
}

/// The register of a word access in its block, its offset; a byte or a halfword is a bus fault.
fn register(access: &Access) -> Result<u32, BusFault> {
    if access.width() == Width::W32 {
        Ok(access.offset())
    } else {
        Err(BusFault::new())
    }
}

/// The six blocks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SigPeripherals {
    /// `TIM0` to `TIM3`.
    pub(crate) tim: [Timer; 4],
    /// The converter.
    pub(crate) adc: Converter,
    /// The clock block.
    pub(crate) clk: ClockBlock,
}

/// The events sigbench's bench models counted since reset (specs/architecture/bench-board.md, "Events").
///
/// Each kind as the C model's `sp_events` counts it: each timer's updates (not a forced one), its matches, and its
/// captures, the converter's codes into its ring, and the clock block's switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SigEvents {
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
}

impl SigEvents {
    /// The counts in the C model's order of `sp_events`' kinds: the wraps, the matches, the captures, the codes, the
    /// switches.
    #[must_use]
    pub fn kinds(&self) -> [u64; 14] {
        // #[gamma::skip(literal.int_increment, reason = "every entry is written after")]
        let mut kinds = [0; 14];
        kinds[..4].copy_from_slice(&self.wraps);
        kinds[4..8].copy_from_slice(&self.matches);
        kinds[8..12].copy_from_slice(&self.captures);
        kinds[12] = self.codes;
        kinds[13] = self.switches;
        kinds
    }
}

impl SigPeripherals {
    /// The events since reset.
    pub(crate) fn events(&self) -> SigEvents {
        let mut events = SigEvents {
            codes: self.adc.codes(),
            switches: self.clk.switches(),
            ..SigEvents::default()
        };
        for (n, timer) in self.tim.iter().enumerate() {
            (events.wraps[n], events.matches[n], events.captures[n]) = timer.events();
        }
        events
    }
}
