//! Counters: values, wraps, width, continuation, and the queries against a step-by-step walk of the edges.

use super::*;
use crate::time::ClockEnable;
use crate::time::testing::{ps, recompute};

/// One edge of the brute-force counter: the next value and whether the step is a wrap.
fn step(v: u32, top: u32, max: u32, dir: Direction) -> (u32, bool) {
    match dir {
        Direction::Up if v == top => (0, true),
        Direction::Up if v == max => (0, false),
        Direction::Up => (v + 1, false),
        Direction::Down if v == 0 => (top, true),
        Direction::Down => (v - 1, false),
    }
}

/// The shape of a counter on `root / d`, loaded with `v0` at `at`.
#[derive(Clone, Copy, Debug)]
struct Case {
    d: u32,
    top: u32,
    bits: u32,
    dir: Direction,
    at: u64,
    v0: u32,
}

impl Case {
    fn max(&self) -> u32 {
        (1 << self.bits) - 1
    }

    fn counter(&self) -> Anchored<Counter> {
        let clock = Anchored::first(Clock::root().divide(self.d));
        let form = Counter::on(clock)
            .wrap(self.top)
            .direction(self.dir)
            .width(self.bits);
        Anchored::first(form).load(ps(self.at), self.v0)
    }

    /// The instants of the edges after the load and the brute-force values and wrap counts there (index 0: at
    /// the load).
    fn brute(&self, n: usize) -> Vec<(u64, u32, u64)> {
        let d = u64::from(self.d);
        let mut out = vec![(self.at, self.v0, 0)];
        let (mut v, mut wraps, mut t) = (self.v0, 0, (self.at / d + 1) * d);
        for _ in 0..n {
            let (next, wrap) = step(v, self.top, self.max(), self.dir);
            (v, wraps) = (next, wraps + u64::from(wrap));
            out.push((t, v, wraps));
            t += d;
        }
        out
    }
}

/// `tl` against the brute-force series `values` at `instants`: the value at each instant and just before the
/// next, the next change as the first instant with another value, and `seek_from` as the first with a value.
fn agrees<T: Seek>(tl: &T, instants: &[u64], values: &[T::Value]) {
    for (i, (&t, v)) in instants.iter().zip(values).enumerate() {
        assert!(tl.value_at(ps(t)) == *v, "value at {t}");
        let next = values
            .iter()
            .skip(i)
            .position(|w| w != v)
            .map(|j| instants[i + j]);
        if let Some(n) = next {
            assert_eq!(tl.next_change(ps(t)), Some(ps(n)), "next change after {t}");
            assert!(tl.value_at(ps(n - 1)) == *v, "constant before {n}");
        } else {
            let horizon = instants.last().copied().unwrap_or(t);
            assert!(
                tl.next_change(ps(t)).is_none_or(|n| n.as_ps() > horizon),
                "no change after {t} up to {horizon}"
            );
        }
        for w in values {
            if let Some(j) = values.iter().skip(i).position(|x| x == w) {
                assert_eq!(
                    tl.seek_from(ps(t), w.clone()),
                    Some(ps(instants[i + j])),
                    "seek from {t}"
                );
            }
        }
    }
}

fn check_case(c: Case) {
    let cnt = c.counter();
    let series = c.brute(24);
    let instants: Vec<u64> = series.iter().map(|s| s.0).collect();
    let values: Vec<u32> = series.iter().map(|s| s.1).collect();
    agrees(&cnt, &instants, &values);
    let wraps: Vec<u64> = series.iter().map(|s| s.2).collect();
    agrees(&cnt.wraps(), &instants, &wraps);
    for v in 0..=c.max() {
        agrees(
            &cnt.reaches(v),
            &instants,
            &values.iter().map(|&x| x == v).collect::<Vec<_>>(),
        );
        agrees(
            &cnt.below(v),
            &instants,
            &values.iter().map(|&x| x < v).collect::<Vec<_>>(),
        );
    }
    agrees(
        &cnt.below(c.max() + 1),
        &instants,
        &vec![true; values.len()],
    );
}

