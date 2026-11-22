//! TIM-044-ug-clears-counter..TIM-050-overflow-uev: update generation (EGR.UG), URS, UDIS and the overflow UEV (crates/sim-periph-stm32/spec/tim/tests.md "Update
//! generation, URS, UDIS").

use crate::fixture::{Fx, clock, us};
use crate::regs::*;
use sim_periph::Instant;

#[test]
fn tim_044_ug_clears() {
    let mut fx = Fx::new("TIM-044-ug-clears-counter");
    fx.run(0xFFFF_FFFF, 0, 0, 0);
    fx.is_at(20, CNT, 9);
    let read = fx.w_then(EGR, 1, CNT);
    fx.value_is("CNT in the UG instant", read, 0);
    fx.is_at(21, CNT, 1);
    fx.is_at(22, CNT, 2);
    let mut fx = Fx::new("TIM-044-ug-clears-counter (P = 4)");
    fx.run(0xFFFF_FFFF, 3, 0, 0);
    fx.at(21);
    let read = fx.w_then(EGR, 1, CNT);
    fx.value_is("CNT in the UG instant", read, 0);
    fx.is_at(24, CNT, 0);
    fx.is_at(25, CNT, 1);
}

#[test]
fn tim_044_ug_slow_kernel() {
    let mut fx = Fx::with_clock("TIM-044-ug-clears-counter (1 MHz)", clock(1_000_000));
    fx.w_at(0, ARR, 5);
    fx.at_time(Instant::from_ps(10_250_000));
    fx.w(EGR, 1);
    fx.is(SR, 1);
    fx.is(CNT, 0);
    fx.at_time(Instant::from_ps(10_500_000));
    fx.w(SR, 0);
    for time in [Instant::from_ps(10_750_000), us(11), us(20)] {
        fx.at_time(time);
        fx.is(SR, 0);
    }
}

/// The writes of `tim_045`: `w(ARR, 7)@20; w(PSC, 1)@20`, the UG at @21 (the caller observes it) and `w(SR, 0)@22`.
fn ug_loads_writes(fx: &mut Fx) {
    fx.w_at(20, ARR, 7);
    fx.w(PSC, 1);
    fx.at(21);
}

#[test]
fn tim_045_ug_loads() {
    let mut fx = Fx::new("TIM-045-ug-reloads");
    fx.run(0xFFFF_FFFF, 0, ARPE, 0);
    ug_loads_writes(&mut fx);
    let read = fx.w_then(EGR, 1, CNT);
    fx.value_is("CNT in the UG instant", read, 0);
    fx.w_at(22, SR, 0);
    fx.is_at(23, CNT, 1);
    fx.is_at(35, CNT, 7);
    fx.is_at(36, SR, 0);
    fx.is_at(37, CNT, 0);
    fx.is(SR, 1);
    // With URS: the same writes; the UG sets no flag, the first UEV is the overflow at @37.
    let mut fx = Fx::new("TIM-045-ug-reloads (URS = 1)");
    fx.run(0xFFFF_FFFF, 0, ARPE | URS, UIE | UDE);
    ug_loads_writes(&mut fx);
    fx.w(EGR, 1);
    fx.is(SR, 0);
    fx.w_at(22, SR, 0);
    fx.is_at(23, CNT, 1);
    fx.at(36);
    fx.irq_is(&[]);
    fx.dma_is(&[]);
    fx.at(37);
    fx.irq_is(&[(37, true)]);
    fx.dma_is(&[(37, true)]);
}

#[test]
fn tim_046_ug_sets_uif() {
    let mut fx = Fx::new("TIM-046-ug-sets-uif");
    fx.w_at(4, DIER, UIE | UDE);
    fx.w_at(5, EGR, 1);
    fx.is(SR, 1);
    fx.irq_is(&[(5, true)]);
    fx.dma_is(&[(5, true)]);
    fx.w_at(6, SR, 0);
    fx.irq_is(&[(5, true), (6, false)]);
    fx.w_at(8, EGR, 1);
    fx.irq_is(&[(5, true), (6, false), (8, true)]);
    fx.dma_is(&[(5, true)]);
}

#[test]
fn tim_047_ug_urs() {
    let mut fx = Fx::new("TIM-047-ug-urs-no-uif");
    fx.w_at(2, CR1, URS);
    fx.at(4);
    for (offset, value) in [(DIER, UIE | UDE), (CNT, 0xFF), (PSC, 3), (ARR, 9)] {
        fx.w(offset, value);
    }
    fx.w_at(5, EGR, 1);
    fx.is(CNT, 0);
    fx.is(SR, 0);
    fx.irq_is(&[]);
    fx.dma_is(&[]);
    fx.w_at(10, CR1, URS | CEN);
    fx.is_at(14, CNT, 0);
    fx.is_at(15, CNT, 1);
    fx.at(51);
    fx.irq_is(&[(51, true)]);
    fx.dma_is(&[(51, true)]);
}

