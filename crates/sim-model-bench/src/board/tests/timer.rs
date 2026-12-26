//! The timers' hand-worked cases (specs/architecture/bench-peripherals.md, "The timers"), each read the C model's
//! (`tools/bench/peripherals/test_timer.c`), and cases beyond the table, each valued by the C model.

use super::Op::{R, W};
use super::{
    ARR, CAPN, CAPT, CCR, CLK, CNT, CTRL, DIV, ENR, Op, SR, SRC, TIM0, TIM1, TIM2, TIM3, events,
    run, run_on, unchanged_at_reset,
};
use crate::BenchMachine;
use crate::machine::Swapped;
use sim::memory::Chip;

const PSC: u32 = 0x04;
const EGR: u32 = 0x14;
const BURST: u32 = 0x24;
const TABLE: u32 = 0x40;

/// 0 each, but `TIMn.ARR` `0xFFFF_FFFF`.
#[test]
fn reset() {
    unchanged_at_reset(&[
        (TIM0 + CTRL, 0),
        (TIM0 + PSC, 0),
        (TIM0 + ARR, 0xFFFF_FFFF),
        (TIM0 + CNT, 0),
        (TIM0 + SR, 0),
        (TIM0 + EGR, 0),
        (TIM0 + CCR, 0),
        (TIM0 + CAPT, 0),
        (TIM0 + CAPN, 0),
        (TIM0 + BURST, 0),
        (TIM0 + TABLE, 0),
        (TIM0 + TABLE + 0x3C, 0),
        (TIM1 + ARR, 0xFFFF_FFFF),
        (TIM1 + CNT, 0),
        (TIM1 + SR, 0),
        (TIM2 + ARR, 0xFFFF_FFFF),
        (TIM2 + CTRL, 0),
        (TIM2 + CAPN, 0),
        (TIM3 + ARR, 0xFFFF_FFFF),
        (TIM3 + CCR, 0),
        (TIM3 + TABLE + 0x20, 0),
    ]);
}

