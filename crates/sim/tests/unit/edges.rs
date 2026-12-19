//! The exact clock (`sim::time`'s module doc): `edge`, `first_at_or_after`, `edges_through`, `divided`, and
//! `renumbered` against an exact reference in `u128` rationals, whose values the worked values check
//! (specs/planned/connections/clocks-extremes.md at caefe55d3), for 1 Hz, 32.768 kHz, 48 MHz, 120 MHz, 160 MHz,
//! 999 999 999 999 Hz, and 10^12 Hz at anchors 0 and 1; the ranges' cases; the laws that bind the functions; and the
//! bench rule.
//!
//! The reference holds edge 0 and the period in `den`ths of a picosecond, `den` the frequency over its gcd with 10^12:
//! edge `n` falls exactly at `(zero + n × num) / den` ps, and its instant is that rounded up, `None` past `u64::MAX` or
//! where a product passes `u128`, past 2^88 ps.

use core::num::NonZeroU64;

use sim::time::{Clock, CycleAt, CycleCount, Freq, Instant};

/// Picoseconds per second.
const TICKS: u128 = 1_000_000_000_000;

/// The greatest common divisor of `a` and `b`.
const fn gcd(a: u128, b: u128) -> u128 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// A clock in exact rationals: edge `n` falls at `(zero + n × num) / den` ps; `zero` or `num` `None` where it passes
/// `u128`.
#[derive(Clone, Copy, Debug)]
struct Exact {
    zero: Option<u128>,
    num: Option<u128>,
    den: u128,
}

impl Exact {
    /// The clock of `hz` whose edge 0 falls at `anchor` ps.
    fn of(hz: u64, anchor: u64) -> Self {
        let g = gcd(TICKS, u128::from(hz));
        let den = u128::from(hz) / g;
        Self {
            zero: Some(u128::from(anchor) * den),
            num: Some(TICKS / g),
            den,
        }
    }

    /// Edge `n`'s exact value in `den`ths of a picosecond.
    fn at(self, n: u64) -> Option<u128> {
        let periods = if n == 0 {
            0
        } else {
            u128::from(n).checked_mul(self.num?)?
        };
        self.zero?.checked_add(periods)
    }

    /// Edge `n`'s instant: its exact value rounded up, `None` past the last instant.
    fn edge(self, n: u64) -> Option<Instant> {
        let ps = self.at(n)?.div_ceil(self.den);
        u64::try_from(ps).ok().map(Instant::from_ps)
    }

    /// The edges after edge 0 whose exact values are at or before `t`.
    fn edges_through(self, t: u64) -> u64 {
        let (Some(zero), Some(num)) = (self.zero, self.num) else {
            return 0;
        };
        (u128::from(t) * self.den)
            .checked_sub(zero)
            .map_or(0, |span| {
                u64::try_from(span / num).expect("at most t edges")
            })
    }

    /// The first edge whose instant is at or after `t`: for `t` above 0, the first whose exact value exceeds `t - 1`.
    fn first_at_or_after(self, t: u64) -> u64 {
        let (Some(before), Some(zero)) = (t.checked_sub(1), self.zero) else {
            return 0;
        };
        let bound = u128::from(before) * self.den;
        match (zero > bound, self.num) {
            (true, _) => 0,
            (false, None) => 1,
            (false, Some(num)) => u64::try_from((bound - zero) / num + 1).expect("at most t edges"),
        }
    }

    /// The same edges numbered from edge `j`.
    fn renumbered(self, j: u64) -> Self {
        Self {
            zero: self.at(j),
            ..self
        }
    }

    /// Every `k`-th edge from edge `phase`.
    fn divided(self, k: u64, phase: u64) -> Self {
        Self {
            zero: self.at(phase),
            num: self.num.and_then(|num| num.checked_mul(u128::from(k))),
            den: self.den,
        }
    }

    /// The last edge with an instant, whose exact value is at or before `u64::MAX`; `None` where edge 0 has none.
    fn last(self) -> Option<u64> {
        let room = (u128::from(u64::MAX) * self.den).checked_sub(self.zero?)?;
        Some(self.num.map_or(0, |num| {
            u64::try_from(room / num).expect("at most u64::MAX edges")
        }))
    }

    /// The first edge whose instant the clock no longer computes in 64 bits: where `n × (num mod den)`, edge 0's
    /// part of a picosecond in `den`ths, and `den - 1` pass `u64::MAX`; `None` for a whole period.
    fn switch(self) -> Option<u64> {
        let rem = self.num? % self.den;
        let room = (1_u128 << 64).checked_sub(self.zero? % self.den + self.den - 1)?;
        (rem != 0).then(|| u64::try_from(room.div_ceil(rem)).unwrap_or(u64::MAX))
    }
}

