//! The timed filters (specs/architecture/agenda.md, "The timed filters"): `Edges` counts a clock's edges after a
//! start across the clock's changes, the old clock's at or before a change and the new one's after it, against a `u128`
//! reference of the test's own: edge `n` of a clock whose exact edges fall at `anchor + (o + n × p) / d` ps lies at that
//! value rounded up, so the edges at or before `x` ps are the `n` with `o + n × p <= (x - anchor) × d`.

use core::num::NonZeroU64;

use sim::signal::{Change, Edges};
use sim::time::{Clock, CycleAt, Freq, Instant};

/// Picoseconds per second.
const TICKS: u128 = 1_000_000_000_000;

/// A clock as the reference sees it: its anchor, and its exact edge `n` at `anchor + (o + n × p) / d` ps.
#[derive(Clone, Copy, Debug)]
struct Exact {
    anchor: u128,
    o: u128,
    p: u128,
    d: u128,
}

impl Exact {
    /// The clock of `hz` anchored at `anchor` ps.
    const fn of(hz: u64, anchor: u64) -> Self {
        Self {
            anchor: anchor as u128,
            o: 0,
            p: TICKS,
            d: hz as u128,
        }
    }

    /// Every `k`-th edge of this one from its edge `phase`.
    const fn divided(self, k: u64, phase: u64) -> Self {
        Self {
            o: self.o + phase as u128 * self.p,
            p: self.p * k as u128,
            ..self
        }
    }

    /// The edges whose instants lie at or before `x` ps.
    fn through(self, x: u128) -> u128 {
        let Some(after) = x.checked_sub(self.anchor) else {
            return 0;
        };
        (after * self.d)
            .checked_sub(self.o)
            .map_or(0, |span| span / self.p + 1)
    }

    /// The instant of edge `n`, rounded up; none past the last instant.
    fn edge(self, n: u128) -> Option<u64> {
        u64::try_from(self.anchor + (self.o + n * self.p).div_ceil(self.d)).ok()
    }
}

/// A count of edges as the reference keeps it: the clocks in turn, each from its start or change on.
struct Reference {
    segments: Vec<(Exact, u128)>,
}

impl Reference {
    /// The edges at or before `t` after the start.
    fn count(&self, t: u64) -> u128 {
        let t = u128::from(t);
        let mut counted = 0;
        for (k, &(clock, from)) in self.segments.iter().enumerate() {
            let to = self.segments.get(k + 1).map_or(t, |&(_, next)| next.min(t));
            counted += clock.through(to).saturating_sub(clock.through(from));
        }
        counted
    }

    /// The instant of edge `n` of the count, none at or before the last change or past the last instant.
    fn at(&self, n: u128) -> Option<u64> {
        let &(clock, from) = self.segments.last()?;
        let before = self.count(u64::try_from(from).ok()?);
        if n <= before {
            return None;
        }
        clock.edge(clock.through(from) + n - before - 1)
    }

    /// The first edge after `t` whose number is a multiple of `k`.
    fn every(&self, k: u128, t: u64) -> Option<u64> {
        self.at((self.count(t) + 1).next_multiple_of(k))
    }
}

/// The clock of `hz` anchored at `anchor` ps, for sim and for the reference.
fn clock(hz: u64, anchor: u64) -> (Clock, Exact) {
    let freq = Freq::from_hz(hz).expect("a frequency");
    (
        Clock::new(freq, Instant::from_ps(anchor)),
        Exact::of(hz, anchor),
    )
}

/// A case: the clock and the start, then each change, an instant and the clock after it.
struct Case {
    start: ((Clock, Exact), u64),
    changes: Vec<(u64, (Clock, Exact))>,
}

impl Case {
    /// `Edges` after the case's changes, and the reference.
    fn build(&self) -> (Edges, Reference) {
        let ((clock, exact), start) = self.start;
        let mut edges = Edges::new(clock, Instant::from_ps(start));
        let mut reference = Reference {
            segments: vec![(exact, u128::from(start))],
        };
        let mut before = clock;
        for &(at, (after, exact)) in &self.changes {
            edges.change(Change {
                at: Instant::from_ps(at),
                before,
                after,
            });
            reference.segments.push((exact, u128::from(at)));
            before = after;
        }
        (edges, reference)
    }

    /// `count`, `at`, and `every` of `Edges` against the reference, at `instants` from the last change on and for the
    /// first `n` edges.
    fn check(&self, instants: &[u64], n: u64) {
        let (edges, reference) = self.build();
        for &t in instants {
            assert_eq!(
                u128::from(edges.count(Instant::from_ps(t))),
                reference.count(t),
                "count at {t}"
            );
            for k in 1..=4 {
                let every = edges.every(NonZeroU64::new(k).expect("k > 0"), Instant::from_ps(t));
                assert_eq!(
                    every.map(Instant::as_ps),
                    reference.every(u128::from(k), t),
                    "every {k} after {t}"
                );
            }
        }
        for m in 0..n {
            assert_eq!(
                edges.at(m).map(Instant::as_ps),
                reference.at(u128::from(m)),
                "edge {m}"
            );
        }
    }
}

