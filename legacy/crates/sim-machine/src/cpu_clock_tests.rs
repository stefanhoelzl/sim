use super::*;
use crate::test_clocks::{driven, from_zero, stopped};
use proptest::prelude::*;
use sim_periph::Freq;
use sim_time::Ratio;

/// Picoseconds per second.
const PS_PER_S: u128 = 1_000_000_000_000;

fn mhz(n: u64) -> Option<Freq> {
    Freq::hz(n * 1_000_000).ok()
}

/// The grid of a clock of `num / den` Hz whose edge 0 is at `t0` ps.
fn grid(num: u64, den: u64, t0: u64) -> Ratio {
    let (num, den) = (u128::from(num), u128::from(den));
    Ratio::new(u128::from(t0) * num, PS_PER_S * den, num).unwrap()
}

/// The spacing `(period, den)` of a grid, both nonzero.
fn spacing(period: u64, den: u64) -> (NonZeroU64, NonZeroU64) {
    (
        NonZeroU64::new(period).unwrap(),
        NonZeroU64::new(den).unwrap(),
    )
}

/// The cycle times of `grid` from cycle `first`, which is edge `j`.
fn times_of(grid: Ratio, first: u64, j: u64) -> TickTimes {
    TickTimes::of_grid(
        Ticks::new(first),
        grid.edge_exact(j).unwrap(),
        grid.spacing(),
    )
    .unwrap()
}

/// The clocks of the grid tests: whole and fractional periods in picoseconds (48 MHz = 20 833.3.. ps, a fractional
/// PLL value, 32.768 kHz = 30 517 578.125 ps), with edge 0 at the reset instant and at odd instants.
fn grids() -> impl Iterator<Item = Ratio> {
    let freqs = [
        (48_000_000, 1),
        (160_000_000, 1),
        (3_000_000, 1),
        (32_768, 1),
        (4_000_000, 1),
        (1_310_719_999, 8_192),
    ];
    freqs.into_iter().flat_map(|(num, den)| {
        [0, 300_000_123, 700_000_001]
            .into_iter()
            .map(move |t0| grid(num, den, t0))
    })
}

#[test]
fn cycle_times_need_a_start_within_64_bits() {
    let past = u128::from(u64::MAX) + 1;
    assert_eq!(
        TickTimes::of_grid(Ticks::ZERO, past, spacing(1, 1)),
        None,
        "past 64-bit picoseconds"
    );
    let times = TickTimes::of_grid(Ticks::new(3), 7, spacing(5, 2)).unwrap();
    assert_eq!(
        (times.time_of(0), times.time_of(1)),
        (Some(Instant::from_ps(4)), Some(Instant::from_ps(6)))
    );
}

#[test]
fn cycle_times_are_the_edges_of_every_grid() {
    let ns = || (0..64).chain([1_000, 48_000, 3_000_001, 123_456_789]);
    for g in grids() {
        for j in [0, 1, 2, 47, 8_191, 3_000_001] {
            let times = times_of(g, 1_000 + j, j);
            for n in ns() {
                assert_eq!(times.time_of(n), g.edge_instant(j + n), "{g:?} j {j} n {n}");
            }
        }
    }
}

#[test]
fn cycle_times_leave_what_64_bits_do_not_reach_to_the_clock() {
    let fast = times_of(grid(48_000_000, 1, 0), 5, 5);
    assert_eq!(fast.time_of(u64::MAX - 5), None, "the period's remainder");
    assert_eq!(fast.time_of(u64::MAX - 4), None, "no such cycle");
    let whole = times_of(grid(4_000_000, 1, 0), 0, 0);
    assert_eq!(
        whole.time_of(u64::MAX / 250_000 + 1),
        None,
        "the whole periods"
    );
    // A period of 1 ps plus 1 / num: the rounding up of the last cycle passes the 64 bits.
    let sub_ps = times_of(grid(999_999_999_999, 1, 0), 0, 0);
    assert_eq!(sub_ps.time_of(u64::MAX), None, "the rounding");
    let late =
        TickTimes::of_grid(Ticks::ZERO, u128::from(u64::MAX - 10), spacing(250_000, 1)).unwrap();
    assert_eq!(late.time_of(1), None, "beyond Instant");
    let end = TickTimes::of_grid(Ticks::new(u64::MAX - 10), 0, spacing(250_000, 1)).unwrap();
    assert_eq!(
        end.time_of(10),
        Some(Instant::from_ps(2_500_000)),
        "the last cycle"
    );
    assert_eq!(end.time_of(11), None, "no such cycle");
}