/// Every shape with small numbers: up and down, a top of 0, 1, and 3 under a width of 3 bits, loads below, at,
/// and above the top, against the edge-by-edge walk.
#[test]
fn counters_and_their_queries_match_the_edge_walk() {
    let shapes = [Direction::Up, Direction::Down]
        .into_iter()
        .flat_map(|dir| [0, 1, 3, 7].map(|top| (dir, top)))
        .flat_map(|(dir, top)| [0, 1, 3, 5, 7].map(|v0| (dir, top, v0)));
    for (dir, top, v0) in shapes {
        for (d, at) in [(1, 0), (3, 4)] {
            check_case(Case {
                d,
                top,
                bits: 3,
                dir,
                at,
                v0,
            });
        }
    }
}

/// TIM2 of time.md: CEN at 100 000 ps, PSC 1, ARR 3 on HSI16 (62 500 ps). The gate stands before the prescaler,
/// so `CK_CNT`'s first edge is the 2nd HSI16 edge after 100 000, 187 500, then every 125 000: CNT 1, 2, 3 at
/// 187 500, 312 500, 437 500, and the wrap to 0 at 562 500.
#[test]
fn tim2_counts_ck_cnt_edges_and_wraps() {
    let ker = Anchored::first(Clock::root().divide(62_500));
    let ck_cnt_form = |cen: bool| ker.gate(ClockEnable::from(cen)).divide(2);
    let ck_cnt = recompute(
        &Anchored::first(ck_cnt_form(false)),
        ck_cnt_form(true),
        ps(100_000),
    );
    let cnt = Anchored::first(Counter::on(ck_cnt).wrap(3));
    assert_eq!(cnt.value_at(ps(187_499)), 0);
    assert_eq!(cnt.value_at(ps(187_500)), 1);
    assert_eq!(cnt.value_at(ps(437_500)), 3);
    assert_eq!(cnt.value_at(ps(562_500)), 0);
    assert_eq!(cnt.wraps().next_change(ps(100_000)), Some(ps(562_500)));
    assert_eq!(cnt.reaches(2).next_change(ps(100_000)), Some(ps(312_500)));
    assert_eq!(cnt.below(2).next_change(ps(100_000)), Some(ps(312_500)));
    assert_eq!(cnt.below(2).next_change(ps(312_500)), Some(ps(562_500)));
}

/// `SysTick`'s CVR: ENABLE at 5 000 ps with RVR 4 on 100 MHz: the clock's edge at 10 000 wraps CVR from 0 to 4,
/// then 3, 2, 1, 0 at 20 000 to 50 000.
#[test]
fn a_down_counter_wraps_from_zero_to_top() {
    let core = Anchored::first(Clock::root().divide(10_000));
    let form = |enable: bool| {
        Counter::on(core.gate(ClockEnable::from(enable)))
            .wrap(4)
            .direction(Direction::Down)
    };
    let cvr = recompute(&Anchored::first(form(false)), form(true), ps(5_000));
    assert_eq!(cvr.value_at(ps(10_000)), 4);
    assert_eq!(cvr.value_at(ps(49_999)), 1);
    assert_eq!(cvr.reaches(0).next_change(ps(10_000)), Some(ps(50_000)));
    assert_eq!(cvr.wraps().next_change(ps(5_000)), Some(ps(10_000)));
}

/// TIM-034: a load above ARR counts on to `2^bits - 1` and rolls over to 0 without a
/// wrap. 16 bits, ARR 9, load 65 534 at 0 on root / 10: 65 535 at 10, 0 at 20 (no wrap), 9 at 110, the wrap at 120.
#[test]
fn a_load_above_top_rolls_over_at_the_width_without_a_wrap() {
    let clock = Anchored::first(Clock::root().divide(10));
    let cnt = Anchored::first(Counter::on(clock).wrap(9).width(16)).load(ps(0), 65_534);
    assert_eq!(cnt.value_at(ps(10)), 65_535);
    assert_eq!(cnt.value_at(ps(20)), 0);
    assert_eq!(cnt.wraps().value_at(ps(20)), 0);
    assert_eq!(cnt.wraps().next_change(ps(0)), Some(ps(120)));
    assert_eq!(cnt.reaches(9).next_change(ps(0)), Some(ps(110)));
}

