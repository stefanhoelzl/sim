//! The processor clock and the start times of its cycles, kept across runs (core-machine.md "The run loop"): the
//! time of the CPU position and of every access of a run come from one [`TickTimes`] of the clock as delivered,
//! without 128-bit arithmetic, instead of being rebuilt per run or computed per call. A run's accesses take their
//! times from a [`RunClock`] made from them when the run starts (mmio.md "Time of an access"): its bound is
//! checked once, so an access time needs no overflow checks. The clock does not change in a run: a clock is
//! delivered only at the commit of an instant, between runs (core-machine.md "The run loop").
//!
//! The cycle times are those of the anchored clock the core's processor clock input holds: edge `k` at its exact
//! rational instant, rounded up to a whole picosecond once (the grid of [`Clock::edge_grid`]). A delivery of
//! another clock drops them ([`CpuClock::deliver`]); a delivery of the same anchored clock (an unchanged form)
//! keeps them, so [`CpuClock::time_at`] and [`CpuClock::start_run`] find no cycle times only after a change, until
//! they are made anew.

use std::num::NonZeroU64;

use sim_periph::time::Timeline;
use sim_periph::{Anchored, Clock};
use sim_types::image::RunTimes;
use sim_types::{Instant, Ticks};

use crate::wire::End;

/// The run loop's questions to the processor clock: its cycles as the anchored clock counts them (cycle `k` is
/// edge `k`, at its exact rational instant rounded up once).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cycles<'a>(pub(crate) &'a Anchored<Clock>);

impl Cycles<'_> {
    /// Whether the clock has edges after its anchor (not gated off, not stopped by its source).
    #[inline]
    pub(crate) fn runs(self) -> bool {
        self.0.runs()
    }

    /// The instant cycle `ticks` starts; `None` while stopped, below the anchor's count, and beyond representable
    /// time.
    #[inline]
    pub(crate) fn time_of(self, ticks: Ticks) -> Option<Instant> {
        let at = self.0.edge_instant(ticks.get()).ok();
        at.filter(|&t| self.runs() && t != Instant::MAX)
    }

    /// The first cycle at or after `t` (the anchor's count for an instant at or before the anchor); `None` while
    /// stopped. Saturates at [`Ticks::MAX`].
    #[inline]
    pub(crate) fn next_cycle(self, t: Instant) -> Option<Ticks> {
        if !self.runs() {
            return None;
        }
        let Some(before) = t.as_ps().checked_sub(1) else {
            return Some(Ticks::new(self.0.value_at(t)));
        };
        let n = self.0.value_at(Instant::from_ps(before));
        let at_or_after = self.0.edge_instant(n).is_ok_and(|e| e >= t);
        Some(Ticks::new(if at_or_after {
            n
        } else {
            n.saturating_add(1)
        }))
    }
}

/// The start times of the cycles from a first cycle on, as the processor clock's
/// [`Clock::edge_instant`] gives them, without 128-bit arithmetic.
///
/// The use case is the access times of a CPU run, counted in cycles from the run's first cycle. The exact
/// period is `whole + rem / num` ps, and the first cycle's exact start lies `excess / num` ps before its rounded
/// start `base`, so cycle `first + n` starts at `base + n × whole + ceil((n × rem − excess) / num)` ps (rounded up
/// to whole picoseconds as `edge_instant` rounds; the last term is 0 while `n × rem <= excess`). Valid for the
/// anchored clock it was made from.
///
/// Every term of that sum is monotone in `n`, so the 64-bit arithmetic reaches every `n` up to a last one,
/// found once when the times are made: a conversion is one compare and the arithmetic without checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TickTimes {
    first: Ticks,
    base: Instant,
    whole: u64,
    rem: u64,
    num: NonZeroU64,
    excess: u64,
    /// The last `n` the 64-bit arithmetic reaches.
    last: u64,
}