/// The run clock of a run from edge `j + off` of `grid` with `budget` gives its edges up to its bound, no further.
#[track_caller]
fn assert_run_clock(grid: Ratio, j: u64, off: u64, budget: u64) {
    let run = RunClock::new(times_of(grid, j, j), off, budget).unwrap();
    let bound = budget + RunClock::OVERRUN;
    for n in (0..64).chain([1_000, 3_000_001, bound - 1, bound]) {
        let exact = grid.edge_instant(j + off + n);
        assert_eq!(run.time_of(n), exact, "{grid:?} j {j} off {off} n {n}");
    }
    assert_eq!(run.time_of(bound + 1), None, "beyond the bound");
    assert_eq!(run.time_of(u64::MAX), None, "beyond the bound");
}

#[test]
fn run_clocks_give_the_cycle_times_up_to_their_bound() {
    for g in grids() {
        assert_run_clock(g, 0, 0, 0);
        assert_run_clock(g, 1, 3, 1_000);
        assert_run_clock(g, 8_191, 1_000_003, 48);
    }
}

#[test]
fn a_run_clock_is_refused_exactly_where_the_cycle_times_do_not_reach_its_bound() {
    // 4 MHz from 0 ps: 250 000 ps per cycle, cycle n at n × 250 000 ps; the last cycle that fits is
    // u64::MAX / 250 000.
    let whole = TickTimes::of_grid(Ticks::ZERO, 0, spacing(250_000, 1)).unwrap();
    let last = u64::MAX / 250_000;
    let off = last - RunClock::OVERRUN;
    let run = RunClock::new(whole, off, 0).unwrap();
    assert_eq!(
        run.time_of(RunClock::OVERRUN),
        Some(Instant::from_ps(last * 250_000)),
        "the bound is the last reachable cycle"
    );
    assert_eq!(RunClock::new(whole, off, 1), None, "one cycle further");
    assert_eq!(RunClock::new(whole, off + 1, 0), None, "one cycle later");
    assert_eq!(
        RunClock::new(whole, 0, u64::MAX),
        None,
        "the bound overflows"
    );
    assert_eq!(
        RunClock::new(whole, u64::MAX, 0),
        None,
        "the cycle overflows"
    );
    // 48 MHz: the period's remainder (20 833⅓ ps) limits the reach before the whole periods do.
    let frac = TickTimes::of_grid(Ticks::new(5), 5 * 62_500, spacing(62_500, 3)).unwrap();
    for (off, budget) in [
        (0, 0),
        (u64::MAX / 4, 0),
        (0, u64::MAX / 4),
        (u64::MAX - (1 << 33), 0),
    ] {
        let reach = off
            .checked_add(budget)
            .and_then(|n| n.checked_add(RunClock::OVERRUN))
            .and_then(|n| frac.time_of(n));
        assert_eq!(
            RunClock::new(frac, off, budget).is_some(),
            reach.is_some(),
            "off {off} budget {budget}"
        );
    }
}

/// A 48 MHz clock from 0 ps, cycle 0: 62 500 / 3 ps per cycle, with the last cycle the 64-bit cycle times from
/// cycle 0 reach.
fn mhz48() -> (Anchored<Clock>, u64) {
    let clock = from_zero(mhz(48));
    let (exact, spacing) = clock.edge_grid(Ticks::ZERO).unwrap();
    let times = TickTimes::of_grid(Ticks::ZERO, exact, spacing).unwrap();
    (clock, times.last)
}

fn cpu(clock: Anchored<Clock>) -> CpuClock {
    let mut cpu = CpuClock::new((0, 0));
    cpu.deliver(clock);
    cpu
}

/// The start of cycle `n` of `clock`, as the run loop asks the clock itself.
fn edge(clock: &Anchored<Clock>, n: u64) -> Option<Instant> {
    Cycles(clock).time_of(Ticks::new(n))
}

fn ps(t: u64) -> Instant {
    Instant::from_ps(t)
}

/// The first cycle at or after `t` of `clock`.
fn next(clock: &Anchored<Clock>, t: u64) -> Option<u64> {
    Cycles(clock).next_cycle(ps(t)).map(Ticks::get)
}

