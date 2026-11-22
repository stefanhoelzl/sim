//! The clock forms of time.md "Clocks", the folding of a chain into the form (a form holds two pairs of a gate and a
//! prescaler after one ratio), and the continuation rules of time.md "Anchor continuity with `#[continuous]`", with
//! their numbers worked out by hand in the comments.

use super::*;
use crate::time::testing::{ps, recompute};

fn first(form: Clock) -> Anchored<Clock> {
    Anchored::first(form)
}

/// The edges of `c` up to `end`, following `next_change` from `Instant::ZERO`.
fn edges(c: &Anchored<Clock>, end: u64) -> Vec<u64> {
    let mut out = vec![];
    let mut t = Instant::ZERO;
    while let Some(e) = c.next_change(t).filter(|e| e.as_ps() <= end) {
        out.push(e.as_ps());
        t = e;
    }
    out
}

/// The output edges up to `end` of a chain of `(enable, divide)` pairs on the root, stepped edge by edge.
fn brute(pairs: &[(bool, u64)], end: u64) -> Vec<u64> {
    let mut phases = vec![0; pairs.len()];
    let mut out = vec![];
    for t in 1..=end {
        let passes = pairs
            .iter()
            .zip(&mut phases)
            .all(|(&(enable, div), phase)| {
                if !enable {
                    return false;
                }
                *phase = (*phase + 1) % div;
                *phase == 0
            });
        if passes {
            out.push(t);
        }
    }
    out
}

fn hsi16() -> Anchored<Clock> {
    first(Clock::root().divide(62_500))
}

// ----- the operations of time.md's table ---------------------------------------------------------------------

#[test]
fn the_root_clock_counts_picoseconds() {
    let root = first(Clock::root());
    assert_eq!(root.value_at(ps(0)), 0);
    assert_eq!(root.value_at(ps(12_345)), 12_345);
    assert_eq!(root.next_change(ps(7)), Some(ps(8)));
}

#[test]
fn divide_gives_every_nth_parent_edge() {
    let c = hsi16();
    assert_eq!(c.value_at(ps(62_499)), 0);
    assert_eq!(c.value_at(ps(62_500)), 1);
    assert_eq!(c.next_change(ps(0)), Some(ps(62_500)));
    assert_eq!(c.seek_from(ps(0), 3), Some(ps(187_500)));
    // every edge of the divided clock is an edge of its parent
    let parent = first(Clock::root().divide(3));
    let child = first(Clock::from(parent).divide(4));
    let parent_edges = edges(&parent, 200);
    assert!(edges(&child, 200).iter().all(|e| parent_edges.contains(e)));
    assert_eq!(edges(&child, 40), [12, 24, 36]);
}

#[test]
fn a_closed_gate_holds_the_count() {
    let off = first(Clock::root().divide(10).gate(ClockEnable::from(false)));
    assert_eq!(off.value_at(ps(1_000)), 0);
    assert_eq!(off.next_change(ps(0)), None);
    assert_eq!(off.seek_from(ps(0), 1), None);
    let on = first(Clock::root().divide(10).gate(ClockEnable::from(true)));
    assert_eq!(edges(&on, 30), [10, 20, 30]);
}

/// A PLL: 16 MHz x 15 / 3 = 80 MHz, 12 500 ps: every edge whole, every 5th an HSI16 edge. The VCO alone, 240 MHz
/// (4 166.67 ps): rounded up once per edge, no drift after 15 million edges.
#[test]
fn a_ratio_then_a_divide_is_exact() {
    let pll = first(Clock::from(hsi16()).ratio(15, 1).divide(3));
    for k in 1..=10 {
        assert_eq!(pll.seek_from(ps(0), k), Some(ps(12_500 * k)));
    }
    let vco = first(Clock::from(hsi16()).ratio(15, 1));
    assert_eq!(vco.seek_from(ps(0), 1), Some(ps(4_167)));
    assert_eq!(vco.seek_from(ps(0), 15), Some(ps(62_500)));
    assert_eq!(vco.seek_from(ps(0), 15_000_000), Some(ps(62_500_000_000)));
}

#[test]
fn a_mux_takes_the_selected_arms_edges() {
    let a = first(Clock::root().divide(10));
    let b = first(Clock::root().divide(15));
    let mux = |sel: bool| if sel { Clock::from(a) } else { Clock::from(b) };
    let m = first(mux(true));
    assert_eq!(edges(&m, 30), [10, 20, 30]);
    let m = recompute(&m, mux(false), ps(31));
    assert_eq!(m.value_at(ps(31)), 3);
    assert_eq!(m.next_change(ps(31)), Some(ps(45)));
}

#[test]
fn clock_enable_converts_an_enable_bit() {
    assert_eq!(ClockEnable::from(true), ClockEnable::Enabled);
    assert_eq!(ClockEnable::from(false), ClockEnable::Disabled);
}

