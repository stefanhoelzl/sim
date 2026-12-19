//! The sig models against the C model (crates/sim-model-bench/src/sig.rs, "Tests"): the hand-worked cases of
//! specs/architecture/bench-board.md ("The bench blocks' hand-worked cases"), each read against the C model's value
//! (`tools/bench/peripherals/test_sig_peripherals.c`); the two order-free rules on the bench machine and on a chip with
//! each producer's connections in the reverse order; the narrow accesses; the seeded traces of the C model,
//! `tests/data/sig-traces.txt`, replayed; and no allocation in a warmed run of the kernels' work.
//!
//! Each access goes through a `Bus` that wakes to its instant first, as `Core::wake` does, at the row's bench cycle
//! `c`, `c` × 6 250 ps. "time backwards" has no bus form, since sim's time never runs back (`changes-in-order`); "the
//! removed blocks" is the route's bus fault. The register offsets are the note's, written here as the C test writes
//! them.

use sim::memory::{Bus, BusFault, Chip, Transfer, Width};
use sim::time::{Freq, Instant};
use sim_engine::Translator;
use sim_model_cortex_m::{CortexM, CortexMConfig};
use sim_test_support::allocations;

use super::SIG_PERIPHERALS;
use crate::BenchMachine;
use crate::cpu_only::{FLASH, SRAM, SRAM_SIZE, TestMachine};
use crate::machine::Swapped;

const TIM0: u32 = 0x0000;
const TIM1: u32 = 0x1000;
const TIM2: u32 = 0x2000;
const TIM3: u32 = 0x3000;
const ADC: u32 = 0x6000;
const CLK: u32 = 0x8000;
// A timer's registers.
const CTRL: u32 = 0x00;
const PSC: u32 = 0x04;
const ARR: u32 = 0x08;
const CNT: u32 = 0x0C;
const SR: u32 = 0x10;
const EGR: u32 = 0x14;
const CCR: u32 = 0x18;
const CAPT: u32 = 0x1C;
const CAPN: u32 = 0x20;
const BURST: u32 = 0x24;
const TABLE: u32 = 0x40;
// The converter's (CTRL and SR as a timer's).
const START: u32 = 0x04;
const DR: u32 = 0x08;
const COUNT: u32 = 0x0C;
const LVL: u32 = 0x14;
// The clock block's.
const SRC: u32 = 0x00;
const DIV: u32 = 0x04;
const CSR: u32 = 0x08;
const ENR: u32 = 0x0C;

/// The test machines' core clock, 160 MHz.
// compile-time: 160 MHz is in 1 Hz to 10^12 Hz.
const CLOCK: Freq = match Freq::from_hz(160_000_000) {
    Ok(freq) => freq,
    Err(_) => panic!("160 MHz is a frequency"),
};

/// The picoseconds of a bench cycle.
const PS: u64 = 6_250;

/// The instant of the bench cycle `c`.
const fn at(c: u64) -> Instant {
    Instant::from_ps(c * PS)
}

/// One access of a case: `W` writes, `R` reads and expects its value.
#[derive(Clone, Copy, Debug)]
enum Op {
    W(u64, u32, u32),
    R(u64, u32, u32),
}

use Op::{R, W};

/// The word transfer at `offset` from the window's base.
fn word(offset: u32) -> Transfer {
    Transfer::new(SIG_PERIPHERALS + offset, Width::W32).expect("an aligned word")
}

/// The bus of the chip `C` of the bench machine's state at reset.
fn bus<C: Chip<State = BenchMachine>>() -> Bus<C> {
    Bus::new(BenchMachine::reset(CLOCK))
}

/// A read of `offset` at the bench cycle `c`, after the models due wake.
fn read<C: Chip<State = BenchMachine>>(
    bus: &mut Bus<C>,
    c: u64,
    offset: u32,
) -> Result<u32, BusFault> {
    bus.wake(at(c));
    bus.read(word(offset), || at(c)).map(|(value, _)| value)
}

/// A write of `value` to `offset` at the bench cycle `c`, after the models due wake.
fn write<C: Chip<State = BenchMachine>>(
    bus: &mut Bus<C>,
    c: u64,
    offset: u32,
    value: u32,
) -> Result<(), BusFault> {
    bus.wake(at(c));
    bus.write(word(offset), value, || at(c)).map(|_| ())
}