fn freq(hz: u64) -> Freq {
    Freq::from_hz(hz).expect("a frequency of 1 Hz to 10^12 Hz")
}

fn nonzero(k: u64) -> NonZeroU64 {
    NonZeroU64::new(k).expect("k is not 0")
}

/// The edges around `bases`, three on each side, inside the cycle line.
fn around(bases: &[u64]) -> Vec<u64> {
    let mut edges: Vec<u64> = bases
        .iter()
        .flat_map(|&base| (-3..=3).filter_map(move |k| base.checked_add_signed(k)))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges
}

/// The edges a clock is checked on: around 0, 2^32, 2^63, its last edge with an instant, `u64::MAX`, and the switch
/// between its paths.
fn edges_of(exact: Exact) -> Vec<u64> {
    let mut bases = vec![0, 1 << 32, 1 << 63, u64::MAX];
    bases.extend(exact.last());
    bases.extend(exact.switch());
    around(&bases)
}

/// Checks `clock` against `exact` at instant `t`: the first edge at or after it and the edges through it.
fn check_at(clock: Clock, exact: Exact, t: u64) {
    let at = Instant::from_ps(t);
    assert_eq!(
        clock.first_at_or_after(at),
        CycleAt::new(exact.first_at_or_after(t)),
        "first_at_or_after({t}) of {clock:?}"
    );
    assert_eq!(
        clock.edges_through(at),
        CycleCount::new(exact.edges_through(t)),
        "edges_through({t}) of {clock:?}"
    );
}

/// Checks `clock` against `exact` on `edges`: each edge's instant; for an edge with one, the round trips through
/// `first_at_or_after` and `edges_through` and both one picosecond before and after it; and the clock renumbered
/// from it, whose edge `m` is edge `n + m` wherever that doesn't pass `u64::MAX`.
fn check_against(clock: Clock, exact: Exact, edges: &[u64]) {
    for t in [0, 1, u64::MAX - 1, u64::MAX] {
        check_at(clock, exact, t);
    }
    for &n in edges {
        let edge = clock.edge(CycleAt::new(n));
        assert_eq!(edge, exact.edge(n), "edge {n} of {clock:?}");
        if let Some(at) = edge {
            assert_eq!(clock.first_at_or_after(at), CycleAt::new(n), "{clock:?}");
            assert_eq!(clock.edges_through(at), CycleCount::new(n), "{clock:?}");
            for t in [at.as_ps().saturating_sub(1), at.as_ps().saturating_add(1)] {
                check_at(clock, exact, t);
            }
        }
        check_renumbered(clock, exact, n);
    }
}

/// Checks `clock` renumbered from its edge `j` against `exact`'s and against `clock`'s own edges.
fn check_renumbered(clock: Clock, exact: Exact, j: u64) {
    let renumbered = clock.renumbered(CycleAt::new(j));
    let exact_renumbered = exact.renumbered(j);
    let mut ms = vec![0, 1, 2, 3, 1 << 20, u64::MAX];
    ms.extend(exact.last().and_then(|last| last.checked_sub(j)));
    for m in around(&ms) {
        let edge = renumbered.edge(CycleAt::new(m));
        assert_eq!(
            edge,
            exact_renumbered.edge(m),
            "edge {m} of {clock:?} renumbered from {j}"
        );
        if let Some(n) = j.checked_add(m) {
            assert_eq!(edge, clock.edge(CycleAt::new(n)), "{clock:?}: {j} + {m}");
        }
    }
    let first = exact_renumbered.edge(0).map_or(u64::MAX, Instant::as_ps);
    for t in [
        0,
        1,
        first.saturating_sub(1),
        first,
        first.saturating_add(1),
        u64::MAX,
    ] {
        check_at(renumbered, exact_renumbered, t);
    }
}

/// `hz` anchored at `anchor` against the reference on its edges.
fn check(hz: u64, anchor: u64) {
    let clock = Clock::new(freq(hz), Instant::from_ps(anchor));
    let exact = Exact::of(hz, anchor);
    check_against(clock, exact, &edges_of(exact));
}