// ----- the RCC chain of time.md ------------------------------------------------------------------------------

/// HSI16 -> PLL1 (N 10, M 1, R 1: 160 MHz) -> SYSCLK -> HPRE 2, PPRE1 4 -> TIM2EN: 20 MHz, every edge a SYSCLK
/// edge. The PLL is first anchored at N 20 and configured at 105 000 ps: its origin is HSI16's next edge,
/// 125 000 ps, so its first edge 131 250 ps. SWS switches at 140 000 ps: SYSCLK's next edge is `PLL1_R`'s 143 750 ps;
/// its count 2 (HSI16 edges at 62 500 and 125 000) continues.
#[test]
fn the_rcc_chain_switches_to_the_pll_on_its_own_grid() {
    let hsi16 = first(Clock::root().divide(62_500).gate(ClockEnable::Enabled));
    let pll1_r = |n: u64| Clock::from(hsi16).ratio(n, 1).divide(1);
    let mut pll = first(pll1_r(20));
    assert_eq!(pll.next_change(ps(0)), Some(ps(3_125)));
    pll = recompute(&pll, pll1_r(10), ps(105_000));
    assert_eq!(pll.next_change(ps(105_000)), Some(ps(131_250)));
    let mut sysclk = first(Clock::from(hsi16));
    sysclk = recompute(&sysclk, Clock::from(pll), ps(140_000));
    assert_eq!(sysclk.value_at(ps(140_000)), 2);
    assert_eq!(sysclk.next_change(ps(140_000)), Some(ps(143_750)));
    let tim2_ker_ck = first(
        Clock::from(sysclk)
            .divide(2)
            .divide(4)
            .gate(ClockEnable::Enabled),
    );
    let tim2 = edges(&tim2_ker_ck, 300_000);
    let sys = edges(&sysclk, 300_000);
    assert!(tim2.iter().all(|e| sys.contains(e)));
    // 8 SYSCLK edges after 140 000: 143 750 + 7 * 6 250
    assert_eq!(tim2.first(), Some(&187_500));
    assert_eq!(tim2.get(1), Some(&237_500));
}

// ----- the folding into the form -----------------------------------------------------------------------------

#[test]
fn consecutive_divides_multiply() {
    let c = Clock::root().divide(2).divide(3);
    assert_eq!(c, Clock::root().divide(6));
    assert_eq!(edges(&first(c), 40), brute(&[(true, 2), (true, 3)], 40));
}

#[test]
fn consecutive_gates_join() {
    let on = ClockEnable::Enabled;
    let off = ClockEnable::Disabled;
    assert_eq!(Clock::root().gate(on).gate(off), Clock::root().gate(off));
    assert_eq!(Clock::root().gate(off).gate(on), Clock::root().gate(off));
    assert_eq!(
        edges(&first(Clock::root().divide(3).gate(on).gate(on)), 9),
        brute(&[(true, 3), (true, 1)], 9)
    );
    assert_eq!(
        edges(&first(Clock::root().divide(3).gate(on).gate(off)), 9),
        brute(&[(true, 3), (false, 1)], 9)
    );
}

#[test]
fn what_stands_before_a_ratio_folds_into_it() {
    // the timer x2 of RM0456 r7 §11.4.15: a ratio after a divide
    assert_eq!(
        Clock::root().divide(4).ratio(2, 1),
        Clock::root().ratio(2, 4)
    );
    assert_eq!(
        edges(&first(Clock::root().divide(4).ratio(2, 1)), 8),
        [2, 4, 6, 8]
    );
    assert_eq!(
        Clock::root().gate(ClockEnable::Disabled).ratio(2, 1),
        Clock::root().ratio(2, 1).gate(ClockEnable::Disabled)
    );
    assert_eq!(
        Clock::root().ratio(2, 3).divide(5).ratio(7, 11),
        Clock::root().ratio(14, 165)
    );
}

/// The chains of the RCC, TIM, USART, and system timer models fit the form exactly: their edges are the
/// brute-force chain's.
#[test]
fn the_chains_of_the_models_fit_the_form() {
    let on = ClockEnable::Enabled;
    // RCC pclk1().gate(en): divide HPRE, divide PPRE, gate
    assert_eq!(
        edges(&first(Clock::root().divide(2).divide(3).gate(on)), 60),
        brute(&[(true, 6), (true, 1)], 60)
    );
    // HSI16: divide, gate
    assert_eq!(
        edges(&first(Clock::root().divide(5).gate(on)), 60),
        brute(&[(true, 5), (true, 1)], 60)
    );
    // TIM: ker_ck.gate(CEN).divide(PSC + 1) on an anchored input; SysTick: source.gate(ENABLE)
    let ker = first(Clock::root().divide(5));
    assert_eq!(
        edges(&first(ker.gate(on).divide(3)), 60),
        brute(&[(true, 5), (true, 3)], 60)
    );
    assert_eq!(
        edges(&first(ker.gate(on)), 60),
        brute(&[(true, 5), (true, 1)], 60)
    );
    // USART: the kernel clock divided by the oversampling
    assert_eq!(
        edges(&first(ker.divide(4)), 60),
        brute(&[(true, 5), (true, 4)], 60)
    );
}

