//! TIM-021-disabled-counter-holds..TIM-034-cnt-above-arr: the up-counting time base: enable and disable, prescaler, overflow, wrap, CNT access, kernel clock
//! (crates/sim-periph-stm32/spec/tim/tests.md "Counting"). Fixture notes: `run(arr, psc, c, dier)` enables the counter at E0 = @11, CNT = j
//! at `@11 + j·P`; the UEV m is at `@11 + m·(arr + 1)·P`.

use crate::fixture::{Fx, clock, rise_fall, us};
use crate::regs::*;
use sim_periph::Instant;

#[test]
fn tim_021_cen0_holds() {
    let mut fx = Fx::new("TIM-021-disabled-counter-holds");
    fx.w_at(0, ARR, 9);
    fx.w_at(1, EGR, 1);
    fx.w_at(2, SR, 0);
    fx.w_at(3, DIER, UIE);
    fx.w_at(4, CNT, 5);
    fx.at(1000);
    fx.is(CNT, 5);
    fx.is(SR, 0);
    fx.irq_is(&[]);
    fx.w(CR1, CEN);
    fx.is_at(1002, CNT, 6);
}

#[test]
fn tim_022_cen_enable() {
    let mut fx = Fx::new("TIM-022-cen-start-instant");
    fx.run(39, 0, 0, 0);
    fx.is(CNT, 0);
    fx.is_at(11, CNT, 0);
    fx.is_at(12, CNT, 1);
    fx.is_at(13, CNT, 2);
}

#[test]
fn tim_022_count_p4() {
    let mut fx = Fx::new("TIM-022-cen-start-instant (P = 4)");
    fx.run(0xFFFF_FFFF, 3, 0, 0);
    for (k, cnt) in [(14, 0), (15, 1), (18, 1), (19, 2), (111, 25)] {
        fx.is_at(k, CNT, cnt);
    }
}

#[test]
fn tim_023_prescaler_ratios() {
    for psc in [0, 1, 7, 255, 0xFFFF] {
        let mut fx = Fx::new("TIM-023-prescaler-ticks");
        fx.run(3, psc, 0, UIE);
        let period = 4 * (u64::from(psc) + 1);
        fx.serve(11 + period, period, 4, 2);
        fx.irq_is(&rise_fall(11 + period, period, 4, 2));
    }
    let mut fx = Fx::new("TIM-023-prescaler-ticks (PSC = 0xFFFF)");
    fx.run(0xFFFF_FFFF, 0xFFFF, 0, 0);
    fx.is_at(11 + 65535, CNT, 0);
    fx.is_at(11 + 65536, CNT, 1);
}

#[test]
fn tim_024_count_sequence() {
    let mut fx = Fx::new("TIM-024-count-up-overflow");
    fx.run(3, 3, 0, 0);
    let seq = [1, 2, 3, 0, 1, 2, 3, 0];
    for (n, cnt) in (1..).zip(seq) {
        fx.is_at(11 + 4 * n + 1, CNT, cnt);
        fx.is_at(11 + 4 * n + 2, CNT, cnt);
        if n == 3 {
            fx.is(SR, 0);
        }
        if n == 4 {
            fx.is(SR, 1);
        }
        fx.is_at(11 + 4 * n + 3, CNT, cnt);
    }
    let mut fx = Fx::new("TIM-024-count-up-overflow (ARR = 1)");
    fx.run(1, 0, 0, UIE);
    for (k, cnt) in [(12, 1), (13, 0), (14, 1), (15, 0)] {
        fx.is_at(k, CNT, cnt);
    }
    fx.irq_is(&[(13, true)]);
}

#[test]
fn tim_025_period_exact() {
    for arr in [39, 99, 249] {
        let mut fx = Fx::new("TIM-025-overflow-period");
        fx.run(arr, 0, 0, UIE);
        let period = u64::from(arr) + 1;
        fx.serve(11 + period, period, 40, 2);
        fx.irq_is(&rise_fall(11 + period, period, 40, 2));
    }
}

#[test]
fn tim_025_multitimer() {
    // (ARR, rises in [@11, @10011]) of the three harnesses standing for TIM2, TIM3, and TIM4.
    let timers = [(39, 250), (99, 100), (249, 40)];
    let mut fxs: Vec<Fx> = timers
        .iter()
        .map(|_| Fx::new("TIM-025-overflow-period (multitimer)"))
        .collect();
    for (fx, &(arr, _)) in fxs.iter_mut().zip(&timers) {
        fx.run(arr, 0, 0, UIE);
    }
    for (fx, &(arr, rises)) in fxs.iter_mut().zip(&timers) {
        let period = u64::from(arr) + 1;
        fx.serve(11 + period, period, rises, 2);
        fx.irq_is(&rise_fall(11 + period, period, rises, 2));
    }
}

#[test]
fn tim_026_wrap32() {
    let mut fx = Fx::new("TIM-026-full-range-overflow");
    fx.w_at(4, CNT, 0xFFFF_FFFE);
    fx.w_at(10, CR1, CEN);
    fx.is_at(11, CNT, 0xFFFF_FFFE);
    fx.is_at(12, CNT, 0xFFFF_FFFF);
    fx.is(SR, 0);
    fx.is_at(13, CNT, 0);
    fx.is(SR, 1);
}

#[test]
fn tim_027_arr_zero() {
    let mut fx = Fx::new("TIM-027-arr-zero-blocked");
    fx.run(0, 0, 0, UIE);
    for k in [12, 100, 1000] {
        fx.is_at(k, CNT, 0);
        fx.is(SR, 0);
    }
    fx.irq_is(&[]);
    fx.w(ARR, 4);
    fx.is_at(1002, CNT, 1);
    fx.is_at(1005, CNT, 4);
    fx.is_at(1006, CNT, 0);
    fx.irq_is(&[(1006, true)]);
}