/// The same on 32 bits, the default: the roll-over after `u32::MAX`. A width above 32 is 32, and a load is cut to
/// the width.
#[test]
fn a_wide_counter_rolls_over_after_u32_max() {
    let clock = Anchored::first(Clock::root().divide(10));
    let wide = Anchored::first(Counter::on(clock).wrap(9)).load(ps(0), u32::MAX - 1);
    assert_eq!(wide.value_at(ps(10)), u32::MAX);
    assert_eq!(wide.value_at(ps(20)), 0);
    assert_eq!(wide.wraps().next_change(ps(0)), Some(ps(120)));
    assert_eq!(Counter::on(clock).width(40), Counter::on(clock));
    let cut = Anchored::first(Counter::on(clock).wrap(9).width(4)).load(ps(0), 0x1_5);
    assert_eq!(cut.value_at(ps(0)), 5);
}

/// A width of 0 bits holds 0, and a top above the width counts as the width's maximum.
#[test]
fn a_counter_narrower_than_its_top_wraps_at_its_width() {
    let clock = Anchored::first(Clock::root().divide(10));
    let zero = Anchored::first(Counter::on(clock).wrap(9).width(0));
    assert_eq!(zero.value_at(ps(100)), 0);
    assert_eq!(zero.next_change(ps(0)), None);
    let narrow = Anchored::first(Counter::on(clock).wrap(9).width(2));
    assert_eq!(narrow.value_at(ps(30)), 3);
    assert_eq!(narrow.value_at(ps(40)), 0);
    assert_eq!(narrow.wraps().value_at(ps(40)), 1);
}

/// A counter changes only at its edges: a load changes no query at its instant; `reaches(0)` after `load(0)` is
/// true from the load on, and its next change is the counter's next edge.
#[test]
fn a_load_is_no_change_of_a_query() {
    let clock = Anchored::first(Clock::root().divide(10));
    let cnt = Anchored::first(Counter::on(clock).wrap(9)).load(ps(25), 0);
    let at_zero = cnt.reaches(0);
    assert!(at_zero.value_at(ps(25)));
    assert!(at_zero.value_at(ps(3)), "constant before the anchor");
    assert_eq!(at_zero.next_change(ps(3)), Some(ps(30)));
    assert_eq!(cnt.wraps().value_at(ps(25)), 0);
    assert_eq!(cnt.wraps().seek_from(ps(25), 0), Some(ps(25)));
    assert_eq!(cnt.wraps().seek_from(ps(200), 0), None);
    assert_eq!(cnt.next_change(ps(3)), Some(ps(30)));
}

/// A counter on a clock that stops: no further change, no seek past its count.
#[test]
fn a_counter_on_a_stopped_clock_holds() {
    let clock = Anchored::first(Clock::root().divide(10).gate(ClockEnable::Disabled));
    let cnt = Anchored::first(Counter::on(clock).wrap(9));
    assert_eq!(cnt.next_change(ps(0)), None);
    assert_eq!(cnt.seek_from(ps(0), 3), None);
    assert_eq!(cnt.seek_from(ps(0), 10), None);
    assert_eq!(cnt.wraps().next_change(ps(0)), None);
    assert_eq!(cnt.below(3).next_change(ps(0)), None);
    assert_eq!(cnt.reaches(3).next_change(ps(0)), None);
}

/// At the root clock's last count, and after a load there, no step follows.
#[test]
fn no_step_follows_the_last_count() {
    let root = Anchored::first(Counter::on(Anchored::first(Clock::root())).wrap(9));
    assert_eq!(root.next_change(Instant::MAX), None);
    assert_eq!(root.wraps().next_change(Instant::MAX), None);
    assert_eq!(root.reaches(3).next_change(Instant::MAX), None);
    assert_eq!(root.below(3).next_change(Instant::MAX), None);
    // a load far past the clock's last count: no step after it
    let far = Anchored::first(Counter::on(Anchored::first(Clock::root()))).load(Instant::MAX, 0);
    assert_eq!(far.next_change(Instant::MAX), None);
}