/// root / 10, gate g2, / 4, gate g3, / 2 folds into (g2 && g3, / 8): exact except across g3's restart. The exact
/// chain anchors its middle: x = root / 10, gate g2, / 4 as its own clock, then x, gate g3, / 2.
/// g2 off at 45 and on at 73: both stop the /4 at phase 0 (four /10 edges through 45): next edge 110 either way.
/// g3 off at 45 and on at 73: exact, the /4 runs on and its edge at 80 completes the /2 (one /4 edge at 40 before
/// the close): 80; folded, the /8 stops at phase 4: 110.
#[test]
fn a_third_pair_folds_and_differs_only_across_its_gate() {
    let pair = |g2: bool, g3: bool| {
        let (g2, g3) = (ClockEnable::from(g2), ClockEnable::from(g3));
        let folded = Clock::root()
            .divide(10)
            .gate(g2)
            .divide(4)
            .gate(g3)
            .divide(2);
        (folded, Clock::root().divide(10).gate(g2).divide(4), g3)
    };
    let run = |toggle_g2: bool| {
        let (f0, x0, _) = pair(true, true);
        let (mut folded, mut x) = (first(f0), first(x0));
        let mut y = first(Clock::from(x).gate(ClockEnable::Enabled).divide(2));
        assert_eq!(edges(&folded, 80), [80]);
        assert_eq!(edges(&y, 80), [80]);
        for (t, on) in [(45, false), (73, true)] {
            let (f, xf, g3) = if toggle_g2 {
                pair(on, true)
            } else {
                pair(true, on)
            };
            folded = recompute(&folded, f, ps(t));
            x = recompute(&x, xf, ps(t));
            y = recompute(&y, Clock::from(x).gate(g3).divide(2), ps(t));
        }
        (folded.next_change(ps(73)), y.next_change(ps(73)))
    };
    assert_eq!(run(true), (Some(ps(110)), Some(ps(110))));
    assert_eq!(run(false), (Some(ps(110)), Some(ps(80))));
}

// ----- the edge cases of the form ----------------------------------------------------------------------------

/// A period below 1 ps puts two edges on one instant: such a clock never ticks.
#[test]
fn a_sub_picosecond_ratio_never_ticks() {
    let c = first(Clock::root().ratio(2, 1));
    assert_eq!(c.next_change(ps(0)), None);
    assert_eq!(c.value_at(ps(1_000)), 0);
}

/// root / (2^32 - 1)^2: the first edge at 18 446 744 065 119 617 025 ps fits, the next one is past `Instant::MAX`.
#[test]
fn an_edge_past_the_end_never_comes() {
    let c = first(Clock::root().divide(u32::MAX).divide(u32::MAX));
    let edge = u64::from(u32::MAX) * u64::from(u32::MAX);
    assert_eq!(c.next_change(ps(0)), Some(ps(edge)));
    assert_eq!(c.next_change(ps(edge)), None);
    assert_eq!(c.value_at(Instant::MAX), 1);
    assert_eq!(c.edge_instant(2), Ok(Instant::MAX));
}

#[test]
fn a_zero_or_overflowing_operation_never_ticks() {
    for c in [
        Clock::root().divide(0),
        Clock::root().ratio(0, 1),
        Clock::root().ratio(1, 0),
        Clock::root().ratio(u64::MAX, 1).ratio(u64::MAX, 1),
        Clock::root()
            .divide(u32::MAX)
            .divide(u32::MAX)
            .divide(u32::MAX),
        Clock::root()
            .divide(u32::MAX)
            .divide(u32::MAX)
            .ratio(1, 1)
            .divide(u32::MAX)
            .divide(u32::MAX)
            .ratio(1, 3),
        Clock::root()
            .divide(u32::MAX)
            .ratio(1, u64::from(u32::MAX))
            .divide(u32::MAX)
            .ratio(1, u64::from(u32::MAX)),
        Clock::root()
            .ratio(u64::from(u32::MAX), 1)
            .ratio(u64::from(u32::MAX), 1)
            .ratio(u64::from(u32::MAX), 1),
    ] {
        assert_eq!(first(c).next_change(ps(0)), None, "{c:?}");
    }
    // a ratio over a stopped clock
    let stopped = first(Clock::root().gate(ClockEnable::Disabled));
    assert_eq!(
        first(Clock::from(stopped).ratio(2, 1)).next_change(ps(0)),
        None
    );
}