/// The instants around `t`: before, at, and after it by 1 ps.
fn around(t: u64) -> [u64; 3] {
    [t.saturating_sub(1), t, t + 1]
}

/// Each clock from a start on an edge and between edges, anchored at 0 and at 1 ps: 32.768 kHz, 48 MHz, 120 MHz, 160
/// MHz, and 48 MHz divided by 3 from its edge 1.
#[test]
fn edges_of_each_clock_from_each_start_are_the_reference_s() {
    for anchor in [0, 1] {
        let clocks = [
            clock(32_768, anchor),
            clock(48_000_000, anchor),
            clock(120_000_000, anchor),
            clock(160_000_000, anchor),
            {
                let (c, e) = clock(48_000_000, anchor);
                let three = NonZeroU64::new(3).expect("3 > 0");
                (c.divided(three, CycleAt::new(1)), e.divided(3, 1))
            },
        ];
        for (sim, exact) in clocks {
            let on_edge = exact.edge(2).expect("an instant");
            for start in [on_edge, on_edge + 7, 0] {
                let case = Case {
                    start: ((sim, exact), start),
                    changes: Vec::new(),
                };
                let later = exact.edge(9).expect("an instant");
                let mut instants = around(later).to_vec();
                instants.extend(around(start + 1));
                case.check(&instants, 12);
            }
        }
    }
}

/// A change at an edge of the old clock, of the new one, of both, and between them; two at one instant and back, A-B-A,
/// counting A's edges to the instant once; and near the last instant.
#[test]
fn edges_across_each_kind_of_change_are_the_reference_s() {
    let (mhz48, mhz120, mhz160) = (
        clock(48_000_000, 0),
        clock(120_000_000, 0),
        clock(160_000_000, 0),
    );
    // 48 MHz's edge 3 is 62 500 ps, 120 MHz's edge 7 58 334, both 160 MHz's edge 10 and 48 MHz's 3 at 62 500.
    for (at, after) in [
        (62_500, mhz120),
        (58_334, mhz120),
        (62_500, mhz160),
        (50_001, mhz120),
    ] {
        let case = Case {
            start: (mhz48, 1_000),
            changes: vec![(at, after)],
        };
        let mut instants = around(at).to_vec();
        instants.retain(|&t| t >= at);
        instants.extend(around(100_000));
        case.check(&instants, 16);
    }
    let bounce = Case {
        start: (mhz48, 0),
        changes: vec![(50_000, mhz120), (50_000, mhz48)],
    };
    let straight = Case {
        start: (mhz48, 0),
        changes: Vec::new(),
    };
    bounce.check(&[50_000, 62_500, 100_000], 8);
    assert_eq!(bounce.build().0.at(5), straight.build().0.at(5));
    let late = u64::MAX - 10_000_000;
    let near = Case {
        start: (mhz48, 0),
        changes: vec![(late, mhz160)],
    };
    near.check(&[late, late + 6_250, u64::MAX - 1, u64::MAX], 0);
    let (edges, _) = near.build();
    let past = edges.count(Instant::from_ps(u64::MAX)) + 1;
    assert_eq!(edges.at(past + 10_000), None);
    assert_eq!(edges.every(NonZeroU64::MAX, Instant::from_ps(late)), None);
}

/// `sigbench`'s "a switch": a timer on the bus clock from 0 counts 48 MHz's 30 edges to 625 000 ps, `TIM3`'s update
/// at cycle 100, then 120 MHz's 75 to 1 250 000 ps: 105. And "a divider": 48 MHz's 30 edges to 625 000 ps, then every
/// second of 48 MHz's from there, 15 of 30, to 1 250 000 ps: 45 (specs/architecture/bench-board.md,
/// "The bench blocks' hand-worked cases").
#[test]
fn sigbench_s_switch_and_divider_count_their_table_s_values() {
    let (mhz48, mhz120) = (clock(48_000_000, 0), clock(120_000_000, 0));
    let switch = Case {
        start: (mhz48, 0),
        changes: vec![(625_000, mhz120)],
    };
    assert_eq!(switch.build().0.count(Instant::from_ps(1_250_000)), 105);
    let two = NonZeroU64::new(2).expect("2 > 0");
    let halved = (mhz48.0.divided(two, CycleAt::new(0)), mhz48.1.divided(2, 0));
    let divider = Case {
        start: (mhz48, 0),
        changes: vec![(625_000, halved)],
    };
    assert_eq!(divider.build().0.count(Instant::from_ps(1_250_000)), 45);
    switch.check(&[625_000, 1_250_000], 40);
    divider.check(&[625_000, 1_250_000], 40);
}

/// A count before the last change panics in a debug build: the count keeps no edge from before it
/// (specs/architecture/agenda.md, "Invariants not enforced by types").
#[test]
#[should_panic(expected = "Edges::count takes an instant at or after the last change")]
fn a_count_before_the_last_change_panics() {
    let (mhz48, mhz120) = (clock(48_000_000, 0).0, clock(120_000_000, 0).0);
    let mut edges = Edges::new(mhz48, Instant::from_ps(0));
    edges.change(Change {
        at: Instant::from_ps(50_000),
        before: mhz48,
        after: mhz120,
    });
    let _ = edges.count(Instant::from_ps(49_999));
}