/// The divisors and phases of [`check_divided`]: small ones, `k × num` near 2^104 at `u64::MAX`, and a phase at and past
/// the last edge.
const DIVIDERS: [(u64, u64); 8] = [
    (1, 0),
    (2, 1),
    (3, 5),
    (1000, 7),
    ((1 << 32) + 1, 3),
    (u64::MAX, 0),
    (u64::MAX, 1),
    (2, u64::MAX),
];

/// `hz` anchored at `anchor` divided by each of [`DIVIDERS`], and that clock divided again by 3 from its edge 1 and by
/// `u64::MAX` from its edge 2, against the reference: their edges are the source's, `phase + m × k`, and `None` where
/// `m × k × num` passes `u128`.
fn check_divided(hz: u64, anchor: u64) {
    let clock = Clock::new(freq(hz), Instant::from_ps(anchor));
    let exact = Exact::of(hz, anchor);
    for (k, phase) in DIVIDERS {
        let divided = clock.divided(nonzero(k), CycleAt::new(phase));
        let exact_divided = exact.divided(k, phase);
        let edges = edges_of(exact_divided);
        check_against(divided, exact_divided, &edges);
        for &m in &edges {
            let n = u128::from(phase) + u128::from(m) * u128::from(k);
            if let Ok(n) = u64::try_from(n) {
                assert_eq!(
                    divided.edge(CycleAt::new(m)),
                    clock.edge(CycleAt::new(n)),
                    "{hz} Hz from {anchor} divided by {k} from {phase}: edge {m}"
                );
            }
        }
        for (k2, phase2) in [(3, 1), (u64::MAX, 2)] {
            let again = divided.divided(nonzero(k2), CycleAt::new(phase2));
            let exact_again = exact_divided.divided(k2, phase2);
            check_against(again, exact_again, &edges_of(exact_again));
        }
    }
}

mod each_clock {
    use super::check;

    sim_test_support::test_each!(check; [
        hz_1 = 1,
        khz_32_768 = 32_768,
        mhz_48 = 48_000_000,
        mhz_120 = 120_000_000,
        mhz_160 = 160_000_000,
        hz_999_999_999_999 = 999_999_999_999,
        thz_1 = 1_000_000_000_000,
    ]; [
        anchor_0 = 0,
        anchor_1 = 1,
    ]);
}

mod each_clock_divided {
    use super::check_divided;

    sim_test_support::test_each!(check_divided; [
        hz_1 = 1,
        khz_32_768 = 32_768,
        mhz_48 = 48_000_000,
        mhz_120 = 120_000_000,
        mhz_160 = 160_000_000,
        hz_999_999_999_999 = 999_999_999_999,
        thz_1 = 1_000_000_000_000,
    ]; [
        anchor_0 = 0,
        anchor_1 = 1,
    ]);
}

/// A worked value: the clock's frequency and anchor, the edge, where it falls exactly, `whole + part / of` ps, and its
/// instant.
struct Worked {
    hz: u64,
    anchor: u64,
    n: u64,
    whole: u128,
    part: (u128, u128),
    edge: Option<u64>,
}