/// An unanchored form read as an anchored value behaves as its first anchoring.
#[test]
fn an_unanchored_form_reads_as_its_first_anchoring() {
    let form = Clock::root().divide(10);
    let raw = Anchored(form);
    assert_eq!(raw.value_at(ps(25)), 2);
    assert_eq!(raw.next_change(ps(25)), Some(ps(30)));
    assert_eq!(raw.seek_from(ps(0), 2), Some(ps(20)));
    assert_eq!(raw.carried(ps(0)), first(form));
}

/// `seek_edges_after(t, n)` is `seek_count` of the count at `t` plus `n`, on an unanchored form and on an anchored
/// clock: `n = 0` is `t` itself, before the anchor the edges count from the anchor's.
#[test]
fn the_nth_edge_after_an_instant_is_the_seek_of_the_count_plus_n() {
    let re_anchored = recompute(
        &first(Clock::root().divide(10)),
        Clock::root().divide(20),
        ps(25),
    );
    for c in [Clock::root().divide(10), re_anchored.0] {
        for (t, n) in [
            (ps(0), 0),
            (ps(3), 1),
            (ps(25), 1),
            (ps(25), 3),
            (ps(30), 2),
        ] {
            let seek = c.seek_count(t, c.count_at(t) + n);
            assert_eq!(c.seek_edges_after(t, n), seek, "{c:?} at {t:?} plus {n}");
        }
    }
    assert_eq!(
        Clock::root().divide(10).seek_edges_after(ps(25), 2),
        Some(ps(40))
    );
    assert_eq!(re_anchored.0.seek_edges_after(ps(3), 1), Some(ps(40)));
    assert_eq!(re_anchored.0.seek_edges_after(ps(3), 0), Some(ps(3)));
}

// ----- anchored values: the mark, before the anchor, edge_instant --------------------------------------------

/// A chain built on an anchored input (through `Deref`) keeps the input's edges across the input's re-anchor:
/// ker 100 MHz, the chain / 2 (edges at 20 000 k); at 25 000 ker changes to 50 MHz (phase 5 000 kept: next edges
/// 40 000, 60 000), the chain's phase 2 % 2 = 0: its next edge is the 2nd new ker edge, 60 000.
#[test]
fn a_chain_on_an_anchored_input_follows_its_edges() {
    let mut ker = first(Clock::root().divide(10_000));
    let mut chain = first(ker.gate(ClockEnable::Enabled).divide(2));
    assert_eq!(edges(&chain, 40_000), [20_000, 40_000]);
    ker = recompute(&ker, Clock::root().divide(20_000), ps(25_000));
    assert_eq!(ker.next_change(ps(25_000)), Some(ps(40_000)));
    chain = recompute(&chain, ker.gate(ClockEnable::Enabled).divide(2), ps(25_000));
    assert_eq!(chain.value_at(ps(25_000)), 1);
    assert_eq!(chain.next_change(ps(25_000)), Some(ps(60_000)));
}

/// Before its anchor a re-anchored clock is constant at its count there, and its next change is its first edge
/// after the anchor.
#[test]
fn a_clock_is_constant_before_its_anchor() {
    let c = recompute(
        &first(Clock::root().divide(10)),
        Clock::root().divide(20),
        ps(25),
    );
    assert_eq!(c.value_at(ps(3)), 2);
    assert_eq!(c.value_at(ps(25)), 2);
    // phase 5 of / 10 kept into / 20: 15 more root edges, 40
    assert_eq!(c.next_change(ps(3)), Some(ps(40)));
    assert_eq!(c.seek_from(ps(3), 2), Some(ps(3)));
    assert_eq!(c.seek_from(ps(3), 1), None);
}

#[test]
fn edge_instant_answers_below_at_and_above_the_anchors_count() {
    let fresh = first(Clock::root().divide(10));
    assert_eq!(fresh.edge_instant(0), Ok(Instant::ZERO));
    assert_eq!(fresh.edge_instant(3), Ok(ps(30)));
    let moved = recompute(&fresh, Clock::root().divide(20), ps(25));
    assert_eq!(moved.edge_instant(1), Err(BeforeAnchor));
    assert_eq!(moved.edge_instant(2), Ok(ps(25)));
    assert_eq!(moved.edge_instant(3), Ok(ps(40)));
    let stopped = recompute(
        &fresh,
        Clock::root().divide(10).gate(ClockEnable::Disabled),
        ps(25),
    );
    assert_eq!(stopped.edge_instant(3), Ok(Instant::MAX));
    assert_eq!(
        BeforeAnchor.to_string(),
        "the edge lies before the anchor of the clock"
    );
}