#[test]
fn tim_028_cnt_read() {
    let mut fx = Fx::new("TIM-028-cnt-read-instant");
    fx.run(0xFFFF_FFFF, 0, 0, 0);
    for (k, cnt) in [(11, 0), (12, 1), (100, 89), (1000, 989)] {
        fx.is_at(k, CNT, cnt);
    }
}

#[test]
fn tim_029_cnt_write() {
    let mut fx = Fx::new("TIM-029-cnt-write (stopped)");
    fx.w_at(4, CNT, 0xDEAD_BEEF);
    for k in [4, 5, 4000] {
        fx.is_at(k, CNT, 0xDEAD_BEEF);
    }
    let mut fx = Fx::new("TIM-029-cnt-write (running, P = 1)");
    fx.run(0xFFFF_FFFF, 0, 0, 0);
    fx.w_at(50, CNT, 0x100);
    fx.is(CNT, 0x100);
    fx.is_at(51, CNT, 0x101);
    fx.is_at(52, CNT, 0x102);
    let mut fx = Fx::new("TIM-029-cnt-write (running, P = 2)");
    fx.run(0xFFFF_FFFF, 1, 0, 0);
    fx.w_at(50, CNT, 0x100);
    fx.is_at(51, CNT, 0x101);
    fx.is_at(52, CNT, 0x101);
    fx.is_at(53, CNT, 0x102);
}

#[test]
fn tim_030_cen_clear() {
    let mut fx = Fx::new("TIM-030-cen-stop-instant");
    fx.run(39, 0, 0, 0);
    fx.w_at(30, CR1, 0);
    fx.is_at(31, CNT, 20);
    fx.is_at(40, CNT, 20);
    fx.is_at(60, SR, 0);
    fx.is_at(5000, CNT, 20);
    let mut fx = Fx::new("TIM-030-cen-stop-instant (positive part: no clear)");
    fx.run(39, 0, 0, 0);
    fx.is_at(51, SR, 1);
    let mut fx = Fx::new("TIM-030-cen-stop-instant (P = 4)");
    fx.run(0xFFFF_FFFF, 3, 0, 0);
    fx.w_at(22, CR1, 0);
    for k in [23, 30, 100] {
        fx.is_at(k, CNT, 3);
    }
}

#[test]
fn tim_031_cen_restart() {
    let mut fx = Fx::new("TIM-031-cen-resume");
    fx.run(39, 0, 0, 0);
    fx.w_at(30, CR1, 0);
    fx.w_at(100, CR1, CEN);
    fx.is_at(101, CNT, 20);
    fx.is_at(102, CNT, 21);
    fx.is_at(103, CNT, 22);
    let mut fx = Fx::new("TIM-031-cen-resume (prescaler phase)");
    fx.run(0xFFFF_FFFF, 3, 0, 0);
    fx.w_at(21, CR1, 0);
    fx.is_at(40, CNT, 2);
    fx.w_at(50, CR1, CEN);
    fx.is_at(51, CNT, 2);
    fx.is_at(52, CNT, 3);
    fx.is_at(56, CNT, 4);
}

#[test]
fn tim_032_clock_stop() {
    let mut fx = Fx::new("TIM-032-kernel-clock-off");
    fx.run(39, 0, 0, UIE);
    fx.at(20);
    fx.kernel_clock(None);
    fx.is_at(60, ARR, 39);
    fx.is_at(120, CNT, 9);
    fx.irq_is(&[]);
    fx.kernel_clock(clock(4_000_000));
    fx.is(CNT, 9);
    fx.is_at(121, CNT, 10);
    fx.at(151);
    fx.irq_is(&[(151, true)]);
}

#[test]
fn tim_033_clock_change() {
    let mut fx = Fx::new("TIM-033-clock-frequency-change");
    fx.run(39, 0, 0, UIE);
    fx.at(20);
    fx.kernel_clock(clock(8_000_000));
    fx.at_time(Instant::from_ps(8_750_000));
    fx.is(CNT, 39);
    fx.at_time(Instant::from_ps(8_875_000));
    fx.is(CNT, 0);
    fx.irq_times_is(&[(Instant::from_ps(8_875_000), true)]);
    // 1 MHz kernel clock, 4 MHz bus: the bench order on 1 µs edges, E0 = 11 µs, UEV 10 cycles later.
    let mut fx = Fx::with_clock("TIM-033-clock-frequency-change (1 MHz)", clock(1_000_000));
    for (time, offset, value) in [
        (0, CR1, 0),
        (0, PSC, 0),
        (0, ARR, 9),
        (1, EGR, 1),
        (2, SR, 0),
        (3, DIER, UIE),
        (10, CR1, CEN),
    ] {
        fx.at_time(us(time));
        fx.w(offset, value);
    }
    fx.at_time(us(21));
    fx.irq_times_is(&[(us(21), true)]);
}

#[test]
fn tim_034_wrap_past_arr() {
    let mut fx = Fx::new("TIM-034-cnt-above-arr");
    fx.run(39, 0, 0, UIE);
    fx.w_at(30, CNT, 0xFFFF_FFF0);
    fx.is_at(45, CNT, 0xFFFF_FFFF);
    fx.is_at(46, CNT, 0);
    fx.is(SR, 0);
    fx.irq_is(&[]);
    fx.is_at(85, CNT, 39);
    fx.is_at(86, CNT, 0);
    fx.irq_is(&[(86, true)]);
}
