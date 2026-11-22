//! The timeline contract on every framework timeline, re-anchored values included (`check_timeline`,
//! `check_seek`), the canonical continuation, the coincidence of edges along a chain, the folding of the form,
//! and brute-force oracles for counters, their queries, and continuous latches through every re-anchor.

use proptest::prelude::*;
use sim_periph::time::check::{
    anchor, check_seek, check_timeline, continued, first_set, load, restart, stamp,
};
use sim_periph::time::{
    Anchored, Clock, ClockEnable, Counter, Direction, Latch, LatchSource, Seek, Step, Timeline,
    TimelineExt,
};
use sim_types::Instant;

fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Divide(u32),
    Gate(bool),
    Ratio(u32, u32),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (1u32..=12).prop_map(Op::Divide),
        2 => any::<bool>().prop_map(Op::Gate),
        1 => (1u32..=4, 1u32..=4).prop_map(|(n, m)| Op::Ratio(n, m)),
    ]
}

/// A chain on `source`; a ratio stands behind a divide by 4, so no period falls below 1 ps.
fn build(source: Clock, ops: &[Op]) -> Clock {
    ops.iter().fold(source, |c, o| match *o {
        Op::Divide(n) => c.divide(n),
        Op::Gate(e) => c.gate(ClockEnable::from(e)),
        Op::Ratio(n, m) => c.divide(4).ratio(n.into(), m.into()),
    })
}

fn chain() -> impl Strategy<Value = Vec<Op>> {
    prop::collection::vec(op(), 0..6)
}

/// Re-anchors: `(dt, ops, restart)`, a continuation with the chain `ops` at `t += dt`, or a restart there.
fn reanchors() -> impl Strategy<Value = Vec<(u64, Vec<Op>, bool)>> {
    prop::collection::vec((1u64..400, chain(), prop::bool::weighted(0.15)), 0..6)
}

/// The clock of `first` re-anchored by `steps`, with the instants of the re-anchors; the count continues at each.
fn anchored(first: &[Op], steps: &[(u64, Vec<Op>, bool)]) -> (Anchored<Clock>, Vec<u64>) {
    let mut c = anchor(build(Clock::root(), first));
    let (mut t, mut at) = (0, vec![]);
    for (dt, ops, again) in steps {
        t += dt;
        let before = c.value_at(ps(t));
        c = if *again {
            restart(&c, ps(t))
        } else {
            continued(&c, build(Clock::root(), ops), ps(t))
        };
        assert_eq!(c.value_at(ps(t)), before, "the count continues at {t}");
        at.push(t);
    }
    (c, at)
}

/// The edges of `c` after `from` up to `end`.
fn edges(c: &Anchored<Clock>, from: u64, end: u64) -> Vec<u64> {
    let mut out = vec![];
    let mut t = ps(from);
    while let Some(e) = c.next_change(t).filter(|e| e.as_ps() <= end) {
        out.push(e.as_ps());
        t = e;
    }
    out
}