/// `edge_grid(first)`: the exact instant of edge `first` and the spacing, so edge `first + n` follows; none while
/// stopped and below the anchor's count; at the anchor's count only where the anchor lies one period before the
/// next edge. root / 10 fresh: edges 10, 20, ..; re-anchored at 25 to root / 20 (count 2, next edge 40, as above);
/// restarted at 25 instead (count 2, next edge 35, one period later).
#[test]
fn edge_grid_answers_stopped_below_at_and_above_the_anchors_count() {
    let grid = |c: &Anchored<Clock>, first: u64| {
        (c.edge_grid(Ticks::new(first))).map(|(exact, (p, d))| (exact, (p.get(), d.get())))
    };
    let fresh = first(Clock::root().divide(10));
    assert_eq!(grid(&fresh, 0), Some((0, (10, 1))), "on the grid at 0");
    assert_eq!(grid(&fresh, 3), Some((30, (10, 1))));
    let moved = recompute(&fresh, Clock::root().divide(20), ps(25));
    assert_eq!(grid(&moved, 1), None, "below the anchor's count");
    assert_eq!(grid(&moved, 2), None, "25 is no period before 40");
    assert_eq!(grid(&moved, 3), Some((40, (20, 1))));
    let restarted = fresh.restart(ps(25));
    assert_eq!(
        grid(&restarted, 2),
        Some((25, (10, 1))),
        "one period before 35"
    );
    assert_eq!(grid(&restarted, 4), Some((45, (10, 1))));
    let stopped = recompute(
        &fresh,
        Clock::root().divide(10).gate(ClockEnable::Disabled),
        ps(25),
    );
    assert_eq!(grid(&stopped, 2), None, "stopped");
}

// ----- continuation ------------------------------------------------------------------------------------------

/// Continuing with the unchanged form gives the value before itself, also after a restart.
#[test]
fn an_unchanged_form_continues_as_itself() {
    let form = Clock::root()
        .divide(10)
        .gate(ClockEnable::Enabled)
        .divide(3);
    let c = first(form);
    assert_eq!(recompute(&c, form, ps(55)), c);
    let restarted = c.restart(ps(55));
    assert_eq!(recompute(&restarted, form, ps(70)), restarted);
}

/// A form on another source with the same edges from the continuation on (the root clock restarted at 55, which
/// moves no edge) is the same form too: the value before stays.
#[test]
fn a_source_with_the_same_edges_continues_as_itself() {
    let c = first(Clock::root());
    let restarted = first(Clock::root()).restart(ps(55));
    assert_ne!(Clock::from(restarted), Clock::root(), "another source");
    assert_eq!(recompute(&c, Clock::from(restarted), ps(60)), c);
}

/// The case of `a_real_change_takes_effect_at_its_instant_and_notifies_once` in
/// `crates/sim-machine/tests/machine/clock_net.rs`: 100 MHz to 50 MHz at 105 000 ps, inside the 11th cycle. As
/// a legacy frequency change (a ratio change on the root): origin 105 000, next edge one 20 000 ps period later,
/// 125 000. As divide(10 000) to divide(20 000): 5 000 parent edges since the edge at 100 000, so 15 000 more:
/// 120 000.
#[test]
fn a_frequency_change_mid_cycle() {
    let legacy = first(Clock::root().ratio(1, 10_000));
    let legacy = recompute(&legacy, Clock::root().ratio(1, 20_000), ps(105_000));
    assert_eq!(legacy.value_at(ps(105_000)), 10);
    assert_eq!(legacy.next_change(ps(105_000)), Some(ps(125_000)));
    let divided = first(Clock::root().divide(10_000));
    let divided = recompute(&divided, Clock::root().divide(20_000), ps(105_000));
    assert_eq!(divided.value_at(ps(105_000)), 10);
    assert_eq!(divided.next_change(ps(105_000)), Some(ps(120_000)));
}

/// The gate's place, a 100 MHz divide of the root anchored at 0, gate opened at 105 000: behind the divide the
/// prescaler kept counting (phase 5 000): 110 000; in front of it the prescaler stopped at phase 0: 115 000.
#[test]
fn the_gates_place_decides_the_edge_after_it_opens() {
    let behind = |e| Clock::root().divide(10_000).gate(e);
    let c = recompute(
        &first(behind(ClockEnable::Disabled)),
        behind(ClockEnable::Enabled),
        ps(105_000),
    );
    assert_eq!(c.value_at(ps(105_000)), 0);
    assert_eq!(c.next_change(ps(105_000)), Some(ps(110_000)));
    let before = |e| Clock::root().gate(e).divide(10_000);
    let c = recompute(
        &first(before(ClockEnable::Disabled)),
        before(ClockEnable::Enabled),
        ps(105_000),
    );
    assert_eq!(c.next_change(ps(105_000)), Some(ps(115_000)));
}