/// 48 MHz from 0 ps: cycle `k` starts at `ceil(k × 62 500 / 3)` ps, so cycle 1 at 20 834 ps (exactly
/// 20 833.33), cycle 3 at 62 500 ps (on the grid), cycle 4 at 83 334 ps.
#[test]
fn cycle_starts_are_the_exact_edges_rounded_up_once() {
    let clock = from_zero(mhz(48));
    let starts = [0, 1, 3, 4].map(|k| edge(&clock, k).map(Instant::as_ps));
    assert_eq!(starts, [Some(0), Some(20_834), Some(62_500), Some(83_334)]);
    let cases = [
        (0, 0, "t = 0: the anchor's cycle"),
        (1, 1, "one ps after the anchor's edge"),
        (20_833, 1, "before the rounded start of cycle 1"),
        (20_834, 1, "on the rounded start of cycle 1"),
        (20_835, 2, "one ps after it"),
        (62_500, 3, "on an edge of the grid"),
        (62_501, 4, "one ps after it"),
    ];
    for (t, cycle, what) in cases {
        assert_eq!(next(&clock, t), Some(cycle), "{what}");
    }
}

/// A clock anchored later: an instant before the anchor gives the anchor's count; a cycle below the anchor's
/// count has no start. 48 MHz from 0, then 4 MHz (250 000 ps per cycle) from cycle 3 at 62 500 ps.
#[test]
fn before_the_anchor_the_next_cycle_is_the_anchors_count() {
    let later = driven(&stopped(), mhz(1), ps(1_000_000));
    assert_eq!(next(&later, 0), Some(0), "before the anchor");
    assert_eq!(next(&later, 1_000_000), Some(0), "at the anchor");
    assert_eq!(edge(&later, 1), Some(ps(2_000_000)));
    let slower = driven(&from_zero(mhz(48)), mhz(4), ps(62_500));
    assert_eq!(edge(&slower, 2), None, "below the anchor's count");
    assert_eq!(edge(&slower, 3), Some(ps(62_500)), "the anchor's cycle");
    assert_eq!(edge(&slower, 4), Some(ps(312_500)));
    assert_eq!(next(&slower, 10), Some(3), "before the anchor");
    assert_eq!(next(&slower, 62_501), Some(4));
}

/// A stopped clock and a clock gated off have no cycles; at the end of time, the next cycle is the first one past
/// it, which has no start (1 MHz: cycle 18 446 744 073 709 starts at 18 446 744 073 709 000 000 ps, the next one
/// after `Instant::MAX`).
#[test]
fn a_stopped_clock_has_no_cycles_and_the_last_cycle_is_the_last_start_in_time() {
    for clock in [stopped(), driven(&from_zero(mhz(1)), None, ps(5))] {
        assert_eq!(next(&clock, 0), None);
        assert_eq!(edge(&clock, 0), None);
    }
    let clock = from_zero(mhz(1));
    let last = 18_446_744_073_709;
    assert_eq!(edge(&clock, last), Some(ps(18_446_744_073_709_000_000)));
    assert_eq!(edge(&clock, last + 1), None, "beyond representable time");
    assert_eq!(next(&clock, u64::MAX), Some(last + 1));
    assert_eq!(edge(&clock, u64::MAX), None);
}

#[test]
fn a_run_has_a_run_clock_exactly_where_the_cycle_times_reach_its_bound() {
    let (clock, last) = mhz48();
    let mut cpu = cpu(clock);
    assert!(!cpu.start_run(Ticks::ZERO, 0), "no cycle times");
    cpu.renew(Ticks::ZERO);
    let start = last - RunClock::OVERRUN;
    assert!(cpu.start_run(Ticks::new(start), 0));
    assert_eq!(cpu.run_time_at(0), edge(&clock, start));
    assert_eq!(
        cpu.run_time_at(RunClock::OVERRUN),
        edge(&clock, last),
        "the bound"
    );
    assert_eq!(cpu.run_time_at(RunClock::OVERRUN + 1), None, "beyond");
    assert!(!cpu.start_run(Ticks::new(start), 1), "a cycle more budget");
    assert_eq!(cpu.run_time_at(0), None, "the run has no run clock");
    assert!(!cpu.start_run(Ticks::new(start + 1), 0), "a cycle later");
}