#[test]
fn a_wrap() {
    let bus = run(
        "a wrap",
        &[
            W(0, TIM0 + ARR, 99),
            W(0, TIM0 + CTRL, 1),
            R(99, TIM0 + CNT, 99),
            R(100, TIM0 + CNT, 0),
            R(100, TIM0 + SR, 1),
            R(101, TIM0 + SR, 0),
        ],
    );
    assert_eq!(events(&bus)[0..8], [1, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn an_overrun() {
    run(
        "an overrun",
        &[
            W(0, TIM0 + ARR, 99),
            W(0, TIM0 + CTRL, 1),
            R(99, TIM0 + CNT, 99),
            R(200, TIM0 + SR, 0x101),
        ],
    );
}

#[test]
fn a_forced_update() {
    run(
        "a forced update",
        &[
            W(0, TIM0 + ARR, 99),
            W(0, TIM0 + CTRL, 1),
            W(50, TIM0 + ARR, 9),
            W(50, TIM0 + EGR, 1),
            R(59, TIM0 + CNT, 9),
            R(60, TIM0 + CNT, 0),
            R(60, TIM0 + SR, 1),
        ],
    );
}

#[test]
fn khz32() {
    run(
        "32.768 kHz",
        &[
            W(1000, TIM3 + CTRL, 3),
            R(4882, TIM3 + CNT, 0),
            R(4883, TIM3 + CNT, 1),
            R(14649, TIM3 + CNT, 3),
        ],
    );
}

#[test]
fn cmpok() {
    run(
        "CMPOK",
        &[
            W(1000, TIM3 + CTRL, 3),
            W(1000, TIM3 + CCR, 5),
            R(14648, TIM3 + SR, 0),
            R(14649, TIM3 + SR, 4),
            R(24415, TIM3 + SR, 2),
        ],
    );
}

#[test]
fn mhz48_psc_2() {
    run(
        "48 MHz, PSC 2",
        &[
            W(0, TIM1 + PSC, 2),
            W(0, TIM1 + CTRL, 5),
            R(9, TIM1 + CNT, 0),
            R(10, TIM1 + CNT, 1),
            R(30, TIM1 + CNT, 3),
        ],
    );
}

#[test]
fn a_start_between_ticks() {
    run(
        "a start between ticks",
        &[
            W(5, TIM1 + CTRL, 5),
            R(6, TIM1 + CNT, 0),
            R(7, TIM1 + CNT, 1),
            R(10, TIM1 + CNT, 2),
        ],
    );
}

#[test]
fn a_compare_moved_earlier() {
    run(
        "a compare moved earlier",
        &[
            W(0, TIM0 + CTRL, 0x11),
            W(0, TIM0 + CCR, 500),
            W(10, TIM0 + CCR, 300),
            R(300, TIM0 + SR, 6),
            R(300, TIM0 + CAPN, 1),
            R(300, TIM0 + CAPT, 300),
        ],
    );
}

#[test]
fn a_compare_moved_later() {
    run(
        "a compare moved later",
        &[
            W(0, TIM0 + CTRL, 1),
            W(0, TIM0 + CCR, 300),
            W(100, TIM0 + CCR, 500),
            R(300, TIM0 + SR, 4),
            R(500, TIM0 + SR, 2),
        ],
    );
}

#[test]
fn a_compare_behind_the_count() {
    run(
        "a compare behind the count",
        &[
            W(0, TIM0 + ARR, 999),
            W(0, TIM0 + CTRL, 1),
            W(310, TIM0 + CCR, 200),
            R(400, TIM0 + SR, 4),
            R(1200, TIM0 + SR, 3),
        ],
    );
}

/// The chain's setup: `TIM2` capturing `TIM1`'s output with `ctrl2`; `TIM1` started by `TIM0`'s update, a burst of
/// `burst` periods from the table 30, 60, 45; `TIM0` from 0, its update at 1000.
fn chain(ctrl2: u32, burst: u32) -> Vec<Op> {
    vec![
        W(0, TIM2 + CTRL, ctrl2),
        W(0, TIM1 + ARR, 79),
        W(0, TIM1 + TABLE, 30),
        W(0, TIM1 + TABLE + 4, 60),
        W(0, TIM1 + TABLE + 8, 45),
        W(0, TIM1 + BURST, burst),
        W(0, TIM1 + CTRL, 0xD),
        W(0, TIM0 + ARR, 999),
        W(0, TIM0 + CTRL, 1),
    ]
}

/// Edges at 1000, 1100, 1267, 1467: `TIM1` starts at `TIM0`'s update, its burst of 2 ends at 1534.
#[test]
fn the_chain() {
    let mut ops = chain(0x25, 2);
    for (offset, value) in [
        (CAPN, 4),
        (CAPT, 300),
        (CAPT, 330),
        (CAPT, 380),
        (CAPT, 440),
        (CAPN, 0),
    ] {
        ops.push(R(1600, TIM2 + offset, value));
    }
    let bus = run("the chain", &ops);
    let events = events(&bus);
    assert_eq!(
        (events[0], events[1], events[5], events[10], events[2]),
        (1, 2, 2, 4, 0)
    );
}

#[test]
fn a_gate() {
    run(
        "a gate",
        &[
            W(0, CLK + ENR, 7),
            W(0, TIM3 + ARR, 5),
            R(0, TIM3 + ARR, 0),
            W(0, CLK + ENR, 0xF),
            R(0, TIM3 + ARR, 0xFFFF_FFFF),
        ],
    );
}

/// An edge of `TIM0`'s output every 5 cycles from 0 into `TIM1`'s FIFO: the 33rd, at 160, finds it full.
#[test]
fn a_full_capture_fifo() {
    run(
        "a full capture FIFO",
        &[
            W(0, TIM1 + CTRL, 0x21),
            W(0, TIM0 + ARR, 9),
            W(0, TIM0 + CCR, 5),
            W(0, TIM0 + CTRL, 1),
            R(155, TIM1 + SR, 0),
            R(155, TIM1 + CAPN, 32),
            R(160, TIM1 + SR, 0x100),
            R(160, TIM1 + CAPN, 32),
        ],
    );
}

#[test]
fn no_trigger_at_a_forced_update() {
    run(
        "no trigger at a forced update",
        &[
            W(0, TIM1 + CTRL, 9),
            W(0, TIM0 + CTRL, 1),
            W(50, TIM0 + EGR, 1),
            R(60, TIM1 + CNT, 0),
        ],
    );
}

/// `PSC` written while `EN` is set reads back at once and acts at the next update, at 10: the count from then rises
/// every second tick.
#[test]
fn a_prescaler_written_while_running_acts_at_the_next_update() {
    run(
        "PSC while running",
        &[
            W(0, TIM0 + ARR, 9),
            W(0, TIM0 + CTRL, 1),
            W(5, TIM0 + PSC, 1),
            R(5, TIM0 + PSC, 1),
            R(9, TIM0 + CNT, 9),
            R(10, TIM0 + CNT, 0),
            R(12, TIM0 + CNT, 1),
            R(29, TIM0 + CNT, 9),
            R(30, TIM0 + CNT, 0),
            R(30, TIM0 + SR, 0x101),
        ],
    );
}

/// `CTRL` 0 and `EGR` on a stopped timer and `EGR` 0 on a running one do nothing; `CTRL` written again with `EN` and the same
/// source keeps the count; with another `CKSEL` while `EN` is set, the timer restarts on the new source (the C model's
/// stop and start, one rule the note keeps open only for the edges it makes).
#[test]
fn egr_without_ug_ctrl_again_and_a_restart_on_another_source() {
    run(
        "EGR, CTRL again, a restart",
        &[
            W(0, TIM0 + CTRL, 0),
            W(0, TIM0 + EGR, 1),
            R(3, TIM0 + CNT, 0),
            W(3, TIM0 + ARR, 99),
            W(3, TIM0 + CTRL, 1),
            W(20, TIM0 + EGR, 0),
            R(20, TIM0 + CNT, 0x11),
            W(30, TIM0 + CTRL, 1),
            R(40, TIM0 + CNT, 0x25),
            W(50, TIM0 + CTRL, 5),
            R(60, TIM0 + CNT, 3),
            R(60, TIM0 + SR, 0),
        ],
    );
}

/// `CMPOK`'s unfired instants, at most four: compares written on a bus clock of 6 MHz and then, after a switch to
/// 120 MHz, three more within a few cycles; the fifth replaces the fourth, so its instant, 206, sets nothing.
#[test]
fn cmpok_keeps_four_instants_the_newest_last() {
    run(
        "CMPOK's four instants",
        &[
            W(0, TIM3 + ARR, 99),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + DIV, 7),
            W(0, TIM0 + CTRL, 7),
            W(110, TIM0 + CCR, 0),
            W(140, TIM0 + CCR, 0),
            W(170, TIM0 + CCR, 0),
            W(180, CLK + SRC, 1),
            W(180, CLK + DIV, 0),
            W(201, TIM0 + CCR, 0),
            W(202, TIM0 + CCR, 0),
            W(203, TIM0 + CCR, 0),
            R(204, TIM0 + SR, 4),
            R(206, TIM0 + SR, 0),
            R(207, TIM0 + SR, 4),
            R(214, TIM0 + SR, 4),
            R(239, TIM0 + SR, 0),
            R(240, TIM0 + SR, 4),
        ],
    );
}

/// `EN` falling holds `CNT` at its count, 100, and drops the output, an edge `TIM1` captures beside the start's.
#[test]
fn a_stop_holds_the_count_and_drops_the_output() {
    run(
        "a stop",
        &[
            W(0, TIM1 + CTRL, 0x21),
            W(0, TIM0 + ARR, 999),
            W(0, TIM0 + CCR, 500),
            W(0, TIM0 + CTRL, 1),
            W(100, TIM0 + CTRL, 0),
            R(200, TIM0 + CNT, 100),
            R(200, TIM1 + CAPN, 2),
            R(200, TIM1 + CAPT, 0),
            R(200, TIM1 + CAPT, 100),
        ],
    );
}

/// `TABLE[k]` reads back its own value, its neighbours theirs.
#[test]
fn each_table_entry_holds_its_own_value() {
    run(
        "TABLE",
        &[
            W(0, TIM0 + TABLE + 8, 7),
            R(0, TIM0 + TABLE + 8, 7),
            R(0, TIM0 + TABLE + 4, 0),
            R(0, TIM0 + TABLE + 12, 0),
        ],
    );
}

/// `CCR` equal to `ARR` matches at its tick, before the update; a compare in a later period matches there too.
#[test]
fn a_compare_at_arr_and_one_each_period() {
    run(
        "CCR at ARR",
        &[
            W(0, TIM0 + ARR, 9),
            W(0, TIM0 + CCR, 9),
            W(0, TIM0 + CTRL, 1),
            R(8, TIM0 + SR, 4),
            R(9, TIM0 + SR, 2),
            R(12, TIM0 + SR, 1),
            W(13, TIM0 + CCR, 5),
            R(15, TIM0 + SR, 2),
            R(25, TIM0 + SR, 7),
        ],
    );
}

/// A `PSC` pending at `EN`'s fall, then written while `EN` is clear, reads the new value.
#[test]
fn a_prescaler_written_after_the_stop_replaces_the_pending_one() {
    run(
        "PSC after a stop",
        &[
            W(0, TIM0 + CTRL, 1),
            W(0, TIM0 + PSC, 3),
            W(10, TIM0 + CTRL, 0),
            W(10, TIM0 + PSC, 5),
            R(10, TIM0 + PSC, 5),
        ],
    );
}

/// The output's edges of a forced update, at 20, and of a compare written behind the count, at 40, beside the start's
/// and the match's: `TIM1` captures each.
#[test]
fn a_forced_update_and_a_compare_behind_the_count_are_edges() {
    let mut ops = vec![
        W(0, TIM1 + CTRL, 0x21),
        W(0, TIM0 + ARR, 999),
        W(0, TIM0 + CCR, 5),
        W(0, TIM0 + CTRL, 1),
        W(20, TIM0 + EGR, 1),
        W(40, TIM0 + CCR, 10),
        R(50, TIM1 + CAPN, 4),
    ];
    ops.extend([0, 5, 20, 25].map(|value| R(50, TIM1 + CAPT, value)));
    run("edges", &ops);
}

/// A timer armed with `TRGEN` after a stop reads `CNT` 0, not the held count.
#[test]
fn an_armed_timer_counts_from_0() {
    run(
        "armed",
        &[
            W(0, TIM1 + CTRL, 1),
            W(50, TIM1 + CTRL, 0),
            R(55, TIM1 + CNT, 50),
            W(60, TIM1 + CTRL, 9),
            R(70, TIM1 + CNT, 0),
        ],
    );
}

/// A compare matches in each period, the update clearing the period's match, and again after a restart; a compare
/// written above the count after a match raises the output again, an edge `TIM1` captures, and its match at 50 drops
/// it.
#[test]
fn a_match_each_period_and_a_compare_written_above_the_count() {
    run(
        "each period",
        &[
            W(0, TIM0 + ARR, 9),
            W(0, TIM0 + CCR, 5),
            W(0, TIM0 + CTRL, 1),
            R(6, TIM0 + SR, 6),
            R(16, TIM0 + SR, 3),
            R(26, TIM0 + SR, 3),
        ],
    );
    run(
        "a restart",
        &[
            W(0, TIM0 + ARR, 999),
            W(0, TIM0 + CCR, 5),
            W(0, TIM0 + CTRL, 1),
            R(8, TIM0 + SR, 6),
            W(10, TIM0 + CTRL, 0),
            W(20, TIM0 + CTRL, 1),
            R(30, TIM0 + SR, 2),
        ],
    );
    let mut ops = vec![
        W(0, TIM1 + CTRL, 0x21),
        W(0, TIM0 + ARR, 999),
        W(0, TIM0 + CCR, 5),
        W(0, TIM0 + CTRL, 1),
        W(20, TIM0 + CCR, 50),
        R(60, TIM1 + CAPN, 4),
    ];
    ops.extend([0, 5, 20, 50].map(|value| R(60, TIM1 + CAPT, value)));
    run("a compare above the count", &ops);
}

/// A stop that also changes `CKSEL` holds the count of the source the timer ran on: 30 ticks of 48 MHz to 100, and 3
/// of 32.768 kHz to 14 649 (the human's rule, 2026-12-15; the C model's test has the case).
#[test]
fn a_stop_on_another_source_holds_the_count_it_ran_on() {
    run(
        "a stop on another source",
        &[
            W(0, TIM0 + CTRL, 5),
            W(100, TIM0 + CTRL, 0),
            R(200, TIM0 + CNT, 30),
            W(300, TIM0 + CTRL, 3),
            W(14649, TIM0 + CTRL, 0),
            R(20000, TIM0 + CNT, 3),
        ],
    );
}

/// `TIM2` with `TRGEN` and `CAPSEL` 2 (`0x2D`): `TIM1`'s update triggers it and its output's rise is an edge, in one
/// wave. A burst of 1: `TIM2` is stopped at `TIM1`'s update, so that edge captures nothing; a burst of 3: it runs at
/// `TIM1`'s second update, whose edge captures the run before the restart.
fn a_trigger_and_an_edge_in_one_wave<C: Chip<State = BenchMachine>>() {
    for (burst, reads) in [
        (1, [2, 0xDC, 0xFA, 0, 0, 0x28, 0]),
        (3, [6, 0x3C, 0x50, 0x2D, 0x3C, 0x28, 0]),
    ] {
        let mut ops = chain(0x2D, burst);
        for (offset, value) in [CAPN, CAPT, CAPT, CAPT, CAPT, CNT, SR]
            .into_iter()
            .zip(reads)
        {
            ops.push(R(2400, TIM2 + offset, value));
        }
        run_on::<C>(&format!("a trigger and an edge, a burst of {burst}"), &ops);
    }
}

#[test]
fn a_trigger_and_an_edge_in_one_wave_are_order_free() {
    a_trigger_and_an_edge_in_one_wave::<BenchMachine>();
    a_trigger_and_an_edge_in_one_wave::<Swapped>();
}

/// The diff read's cases, each valued by the C model (`target/feature-7/c/kill3.c`): a 48 MHz timer started after a
/// switch counts 48 MHz, not the bus clock's.
#[test]
fn a_48_mhz_timer_after_a_switch() {
    run(
        "48 MHz after a switch",
        &[
            W(0, TIM3 + ARR, 99),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + SRC, 1),
            W(200, TIM1 + CTRL, 5),
            R(300, TIM1 + CNT, 30),
        ],
    );
}

/// A slow compare's `CMPOK` pending at a switch, then two fast compares: each is set at its own third tick, and the
/// slow one's is gone with the switch's new source.
#[test]
fn compares_across_a_switch() {
    run(
        "compares across a switch",
        &[
            W(0, TIM3 + ARR, 99),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + DIV, 7),
            W(0, TIM0 + CTRL, 7),
            W(50, TIM0 + CCR, 0),
            W(60, CLK + SRC, 1),
            W(60, CLK + DIV, 0),
            W(101, TIM0 + CCR, 0),
            W(102, TIM0 + CCR, 0),
            R(103, TIM0 + SR, 4),
            R(104, TIM0 + SR, 4),
            R(105, TIM0 + SR, 0),
            R(106, TIM0 + SR, 4),
            R(150, TIM0 + SR, 0),
            R(200, TIM0 + SR, 0),
        ],
    );
}