/// The value at the change instant is kept across a change of the wrap, the direction, or the clock, and an
/// unchanged form continues as itself.
#[test]
fn continuation_keeps_the_value() {
    let clock = Anchored::first(Clock::root().divide(10));
    let form = Counter::on(clock).wrap(9);
    let cnt = Anchored::first(form);
    assert_eq!(recompute(&cnt, form, ps(35)), cnt);
    let down = recompute(&cnt, form.direction(Direction::Down), ps(35));
    assert_eq!(down.value_at(ps(35)), 3);
    assert_eq!(down.value_at(ps(40)), 2);
    let short = recompute(&cnt, form.wrap(4), ps(35));
    assert_eq!(short.value_at(ps(50)), 0);
    // a counter on an unanchored form continues its clock: a divide change keeps the group position
    let own = |d| Counter::on(Clock::root().divide(d)).wrap(9);
    let mut cnt = Anchored::first(own(10));
    cnt = recompute(&cnt, own(20), ps(35));
    assert_eq!(cnt.value_at(ps(35)), 3);
    assert_eq!(cnt.next_change(ps(35)), Some(ps(50)));
    assert_eq!(recompute(&cnt, own(20), ps(60)), cnt);
    // a narrower width cuts the kept value
    let wide = Anchored::first(Counter::on(clock).wrap(99)).load(ps(0), 37);
    assert_eq!(
        recompute(&wide, Counter::on(clock).wrap(99).width(4), ps(0)).value_at(ps(0)),
        5
    );
}

/// An unanchored counter read as an anchored value behaves as its first anchoring, its clock too.
#[test]
fn an_unanchored_counter_reads_as_its_first_anchoring() {
    let form = Counter::on(Clock::root().divide(10)).wrap(9);
    let raw = Anchored(form);
    assert_eq!(raw.value_at(ps(35)), 3);
    assert_eq!(raw.carried(ps(0)), Anchored::first(form));
}

/// The record of `Anchored<Counter>::formula` evaluated as generated code does
/// (`sim_types::image::formula_value`) gives `value_at` at every instant from the record's start on, for counters
/// on divided, gated, stopped, and recomputed clocks, both directions, widths 3 to 32, wraps from 0 to the full
/// range, and loads above the top, at 64 instants each up to 2^48 ps later.
#[test]
fn the_formula_record_is_value_at_bit_for_bit() {
    let mut s = 0x9E37_79B9_7F4A_7C15_u64;
    let mut rnd = move |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n.max(1)
    };
    let mut served = 0;
    for case in 0..4_000 {
        let d = u32::try_from(1 + rnd(9)).unwrap() * if case % 3 == 0 { 1 } else { 997 };
        let bits = [32, 16, 8, 3][usize::try_from(rnd(4)).unwrap()];
        let top = match rnd(3) {
            0 => u32::MAX,
            1 => u32::try_from(rnd(20)).unwrap(),
            _ => u32::try_from(rnd(1 << bits)).unwrap(),
        };
        let dir = if rnd(2) == 0 {
            Direction::Up
        } else {
            Direction::Down
        };
        let enable = ClockEnable::from(rnd(5) != 0);
        let root = Anchored::first(Clock::root().divide(d));
        let form = |c: Clock, e| Counter::on(c.gate(e)).wrap(top).direction(dir).width(bits);
        let mut counter = Anchored::first(form(*root, ClockEnable::Enabled));
        let at = rnd(1 << 20);
        if rnd(2) == 0 {
            counter = counter.load(ps(at), u32::try_from(rnd(1 << bits)).unwrap());
        }
        let at2 = at + rnd(1 << 16);
        let d2 = u32::try_from(1 + rnd(7)).unwrap();
        counter = recompute(&counter, form(root.divide(d2), enable), ps(at2));
        let from = at2 + rnd(1 << 12);
        let rec = counter.formula(ps(from)).unwrap();
        served += 1;
        for _ in 0..64 {
            let span = 8 + rnd(40);
            let t = from + rnd(1 << span);
            assert_eq!(
                sim_types::image::formula_value(&rec, t),
                counter.value_at(ps(t)),
                "case {case} at {t}: {counter:?}"
            );
        }
    }
    assert_eq!(served, 4_000);
}