/// The worked values of specs/planned/connections/clocks-extremes.md at caefe55d3, a row each; a row's last edge with
/// an instant is marked by the reference's `last`.
const WORKED: [Worked; 21] = [
    w(
        (48_000_000, 0),
        1 << 32,
        89_478_485_333_333,
        (1, 3),
        Some(89_478_485_333_334),
    ),
    w(
        (48_000_000, 0),
        885_443_715_538_058,
        18_446_744_073_709_541_666,
        (2, 3),
        Some(18_446_744_073_709_541_667),
    ),
    w(
        (48_000_000, 0),
        885_443_715_538_059,
        18_446_744_073_709_562_500,
        (0, 1),
        None,
    ),
    w((48_000_000, 1), 1, 20_834, (1, 3), Some(20_835)),
    w(
        (48_000_000, 1),
        885_443_715_538_058,
        18_446_744_073_709_541_667,
        (2, 3),
        Some(18_446_744_073_709_541_668),
    ),
    w((120_000_000, 0), 1, 8_333, (1, 3), Some(8_334)),
    w(
        (120_000_000, 0),
        2_213_609_288_845_146,
        18_446_744_073_709_550_000,
        (0, 1),
        Some(18_446_744_073_709_550_000),
    ),
    w(
        (120_000_000, 0),
        2_213_609_288_845_147,
        18_446_744_073_709_558_333,
        (1, 3),
        None,
    ),
    w((32_768, 0), 1, 30_517_578, (1, 8), Some(30_517_579)),
    w(
        (32_768, 0),
        1 << 32,
        131_072_000_000_000_000,
        (0, 1),
        Some(131_072_000_000_000_000),
    ),
    w(
        (32_768, 0),
        604_462_909_807,
        18_446_744_073_699_951_171,
        (7, 8),
        Some(18_446_744_073_699_951_172),
    ),
    w(
        (32_768, 0),
        604_462_909_808,
        18_446_744_073_730_468_750,
        (0, 1),
        None,
    ),
    w(
        (160_000_000, 0),
        2_951_479_051_793_528,
        18_446_744_073_709_550_000,
        (0, 1),
        Some(18_446_744_073_709_550_000),
    ),
    w(
        (1, 0),
        18_446_744,
        18_446_744_000_000_000_000,
        (0, 1),
        Some(18_446_744_000_000_000_000),
    ),
    w((999_999_999_999, 0), 1, 1, (1, 999_999_999_999), Some(2)),
    w(
        (999_999_999_999, 0),
        1 << 63,
        9_223_372_036_863_999_180,
        (36_863_999_180, 999_999_999_999),
        Some(9_223_372_036_863_999_181),
    ),
    w(
        (999_999_999_999, 0),
        18_446_744_073_691_104_870,
        18_446_744_073_709_551_614,
        (73_709_551_614, 999_999_999_999),
        Some(18_446_744_073_709_551_615),
    ),
    w(
        (999_999_999_999, 0),
        18_446_744_073_691_104_871,
        18_446_744_073_709_551_615,
        (73_709_551_615, 999_999_999_999),
        None,
    ),
    w(
        (1_000_000_000_000, 0),
        u64::MAX,
        18_446_744_073_709_551_615,
        (0, 1),
        Some(u64::MAX),
    ),
    w(
        (1_000_000_000_000, 1),
        u64::MAX - 1,
        18_446_744_073_709_551_615,
        (0, 1),
        Some(u64::MAX),
    ),
    w(
        (1_000_000_000_000, 1),
        u64::MAX,
        18_446_744_073_709_551_616,
        (0, 1),
        None,
    ),
];

const fn w(
    (hz, anchor): (u64, u64),
    n: u64,
    whole: u128,
    part: (u128, u128),
    edge: Option<u64>,
) -> Worked {
    Worked {
        hz,
        anchor,
        n,
        whole,
        part,
        edge,
    }
}

/// The reference gives each worked value: where the edge falls and its instant; an edge with an instant whose next
/// edge has none is the reference's last. The clock gives the same instant.
#[test]
fn the_reference_and_the_clock_give_the_worked_values() {
    for row in &WORKED {
        let exact = Exact::of(row.hz, row.anchor);
        let (part, of) = row.part;
        assert_eq!(
            exact.den % of,
            0,
            "{} Hz: a part in the clock's denominator",
            row.hz
        );
        assert_eq!(
            exact.at(row.n),
            Some(row.whole * exact.den + part * (exact.den / of)),
            "{} Hz from {}: where edge {} falls",
            row.hz,
            row.anchor,
            row.n
        );
        let edge = row.edge.map(Instant::from_ps);
        assert_eq!(exact.edge(row.n), edge, "{} Hz: edge {}", row.hz, row.n);
        let clock = Clock::new(freq(row.hz), Instant::from_ps(row.anchor));
        assert_eq!(
            clock.edge(CycleAt::new(row.n)),
            edge,
            "{} Hz: edge {}",
            row.hz,
            row.n
        );
        if row.edge.is_some() && row.n.checked_add(1).and_then(|n| exact.edge(n)).is_none() {
            assert_eq!(exact.last(), Some(row.n), "{} Hz: the last edge", row.hz);
        }
    }
}

/// 48 MHz from 0 (`sim::time`'s module doc): edges 1 to 3 fall at 20 833 + 1/3, 41 666 + 2/3, and 62 500 ps, and
/// are at 20 834, 41 667, and 62 500 ps; each instant leads back to its edge.
#[test]
fn an_edge_of_48_mhz_is_at_its_instant_and_leads_back_to_itself() {
    let clock = Clock::new(freq(48_000_000), Instant::from_ps(0));
    let edges = [0, 20_834, 41_667, 62_500].map(|ps| Some(Instant::from_ps(ps)));
    assert_eq!([0, 1, 2, 3].map(|n| clock.edge(CycleAt::new(n))), edges);
    let ts = [20_833, 20_834, 41_666, 41_667, 62_499, 62_500];
    let first = ts.map(|t| clock.first_at_or_after(Instant::from_ps(t)).get());
    let through = ts.map(|t| clock.edges_through(Instant::from_ps(t)).get());
    assert_eq!(first, [1, 1, 2, 2, 3, 3]);
    assert_eq!(through, [0, 1, 1, 2, 2, 3]);
}

