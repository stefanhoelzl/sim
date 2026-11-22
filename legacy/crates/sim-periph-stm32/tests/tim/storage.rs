//! TIM-013-cr1-fields..TIM-020-dmar-passthrough, TIM-072-stub-control-warning: register storage and access, the SR flags, the DMAR window, the stub warnings
//! (crates/sim-periph-stm32/spec/tim/tests.md "Register storage and access", "Wiring, clocks, warnings").

use crate::fixture::Fx;
use crate::regs::*;

#[test]
fn tim_013_cr1_mask() {
    let mut fx = Fx::new("TIM-013-cr1-fields");
    fx.at(4);
    fx.stores(CR1, 0xFFFF_FFFE, 0x0000_1BFE);
    for bit in [1, 2, 3, 4, 7, 8, 9, 11, 12] {
        fx.stores(CR1, 1 << bit, 1 << bit);
    }
    fx.stores(CR1, 0x60, 0x60);
    for bit in [10, 13, 14, 15, 16, 31] {
        fx.stores(CR1, 1 << bit, 0);
    }
    fx.stores(CR1, 1, 1);
    fx.stores(CR1, 0, 0);
}

#[test]
fn tim_014_dier_mask() {
    let mut fx = Fx::new("TIM-014-dier-fields");
    fx.at(4);
    fx.stores(DIER, 0xFFFF_FFFF, 0x00F0_5F5F);
    for bit in [0, 1, 2, 3, 4, 6, 8, 9, 10, 11, 12, 14, 20, 21, 22, 23] {
        fx.stores(DIER, 1 << bit, 1 << bit);
    }
    for bit in [5, 7, 13, 15, 16, 24, 31] {
        fx.stores(DIER, 1 << bit, 0);
    }
    fx.irq_is(&[]);
    fx.dma_is(&[]);
}

#[test]
fn tim_015_storage_masks() {
    let masks = [
        (CR2, 0x0200_00F8),
        (SMCR, 0x0331_FFFF),
        (CCMR1, 0x0101_FFFF),
        (CCMR2, 0x0101_FFFF),
        (CCER, 0x0000_BBBB),
        (CCR1, 0xFFFF_FFFF),
        (CCR2, 0xFFFF_FFFF),
        (CCR3, 0xFFFF_FFFF),
        (CCR4, 0xFFFF_FFFF),
        (ECR, 0x07FF_00FF),
        (TISEL, 0x0F0F_0F0F),
        (AF1, 0x0003_C000),
        (AF2, 0x0007_0000),
        (DCR, 0x000F_1F1F),
    ];
    let mut fx = Fx::new("TIM-015-storage-registers");
    fx.at(4);
    for (offset, mask) in masks {
        fx.stores(offset, 0xFFFF_FFFF, mask);
        fx.stores(offset, 0, 0);
    }
    fx.is(CR1, 0);
    fx.irq_is(&[]);
    fx.dma_is(&[]);
}

#[test]
fn tim_016_psc_arr_cnt() {
    let mut fx = Fx::new("TIM-016-psc-arr-width");
    fx.at(4);
    fx.stores(PSC, 0x5A5A, 0x5A5A);
    fx.stores(ARR, 0xA5A5_5A5A, 0xA5A5_5A5A);
    fx.stores(CNT, 0xA5A5_5A5A, 0xA5A5_5A5A);
    // The preload value is read while another one is active and the counter keeps its old ratio.
    let mut fx = Fx::new("TIM-016-psc-arr-width (preload read while running)");
    fx.run(39, 0, ARPE, 0);
    fx.at(20);
    fx.w(ARR, 19);
    fx.w(PSC, 3);
    fx.is(ARR, 19);
    fx.is(PSC, 3);
    fx.is_at(50, CNT, 39);
}

#[test]
fn tim_017_sr_rc_w0() {
    let mut fx = Fx::new("TIM-017-sr-fields");
    fx.w_at(1, ARR, 5);
    fx.w_at(2, EGR, 1);
    fx.is(SR, 1);
    fx.at(3);
    fx.stores(SR, 0xFFFF_FFFF, 1);
    fx.at(4);
    fx.stores(SR, 0xFFFF_FFFE, 0);
    fx.at(5);
    fx.stores(SR, 0xFFFF_FFFF, 0);
    fx.w_at(6, EGR, 1);
    fx.is(SR, 1);
    fx.at(7);
    fx.stores(SR, 0, 0);
}

#[test]
fn tim_018_sr_read() {
    let mut fx = Fx::new("TIM-018-sr-read-no-clear");
    fx.w_at(4, DIER, UIE);
    fx.w_at(5, EGR, 1);
    for k in 60..70 {
        fx.is_at(k, SR, 1);
    }
    fx.irq_is(&[(5, true)]);
}

#[test]
fn tim_019_egr_reads_zero() {
    let mut fx = Fx::new("TIM-019-egr-reads-zero");
    fx.at(4);
    let read = fx.w_then(EGR, 1, EGR);
    fx.value_is("EGR in the write instant", read, 0);
    fx.is_at(5, EGR, 0);
    fx.is(SR, 1);
    fx.at(6);
    fx.w(EGR, 0x5F);
    fx.is(EGR, 0);
}

#[test]
fn tim_020_dmar_window() {
    let mut fx = Fx::new("TIM-020-dmar-passthrough");
    fx.at(4);
    fx.w(DCR, 0x0B);
    fx.w(DMAR, 0x1234);
    fx.is(ARR, 0x1234);
    fx.is(DMAR, 0x1234);
    fx.w(DCR, 0x0A);
    fx.w(DMAR, 0x0005_0007);
    fx.is(PSC, 0x0007);
    fx.w(DCR, 0x0C);
    fx.is(DMAR, 0);
    fx.w(DMAR, 0xFFFF_FFFF);
    fx.is(ARR, 0x1234);
    fx.w(DCR, 0x05);
    fx.w(DMAR, 1);
    fx.is(SR, 1);
}

#[test]
fn tim_072_stub_warning() {
    let mut fx = Fx::new("TIM-072-stub-control-warning");
    fx.w_at(4, CR1, 0x10);
    fx.warnings_are(1, "CR1.DIR = 1");
    fx.is(CR1, 0x10);
    fx.w_at(5, SMCR, 1);
    fx.warnings_are(2, "SMCR.SMS = 1");
    fx.w_at(6, EGR, 0x40);
    fx.warnings_are(3, "EGR.TG = 1");
    fx.is(SR, 0);
    fx.w_at(7, CR1, 0x90);
    fx.warnings_are(4, "CR1 = DIR | ARPE");
    fx.at(8);
    fx.w(DIER, UIE | UDE);
    fx.w(ARR, 0xFF);
    fx.w(EGR, 1);
    fx.w(SR, 0);
    fx.warnings_are(4, "DIER, ARR, UG and SR writes");
    fx.w_at(10, CR1, 0x91);
    fx.warnings_are(5, "CR1 = DIR | ARPE | CEN");
    fx.is_at(12, CNT, 1);
    fx.is_at(13, CNT, 2);
    fx.warnings_are(5, "the whole sequence");
}