/// The formula's boundaries against `value_at`: the first edge after the record's start and the instant before it, the
/// step before the first wrap and the wrap, a down count through 0 onto its top, a full 32-bit top, and a stopped
/// clock, whose count stays.
#[test]
fn a_formula_meets_value_at_at_its_edges_and_wraps() {
    let up = Anchored::first(
        Counter::on(Anchored::first(Clock::root().divide(10)))
            .wrap(4)
            .width(8),
    );
    let down = Anchored::first(
        Counter::on(Anchored::first(Clock::root().divide(10)))
            .wrap(4)
            .direction(Direction::Down),
    )
    .load(ps(3), 1);
    let full = Anchored::first(Counter::on(Anchored::first(Clock::root().divide(10))));
    let stopped = recompute(
        &up,
        Counter::on(Clock::root().divide(10).gate(ClockEnable::Disabled))
            .wrap(4)
            .width(8),
        ps(25),
    );
    for (name, counter, ts) in [
        ("up", up, vec![9, 10, 39, 40, 49, 50]),
        ("down", down, vec![9, 10, 19, 20, 29, 30, 1_000]),
        ("full", full, vec![10 * u64::from(u32::MAX), 10 << 32]),
        ("stopped", stopped, vec![25, 26, 1 << 40]),
    ] {
        let rec = counter
            .formula(ps(3))
            .unwrap_or_else(|| counter.formula(ps(25)).unwrap());
        for t in ts {
            assert_eq!(
                sim_types::image::formula_value(&rec, t),
                counter.value_at(ps(t)),
                "{name} at {t}"
            );
        }
    }
    assert_eq!(
        stopped.formula(ps(25)).map(|r| r.words()[0]),
        Some(u64::MAX)
    );
    assert_eq!(full.value_at(ps(10 << 32)), 0, "the full range wrapped");
}

/// The formula's limits: a clock with edges at fractional picoseconds (48 MHz: 62 500 / 3 ps) gives no record, and
/// neither does an instant before the counter's anchor.
#[test]
fn a_fractional_grid_or_an_instant_before_the_anchor_gives_no_formula() {
    let mhz48 = Anchored::first(Clock::root().ratio(3, 62_500));
    let counter = Anchored::first(Counter::on(mhz48));
    assert_eq!(counter.formula(ps(0)), None, "48 MHz: fractional edges");
    let whole = Anchored::first(Counter::on(Anchored::first(Clock::root().divide(4))));
    let loaded = whole.load(ps(100), 7);
    assert_eq!(loaded.formula(ps(99)), None, "before the anchor");
    assert!(loaded.formula(ps(100)).is_some());
}

/// A counter fits the bits that hold every value it takes from its anchor on, up to its highest: its top (`0xFFFF`
/// counting up from 0), its start counting down (`0x100`, top `0x10`), its width's maximum counting up from above
/// its top (16 bits, top 9, from 65 534), and only 0 for a counter that holds 0.
#[test]
fn a_counter_fits_the_bits_of_its_highest_value() {
    let clock = || Anchored::first(Clock::root().divide(10));
    let up = Anchored::first(Counter::on(clock()).wrap(0xFFFF));
    assert!(up.fits(0xFFFF) && !up.fits(0x7FFF), "up to its top");
    let down = Anchored::first(Counter::on(clock()).wrap(0x10).direction(Direction::Down))
        .load(ps(0), 0x100);
    assert!(down.fits(0x1FF) && !down.fits(0xFF), "down from its start");
    let above = Anchored::first(Counter::on(clock()).wrap(9).width(16)).load(ps(0), 65_534);
    assert!(
        above.fits(0xFFFF) && !above.fits(0x7FFF),
        "the roll-over at the width"
    );
    let zero = Anchored::first(Counter::on(clock()).wrap(0));
    assert!(zero.fits(0), "0 alone");
}