/// From an edge past the last instant, the renumbered clock has no edge with an instant: every edge is `None`, the
/// first edge at or after any instant is edge 0, and no edge lies at or before one; also renumbered again or divided.
/// All such clocks have the same edges, none, and so are equal, among them 999 999 999 999 Hz from its edge past the
/// last, which falls inside the instants' last picosecond, at `u64::MAX` + 73 709 551 615/999 999 999 999 ps.
#[test]
fn a_clock_renumbered_past_the_last_instant_has_no_edge_with_an_instant() {
    let none = Clock::new(freq(1), Instant::from_ps(0)).renumbered(CycleAt::new(u64::MAX));
    for hz in [1, 32_768, 48_000_000, 999_999_999_999, 1_000_000_000_000] {
        for anchor in [0, 1] {
            let last = Exact::of(hz, anchor).last().expect("edge 0 has an instant");
            let clock = Clock::new(freq(hz), Instant::from_ps(anchor));
            let past: Vec<u64> = (1..=4).filter_map(|k| last.checked_add(k)).collect();
            for j in past
                .into_iter()
                .chain((last < u64::MAX).then_some(u64::MAX))
            {
                let past = clock.renumbered(CycleAt::new(j));
                check_no_edge(past, none);
                check_no_edge(past.renumbered(CycleAt::new(1)), none);
                check_no_edge(past.divided(nonzero(2), CycleAt::ZERO), none);
            }
        }
    }
}

/// `clock` has no edge with an instant: edges 0, 1, and `u64::MAX` are `None`, and at instants 0, 1, and `u64::MAX`
/// the first edge at or after is edge 0, and none lies at or before; it is `none`, the clock of no edge.
fn check_no_edge(clock: Clock, none: Clock) {
    assert_eq!(clock, none);
    for m in [0, 1, u64::MAX] {
        assert_eq!(clock.edge(CycleAt::new(m)), None, "{clock:?}: edge {m}");
    }
    for t in [0, 1, u64::MAX].map(Instant::from_ps) {
        assert_eq!(
            clock.first_at_or_after(t),
            CycleAt::ZERO,
            "{clock:?}: {t:?}"
        );
        assert_eq!(clock.edges_through(t), CycleCount::ZERO, "{clock:?}: {t:?}");
    }
}

/// 1 Hz divided by `u64::MAX`: `k × num` is 10^12 × (2^64 - 1), near 2^104; its edge 0 is the source's and edge 1 lies
/// past the last instant; its edge `u64::MAX`, whose `m × k × num` passes `u128`, is `None`; divided again by
/// `u64::MAX`, the period passes `u128`, and the clock keeps its edge 0 alone.
#[test]
fn a_divided_clock_past_the_range_keeps_its_edge_0_alone() {
    let clock = Clock::new(freq(1), Instant::from_ps(0));
    let divided = clock.divided(nonzero(u64::MAX), CycleAt::new(5));
    let edge_5 = Some(Instant::from_ps(5_000_000_000_000));
    assert_eq!(divided.edge(CycleAt::ZERO), edge_5);
    for m in [1, 2, u64::MAX] {
        assert_eq!(divided.edge(CycleAt::new(m)), None, "edge {m}");
    }
    let again = divided.divided(nonzero(u64::MAX), CycleAt::ZERO);
    assert_eq!(again.edge(CycleAt::ZERO), edge_5);
    assert_eq!(again.edge(CycleAt::new(1)), None);
    for (t, first) in [
        (1, 0),
        (5_000_000_000_000, 0),
        (5_000_000_000_001, 1),
        (u64::MAX, 1),
    ] {
        let t = Instant::from_ps(t);
        assert_eq!(again.edges_through(t), CycleCount::ZERO, "{t:?}");
        assert_eq!(again.first_at_or_after(t), CycleAt::new(first), "{t:?}");
    }
}

/// 48 MHz from 0.
fn mhz_48() -> Clock {
    Clock::new(freq(48_000_000), Instant::from_ps(0))
}

