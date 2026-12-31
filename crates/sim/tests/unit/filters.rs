//! The timed filters (specs/architecture/agenda.md, "The timed filters"): `Edges` counts a clock's edges after a
//! start across the clock's changes, the old clock's at or before a change and the new one's after it, against a `u128`
//! reference of the test's own: edge `n` of a clock whose exact edges fall at `anchor + (o + n × p) / d` ps lies at that
//! value rounded up, so the edges at or before `x` ps are the `n` with `o + n × p <= (x - anchor) × d`.

use core::num::{NonZeroU32, NonZeroU64};

use sim::signal::{Change, Digital, Edges, Level};
use sim::time::{AccessInstant, Clock, CoreClock, CycleAt, Freq, Instant};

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
        let mut edges = Edges::new(Digital::clock(clock), Instant::from_ps(start));
        let mut reference = Reference {
            segments: vec![(exact, u128::from(start))],
        };
        let mut before = Digital::clock(clock);
        for &(at, (after, exact)) in &self.changes {
            let after = Digital::clock(after);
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
/// second of 48 MHz's from there, 15 of 30, to 1 250 000 ps: 45 (specs/architecture/bench-peripherals.md,
/// "The clock block").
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
    let (mhz48, mhz120) = (
        Digital::clock(clock(48_000_000, 0).0),
        Digital::clock(clock(120_000_000, 0).0),
    );
    let mut edges = Edges::new(mhz48, Instant::from_ps(0));
    edges.change(Change {
        at: Instant::from_ps(50_000),
        before: mhz48,
        after: mhz120,
    });
    let _ = edges.count(Instant::from_ps(49_999));
}

/// Drawn numbers, the same on every run: a xorshift from a fixed state.
struct Draws(u64);

impl Draws {
    /// The next number, below `n`.
    const fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    /// A frequency of the list, or one time in four any up to 2 GHz.
    fn hz(&mut self) -> u64 {
        const KNOWN: [u64; 9] = [
            160_000_000,
            120_000_000,
            48_000_000,
            110_000_000,
            32_768,
            999_999_937,
            48_000_001,
            31_987,
            16_012_345,
        ];
        let known = KNOWN[usize::try_from(self.below(9)).expect("below 9")];
        let any = 1 + self.below(2_000_000_000);
        if self.below(4) == 0 { any } else { known }
    }

    /// A clock for sim and for the reference, anchored at 0, or one time in three up to 2^20 ps later.
    fn clock(&mut self) -> (Clock, Exact) {
        let (hz, anchor) = (self.hz(), self.below(1 << 20));
        clock(hz, if self.below(3) == 0 { anchor } else { 0 })
    }

    /// A clock anchored within 2^15 ps after one of the 100 edges of `core` from its edge `from`.
    fn clock_near(&mut self, core: Exact, from: u64) -> (Clock, Exact) {
        let edge = core.edge(u128::from(from + self.below(100)));
        let anchor = edge.expect("an instant") + self.below(1 << 15);
        clock(self.hz(), anchor)
    }

    /// The same clock, one time in three divided from a phase.
    fn divided(&mut self, (clock, exact): (Clock, Exact)) -> (Clock, Exact) {
        let (k, phase) = (1 + self.below(5_000), self.below(100));
        if self.below(3) > 0 {
            return (clock, exact);
        }
        let divisor = NonZeroU64::new(k).expect("k > 0");
        (
            clock.divided(divisor, CycleAt::new(phase)),
            exact.divided(k, phase),
        )
    }

    /// A core's clock, numbered from one of its first 2^30 edges.
    fn core(&mut self) -> (CoreClock, Exact) {
        let (clock, exact) = self.clock();
        let from = self.below(1 << 30);
        let clock = clock.renumbered(CycleAt::new(from));
        (CoreClock::new(clock), exact.divided(1, from))
    }
}

/// A count asked at accesses of a core, beside the reference: at each cycle from the last change on, the count at the
/// access equals the count at its instant and the reference's, before and after the count gets the constants of the core's
/// clock.
struct Asked {
    core: (CoreClock, Exact),
    edges: Edges,
    reference: Reference,
    zero: Option<Instant>,
}

