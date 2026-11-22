//! RCC-030-enable-bits-storage, RCC-031-bench-plat-init: the enable bits of the bench `plat_init` (crates/sim-periph-stm32/spec/rcc/tests.md "Enable registers").

use crate::fixture::{Fx, mhz4, plus_hc};
use crate::regs::*;

#[test]
fn rcc_030_enr_bits_rw() {
    let mut fx = Fx::new("RCC-030-enable-bits-storage");
    for (name, offset, bit) in [
        ("AHB1ENR.GPDMA1EN", AHB1ENR, 0),
        ("AHB2ENR1.GPIOAEN", AHB2ENR1, 0),
        ("APB1ENR1.TIM2EN", APB1ENR1, 0),
        ("APB1ENR1.TIM3EN", APB1ENR1, 1),
        ("APB1ENR1.TIM4EN", APB1ENR1, 2),
        ("APB2ENR.USART1EN", APB2ENR, 14),
        // Boundary bits of the same registers.
        ("AHB1ENR.SRAM1EN", AHB1ENR, 31),
        ("AHB2ENR1.SRAM3EN", AHB2ENR1, 31),
        ("APB2ENR.SAI2EN", APB2ENR, 22),
    ] {
        let v = fx.r(offset);
        fx.w(offset, v | 1 << bit);
        let set = fx.r(offset);
        assert_eq!(
            set,
            v | 1 << bit,
            "RCC-030-enable-bits-storage: {name} set: expected {:#x}, got {set:#x}",
            v | 1 << bit
        );
        fx.w(offset, v);
        let clear = fx.r(offset);
        assert_eq!(
            clear, v,
            "RCC-030-enable-bits-storage: {name} cleared: expected {v:#x}, got {clear:#x}"
        );
    }
}

#[test]
fn rcc_031_plat_init_sequence() {
    let mut fx = Fx::new("RCC-031-bench-plat-init");
    let mut writes = Vec::new();
    for (offset, reset, set) in [
        (AHB1ENR, 0xD000_0100, 1),
        (AHB2ENR1, 0xC000_0000, 1),
        (APB1ENR1, 0, 7),
        (APB2ENR, 0, 0x4000),
    ] {
        let v = fx.r(offset);
        assert_eq!(
            v, reset,
            "RCC-031-bench-plat-init: reset value of {offset:#x}: expected {reset:#x}, got {v:#x}"
        );
        writes.push(fx.h.now());
        fx.w(offset, v | set);
        fx.adv(1);
    }
    fx.adv(10);
    for (offset, want) in [
        (AHB1ENR, 0xD000_0101),
        (AHB2ENR1, 0xC000_0001),
        (APB1ENR1, 0x0000_0007),
        (APB2ENR, 0x0000_4000),
    ] {
        fx.is(offset, want);
    }
    // Each gated line of RCC-050-bus-clock-gating is on exactly 2 hc after the write of its enable bit and off at the write;
    // USART1's kernel clock follows USART1EN (RCC-053-usart1-kernel-gate).
    let groups: [&[(&str, crate::fixture::Line)]; 4] = [
        &[("gpdma1_hclk", |p| &p.gpdma1_hclk)],
        &[("gpioa_hclk", |p| &p.gpioa_hclk)],
        &[
            ("tim2_pclk", |p| &p.tim2_pclk),
            ("tim3_pclk", |p| &p.tim3_pclk),
            ("tim4_pclk", |p| &p.tim4_pclk),
            ("tim2_ker_ck", |p| &p.tim2_ker_ck),
            ("tim3_ker_ck", |p| &p.tim3_ker_ck),
            ("tim4_ker_ck", |p| &p.tim4_ker_ck),
        ],
        &[
            ("usart1_pclk", |p| &p.usart1_pclk),
            ("usart1_ker_ck", |p| &p.usart1_ker_ck),
        ],
    ];
    for (lines, t_w) in groups.into_iter().zip(writes) {
        for &(name, line) in lines {
            fx.line_is(name, line, plus_hc(t_w, 2), mhz4());
            fx.line_is(name, line, t_w, None);
        }
    }
}