/// Two clocks are equal where their edges and their numbering are, however they were made: edge 3 of 48 MHz falls at
/// 62 500 ps, every third edge of 48 MHz is 16 MHz's, and every fourth of 160 MHz is every third of 120 MHz, 40 MHz; a
/// divider of a divider, a renumbered divider, and a divider of a renumbered clock; and two clocks of periods of 2^64 ps
/// or more whose edges 0 have the same instant, equal where their edges' instants are (the human's decision).
#[test]
fn clocks_of_equal_edges_and_numbering_are_equal() {
    let (at, k) = (CycleAt::new, nonzero);
    let from_0 = |hz| Clock::new(freq(hz), Instant::from_ps(0));
    let pairs = [
        (
            mhz_48().renumbered(at(3)),
            Clock::new(freq(48_000_000), Instant::from_ps(62_500)),
        ),
        (
            mhz_48().renumbered(at(1)).renumbered(at(2)),
            mhz_48().renumbered(at(3)),
        ),
        (
            mhz_48().divided(k(3), at(3)),
            Clock::new(freq(16_000_000), Instant::from_ps(62_500)),
        ),
        (from_0(160_000_000).divided(k(4), at(0)), from_0(40_000_000)),
        (from_0(120_000_000).divided(k(3), at(0)), from_0(40_000_000)),
        (
            mhz_48().divided(k(2), at(1)).divided(k(3), at(1)),
            mhz_48().divided(k(6), at(3)),
        ),
        (
            mhz_48().divided(k(2), at(1)).renumbered(at(5)),
            mhz_48().divided(k(2), at(11)),
        ),
        (
            mhz_48().renumbered(at(1)).divided(k(3), at(0)),
            mhz_48().divided(k(3), at(1)),
        ),
        (mhz_48().divided(k(1), at(0)), mhz_48()),
        // Periods of 2^64 ps or more: edge 0 at 20 833 + 1/3 ps and at 20 834 ps, both at the instant 20 834 ps, and no
        // other edge with an instant.
        (
            mhz_48()
                .renumbered(at(1))
                .divided(k(1_000_000_000_000_000), at(0)),
            Clock::new(freq(1), Instant::from_ps(20_834)).divided(k(u64::MAX), at(0)),
        ),
    ];
    for (k, (a, b)) in pairs.into_iter().enumerate() {
        assert_eq!(a, b, "pair {k}");
    }
}

/// Two clocks differ where an edge or the numbering does: edge 1 of 48 MHz falls at 20 833 + 1/3 ps, not at 20 834;
/// another anchor, another numbering, another phase, another frequency; and two clocks whose edges after edge 0 lie past
/// the range but whose periods, below 2^64 ps, differ (the human's decision).
#[test]
fn clocks_of_other_edges_or_numbering_differ() {
    let at = CycleAt::new;
    let pairs = [
        (
            mhz_48().renumbered(at(1)),
            Clock::new(freq(48_000_000), Instant::from_ps(20_834)),
        ),
        (mhz_48(), Clock::new(freq(48_000_000), Instant::from_ps(1))),
        (mhz_48().renumbered(at(3)), mhz_48()),
        (
            mhz_48().divided(nonzero(3), at(1)),
            mhz_48().divided(nonzero(3), at(0)),
        ),
        (mhz_48(), Clock::new(freq(120_000_000), Instant::from_ps(0))),
        (
            Clock::new(freq(1), Instant::MAX),
            Clock::new(freq(4), Instant::MAX),
        ),
    ];
    for (k, (a, b)) in pairs.into_iter().enumerate() {
        assert_ne!(a, b, "pair {k}");
    }
}

/// The bench rule (specs/architecture/bench-board.md, "Time and clocks"): a clock of `p / q` ticks per bench cycle of
/// 6 250 ps, anchored at 0, has counted `floor(t_b × p / q)` ticks at the bench cycle `t_b`. `edges_through` gives that
/// count at every bench cycle of a whole common period, `q` cycles, both ends.
fn bench_rule((hz, p, q): (u64, u64, u64)) {
    let clock = Clock::new(freq(hz), Instant::from_ps(0));
    for t_b in 0..=q {
        assert_eq!(
            clock.edges_through(Instant::from_ps(t_b * 6_250)),
            CycleCount::new(t_b * p / q),
            "{hz} Hz at bench cycle {t_b}"
        );
    }
}

sim_test_support::test_each!(bench_rule; [
    the_bench_rule_counts_32_768_khz = (32_768, 16, 78_125),
    the_bench_rule_counts_48_mhz = (48_000_000, 3, 10),
    the_bench_rule_counts_120_mhz = (120_000_000, 3, 4),
]);