/// `BURST` written while a timer runs that started with none: the next update loads `TABLE[0]`, the table's first.
#[test]
fn a_burst_written_while_running() {
    run(
        "a burst written while running",
        &[
            W(0, TIM0 + TABLE, 5),
            W(0, TIM0 + TABLE + 4, 7),
            W(0, TIM0 + ARR, 9),
            W(0, TIM0 + CTRL, 1),
            W(1, TIM0 + BURST, 2),
            R(11, TIM0 + CCR, 5),
        ],
    );
}

/// Compare writes one cycle apart on the bench clock: each sets `CMPOK` at its third tick, so that three reads in a
/// row each see one.
#[test]
fn compares_one_cycle_apart() {
    run(
        "compares one cycle apart",
        &[
            W(0, TIM0 + CTRL, 1),
            W(0, TIM0 + CCR, 0),
            W(1, TIM0 + CCR, 0),
            W(2, TIM0 + CCR, 0),
            W(10, TIM0 + CCR, 0),
            W(11, TIM0 + CCR, 0),
            R(12, TIM0 + SR, 4),
            R(13, TIM0 + SR, 4),
            R(14, TIM0 + SR, 4),
        ],
    );
}

/// Four compares pending at once, the cap: a slow one on a bus clock divided by 5 000, then, after the divider's
/// switch back, three fast ones a few cycles apart; each sets `CMPOK` at its own instant (`target/feature-7/c/kill4.c`).
#[test]
fn four_compares_pending() {
    run(
        "four compares pending",
        &[
            W(0, TIM3 + ARR, 999),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + DIV, 4999),
            W(0, TIM0 + CTRL, 7),
            W(1_010, TIM0 + CCR, 0),
            W(1020, CLK + DIV, 0),
            W(2010, TIM0 + CCR, 0),
            W(2014, TIM0 + CCR, 0),
            W(2018, TIM0 + CCR, 0),
            R(2019, TIM0 + SR, 0),
            R(2021, TIM0 + SR, 4),
            R(2025, TIM0 + SR, 4),
            R(2029, TIM0 + SR, 4),
            R(2033, TIM0 + SR, 0),
            R(60000, TIM0 + SR, 4),
            R(120_000, TIM0 + SR, 0),
        ],
    );
}