/// The accesses `ops` on a new bus of `C`, each read against its value; the bus.
fn run_on<C: Chip<State = BenchMachine>>(name: &str, ops: &[Op]) -> Bus<C> {
    let mut bus = bus::<C>();
    for (k, &op) in ops.iter().enumerate() {
        match op {
            W(c, offset, value) => {
                assert_eq!(
                    write(&mut bus, c, offset, value),
                    Ok(()),
                    "{name}: access {}",
                    k + 1
                );
            }
            R(c, offset, value) => {
                assert_eq!(
                    read(&mut bus, c, offset),
                    Ok(value),
                    "{name}: access {} at +{offset:#x} @{c}",
                    k + 1
                );
            }
        }
    }
    bus
}

/// The accesses `ops` on the bench machine.
fn run(name: &str, ops: &[Op]) -> Bus<BenchMachine> {
    run_on::<BenchMachine>(name, ops)
}

/// The count of the events of kind `kind` (the C model's `SP_WRAP(n)` ... `SP_SWITCH`) on `bus`.
fn events<C: Chip<State = BenchMachine>>(bus: &Bus<C>) -> [u64; 14] {
    bus.state().sig_events().kinds()
}

/// Every register at reset, read at 0 and again 100 000 cycles later, nothing having started: 0, but `TIMn.ARR`
/// `0xFFFF_FFFF` and `CLK.ENR` 0xF.
#[test]
fn reset() {
    let mut ops = Vec::new();
    for (offset, value) in [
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
        (ADC + CTRL, 0),
        (ADC + START, 0),
        (ADC + DR, 0),
        (ADC + COUNT, 0),
        (ADC + SR, 0),
        (ADC + LVL, 0),
        (CLK + SRC, 0),
        (CLK + DIV, 0),
        (CLK + CSR, 0),
        (CLK + ENR, 0xF),
    ] {
        ops.push(R(0, offset, value));
        ops.push(R(100_000, offset, value));
    }
    ops.sort_by_key(|&op| match op {
        R(c, ..) | W(c, ..) => c,
    });
    run("reset", &ops);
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
fn triggered_codes() {
    run(
        "triggered codes",
        &[
            W(0, ADC + CTRL, 3),
            W(0, TIM0 + ARR, 7999),
            W(0, TIM0 + CTRL, 1),
            R(11720, ADC + COUNT, 0),
            R(19721, ADC + COUNT, 2),
            R(19721, ADC + DR, 3),
            R(19721, ADC + DR, 6),
        ],
    );
}

#[test]
fn back_to_back() {
    let bus = run(
        "back to back",
        &[
            W(0, ADC + CTRL, 5),
            R(11162, ADC + COUNT, 2),
            R(11163, ADC + COUNT, 3),
            R(11163, ADC + DR, 0),
            R(11163, ADC + DR, 1),
            R(11163, ADC + DR, 2),
        ],
    );
    assert_eq!(events(&bus)[12], 3);
}

#[test]
fn a_held_level() {
    run(
        "a held level",
        &[
            W(0, ADC + LVL, 1_650_000),
            W(0, ADC + CTRL, 9),
            W(0, ADC + START, 1),
            R(3721, ADC + DR, 2048),
        ],
    );
}

/// 30 ticks at 48 MHz up to the switch at 100, 75 at 120 MHz after.
#[test]
fn a_switch() {
    let bus = run(
        "a switch",
        &[
            W(0, TIM0 + CTRL, 7),
            W(0, TIM3 + ARR, 99),
            W(0, TIM3 + CTRL, 1),
            W(50, CLK + SRC, 1),
            R(99, CLK + CSR, 0),
            R(100, CLK + CSR, 3),
            R(200, TIM0 + CNT, 105),
        ],
    );
    assert_eq!(events(&bus)[13], 1);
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

/// 30 ticks at 48 MHz up to the switch at 100, then every second one, 15 of the 30 after.
#[test]
fn a_divider() {
    run(
        "a divider",
        &[
            W(0, TIM0 + CTRL, 7),
            W(0, TIM3 + ARR, 99),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + DIV, 1),
            R(100, CLK + CSR, 1),
            R(200, TIM0 + CNT, 45),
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
fn a_start_during_a_conversion() {
    run(
        "a start during a conversion",
        &[
            W(0, ADC + CTRL, 1),
            W(0, ADC + START, 1),
            W(100, ADC + START, 1),
            R(100, ADC + SR, 0x100),
            R(3721, ADC + SR, 1),
            R(3721, ADC + COUNT, 1),
        ],
    );
}

/// Codes at 3 721 k: the 16th at 59 536, the 32nd at 119 072, the 33rd dropped.
#[test]
fn a_full_ring() {
    run(
        "a full ring",
        &[
            W(0, ADC + CTRL, 5),
            R(59535, ADC + SR, 1),
            R(59536, ADC + SR, 3),
            R(119_071, ADC + SR, 1),
            R(119_072, ADC + SR, 5),
            R(122_793, ADC + SR, 0x100),
            R(122_793, ADC + COUNT, 32),
        ],
    );
}

#[test]
fn en_falling() {
    run(
        "EN falling",
        &[
            W(0, ADC + CTRL, 5),
            W(100, ADC + CTRL, 0),
            R(3720, ADC + COUNT, 0),
            R(3721, ADC + COUNT, 1),
            R(7442, ADC + COUNT, 1),
        ],
    );
}

#[test]
fn the_clamp() {
    run(
        "the clamp",
        &[
            W(0, ADC + LVL, 3_400_000),
            W(0, ADC + CTRL, 9),
            W(0, ADC + START, 1),
            R(3721, ADC + DR, 4095),
        ],
    );
}

/// τ 32 × 160 000 + 2 420: 1 600 000 + floor(-50 000 × 2 420 / 160 000) = 1 599 243 µV, code 1 984.
#[test]
fn the_falling_half() {
    run(
        "the falling half",
        &[
            W(0, ADC + CTRL, 1),
            W(5_122_420, ADC + START, 1),
            R(5_126_141, ADC + DR, 1984),
        ],
    );
}

/// Switches at 100 and 200.
#[test]
fn swf_again() {
    run(
        "SWF again",
        &[
            W(0, TIM3 + ARR, 99),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + SRC, 1),
            W(150, CLK + SRC, 0),
            R(200, CLK + CSR, 0x101),
        ],
    );
}

/// The switch at 50, `TIM0`'s update on the bus clock at 100.
#[test]
fn a_bus_timer_s_update_under_swf() {
    run(
        "a bus timer's update under SWF",
        &[
            W(0, TIM0 + ARR, 29),
            W(0, TIM0 + CTRL, 7),
            W(0, TIM3 + ARR, 49),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + DIV, 0),
            R(100, CLK + CSR, 0x101),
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

// Cases beyond the note's table, each read the C model's (sig_peripherals.c), for the rules the table leaves untried.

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

/// A timer off the bus clock updates under `SWF` without an overrun of the clock block.
#[test]
fn a_timer_off_the_bus_clock_sets_no_overrun() {
    run(
        "off the bus clock",
        &[
            W(0, TIM3 + ARR, 99),
            W(0, TIM3 + CTRL, 1),
            W(0, CLK + SRC, 1),
            W(0, TIM0 + ARR, 9),
            W(0, TIM0 + CTRL, 1),
            R(150, CLK + CSR, 3),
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

/// τ 31 × 160 000 + 2 420, the table's last rising step: 1 550 000 + floor(50 000 × 2 420 / 160 000) µV, code 1 924.
#[test]
fn the_last_rising_step() {
    run(
        "τ 31",
        &[
            W(0, ADC + CTRL, 1),
            W(4_962_420, ADC + START, 1),
            R(4_966_141, ADC + DR, 0x784),
        ],
    );
}

/// Back to back with `EN` cleared: the conversion in flight ends, no other starts; from mode 3, which starts nothing,
/// and from mode 2 without `EN`, a write of mode 2 with `EN` starts one.
#[test]
fn the_back_to_back_mode_s_starts() {
    run(
        "EN clear in mode 2",
        &[
            W(0, ADC + CTRL, 5),
            W(100, ADC + CTRL, 4),
            R(3721, ADC + COUNT, 1),
            R(7442, ADC + COUNT, 1),
        ],
    );
    run(
        "mode 3, then 2",
        &[
            W(0, ADC + CTRL, 7),
            W(0, ADC + CTRL, 5),
            R(3721, ADC + COUNT, 1),
            W(3721, ADC + CTRL, 4),
            W(3800, ADC + CTRL, 5),
            R(7520, ADC + COUNT, 2),
            R(7521, ADC + COUNT, 2),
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

/// An offset in a block that names no register reads 0 and ignores a write; so does a write of a register the converter
/// only reads.
#[test]
fn offsets_with_no_register() {
    run(
        "offsets with no register",
        &[
            R(0, TIM0 + 0x28, 0),
            W(0, TIM0 + 0x28, 5),
            R(0, TIM0 + 0x28, 0),
            R(0, CLK + 0xFFC, 0),
            W(0, CLK + 0xFFC, 1),
            W(0, ADC + COUNT, 5),
            R(0, ADC + COUNT, 0),
            W(0, ADC + DR, 5),
            R(0, ADC + DR, 0),
        ],
    );
}

/// The blocks feature 2b removed (+0x4000, +0x5000, +0x7000) and the window's end: no target, a bus fault.
#[test]
fn the_removed_blocks() {
    let mut bus = bus::<BenchMachine>();
    for offset in [
        0x4000, 0x4008, 0x5010, 0x5000, 0x7008, 0x7000, 0x7FFC, 0x9000,
    ] {
        assert_eq!(
            read(&mut bus, 0, offset),
            Err(BusFault::new()),
            "{offset:#x}"
        );
        assert_eq!(
            write(&mut bus, 0, offset, 1),
            Err(BusFault::new()),
            "{offset:#x}"
        );
    }
}

/// A byte and a halfword, read and written, at each block: a bus fault, and nothing changes.
#[test]
fn a_narrow_access_is_a_bus_fault() {
    let mut bus = bus::<BenchMachine>();
    let before = bus.state().clone();
    for block in [TIM0, TIM1, TIM2, TIM3, ADC, CLK] {
        for width in [Width::W8, Width::W16] {
            let transfer =
                Transfer::new(SIG_PERIPHERALS + block, width).expect("an aligned transfer");
            assert_eq!(
                bus.read(transfer, || at(0)),
                Err(BusFault::new()),
                "{block:#x} {width:?}"
            );
            assert_eq!(
                bus.write(transfer, 0xF, || at(0)),
                Err(BusFault::new()),
                "{block:#x} {width:?}"
            );
        }
    }
    assert_eq!(bus.state(), &before);
}

// The order-free rules (specs/architecture/bench-board.md, "Two changes in one wave"): each case on the bench machine
// and on the chip with each producer's connections reversed, every read the C model's.

/// `TIM3` on the bus clock: its update at 167 pulses its bus update and the switch in one wave; the bus update at the
/// switch's instant sees no `SWF`, so `SR` holds `SWF` alone, in either order. With a source switch too, `TIM0`'s next
/// update on the bus clock, after the switch, sees `SWF` and sets `OVR`.
fn a_bus_timer_under_swf_in_one_wave<C: Chip<State = BenchMachine>>() {
    let setup = [
        W(0, TIM0 + ARR, 29),
        W(0, TIM0 + CTRL, 7),
        W(0, TIM3 + ARR, 49),
        W(0, TIM3 + CTRL, 7),
        W(0, CLK + DIV, 0),
    ];
    let mut ops = setup.to_vec();
    ops.extend([
        R(166, CLK + CSR, 0),
        R(167, CLK + CSR, 1),
        R(167, TIM3 + SR, 1),
        R(300, CLK + CSR, 0),
        R(300, TIM0 + SR, 0x101),
        R(300, TIM0 + CNT, 0),
    ]);
    run_on::<C>("one wave", &ops);
    let mut ops = setup.to_vec();
    ops.extend([
        W(0, CLK + SRC, 1),
        R(300, CLK + CSR, 0x103),
        R(300, TIM0 + CNT, 0),
    ]);
    run_on::<C>("one wave, a source switch", &ops);
}

#[test]
fn a_bus_timer_s_update_and_the_switch_in_one_wave_are_order_free() {
    a_bus_timer_under_swf_in_one_wave::<BenchMachine>();
    a_bus_timer_under_swf_in_one_wave::<Swapped>();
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

/// The C model's seeded traces (`tools/bench/peripherals/sig_traces.c`), which `./x test-tools tools/bench` checks are
/// its output: each replayed on a new bench machine, every read and the event counts at its end the C model's.
#[test]
fn the_c_model_s_traces_replay_exactly() {
    let text = include_str!("../../tests/data/sig-traces.txt");
    let number = |s: &str, radix| u64::from_str_radix(s, radix).expect("a number of the trace");
    let (mut machine, mut name, mut traces) = (bus::<BenchMachine>(), String::new(), 0);
    for (k, line) in text.lines().enumerate() {
        let fields: Vec<&str> = line.split(' ').collect();
        let place = || format!("{name}, line {}", k + 1);
        match fields[..] {
            ["trace", scenario, seed] => {
                (machine, name) = (bus::<BenchMachine>(), format!("{scenario} {seed}"));
                traces += 1;
            }
            [op @ ("W" | "R"), c, offset, value] => {
                let (c, value) = (number(c, 10), number(value, 16));
                let offset = u32::try_from(number(offset, 16)).expect("an offset");
                if op == "W" {
                    let value = u32::try_from(value).expect("a word");
                    assert_eq!(write(&mut machine, c, offset, value), Ok(()), "{}", place());
                } else {
                    assert_eq!(
                        read(&mut machine, c, offset).map(u64::from),
                        Ok(value),
                        "{}",
                        place()
                    );
                }
            }
            ["E", ..] => {
                let counts: Vec<u64> = fields[1..].iter().map(|s| number(s, 10)).collect();
                assert_eq!(events(&machine)[..], counts[..], "{}", place());
            }
            _ => panic!("{}: not a line of a trace: {line}", place()),
        }
    }
    assert_eq!(traces, 56);
}

/// A halfword of a Thumb encoding from `value`, which fits.
fn half(value: u32) -> u16 {
    u16::try_from(value).expect("a field of an encoding")
}

/// `LDR rt, [pc, #4 word]` (T1, §C2.4.77).
fn ldr_lit(rt: u32, word: u32) -> u16 {
    half(0x4800 | rt << 8 | word)
}

/// `STR rt, [rn, #offset]` (T1, §C2.4.183).
fn str_imm(rt: u32, rn: u32, offset: u32) -> u16 {
    half(0x6000 | (offset / 4) << 6 | rn << 3 | rt)
}

/// `LDR rt, [rn, #offset]` (T1, §C2.4.78).
fn ldr_imm(rt: u32, rn: u32, offset: u32) -> u16 {
    half(0x6800 | (offset / 4) << 6 | rn << 3 | rt)
}

/// `MOVS rd, #imm8` (T1, §C2.4.119).
fn movs(rd: u32, imm: u32) -> u16 {
    half(0x2000 | rd << 8 | imm)
}

/// The loop of [`kernels`]: `CLK.SRC` toggled by `EORS r7, r0` (T1, §C2.4.38), so that `TIM3`'s updates switch the
/// bus clock under `TIM0`; `TIM0.CNT`, `TIM2.CAPN` and `CAPT`, `ADC.DR`, and the flags read; `TIM0`'s compare moved
/// earlier.
fn kernels_loop() -> Vec<u16> {
    let mut code = vec![movs(0, 1), 0x4047, str_imm(7, 6, SRC)];
    for (rn, offset) in [
        (1, CNT),
        (3, CAPN),
        (3, CAPT),
        (5, DR),
        (1, SR),
        (6, CSR),
        (3, SR),
        (2, SR),
    ] {
        code.push(ldr_imm(0, rn, offset));
    }
    code.extend([
        movs(0, 25),
        str_imm(0, 1, CCR),
        movs(0, 10),
        str_imm(0, 1, CCR),
    ]);
    code
}

/// A program of each kernel's work, in Thumb (DDI0553 rB.z): r1 to r6 `TIM0`, `TIM1`, `TIM2`, `TIM3`, `ADC`, and `CLK`
/// from a literal pool; `TIM3` on the bench clock updating every 100 cycles, `TIM0` on the bus clock, `TIM1` started by
/// `TIM0`'s updates on 48 MHz, `TIM2` capturing `TIM1`'s output, the converter back to back; then [`kernels_loop`], and
/// `B` back to it (T2, §C2.4.19).
fn kernels() -> Vec<u16> {
    let set: [(u32, u32, u32); 9] = [
        (4, ARR, 99),
        (4, CTRL, 1),
        (1, ARR, 29),
        (1, CTRL, 7),
        (2, ARR, 79),
        (2, CCR, 30),
        (2, CTRL, 0xD),
        (3, CTRL, 0x25),
        (5, CTRL, 5),
    ];
    let body = kernels_loop();
    // The six literals' loads, the setup and `MOVS r7, #0`, the loop, its branch; the pool word-aligned after them.
    let pool = (6 + set.len() * 2 + 1 + body.len() + 1 + 1) & !1;
    let mut code = Vec::new();
    for r in 0..6 {
        // The literal's word from the load's pc + 4, aligned down to a word.
        let pc = (2 * r + 4) & !3;
        let word = (2 * pool + 4 * r - pc) / 4;
        code.push(ldr_lit(
            u32::try_from(r + 1).expect("a register"),
            u32::try_from(word).expect("a word"),
        ));
    }
    for (rn, offset, value) in set {
        code.extend([movs(0, value), str_imm(0, rn, offset)]);
    }
    code.push(movs(7, 0));
    let top = code.len();
    code.extend(body);
    // The branch's offset in halfwords from its pc + 4, 11 bits.
    let back = (top + 0x800 - (code.len() + 2)) & 0x7FF;
    code.push(half(0xE000 | u32::try_from(back).expect("11 bits")));
    code.resize(pool, 0xBF00); // NOP (T1, §C2.4.123)
    for block in [TIM0, TIM1, TIM2, TIM3, ADC, CLK] {
        let base = SIG_PERIPHERALS + block;
        code.extend([half(base & 0xFFFF), half(base >> 16)]);
    }
    code
}

/// A warmed run of [`kernels`] on the bench machine, its wake-ups, reactions, and callbacks among it, allocates nothing
/// over 200 runs of 300 cycles each.
#[test]
fn a_warmed_run_of_the_kernels_work_allocates_nothing() {
    const ENTRY: u32 = FLASH + 0x100;
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(CLOCK));
    let flash = bus.view_mut(FLASH).expect("the flash has a view");
    flash[0..4].copy_from_slice(&(SRAM + SRAM_SIZE).to_le_bytes());
    flash[4..8].copy_from_slice(&(ENTRY | 1).to_le_bytes());
    for (k, halfword) in kernels().iter().enumerate() {
        let at = (ENTRY - FLASH) as usize + 2 * k;
        flash[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    let mut core = CortexM::new(
        config,
        bus,
        Translator::new().expect("the translator builds"),
    );
    core.run_until(at(20_000));
    let warmed = events(core.bus());
    assert!(
        warmed[0] > 0 && warmed[3] > 0 && warmed[10] > 0 && warmed[12] > 0 && warmed[13] > 0,
        "{warmed:?}"
    );
    let mut end = 20_000;
    let counted = allocations(|| {
        for _ in 0..200 {
            end += 300;
            core.run_until(at(end));
        }
    });
    assert_eq!(core.stop(), None);
    assert!(events(core.bus())[13] > warmed[13]);
    assert_eq!(counted, 0);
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

/// The converter's back-to-back mode started again after `EN` cleared and set with the same mode: a new start.
#[test]
fn back_to_back_again_after_a_stop() {
    run(
        "back-to-back again",
        &[
            W(0, ADC + CTRL, 5),
            W(100, ADC + CTRL, 4),
            W(5000, ADC + CTRL, 5),
            R(8720, ADC + COUNT, 1),
            R(8721, ADC + COUNT, 2),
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