#[test]
fn a_run_clock_needs_cycle_times_of_the_current_clock_from_before_the_run() {
    let (clock, _) = mhz48();
    let mut cpu = cpu(clock);
    cpu.renew(Ticks::new(10));
    assert!(
        !cpu.start_run(Ticks::new(9), 1_000),
        "before the first cycle"
    );
    assert!(cpu.start_run(Ticks::new(10), 1_000));
    let slower = driven(&clock, mhz(24), Instant::from_ps(1_000_000));
    cpu.deliver(slower);
    assert_eq!(cpu.clock(), Some(&slower));
    assert!(!cpu.start_run(Ticks::new(10), 1_000), "another clock");
    assert_eq!(cpu.run_time_at(0), None, "its run has no run clock");
    assert_eq!(cpu.time_at(Ticks::new(10)), None, "nor cycle times");
    cpu.renew(Ticks::new(48)); // the new clock's anchor is cycle 48
    for n in [48, 49, 60] {
        assert_eq!(cpu.time_at(Ticks::new(n)), edge(&slower, n), "cycle {n}");
    }
}

#[test]
fn cycle_times_are_kept_for_the_same_clock_only() {
    let (clock, _) = mhz48();
    let mut cpu = cpu(clock);
    cpu.renew(Ticks::ZERO);
    cpu.deliver(clock);
    assert_eq!(
        cpu.time_at(Ticks::new(10)),
        edge(&clock, 10),
        "the same clock keeps its cycle times"
    );
    let off = driven(&clock, None, Instant::from_ps(2_000_000));
    let on = driven(&off, mhz(48), Instant::from_ps(3_000_000));
    cpu.deliver(on);
    assert_eq!(
        cpu.time_at(Ticks::new(10)),
        None,
        "off and on again is another clock"
    );
    cpu.renew(Ticks::new(10));
    assert_eq!(
        cpu.time_at(Ticks::new(10)),
        None,
        "below the anchor: no cycle times"
    );
    cpu.deliver(off);
    cpu.renew(Ticks::new(96));
    assert_eq!(
        cpu.time_at(Ticks::new(96)),
        None,
        "a stopped clock has none"
    );
    assert_eq!(
        driven(&off, None, Instant::from_ps(4_000_000)),
        off,
        "stopped stays stopped"
    );
}

/// mmio.md "Register image": the run times of the counter formulas give every access instant of the run clock:
/// at 48 MHz (fractional picoseconds), 160 MHz, and 4 MHz, for runs from cycles near 0 and 2^40, the access `left`
/// cycles before the budget ends starts at `run_time(w, n0 - left)`, which is `run_time_at(budget - left)`; no run,
/// no run times.
#[test]
fn the_run_times_of_generated_code_are_the_run_clock() {
    for f in [48, 160, 4] {
        let mut cpu = cpu(from_zero(mhz(f)));
        cpu.renew(Ticks::ZERO);
        assert_eq!(cpu.run_times(10), None, "no run");
        for start in [0, 7, 1_000_003, 1 << 40] {
            let budget = 50_000;
            assert!(cpu.start_run(Ticks::new(start), budget));
            let w = cpu.run_times(budget).unwrap();
            for at in (0..300).chain([budget - 1, budget, budget + 17]) {
                let left = budget.wrapping_sub(at);
                assert_eq!(
                    Some(ps(sim_types::image::run_time(
                        &w,
                        w.n0().wrapping_sub(left)
                    ))),
                    cpu.run_time_at(at),
                    "{f} MHz from {start}, cycle {at}"
                );
            }
        }
    }
}

/// A run of `budget` cycles from cycle `start` on `cpu` (with a run clock or without one): the words it writes to
/// an engine that holds `held`.
fn run_words(cpu: &mut CpuClock, held: &mut HeldTimes, start: u64, budget: u64) -> RunWords {
    cpu.start_run(Ticks::new(start), budget);
    held.run_words(cpu, budget)
}