/// Five compares for the four-instant cap, one of them twice in a tick: a slow one written twice, kept once; a medium
/// one after the divider's switch; three fast ones after the next, the last of which takes the place of the one
/// before it, so that its instant sets nothing (`target/feature-7/c/kill5.c`).
#[test]
fn a_fifth_compare_takes_the_last_place() {
    run(
        "a fifth compare",
        &[
            W(0, TIM3 + ARR, 999),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + DIV, 4999),
            W(0, TIM0 + CTRL, 7),
            W(1_010, TIM0 + CCR, 0),
            W(1_011, TIM0 + CCR, 0),
            W(1_020, CLK + DIV, 999),
            W(2_010, TIM0 + CCR, 0),
            W(2_020, CLK + DIV, 0),
            W(3_010, TIM0 + CCR, 0),
            W(3_014, TIM0 + CCR, 0),
            W(3_018, TIM0 + CCR, 0),
            R(3_019, TIM0 + SR, 0),
            R(3_021, TIM0 + SR, 4),
            R(3_023, TIM0 + SR, 0),
            R(3_025, TIM0 + SR, 0),
            R(3_027, TIM0 + SR, 4),
            R(3_029, TIM0 + SR, 0),
            R(3_035, TIM0 + SR, 0),
            R(20_000, TIM0 + SR, 4),
            R(30_000, TIM0 + SR, 0),
            R(60_000, TIM0 + SR, 4),
            R(120_000, TIM0 + SR, 0),
        ],
    );
}
