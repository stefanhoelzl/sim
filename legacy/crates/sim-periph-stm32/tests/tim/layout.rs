//! TIM-001-register-windows..TIM-006-counter-width: instances, layout, access (crates/sim-periph-stm32/spec/tim/tests.md "Instances, layout, access"). The `[machine]` tests
//! `tim_001_bases`, `tim_002_irq_numbers` and `tim_003_dma_mapping` are in tests/tim/DEFERRED.md.

use crate::fixture::Fx;
use crate::regs::*;

#[test]
fn tim_001_instances() {
    let mut fx = Fx::new("TIM-001-register-windows");
    fx.w_at(5, ARR, 0x1234);
    fx.is_at(6, ARR, 0x1234);
}

#[test]
fn tim_002_irq_output() {
    let mut fx = Fx::new("TIM-002-interrupt-lines");
    fx.run(39, 0, 0, UIE);
    fx.at(51);
    fx.irq_is(&[(51, true)]);
}

#[test]
fn tim_004_offsets() {
    let values = [
        (CR2, 0x0200_0050),
        (SMCR, 0x0000_0100),
        (DIER, 0x0000_0100),
        (CCMR1, 0x0000_0A0A),
        (CCMR2, 0x0000_0B0B),
        (CCER, 0x0000_0011),
        (CNT, 0x0BAD_F00D),
        (PSC, 0x1234),
        (ARR, 0xDEAD_BEEF),
        (CCR1, 0x1111_1111),
        (CCR2, 0x2222_2222),
        (CCR3, 0x3333_3333),
        (CCR4, 0x4444_4444),
        (ECR, 0x0000_0001),
        (TISEL, 0x0102_0304),
        (AF1, 0x0003_C000),
        (AF2, 0x0007_0000),
        (DCR, 0x000F_1F1F),
        (CR1, 0x80),
    ];
    let mut fx = Fx::new("TIM-004-register-offsets");
    fx.at(4);
    for (offset, value) in values {
        fx.w(offset, value);
    }
    for (offset, value) in values {
        fx.is(offset, value);
    }
    fx.is(SR, 0);
    fx.is(EGR, 0);
}

#[test]
fn tim_005_reserved_offsets() {
    let reserved = [
        0x30, 0x44, 0x48, 0x4C, 0x50, 0x54, 0x68, 0x6C, 0x100, 0x3D8, 0x3E4, 0x3FC,
    ];
    let mut fx = Fx::new("TIM-005-unmodeled-offsets");
    fx.at(4);
    for offset in reserved {
        fx.w(offset, 0xFFFF_FFFF);
    }
    for offset in reserved {
        fx.is(offset, 0);
    }
    fx.is(ARR, 0xFFFF_FFFF);
    fx.is(PSC, 0);
}

#[test]
fn tim_006_widths() {
    let mut fx = Fx::new("TIM-006-counter-width");
    fx.at(4);
    fx.is(ARR, 0xFFFF_FFFF);
    fx.stores(PSC, 0xFFFF_FFFF, 0x0000_FFFF);
    fx.stores(CNT, 0x8000_0001, 0x8000_0001);
    fx.stores(ARR, 0xFFFF_FFFE, 0xFFFF_FFFE);
    fx.stores(CCR4, 0xFFFF_FFFF, 0xFFFF_FFFF);
}
