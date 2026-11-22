//! TIM-051-uif-set-instant..TIM-055-other-flags-never-set: UIF and the interrupt line (crates/sim-periph-stm32/spec/tim/tests.md "Update flag and interrupt").

use crate::fixture::{Fx, rise_fall};
use crate::regs::*;

#[test]
fn tim_051_uif_set_sticky() {
    let mut fx = Fx::new("TIM-051-uif-set-instant");
    fx.run(39, 0, 0, UIE);
    fx.is_at(50, SR, 0);
    fx.is_at(51, SR, 1);
    fx.is(CNT, 0);
    fx.at(91);
    fx.irq_is(&[(51, true)]);
    fx.ack(100);
    fx.is(SR, 0);
    fx.at(131);
    fx.irq_is(&[(51, true), (100, false), (131, true)]);
}

#[test]
fn tim_052_uif_without_enables() {
    let mut fx = Fx::new("TIM-052-uif-independent-enables");
    fx.run(39, 0, 0, 0);
    fx.is_at(51, SR, 1);
    fx.ack(60);
    fx.is_at(91, SR, 1);
    fx.irq_is(&[]);
    fx.dma_is(&[]);
}

#[test]
fn tim_053_bench_ack() {
    let mut fx = Fx::new("TIM-053-uif-clear");
    fx.run(39, 0, 0, UIE);
    fx.serve(51, 40, 4, 2);
    fx.at(211);
    let mut want = rise_fall(51, 40, 4, 2);
    want.push((211, true));
    fx.irq_is(&want);
    let mut fx = Fx::new("TIM-053-uif-clear (ack at rise + 1)");
    fx.run(39, 0, 0, UIE);
    fx.serve(51, 40, 10, 1);
    fx.irq_is(&rise_fall(51, 40, 10, 1));
    // The UEV at @51 comes after an acknowledge in its own instant (spec.md "Timing", order within one instant).
    let mut fx = Fx::new("TIM-053-uif-clear (ack at the rise's own instant)");
    fx.run(39, 0, 0, UIE);
    fx.ack(51);
    fx.is(SR, 1);
    fx.irq_is(&[(51, true)]);
    fx.ack(52);
    fx.is(SR, 0);
    fx.irq_is(&[(51, true), (52, false)]);
}

#[test]
fn tim_054_irq_line() {
    let mut fx = Fx::new("TIM-054-irq-level");
    fx.w_at(4, EGR, 1);
    fx.irq_is(&[]);
    fx.w_at(10, DIER, UIE);
    fx.w_at(12, DIER, 0);
    fx.w_at(14, DIER, UIE);
    fx.w_at(16, SR, 0);
    fx.w_at(18, EGR, 1);
    fx.w_at(20, DIER, UDE);
    fx.irq_is(&[
        (10, true),
        (12, false),
        (14, true),
        (16, false),
        (18, true),
        (20, false),
    ]);
}

#[test]
fn tim_055_other_sources() {
    let mut fx = Fx::new("TIM-055-other-flags-never-set");
    fx.prep(39, 0, 0);
    fx.w_at(2, SR, 0);
    fx.w_at(3, DIER, 0);
    fx.w_at(4, DIER, 0x00F0_5E5E);
    fx.w_at(10, CR1, CEN);
    fx.is_at(300, SR, 1);
    fx.irq_is(&[]);
    fx.w_at(400, DIER, 0x00F0_5E5F);
    fx.irq_is(&[(400, true)]);
}