/// A gate closed holds the count; opened, the parent's next edge, with a divide's group position kept across the
/// closed time: root / 10 behind a gate, closed at 23 (phase 3), opened at 51: 7 more root edges, 58.
#[test]
fn a_gate_off_and_on_keeps_the_count_and_the_group() {
    let form = |e| Clock::root().gate(e).divide(10);
    let mut c = first(form(ClockEnable::Enabled));
    c = recompute(&c, form(ClockEnable::Disabled), ps(23));
    assert_eq!(c.value_at(ps(40)), 2);
    assert_eq!(c.next_change(ps(23)), None);
    c = recompute(&c, form(ClockEnable::Enabled), ps(51));
    assert_eq!(c.value_at(ps(51)), 2);
    assert_eq!(c.next_change(ps(51)), Some(ps(58)));
}

/// A divide changed to a smaller one past its group position: the group completes at the parent's next edge.
#[test]
fn a_shorter_divide_completes_at_the_next_parent_edge() {
    let c = recompute(
        &first(Clock::root().divide(10)),
        Clock::root().divide(4),
        ps(27),
    );
    assert_eq!(c.next_change(ps(27)), Some(ps(28)));
}

/// A mux from a 100 MHz root divide to HSI16 at 105 000: the next edge is HSI16's own, 125 000.
#[test]
fn a_mux_switch_takes_the_new_arms_next_edge() {
    let a = first(Clock::root().divide(10_000));
    let sysclk = recompute(&first(Clock::from(a)), Clock::from(hsi16()), ps(105_000));
    assert_eq!(sysclk.value_at(ps(105_000)), 10);
    assert_eq!(sysclk.next_change(ps(105_000)), Some(ps(125_000)));
}

/// HSI16 -> PLL at 105 000 -> HSI16 at 200 000: back on HSI16's own edges, 250 000.
#[test]
fn a_mux_round_trip_lands_on_the_first_arms_grid() {
    let hsi16 = hsi16();
    let pll = first(Clock::from(hsi16).ratio(20, 1).divide(2));
    let mut sysclk = first(Clock::from(hsi16));
    sysclk = recompute(&sysclk, Clock::from(pll), ps(105_000));
    sysclk = recompute(&sysclk, Clock::from(hsi16), ps(200_000));
    assert_eq!(sysclk.next_change(ps(200_000)), Some(ps(250_000)));
}

/// A ratio change on HSI16 at 105 000: origin at HSI16's next edge 125 000, the next edge one new period after it
/// (x 4: 15 625 ps), 140 625; a ratio on the root restarts at the change instant itself.
#[test]
fn a_ratio_change_takes_its_origin_at_the_parents_next_edge() {
    let c = first(Clock::from(hsi16()).ratio(2, 1));
    let c = recompute(&c, Clock::from(hsi16()).ratio(4, 1), ps(105_000));
    assert_eq!(c.value_at(ps(105_000)), 3);
    assert_eq!(c.next_change(ps(105_000)), Some(ps(140_625)));
    // the same ratio over the same source keeps its grid when only a divide below it changes
    let below = first(Clock::from(hsi16()).ratio(4, 1).divide(2));
    let below = recompute(
        &below,
        Clock::from(hsi16()).ratio(4, 1).divide(3),
        ps(20_000),
    );
    // ratio edges every 15 625 from 0: one (15 625) since the last /2 edge at 0: two more, 46 875
    assert_eq!(below.next_change(ps(20_000)), Some(ps(46_875)));
}

/// `restart()` keeps the count; a divide's period starts over at the instant (one full period later), a ratio's
/// origin is its parent's first edge at or after it: on HSI16 at 105 000, 125 000 + 6 250.
#[test]
fn restart_starts_the_period_over() {
    let d = first(Clock::root().divide(10_000)).restart(ps(105_000));
    assert_eq!(d.value_at(ps(105_000)), 10);
    assert_eq!(d.next_change(ps(105_000)), Some(ps(115_000)));
    let r = first(Clock::from(hsi16()).ratio(10, 1)).restart(ps(105_000));
    assert_eq!(r.value_at(ps(105_000)), 16);
    assert_eq!(r.next_change(ps(105_000)), Some(ps(131_250)));
    let root = first(Clock::root().ratio(1, 10_000)).restart(ps(105_000));
    assert_eq!(root.next_change(ps(105_000)), Some(ps(115_000)));
}

