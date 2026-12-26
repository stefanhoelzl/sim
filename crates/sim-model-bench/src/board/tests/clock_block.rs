//! The clock block's hand-worked cases (specs/architecture/bench-peripherals.md, "The clock block"), each read the C
//! model's (`tools/bench/peripherals/test_clock_block.c`), and cases beyond the table, each valued by the C model.

use super::Op::{R, W};
use super::{
    ARR, CLK, CNT, CSR, CTRL, DIV, ENR, SR, SRC, TIM0, TIM3, events, run, run_on,
    unchanged_at_reset,
};
use crate::BenchMachine;
use crate::machine::Swapped;
use sim::memory::Chip;

/// 0 each, but `ENR` 0xF.
#[test]
fn reset() {
    unchanged_at_reset(&[
        (CLK + SRC, 0),
        (CLK + DIV, 0),
        (CLK + CSR, 0),
        (CLK + ENR, 0xF),
    ]);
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