impl Asked {
    /// The count from the core's cycle 0 on the first of `clocks`, and from its cycle `from` on the second.
    fn new(core: (CoreClock, Exact), clocks: [(Clock, Exact); 2], from: u64) -> Self {
        let instant = |n: u64| core.1.edge(u128::from(n)).expect("an instant");
        let case = Case {
            start: (clocks[0], instant(0)),
            changes: vec![(instant(from), clocks[1])],
        };
        let (edges, reference) = case.build();
        Self {
            core,
            edges,
            reference,
            zero: clocks[1].0.edge(CycleAt::ZERO),
        }
    }

    /// The count at the core's cycle `n`; nothing past the last instant.
    fn check(&mut self, n: u64) {
        let Some(ps) = self.core.1.edge(u128::from(n)) else {
            return;
        };
        let (at, instant) = (
            AccessInstant::new(&self.core.0, CycleAt::new(n)),
            Instant::from_ps(ps),
        );
        assert_eq!(at, instant);
        let want = self.reference.count(ps);
        for _ in 0..2 {
            let counts = [self.edges.count(at), self.edges.count(instant)];
            assert_eq!(counts.map(u128::from), [want; 2], "{n}: {:?}", self.edges);
            self.edges.follow(&self.core.0);
        }
    }

    /// The core's first cycle at or after edge 0 of the count's clock.
    fn cycle_of_edge_0(&self) -> u64 {
        let zero = self.zero.expect("edge 0 has an instant").as_ps();
        let before = zero.checked_sub(1);
        let cycles = before.map_or(0, |ps| self.core.1.through(u128::from(ps)));
        u64::try_from(cycles).expect("a cycle of the core")
    }

    /// The core's last cycle at or before the first edge the count has after cycle `n`.
    fn before_an_edge(&self, n: u64) -> Option<u64> {
        let ps = self.core.1.edge(u128::from(n))?;
        let edge = self.edges.at(self.edges.count(Instant::from_ps(ps)) + 1)?;
        let through = self.core.1.through(u128::from(edge.as_ps()));
        u64::try_from(through.checked_sub(1)?).ok()
    }
}

/// A count asked at an access is the count at the access's instant and the reference's, for a core and clocks of drawn
/// frequencies, anchors, dividers, and phases, every second clock anchored near the core's first cycles after the last
/// change. The accesses are at the last change, on both sides of the clock's edge 0 where it lies after that, at drawn
/// cycles, one in ten up to 2^45 after the change, and at the three cycles around an edge, in no order. A clock whose edge
/// 0 lies after the first access, which has no constants, and one whose edge 0 lies at or before the core's both occur.
fn a_count_at_an_access_is_the_count_at_its_instant(state: u64) {
    let mut draws = Draws(state);
    let (mut started, mut later) = (0, 0);
    for round in 0..300 {
        let core = draws.core();
        let from = draws.below(1_000_000);
        let before = draws.clock();
        let clock = if round % 2 == 0 {
            draws.clock()
        } else {
            draws.clock_near(core.1, from)
        };
        let clocks = [before, clock].map(|clock| draws.divided(clock));
        let mut asked = Asked::new(core, clocks, from);
        asked.check(from);
        let zero = asked.cycle_of_edge_0();
        if zero > from {
            later += 1;
            asked.check(zero);
            asked.check(zero - 1);
        }
        started += u32::from(zero == 0);
        for k in 0..50 {
            let bits = draws.below(if k % 10 == 0 { 45 } else { 24 });
            let n = from + draws.below(2 << bits);
            asked.check(n);
            for beside in asked.before_an_edge(n).into_iter().flat_map(|m| m..m + 3) {
                asked.check(beside.max(from));
            }
        }
    }
    assert!(started > 0 && later > 0, "{started} started, {later} later");
}

mod drawn {
    use super::a_count_at_an_access_is_the_count_at_its_instant;

