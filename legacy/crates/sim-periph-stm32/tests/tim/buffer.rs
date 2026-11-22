//! TIM-040-psc-preload..TIM-043-uev-reload: prescaler and auto-reload buffering, what a UEV loads (crates/sim-periph-stm32/spec/tim/tests.md "Prescaler and
//! auto-reload buffering").

use crate::fixture::Fx;
use crate::regs::*;

#[test]
fn tim_040_psc_buffered() {
    let mut fx = Fx::new("TIM-040-psc-preload");
    fx.run(9, 1, 0, UIE);
    fx.w_at(20, PSC, 4);
    fx.is(PSC, 4);
    fx.is_at(30, CNT, 9);
    fx.is_at(31, CNT, 0);
    fx.irq_is(&[(31, true)]);
    fx.is_at(36, CNT, 1);
    fx.ack(40);
    fx.at(81);
    fx.irq_is(&[(31, true), (40, false), (81, true)]);
}

#[test]
fn tim_041_arpe0_immediate() {
    let mut fx = Fx::new("TIM-041-arr-immediate");
    fx.run(39, 0, 0, UIE);
    fx.w_at(20, ARR, 19);
    fx.is_at(30, CNT, 19);
    fx.is_at(31, CNT, 0);
    fx.irq_is(&[(31, true)]);
    fx.ack(40);
    fx.at(51);
    fx.irq_is(&[(31, true), (40, false), (51, true)]);
}

#[test]
fn tim_042_arpe1_deferred() {
    let mut fx = Fx::new("TIM-042-arr-preload");
    fx.run(39, 0, ARPE, UIE);
    fx.w_at(20, ARR, 19);
    fx.is(ARR, 19);
    fx.is_at(50, CNT, 39);
    fx.is_at(51, CNT, 0);
    fx.ack(60);
    fx.is_at(70, CNT, 19);
    fx.is_at(71, CNT, 0);
    fx.irq_is(&[(51, true), (60, false), (71, true)]);
}

#[test]
fn tim_043_uev_loads() {
    let mut fx = Fx::new("TIM-043-uev-reload");
    fx.run(39, 3, 0, 0);
    fx.is_at(170, SR, 0);
    fx.is_at(171, SR, 1);
    fx.is_at(174, CNT, 0);
    fx.is_at(175, CNT, 1);
    let mut fx = Fx::new("TIM-043-uev-reload (both loaded at UEV 1)");
    fx.run(9, 0, ARPE, UIE);
    fx.w_at(14, PSC, 3);
    fx.w_at(15, ARR, 19);
    fx.ack(23);
    fx.is_at(24, CNT, 0);
    fx.is_at(25, CNT, 1);
    fx.at(101);
    fx.irq_is(&[(21, true), (23, false), (101, true)]);
}