/// The output edges up to `end` of a chain of `(enable, divide)` pairs on the root, stepped edge by edge.
fn brute(pairs: &[(bool, u32)], end: u64) -> Vec<u64> {
    let mut phases = vec![0; pairs.len()];
    (1..=end)
        .filter(|_| {
            pairs
                .iter()
                .zip(&mut phases)
                .all(|(&(enable, div), phase)| {
                    if !enable {
                        return false;
                    }
                    *phase = (*phase + 1) % div;
                    *phase == 0
                })
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn anchored_clocks_keep_the_contract(first in chain(), steps in reanchors()) {
        let (c, _) = anchored(&first, &steps);
        check_timeline(&c);
        check_seek(&c);
    }

    #[test]
    fn a_clock_count_never_falls(
        first in chain(),
        steps in reanchors(),
        mut ts in prop::collection::vec(0u64..4_000, 2..12),
    ) {
        let (c, _) = anchored(&first, &steps);
        ts.sort_unstable();
        for w in ts.windows(2) {
            prop_assert!(c.value_at(ps(w[0])) <= c.value_at(ps(w[1])));
        }
    }

    /// Spike finding 6: continuing with the unchanged form gives the identical value.
    #[test]
    fn an_unchanged_form_continues_as_itself(first in chain(), steps in reanchors(), dt in 0u64..500) {
        let (c, at) = anchored(&first, &steps);
        let form = match steps.last() {
            Some((_, ops, false)) => ops.clone(),
            Some((_, _, true)) => return Ok(()), // a restart has no form of its own to compare with
            None => first.clone(),
        };
        let t = ps(at.last().copied().unwrap_or(0) + dt);
        prop_assert_eq!(continued(&c, build(Clock::root(), &form), t), c);
    }

    /// After any sequence of divide, gate, source re-anchor, and ratio changes, every edge of a divide or a gate is
    /// an edge of its parent, and every ratio origin is: the `n`-th ratio edge after a change is the parent's
    /// `m`-th edge after its first edge at or after the change.
    #[test]
    fn edges_coincide_along_a_chain(
        steps in prop::collection::vec((1u64..400, chain(), any::<bool>(), 1u32..5), 0..6),
        (n, m) in (1u32..=4, 1u32..=4),
    ) {
        let parent_form = |ops: &[Op]| build(Clock::root().divide(4), ops);
        let mut parent = anchor(parent_form(&[]));
        let mut child = anchor(Clock::from(parent).divide(2));
        let mut pll = anchor(Clock::from(parent).divide(4).ratio(5, 1));
        let (mut t, mut parent_edges, mut child_edges) = (0, vec![], vec![]);
        for (dt, ops, e, d) in &steps {
            parent_edges.extend(edges(&parent, t, t + dt));
            child_edges.extend(edges(&child, t, t + dt));
            t += dt;
            parent = continued(&parent, parent_form(ops), ps(t));
            child = continued(&child, Clock::from(parent).gate(ClockEnable::from(*e)).divide(*d), ps(t));
        }
        parent_edges.extend(edges(&parent, t, t + 2_000));
        for edge in child_edges.into_iter().chain(edges(&child, t, t + 2_000)) {
            prop_assert!(parent_edges.contains(&edge), "child edge {} is no parent edge", edge);
        }
        let t = t + 7;
        pll = continued(&pll, Clock::from(parent).divide(4).ratio(n.into(), m.into()), ps(t));
        if let Some(origin) = parent.next_change(ps(t - 1)) {
            let nth = pll.seek_from(ps(t), pll.value_at(ps(t)) + u64::from(n));
            let mth = parent.seek_from(origin, parent.value_at(origin) + 4 * u64::from(m));
            prop_assert_eq!(nth, mth);
        }
    }

    /// A chain of at most two (gate, divide) pairs is exact: its edges are the brute-force chain's.
    #[test]
    fn a_chain_of_two_pairs_is_exact(pairs in prop::collection::vec((any::<bool>(), 1u32..6), 1..=2)) {
        let form = pairs.iter().fold(Clock::root(), |c, &(e, d)| c.gate(ClockEnable::from(e)).divide(d));
        prop_assert_eq!(edges(&anchor(form), 0, 300), brute(&pairs, 300));
    }

    #[test]
    fn step_chains_keep_the_contract(first in 0u8..3, steps in prop::collection::vec((0u64..200, 0u8..3), 0..4)) {
        let s = Step::now(first);
        let tl = match steps.as_slice() {
            [] => s.left().left(),
            [(a, x)] => s.then_at(ps(*a), *x).right().left(),
            [(a, x), (b, y)] => s.then_at(ps(*a), *x).then_at(ps(*b), *y).left().right(),
            [(a, x), (b, y), (c, z), ..] => {
                s.then_at(ps(*a), *x).then_at(ps(*b), *y).then_at(ps(*c), *z).right().right()
            }
        };
        check_timeline(&tl);
        check_seek(&tl);
        check_timeline(&tl.map(|v| v % 2));
        check_timeline(&tl.zip(Step::events(&stamp(steps.first().map(|s| ps(s.0))))));
    }

    #[test]
    fn count_steps_and_events_keep_the_contract(
        first in chain(),
        steps in reanchors(),
        count in 0u64..40,
        at in 0u64..900,
    ) {
        let (c, _) = anchored(&first, &steps);
        check_timeline(&Step::now(false).then_at_count(c, count, true));
        check_seek(&Step::now(false).then_at_count(c, count, true));
        check_timeline(&Step::events(&stamp(Some(ps(at)))));
        check_seek(&Step::now(at));
        check_seek(&Step::now(at).left::<Step<u64>>());
        check_seek(&Step::now(at).right::<Step<u64>>());
        check_timeline(&Step::now(false).then_at_count(c, count, true).left::<Step<bool>>());
        check_timeline(&Step::now(at).right::<Step<u64>>());
    }
}

/// One edge of the brute-force counter: the next value and whether the step is a wrap.
fn step(v: u32, top: u32, dir: Direction) -> (u32, bool) {
    match dir {
        Direction::Up if v == top => (0, true),
        Direction::Up if v == u32::MAX => (0, false),
        Direction::Up => (v + 1, false),
        Direction::Down if v == 0 => (top, true),
        Direction::Down => (v - 1, false),
    }
}

/// The brute-force history: the counter's value, and the instants that set each latch.
struct History {
    v: u32,
    reached: Vec<u64>,
    went_below: Vec<u64>,
    wrapped_or_ug: Vec<u64>,
}

impl History {
    fn edge(&mut self, edge: u64, top: u32, dir: Direction, v: u32) {
        let old = self.v;
        let (new, wrap) = step(old, top, dir);
        self.v = new;
        if new == v && old != v {
            self.reached.push(edge);
        }
        if new < v && old >= v {
            self.went_below.push(edge);
        }
        if wrap {
            self.wrapped_or_ug.push(edge);
        }
    }
}

fn set_since(sets: &[u64], cleared: Option<Instant>, at: u64) -> bool {
    let from = cleared.map_or(0, Instant::as_ps);
    sets.iter().any(|&s| s >= from && s <= at)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    /// A counter on root / d against a brute-force step simulation through loads, ARR and direction changes,
    /// clears, and UG events; three latches (`reaches(v)`, `below(v)`, and `wraps().either(events)`) through every
    /// re-anchor and clear against the history of their sets at edges; the contract on every query after each.
    #[test]
    fn counters_and_continuous_latches_match_brute_force(
        d in 1u64..6,
        top0 in 0u32..6,
        v in 0u32..7,
        events in prop::collection::vec((1u64..30, 0u8..5, 0u32..8), 0..12),
    ) {
        let clock = anchor(Clock::root().divide(u32::try_from(d).unwrap()));
        let (mut top, mut dir) = (top0, Direction::Up);
        let form = |top: u32, dir: Direction| Counter::on(clock).wrap(top).direction(dir);
        let mut cnt = anchor(form(top, dir));
        let (mut cleared, mut ug): (Option<Instant>, Option<Instant>) = (None, None);
        let mut reach = anchor(Latch::since(cnt.reaches(v), &stamp(cleared)));
        let mut below = anchor(Latch::since(cnt.below(v), &stamp(cleared)));
        let mut uif = anchor(Latch::since(cnt.wraps().either(Step::events(&stamp(ug))), &stamp(cleared)));
        let mut h = History { v: 0, reached: vec![], went_below: vec![], wrapped_or_ug: vec![] };
        let (mut t, mut edge) = (0u64, d);
        for (dt, kind, x) in events {
            t += dt;
            while edge <= t {
                h.edge(edge, top, dir, v);
                prop_assert_eq!(cnt.value_at(ps(edge)), h.v, "value at edge {}", edge);
                prop_assert_eq!(reach.value_at(ps(edge)), set_since(&h.reached, cleared, edge));
                prop_assert_eq!(below.value_at(ps(edge)), set_since(&h.went_below, cleared, edge));
                prop_assert_eq!(uif.value_at(ps(edge)), set_since(&h.wrapped_or_ug, cleared, edge));
                edge += d;
            }
            match kind {
                0 => { cnt = load(&cnt, ps(t), x); h.v = x; }
                1 => { top = x; cnt = continued(&cnt, form(top, dir), ps(t)); }
                2 => {
                    dir = if dir == Direction::Up { Direction::Down } else { Direction::Up };
                    cnt = continued(&cnt, form(top, dir), ps(t));
                }
                3 => cleared = Some(ps(t)),
                _ => { ug = Some(ps(t)); h.wrapped_or_ug.push(t); }
            }
            reach = continued(&reach, Latch::since(cnt.reaches(v), &stamp(cleared)), ps(t));
            below = continued(&below, Latch::since(cnt.below(v), &stamp(cleared)), ps(t));
            uif = continued(&uif, Latch::since(cnt.wraps().either(Step::events(&stamp(ug))), &stamp(cleared)), ps(t));
            prop_assert_eq!(cnt.value_at(ps(t)), h.v);
            prop_assert_eq!(reach.value_at(ps(t)), set_since(&h.reached, cleared, t));
            prop_assert_eq!(below.value_at(ps(t)), set_since(&h.went_below, cleared, t));
            prop_assert_eq!(uif.value_at(ps(t)), set_since(&h.wrapped_or_ug, cleared, t));
            check_timeline(&cnt);
            check_seek(&cnt);
            check_timeline(&cnt.wraps());
            check_seek(&cnt.wraps());
            check_timeline(&cnt.reaches(v));
            check_seek(&cnt.reaches(v));
            check_timeline(&cnt.below(v));
            check_seek(&cnt.below(v));
            check_timeline(&reach);
            check_timeline(&below);
            check_timeline(&uif);
        }
    }

    /// Each latch source's first set from any instant is the brute-force first event at or after it; the step the
    /// counter took at the load's instant, before the load, is an event of that instant.
    #[test]
    fn latch_sources_find_their_first_event(
        d in 1u64..6,
        top in 0u32..6,
        v in 0u32..7,
        load_at in 0u64..60,
        x in 0u32..8,
        from in 0u64..200,
    ) {
        let clock = anchor(Clock::root().divide(u32::try_from(d).unwrap()));
        let cnt = load(&anchor(Counter::on(clock).wrap(top)), ps(load_at), x);
        // the motion before the load, of which only the step at `load_at` itself is an event of the loaded counter
        let mut h = History { v: 0, reached: vec![], went_below: vec![], wrapped_or_ug: vec![] };
        let mut edge = d;
        while edge <= load_at {
            h.edge(edge, top, Direction::Up, v);
            edge += d;
        }
        for sets in [&mut h.reached, &mut h.went_below, &mut h.wrapped_or_ug] {
            sets.retain(|&s| s == load_at);
        }
        h.v = x;
        while edge <= 400 {
            h.edge(edge, top, Direction::Up, v);
            edge += d;
        }
        let first = |sets: &[u64]| sets.iter().copied().find(|&s| s >= from).filter(|&s| s <= 300).map(ps);
        let within = |found: Option<Instant>| found.filter(|f| f.as_ps() <= 300);
        prop_assert_eq!(within(first_set(&cnt.reaches(v), ps(from))), first(&h.reached));
        prop_assert_eq!(within(first_set(&cnt.below(v), ps(from))), first(&h.went_below));
        prop_assert_eq!(within(first_set(&cnt.wraps(), ps(from))), first(&h.wrapped_or_ug));
    }
}