impl TickTimes {
    /// The start times of the cycles from `first` on, cycle `first` at the exact instant `exact / den` ps and every
    /// later cycle `period / den` ps after the one before, each rounded up to a whole picosecond once (as
    /// [`Clock::edge_instant`] rounds); `None` if the start of cycle `first` lies past 64 bits.
    fn of_grid(first: Ticks, exact: u128, (period, den): (NonZeroU64, NonZeroU64)) -> Option<Self> {
        let d = u128::from(den.get());
        let base = u64::try_from(exact / d + u128::from(!exact.is_multiple_of(d))).ok()?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a remainder of a division by `den`, a u64"
        )]
        let excess = ((d - exact % d) % d) as u64;
        let mut times = Self {
            first,
            base: Instant::from_ps(base),
            whole: period.get() / den,
            rem: period.get() % den,
            num: den,
            excess,
            last: 0,
        };
        times.last = times.reach();
        Some(times)
    }

    /// The instant cycle `first + n` starts: what [`Clock::edge_instant`] gives for it; `None` where the 64-bit
    /// arithmetic does not reach (then `edge_instant` decides, also about overflow).
    #[must_use]
    #[inline]
    const fn time_of(&self, n: u64) -> Option<Instant> {
        if n <= self.last {
            Some(self.time_of_reached(n))
        } else {
            None
        }
    }

    /// The time of tick `first + n` with every step checked; `None` where a step overflows.
    fn time_of_checked(&self, n: u64) -> Option<Instant> {
        self.first.get().checked_add(n)?;
        let frac = n.checked_mul(self.rem)?;
        let up = if frac <= self.excess {
            0
        } else {
            (frac - self.excess).div_ceil(self.num.get())
        };
        let ps = n
            .checked_mul(self.whole)?
            .checked_add(up)?
            .checked_add(self.base.as_ps())?;
        Some(Instant::from_ps(ps))
    }

    /// The last `n` [`TickTimes::time_of_checked`] reaches (tick `first` itself is `base`, so `n = 0` is
    /// reached): a binary search, as reaching is monotone in `n`.
    fn reach(&self) -> u64 {
        let (mut lo, mut hi) = (0, u64::MAX);
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if self.time_of_checked(mid).is_some() {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo
    }

    /// [`TickTimes::time_of_checked`] without its checks, for an `n` up to the last one it reaches: every term
    /// is monotone in `n`, so none overflows.
    #[inline]
    const fn time_of_reached(&self, n: u64) -> Instant {
        let frac = n.wrapping_mul(self.rem);
        let up = if frac <= self.excess {
            0
        } else {
            (frac - self.excess).div_ceil(self.num.get())
        };
        Instant::from_ps(
            n.wrapping_mul(self.whole)
                .wrapping_add(up)
                .wrapping_add(self.base.as_ps()),
        )
    }
}

/// The start times of the cycles of one run (mmio.md "Time of an access").
///
/// Cycle `n` of the run is tick `off + n` of
/// [`TickTimes`], for every `n` up to a bound checked once when the run starts, so the time of an access is
/// [`TickTimes::time_of`]'s arithmetic without checks (one compare against the bound). The bound is the run's
/// budget plus [`RunClock::OVERRUN`] cycles, which no block overruns its budget by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RunClock {
    times: TickTimes,
    off: u64,
    bound: u64,
}

impl RunClock {
    /// The cycles past its budget up to which a run takes its access times from the clock.
    const OVERRUN: u64 = 1 << 32;

    /// The cycle times of a run whose first cycle is tick `off` of `times`, with `budget` cycles; `None` where
    /// [`TickTimes::time_of`] does not reach the bound `budget + OVERRUN`.
    #[must_use]
    #[inline]
    fn new(times: TickTimes, off: u64, budget: u64) -> Option<Self> {
        let bound = budget.checked_add(Self::OVERRUN)?;
        (off.checked_add(bound)? <= times.last).then_some(Self { times, off, bound })
    }

    /// The instant cycle `n` of the run starts, as [`TickTimes::time_of`] gives it for tick `off + n`; `None`
    /// beyond the bound.
    #[must_use]
    #[inline]
    const fn time_of(&self, n: u64) -> Option<Instant> {
        if n <= self.bound {
            Some(self.times.time_of_reached(self.off.wrapping_add(n)))
        } else {
            None
        }
    }
}

/// The start times of the cycles of the processor clock from a first cycle on.
#[derive(Clone, Copy, Debug)]
struct CpuTimes {
    first: Ticks,
    times: TickTimes,
}

impl CpuTimes {
    /// The instant cycle `ticks` starts; `None` before `first` or where the 64-bit arithmetic does not reach.
    #[inline]
    fn time_at(&self, ticks: Ticks) -> Option<Instant> {
        self.times
            .time_of(ticks.get().checked_sub(self.first.get())?)
    }
}

/// The processor clock: the core's processor clock input, the clock it holds, and the cached cycle times of that
/// clock.
#[derive(Debug)]
pub(crate) struct CpuClock {
    /// The core's processor clock input.
    pub(crate) input: End,
    /// The clock the input holds (a copy the delivery keeps: the run loop reads it without the core); `None`
    /// before the first delivery (the input's unconnected value: stopped).
    clock: Option<Anchored<Clock>>,
    times: Option<CpuTimes>,
    /// The cycle times of the current run.
    run: Option<RunClock>,
    /// The version of `times`: a new one each time they are made anew ([`CpuClock::renew`]), from 1 on.
    version: u64,
}

