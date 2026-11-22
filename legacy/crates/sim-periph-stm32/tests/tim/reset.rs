//! TIM-010-reset-values..TIM-012-power-on-state: reset values, the reset input, power-on (crates/sim-periph-stm32/spec/tim/tests.md "Reset").

use crate::fixture::{Fx, t};
use crate::regs::*;
use sim_periph::{Reset, SimDuration};

#[test]
fn tim_010_reset_values() {
    let mut fx = Fx::new("TIM-010-reset-values");
    fx.at(4);
    for (offset, reset) in ALL {
        fx.is(offset, reset);
    }
}

#[test]
fn tim_011_reset_input() {
    let mut fx = Fx::new("TIM-011-reset-input");
    fx.run(39, 0, 0, UIE | UDE);
    fx.at(51);
    fx.irq_is(&[(51, true)]);
    fx.dma_is(&[(51, true)]);
    // The reset input is taken on the root clock with k = 1 (spec.md "Input sampling"): the line asserts at @60 and
    // the reset instant t_r is 1 ps later; the release at @61 is taken at @61 + 1 ps, before the reads at @62.
    let t_r = t(60) + SimDuration::from_ps(1);
    fx.at(60);
    fx.reset(Reset::Asserted);
    fx.at_time(t_r);
    let fell = [(t(51), true), (t_r, false)];
    fx.irq_times_is(&fell);
    fx.dma_times_is(&fell);
    fx.at(61);
    fx.reset(Reset::Released);
    fx.at(62);
    for offset in [CR1, DIER, SR, CNT, PSC] {
        fx.is(offset, 0);
    }
    fx.is(ARR, 0xFFFF_FFFF);
    fx.is_at(400, CNT, 0);
    fx.irq_times_is(&fell);
    fx.dma_times_is(&fell);
    fx.w(CR1, CEN);
    fx.is_at(401, CNT, 0);
    fx.is_at(402, CNT, 1);
}

#[test]
fn tim_012_power_on() {
    let mut fx = Fx::new("TIM-012-power-on-state");
    fx.at(1000);
    fx.irq_is(&[]);
    fx.dma_is(&[]);
    fx.is(CR1, 0);
    fx.is(ARR, 0xFFFF_FFFF);
}