    sim_test_support::test_each!(a_count_at_an_access_is_the_count_at_its_instant; [
        state_1 = 0x9E37_79B9_7F4A_7C15,
        state_2 = 0xBF58_476D_1CE4_E5B9,
        state_3 = 0x94D0_49BB_1331_11EB,
        state_4 = 0x2545_F491_4F6C_DD1D,
        state_5 = 0xD6E8_FEB8_6659_FD93,
        state_6 = 0xA076_1D64_78BD_642F,
        state_7 = 0xE703_7ED1_A0B4_28DB,
        state_8 = 0x8EBC_6AF0_9C88_C6E3,
    ]);
}

/// 120 MHz against 999 999 937 Hz, whose edges fall less than a picosecond apart: at the core's first cycles where an
/// edge of the other clock lies after the core's exact edge and at or before the picosecond after it, and around them,
/// the count at the access is the count at its instant, one more than the ratio of the exact values gives.
#[test]
fn a_pair_whose_edges_fall_within_a_picosecond_counts_by_the_instant() {
    let (own, exact) = clock(120_000_000, 0);
    let other = clock(999_999_937, 0);
    let mut asked = Asked::new((CoreClock::new(own), exact), [other; 2], 0);
    for n in [634_921, 634_924, 634_927] {
        let ps = exact.edge(u128::from(n)).expect("an instant");
        let ratio = u128::from(n) * 999_999_937 / 120_000_000;
        assert_eq!(asked.reference.count(ps), ratio + 1, "cycle {n}");
        for near in n - 1..=n + 1 {
            asked.check(near);
        }
    }
}

/// Products past 2^64: 160 MHz against 999 999 937 Hz, whose 999 999 937 × n passes it at cycle 18 446 745 236.
#[test]
fn a_count_whose_product_passes_2_to_the_64_is_exact() {
    let (own, exact) = clock(160_000_000, 0);
    let other = clock(999_999_937, 0);
    let mut asked = Asked::new((CoreClock::new(own), exact), [other; 2], 0);
    let last = u64::MAX / 999_999_937;
    for n in [0, 1, last - 1, last, last + 1, 1 << 40, u64::MAX / 6_250] {
        asked.check(n);
    }
}

/// A count at the access before the last change, 160 MHz's edge 8, on a clock of `hz`, with the core's constants or
/// none.
fn asked_before_the_last_change(hz: u64, follows: bool) {
    let core = CoreClock::new(clock(160_000_000, 0).0);
    let at = |n| AccessInstant::new(&core, CycleAt::new(n));
    let after = Digital::clock(clock(hz, 0).0);
    let mut edges = Edges::new(after, Instant::from_ps(0));
    edges.change(Change {
        at: at(8).into(),
        before: after,
        after,
    });
    if follows {
        edges.follow(&core);
    }
    assert_eq!(edges.count(at(8)), 8 * hz / 160_000_000);
    let _ = edges.count(at(7));
}

/// A count at an access before the last change panics in a debug build, as one at an instant does: with no constants,
/// one to one with the core's clock, and by a ratio (specs/architecture/agenda.md, "Invariants not enforced by types").
#[test]
#[should_panic(expected = "Edges::count takes an instant at or after the last change")]
fn a_count_at_an_access_before_the_last_change_panics() {
    asked_before_the_last_change(160_000_000, false);
}

/// As above, one to one.
#[test]
#[should_panic(expected = "Edges::count takes an instant at or after the last change")]
fn a_count_one_to_one_before_the_last_change_panics() {
    asked_before_the_last_change(160_000_000, true);
}

/// As above, by a ratio.
#[test]
#[should_panic(expected = "Edges::count takes an instant at or after the last change")]
fn a_count_by_a_ratio_before_the_last_change_panics() {
    asked_before_the_last_change(48_000_000, true);
}