/// The engine gets the cycle times only when they change: the first run after they are made writes every word
/// (what `run_times` gives), a later run of the same clock only its `n0`, and a run without a run clock (a budget
/// whose bound overflows) `ok` 0, which leaves the held version.
#[test]
fn a_run_of_an_unchanged_clock_writes_no_cycle_times() {
    let (clock, _) = mhz48();
    let mut cpu = cpu(clock);
    let mut held = HeldTimes::default();
    assert_eq!(held.run_words(&cpu, 10), RunWords::Start(None), "no run");
    cpu.renew(Ticks::ZERO);
    let first = run_words(&mut cpu, &mut held, 7, 1_000);
    assert_eq!(first, RunWords::All(cpu.run_times(1_000).unwrap()));
    let unchanged = run_words(&mut cpu, &mut held, 2_000, 500);
    assert_eq!(unchanged, RunWords::Start(Some(2_500)), "only n0");
    let none = run_words(&mut cpu, &mut held, 0, u64::MAX);
    assert_eq!(none, RunWords::Start(None), "no run clock");
    let after = run_words(&mut cpu, &mut held, 9, 1);
    assert_eq!(after, RunWords::Start(Some(10)), "still held");
}

/// A clock change between runs (here 48 MHz to 24 MHz) writes every word again, at the first run that has a run
/// clock, and so do cycle times made anew for the same clock.
#[test]
fn a_clock_change_between_runs_writes_the_new_cycle_times() {
    let (clock, _) = mhz48();
    let mut cpu = cpu(clock);
    let mut held = HeldTimes::default();
    cpu.renew(Ticks::ZERO);
    let RunWords::All(first) = run_words(&mut cpu, &mut held, 7, 1_000) else {
        panic!("the first run writes every word");
    };
    cpu.deliver(driven(&clock, mhz(24), Instant::from_ps(1_000_000)));
    cpu.renew(Ticks::new(48));
    let none = run_words(&mut cpu, &mut held, 50, u64::MAX);
    assert_eq!(none, RunWords::Start(None), "no run clock");
    let changed = run_words(&mut cpu, &mut held, 50, 1_000);
    let words = cpu.run_times(1_000).unwrap();
    assert_ne!(
        words.words()[2..],
        first.words()[2..],
        "the new clock's cycle times"
    );
    assert_eq!(changed, RunWords::All(words));
    let next = run_words(&mut cpu, &mut held, 50, 1_000);
    assert_eq!(next, RunWords::Start(Some(1_002)));
    cpu.renew(Ticks::new(60));
    let anew = run_words(&mut cpu, &mut held, 60, 1_000);
    assert!(matches!(anew, RunWords::All(_)), "made anew");
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(1),
        ..ProptestConfig::default()
    })]

    /// A run clock exists exactly where the cycle times reach its bound, and gives the edge instant of the grid
    /// for every cycle of the run up to it (mmio.md "Guarantees": `RunClock::time_of(n)` is the instant of edge
    /// `first + off + n` of a grid of `num / den` Hz whose edge 0 is at `t0`, cycle `first` its edge `first`).
    #[test]
    fn run_clocks_are_the_cycle_starts_up_to_their_bound(
        num in 1u64..=1_000_000_000_000, den in 1u64..1_000_000, t0 in 0u64..1 << 50, first in 0u64..1 << 40,
        off in prop_oneof![0u64..1 << 20, any::<u64>()], budget in prop_oneof![0u64..1 << 20, any::<u64>()],
        ns in prop::collection::vec(any::<u64>(), 8),
    ) {
        let grid = Ratio::new(u128::from(t0) * u128::from(num), PS_PER_S * u128::from(den), u128::from(num));
        let Some(grid) = grid else {
            return Ok(());
        };
        let times = grid
            .edge_exact(first)
            .and_then(|exact| TickTimes::of_grid(Ticks::new(first), exact, grid.spacing()));
        let Some(times) = times else {
            return Ok(());
        };
        let reach = off
            .checked_add(budget)
            .and_then(|n| n.checked_add(RunClock::OVERRUN))
            .and_then(|n| times.time_of(n));
        let run = RunClock::new(times, off, budget);
        prop_assert_eq!(run.is_some(), reach.is_some());
        let Some(run) = run else {
            return Ok(());
        };
        let bound = budget + RunClock::OVERRUN;
        for n in ns.into_iter().map(|n| n % bound).chain([0, bound]) {
            let exact = grid.edge_instant(first + off + n);
            prop_assert_eq!(run.time_of(n), exact, "cycle {}", n);
        }
        if let Some(beyond) = bound.checked_add(1) {
            prop_assert_eq!(run.time_of(beyond), None);
        }
    }
}