/// USART-127 to USART-143's shape: a kernel clock at 100 MHz under divide(16); at 225 000 (6 kernel edges since
/// the child edge at 160 000) the kernel clock changes to 50 MHz (its phase 5 000 kept: next edges 240 000, then
/// every 20 000); the child's next edge is the 10th kernel edge after the change, 240 000 + 9 * 20 000 = 420 000.
#[test]
fn a_source_re_anchor_under_a_divide_keeps_the_group_position() {
    let mut ker = first(Clock::root().divide(10_000));
    let mut usart = first(Clock::from(ker).divide(16));
    assert_eq!(usart.seek_from(ps(0), 1), Some(ps(160_000)));
    let t = ps(225_000);
    ker = recompute(&ker, Clock::root().divide(20_000), t);
    assert_eq!(ker.next_change(t), Some(ps(240_000)));
    usart = recompute(&usart, Clock::from(ker).divide(16), t);
    assert_eq!(usart.value_at(t), 1);
    assert_eq!(usart.next_change(t), Some(ps(420_000)));
}

/// Several changes in one recompute have one result, the same as one change after the other at the same instant.
/// A mux switch with an HPRE change at 70 000: SYSCLK from HSI16 (one edge through 70 000, so the / 2 is at
/// phase 1) to a PLL with edges every 6 250 from 0, HPRE 2 to 4: three more PLL edges, 75 000, 81 250, 87 500.
#[test]
fn a_mux_switch_with_a_divide_change_has_one_result() {
    let hsi16 = hsi16();
    let pll = first(Clock::from(hsi16).ratio(10, 1));
    let t = ps(70_000);
    let mut sysclk = first(Clock::from(hsi16));
    let ahb = first(Clock::from(sysclk).divide(2));
    sysclk = recompute(&sysclk, Clock::from(pll), t);
    let both = recompute(&ahb, Clock::from(sysclk).divide(4), t);
    assert_eq!(both.next_change(t), Some(ps(87_500)));
    let mux_first = recompute(
        &recompute(&ahb, Clock::from(sysclk).divide(2), t),
        Clock::from(sysclk).divide(4),
        t,
    );
    assert_eq!(mux_first, both);
}

/// A ratio above a divide, both changed at 105 000: x 20 / 2 to x 20 (3 125 ps from the origin 125 000) / 3:
/// the third new ratio edge, 134 375, in one recompute or in two.
#[test]
fn a_ratio_above_a_divide_has_one_result() {
    let form = |n, r| Clock::from(hsi16()).ratio(n, 1).divide(r);
    let c = first(form(10, 2));
    let t = ps(105_000);
    let both = recompute(&c, form(20, 3), t);
    assert_eq!(both.next_change(t), Some(ps(134_375)));
    let two = recompute(&recompute(&c, form(20, 2), t), form(20, 3), t);
    assert_eq!(two.next_change(t), Some(ps(134_375)));
}

/// A frequency from the root clock in one `ratio`, `f` edges per 10^12 root edges, with both terms past 32 bits:
/// the edges are exact fractions, rounded up once.
#[test]
fn a_ratio_takes_a_frequency_per_second_of_the_root_exactly() {
    const PS_PER_S: u64 = 1_000_000_000_000;
    // 32 768 Hz: one edge every 30 517 578.125 ps; edge 8 falls on a whole picosecond.
    let lse = first(Clock::root().ratio(32_768, PS_PER_S));
    assert_eq!(lse.edge_instant(1), Ok(ps(30_517_579)));
    assert_eq!(lse.edge_instant(8), Ok(ps(244_140_625)));
    assert_eq!(lse.value_at(ps(244_140_624)), 7);
    // 48 MHz: one edge every 20 833.3.. ps; edge 3 at 62 500 ps.
    let msis = first(Clock::root().ratio(48_000_000, PS_PER_S));
    assert_eq!(msis.edge_instant(1), Ok(ps(20_834)));
    assert_eq!(msis.edge_instant(3), Ok(ps(62_500)));
    assert_eq!(
        msis,
        first(Clock::root().ratio(3, 62_500)),
        "the same reduced ratio"
    );
}

/// The canonical rule for a clock without edges: a closed gate behind a parent that
/// re-anchors holds its count and has no next edge either way, so it continues to the value before itself; opened
/// again, it takes the parent's next edge on the parent's new grid.
#[test]
fn a_closed_gate_whose_parent_re_anchors_keeps_its_value() {
    let hclk = first(Clock::root().divide(10));
    let line = first(Clock::from(hclk).gate(ClockEnable::Disabled));
    let faster = recompute(&hclk, Clock::root().divide(5), ps(103));
    let held = recompute(
        &line,
        Clock::from(faster).gate(ClockEnable::Disabled),
        ps(103),
    );
    assert_eq!(held, line, "the value before, unchanged");
    let open = recompute(
        &held,
        Clock::from(faster).gate(ClockEnable::Enabled),
        ps(111),
    );
    assert_eq!(open.value_at(ps(111)), 0, "the count it held");
    // The parent kept its group: 3 root edges since 100 at 103, so its edges are 105, 110, 115.
    assert_eq!(
        open.next_change(ps(111)),
        Some(ps(115)),
        "the next edge of the parent"
    );
}