/// A count with the constants of one stretch of a core's clock, asked at another's accesses, which no bus made it follow,
/// as at a write after a switch: right, for every two of stretches from one instant and from later ones, of one period
/// and of others, and from two instants in one picosecond: 48 MHz from its edge 1 and from 20 833 ps, and its every third
/// edge from edge 1, a whole period of 62 500 ps from 20 833 1/3 ps, and 16 MHz from 20 833 ps. 48 MHz from 0 has edge 1
/// at cycle 0 of the first of each pair alone.
#[test]
fn a_count_asked_from_another_stretch_is_the_count_at_its_instant() {
    let three = NonZeroU64::new(3).expect("3 > 0");
    let from = |hz, anchor, n| CoreClock::new(clock(hz, anchor).0.renumbered(CycleAt::new(n)));
    let stretches = [
        from(160_000_000, 0, 0),
        from(160_000_000, 0, 10),
        from(48_000_000, 0, 0),
        from(48_000_000, 0, 1),
        from(48_000_000, 0, 3),
        from(48_000_000, 20_833, 0),
        CoreClock::new(clock(48_000_000, 0).0.divided(three, CycleAt::new(1))),
        from(16_000_000, 20_833, 0),
        CoreClock::PICOSECONDS,
    ];
    let asked = |hz: u64, made: &CoreClock, at: AccessInstant<'_>| {
        let mut edges = Edges::new(Digital::clock(clock(hz, 0).0), Instant::from_ps(0));
        edges.follow(made);
        assert_eq!(
            edges.count(at),
            edges.count(Instant::from(at)),
            "{made:?} {at:?}"
        );
    };
    for (made, asks) in stretches
        .iter()
        .flat_map(|made| stretches.map(|asks| (made, asks)))
    {
        for n in [0, 1, 7, 100_000] {
            let at = AccessInstant::new(&asks, CycleAt::new(n));
            asked(160_000_000, made, at);
            asked(48_000_000, made, at);
        }
    }
}

/// The rises of a level and of a clock that ends are counted by the instant, whatever core the count
/// followed: 0 of a level, and of the 3 of 16 MHz, at 0, 62 500, and 125 000 ps, the 2 after the start of the count
/// at 0.
#[test]
fn a_count_of_rises_that_end_is_the_count_at_its_instant() {
    let core = CoreClock::new(clock(160_000_000, 0).0);
    let (one, three) = (NonZeroU32::MIN, NonZeroU32::new(3));
    let ending = Digital::periodic(clock(32_000_000, 0).0, one, one, three, Level::Low);
    for (signal, counts) in [(Digital::HIGH, [0, 0, 0]), (ending, [0, 1, 2])] {
        let mut edges = Edges::new(signal, Instant::from_ps(0));
        edges.follow(&core);
        // At 56 250, 62 500, and 10 000 000 ps.
        let asked = [9, 10, 1_600].map(|n| edges.count(AccessInstant::new(&core, CycleAt::new(n))));
        assert_eq!(asked, counts, "{signal:?}");
    }
}

/// Counts are equal, hash, and show alike by their counting alone: the constants of a core's clock, of another's, and none
/// make no difference; another clock or start does.
#[test]
fn counts_are_equal_by_their_counting_whatever_core_asked() {
    use core::hash::{Hash as _, Hasher as _};
    let hash_of = |edges: &Edges| {
        let mut hasher = std::hash::DefaultHasher::new();
        edges.hash(&mut hasher);
        hasher.finish()
    };
    let (mhz160, mhz48) = (clock(160_000_000, 0).0, clock(48_000_000, 0).0);
    for own in [mhz160, mhz48] {
        let fresh = Edges::new(Digital::clock(own), Instant::from_ps(0));
        for core in [mhz160, mhz48] {
            let mut asked = fresh;
            asked.follow(&CoreClock::new(core));
            assert_eq!((asked, hash_of(&asked)), (fresh, hash_of(&fresh)));
            assert_eq!(format!("{asked:?}"), format!("{fresh:?}"));
        }
    }
    let of = |clock, start| Edges::new(Digital::clock(clock), Instant::from_ps(start));
    let fresh = of(mhz160, 0);
    for other in [of(mhz48, 0), of(mhz160, 1), of(mhz160, 6_250)] {
        assert_ne!(other, fresh);
        assert_ne!(hash_of(&other), hash_of(&fresh));
    }
}