/// The words of the engine's run times ([`RunTimes`]) a run writes ([`HeldTimes::run_words`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunWords {
    /// Only the per-run words: `n0`, the run's first cycle plus its budget, while the engine holds the run's cycle
    /// times already; `None` without a run clock (`ok` 0).
    Start(Option<u64>),
    /// Every word ([`CpuClock::run_times`]): the engine holds other cycle times.
    All(RunTimes),
}

/// The version of the processor clock's cycle times that an engine's run times hold (0: none), kept by the
/// executor next to its engine, so that a run writes the cycle times only when they changed.
#[derive(Debug, Default)]
pub(crate) struct HeldTimes(u64);

impl HeldTimes {
    /// The words of the engine's run times the run of `budget` cycles that `cpu` started ([`CpuClock::start_run`])
    /// writes: only `n0` while the engine holds the cycle times of the run's version (the run clock's cycle times
    /// are those of [`CpuClock`]'s, which change only with their version), every word otherwise, and `ok` 0
    /// without a [`RunClock`]. The engine writes what this returns: it then holds the run's version.
    #[inline]
    pub(crate) fn run_words(&mut self, cpu: &CpuClock, budget: u64) -> RunWords {
        if self.0 == cpu.version {
            return RunWords::Start(cpu.run.as_ref().map(|r| r.off.wrapping_add(budget)));
        }
        match cpu.run_times(budget) {
            Some(words) => {
                self.0 = cpu.version;
                RunWords::All(words)
            }
            None => RunWords::Start(None),
        }
    }
}

impl CpuClock {
    /// The processor clock of the core's input `input`, before the first delivery.
    pub(crate) const fn new(input: End) -> Self {
        Self {
            input,
            clock: None,
            times: None,
            run: None,
            version: 0,
        }
    }

    /// The clock the core's processor clock input holds, `None` before the first delivery (stopped).
    pub(crate) const fn clock(&self) -> Option<&Anchored<Clock>> {
        self.clock.as_ref()
    }

    /// The core's processor clock input holds `clock` from now on: another clock drops the cycle times (made anew
    /// from the new clock when next needed); the same clock keeps them.
    pub(crate) fn deliver(&mut self, clock: Anchored<Clock>) {
        if Some(clock) != self.clock {
            self.clock = Some(clock);
            self.times = None;
            self.run = None;
        }
    }

    /// The start of cycle `ticks` from the cached cycle times; `None` if there are none (the clock changed and
    /// nothing made them since, or it is stopped) or they do not reach `ticks`.
    #[inline]
    pub(crate) fn time_at(&self, ticks: Ticks) -> Option<Instant> {
        self.times.as_ref()?.time_at(ticks)
    }

    /// A run of `budget` cycles starts at cycle `start`: its [`RunClock`] from the cached cycle times, none without
    /// them or where they do not reach its bound; whether it has one.
    pub(crate) fn start_run(&mut self, start: Ticks, budget: u64) -> bool {
        self.run = self.times.as_ref().and_then(|times| {
            let off = start.get().checked_sub(times.first.get())?;
            RunClock::new(times.times, off, budget)
        });
        self.run.is_some()
    }

    /// The run times of the run of `budget` cycles that [`CpuClock::start_run`] started, which generated code and
    /// the slow path compute the instant of a counter formula's access from ([`RunTimes`]): `n0`, the run's first
    /// cycle plus `budget`, then the cycle times, so that the access `left` cycles before the budget ends starts at
    /// `run_time(w, n0 - left)`, the instant [`CpuClock::run_time_at`] gives; `None` without a [`RunClock`]. Their
    /// `num` is the grid's denominator, nonzero by its type ([`TickTimes::of_grid`]).
    #[inline]
    pub(crate) fn run_times(&self, budget: u64) -> Option<RunTimes> {
        let r = self.run.as_ref()?;
        let t = &r.times;
        let cycles = [t.whole, t.rem, t.excess, t.base.as_ps()];
        Some(RunTimes::of_cycles(
            r.off.wrapping_add(budget),
            t.num,
            cycles,
        ))
    }

    /// The start of the cycle `at` cycles after the run's first; `None` without a [`RunClock`] or beyond its
    /// bound.
    #[inline]
    pub(crate) fn run_time_at(&self, at: u64) -> Option<Instant> {
        self.run.as_ref()?.time_of(at)
    }

    /// Makes the cycle times those of the clock from cycle `first` on; none while it is stopped or if they cannot
    /// be made.
    #[cold]
    #[inline(never)]
    pub(crate) fn renew(&mut self, first: Ticks) {
        self.version = self.version.wrapping_add(1);
        self.times = self
            .clock
            .and_then(|clock| clock.edge_grid(first))
            .and_then(|(exact, spacing)| TickTimes::of_grid(first, exact, spacing))
            .map(|times| CpuTimes { first, times });
    }
}

#[cfg(test)]
#[path = "cpu_clock_tests.rs"]
mod tests;