/// A closed form that keeps state its source moves is no unchanged timeline: a ratio (its grid origin follows the
/// parent) and a prescaler in front of the closed gate (it counts on) take the new parent. The parent's edges are
/// 105, 110, 115, .. after 103, as above; each form is closed at 103 and opened again at 111, its count 0 kept.
/// - ratio 1 / 2: the new origin is the parent's first edge at or after 103, 105; the first edge one new period
///   (10 ps) after it is 115, so the next edge after 111 is 115.
/// - divide(4) before the gate: 10 edges of the old parent through 103, phase 2; the new parent's 105 and 110 count
///   on to phase 0 behind the closed gate; four more edges: 115, 120, 125, 130.
#[test]
fn a_closed_form_with_a_ratio_or_a_counting_prescaler_takes_its_new_parent() {
    let hclk = first(Clock::root().divide(10));
    let faster = recompute(&hclk, Clock::root().divide(5), ps(103));
    let ratio = |c: Anchored<Clock>, e| Clock::from(c).ratio(1, 2).gate(e);
    let prescaler = |c: Anchored<Clock>, e| Clock::from(c).divide(4).gate(e);
    for (form, next) in [
        (ratio as fn(Anchored<Clock>, ClockEnable) -> Clock, 115),
        (prescaler, 130),
    ] {
        let line = first(form(hclk, ClockEnable::Disabled));
        let closed = recompute(&line, form(faster, ClockEnable::Disabled), ps(103));
        assert_ne!(closed, line);
        let open = recompute(&closed, form(faster, ClockEnable::Enabled), ps(111));
        assert_eq!(open.value_at(ps(111)), 0, "the count it held");
        assert_eq!(open.next_change(ps(111)), Some(ps(next)));
    }
}

/// Two clocks are the same timeline from an instant on when they are equal, or both have no edge after it and the
/// same count there; a running clock and a stopped one with the same count are not.
#[test]
fn a_closed_gate_is_the_same_timeline_as_the_stopped_clock_with_its_count() {
    let hclk = first(Clock::root().divide(10));
    let closed = first(Clock::from(hclk).gate(ClockEnable::Disabled));
    let stopped = Anchored::stopped();
    assert_ne!(closed, stopped);
    assert!(closed.same_timeline(&stopped, ps(0)));
    assert!(hclk.same_timeline(&hclk, ps(0)));
    assert!(!hclk.same_timeline(&stopped, ps(0)), "one has edges");
    let counted = recompute(&hclk, Clock::from(hclk).gate(ClockEnable::Disabled), ps(25));
    assert!(!counted.same_timeline(&stopped, ps(25)), "count 2, not 0");
}

/// The frequency of an anchored clock is the rate of its edges after the anchor: HSI16's 16 MHz, the rate of a
/// clock built on it, and none while gated off.
#[test]
fn the_frequency_is_the_rate_of_the_edges_after_the_anchor() {
    let hsi16 = first(Clock::root().divide(62_500));
    assert_eq!(hsi16.freq(), Freq::hz(16_000_000).ok());
    let pres = first(Clock::from(hsi16).divide(3));
    assert_eq!(pres.freq(), Freq::new(16_000_000, 3).ok());
    let off = recompute(
        &hsi16,
        Clock::root().divide(62_500).gate(ClockEnable::Disabled),
        ps(10),
    );
    assert_eq!(off.freq(), None);
    assert!(hsi16.runs() && pres.runs(), "a clock with a frequency runs");
    assert!(!off.runs(), "a gated-off clock does not run");
}

/// A frequency whose numerator does not fit 64 bits is rounded to the denominator `u64::MAX / (h + 1)`: 10^12 * n / m
/// Hz for a ratio with coprime terms past 32 bits (a numerator near 10^23) lies within half a step of it.
#[test]
fn a_frequency_past_64_bits_is_rounded_to_a_denominator_that_fits() {
    let (n, m) = (99_999_999_977_u64, 100_000_000_003_u64);
    let f = first(Clock::root().ratio(n, m)).freq().expect("it runs");
    let exact = u128::from(n) * 1_000_000_000_000 * u128::from(f.den());
    let got = u128::from(f.num()) * u128::from(m);
    assert!(exact.abs_diff(got) <= u128::from(m) / 2, "{f:?}");
    assert_eq!(
        f,
        Freq::hz(999_999_999_740).unwrap(),
        "999 999 999 740.000 000 008 Hz, rounded"
    );
}

/// A form needs no 16-byte alignment: the 128-bit numerators are held as two 64-bit halves ([`Origin`]).
#[test]
fn a_form_needs_no_16_byte_alignment() {
    assert_eq!(align_of::<Clock>(), 8);
    assert_eq!(align_of::<crate::time::Counter>(), 8);
}