#[test]
fn tim_048_ug_udis() {
    let mut fx = Fx::new("TIM-048-ug-udis");
    fx.w_at(2, CR1, UDIS);
    fx.w_at(3, DIER, UIE | UDE);
    fx.at(4);
    for (offset, value) in [(CNT, 0xFF), (PSC, 3), (ARR, 5)] {
        fx.w(offset, value);
    }
    fx.w_at(5, EGR, 1);
    fx.is(CNT, 0);
    fx.is(SR, 0);
    fx.irq_is(&[]);
    fx.dma_is(&[]);
    fx.w_at(10, CR1, UDIS | CEN);
    fx.is_at(12, CNT, 1);
    fx.is_at(13, CNT, 2);
    fx.is_at(100, CNT, 89);
}

/// `run(39, 0, 0x80, 0x101)` with the last write `CR1 = 0x83` (UDIS = 1 from @10).
fn udis_run(id: &'static str) -> Fx {
    let mut fx = Fx::new(id);
    fx.prep(39, 0, ARPE);
    fx.w_at(2, SR, 0);
    fx.w_at(3, DIER, UIE | UDE);
    fx.w_at(10, CR1, ARPE | UDIS | CEN);
    fx
}

#[test]
fn tim_049_udis_overflow() {
    let mut fx = udis_run("TIM-049-overflow-udis");
    fx.is_at(50, CNT, 39);
    fx.is_at(51, CNT, 0);
    fx.is(SR, 0);
    fx.w_at(60, ARR, 19);
    fx.is_at(70, CNT, 19);
    fx.is_at(91, CNT, 0);
    fx.is(SR, 0);
    fx.irq_is(&[]);
    fx.dma_is(&[]);
    // Positive part: with UDIS = 0 again the next overflow is a UEV that loads the new ARR.
    fx.w_at(100, CR1, ARPE | CEN);
    fx.at(131);
    fx.irq_is(&[(131, true)]);
    fx.dma_is(&[(131, true)]);
    fx.is_at(150, CNT, 19);
    fx.is_at(151, CNT, 0);
    // The same run without any later write: no UEV for as long as UDIS stays 1.
    let mut fx = udis_run("TIM-049-overflow-udis (SR at @500)");
    fx.is_at(51, SR, 0);
    fx.is_at(500, SR, 0);
    fx.irq_is(&[]);
    fx.dma_is(&[]);
}

/// `prep(39, 0, 0x80)`, UIE, `CR1 = cr1 | ARPE | CEN` at @10 (overflows every 40 k from @51), the acknowledge and
/// `ARR = 19` (preload) at @60, then `CR1 = then | ARPE | CEN` at @90, one kernel cycle before the second overflow.
fn udis_written_before_overflow(id: &'static str, cr1: u32, then: u32) -> Fx {
    let mut fx = Fx::new(id);
    fx.prep(39, 0, ARPE);
    fx.w_at(2, SR, 0);
    fx.w_at(3, DIER, UIE);
    fx.w_at(10, CR1, cr1 | ARPE | CEN);
    fx.ack(60);
    fx.w(ARR, 19);
    fx.w_at(90, CR1, then | ARPE | CEN);
    fx
}

/// TIM-049-overflow-udis: the UDIS value written before an overflow decides that overflow's UEV, in both
/// directions. The write is at @90, one kernel cycle before the overflow at @91. A write at the overflow's own
/// instant comes first by the machine's order (instants.md "The order of actions in one instant"); a
/// `sim_machine::Harness` runs an instant's due changes before the test's next write, so that order is not testable
/// here, and board and firmware runs cover it.
#[test]
fn tim_049_udis_write_before_overflow() {
    // A UDIS clear at @90 makes the overflow at @91 a UEV that sets UIF and loads ARR = 19 ...
    let mut fx = udis_written_before_overflow(
        "TIM-049-overflow-udis (UDIS cleared before the overflow)",
        UDIS,
        0,
    );
    fx.is(SR, 0);
    fx.is_at(91, SR, 1);
    fx.irq_is(&[(91, true)]);
    fx.is_at(110, CNT, 19);
    fx.is_at(111, CNT, 0);
    // ... and a UDIS set at @90 leaves it no UEV: no UIF, ARR_act still 39.
    let mut fx = udis_written_before_overflow(
        "TIM-049-overflow-udis (UDIS set before the overflow)",
        0,
        UDIS,
    );
    fx.is_at(91, SR, 0);
    fx.is(CNT, 0);
    fx.irq_is(&[(51, true), (60, false)]);
    fx.is_at(110, CNT, 19);
    fx.is_at(130, CNT, 39);
    fx.is_at(131, CNT, 0);
    fx.irq_is(&[(51, true), (60, false)]);
}

#[test]
fn tim_050_urs1_overflow() {
    let mut fx = Fx::new("TIM-050-overflow-uev");
    fx.prep(39, 0, ARPE | URS);
    fx.is(SR, 0);
    fx.go(UIE | UDE, ARPE | URS);
    fx.is_at(50, SR, 0);
    fx.is_at(51, SR, 1);
    fx.irq_is(&[(51, true)]);
    fx.dma_is(&[(51, true)]);
}
