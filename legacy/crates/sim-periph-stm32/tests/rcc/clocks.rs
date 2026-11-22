//! RCC-040-sysclk-reset..RCC-053-usart1-kernel-gate: the clock tree after reset and the peripheral clock gating (crates/sim-periph-stm32/spec/rcc/tests.md "Clock tree
//! after reset", "Peripheral clock gating"). RCC-054-board-clock-wiring is a machine-level test (tests/DEFERRED.md).

use crate::fixture::{Fx, Line, hc, hz, mhz4, plus_hc};
use crate::regs::*;

/// The gated lines of RCC-050-bus-clock-gating (name, line).
pub(crate) const GATED: [(&str, Line); 10] = [
    ("gpdma1_hclk", |p| &p.gpdma1_hclk),
    ("gpioa_hclk", |p| &p.gpioa_hclk),
    ("tim2_pclk", |p| &p.tim2_pclk),
    ("tim3_pclk", |p| &p.tim3_pclk),
    ("tim4_pclk", |p| &p.tim4_pclk),
    ("tim2_ker_ck", |p| &p.tim2_ker_ck),
    ("tim3_ker_ck", |p| &p.tim3_ker_ck),
    ("tim4_ker_ck", |p| &p.tim4_ker_ck),
    ("usart1_pclk", |p| &p.usart1_pclk),
    ("usart1_ker_ck", |p| &p.usart1_ker_ck),
];

/// One enable bit of RCC-050-bus-clock-gating and the lines it turns on: (name, register, bit, lines).
pub(crate) type Enable = (&'static str, u32, u32, &'static [&'static str]);

/// The enable bits of RCC-050-bus-clock-gating with their lines.
pub(crate) const ENABLES: [Enable; 6] = [
    ("GPDMA1EN", AHB1ENR, 0, &["gpdma1_hclk"]),
    ("GPIOAEN", AHB2ENR1, 0, &["gpioa_hclk"]),
    ("TIM2EN", APB1ENR1, 0, &["tim2_pclk", "tim2_ker_ck"]),
    ("TIM3EN", APB1ENR1, 1, &["tim3_pclk", "tim3_ker_ck"]),
    ("TIM4EN", APB1ENR1, 2, &["tim4_pclk", "tim4_ker_ck"]),
    ("USART1EN", APB2ENR, 14, &["usart1_pclk", "usart1_ker_ck"]),
];

/// The line called `name`.
pub(crate) fn line(name: &str) -> Line {
    let Some((_, line)) = GATED.iter().find(|(n, _)| *n == name) else {
        panic!("no gated line {name}")
    };
    *line
}

/// Sets the enable bit `bit` of `offset` by read-modify-write at the current time; returns the write time.
fn set_enable(fx: &mut Fx, offset: u32, bit: u32) -> sim_periph::Instant {
    let v = fx.r(offset);
    let t_w = fx.h.now();
    fx.w(offset, v | 1 << bit);
    t_w
}

#[test]
fn rcc_040_sysclk_reset() {
    let mut fx = Fx::new("RCC-040-sysclk-reset");
    fx.adv(1000);
    fx.line_is("sysclk", |p| &p.sysclk, hc(0), mhz4());
    fx.line_is("sysclk", |p| &p.sysclk, hc(1000), mhz4());
    fx.is_masked(CR, 0x4, 0x4);
    fx.is_masked(CFGR1, 0xF, 0);
    fx.is_masked(ICSCR1, 0x0080_0000, 0);
    let csr = fx.r(CSR);
    assert_eq!(
        (csr >> 12) & 0xF,
        4,
        "RCC-040-sysclk-reset: MSISSRANGE: CSR = {csr:#x}"
    );
    fx.sysreset();
    fx.adv(2);
    let now = fx.h.now();
    fx.line_is("sysclk after reset", |p| &p.sysclk, now, mhz4());
}

#[test]
fn rcc_041_hclk_reset() {
    let mut fx = Fx::new("RCC-041-hclk-divider");
    fx.adv(1000);
    fx.line_is("hclk", |p| &p.hclk, hc(0), mhz4());
    fx.line_is("hclk", |p| &p.hclk, hc(1000), mhz4());
}

#[test]
fn rcc_042_pclk_reset() {
    let mut fx = Fx::new("RCC-042-pclk-dividers");
    fx.adv(1000);
    for t in [hc(0), hc(1000)] {
        fx.line_is("pclk1", |p| &p.pclk1, t, mhz4());
        fx.line_is("pclk2", |p| &p.pclk2, t, mhz4());
        fx.line_is("pclk3", |p| &p.pclk3, t, mhz4());
    }
}

#[test]
fn rcc_043_timer_clock_x1() {
    let mut fx = Fx::new("RCC-043-timer-clock-x1");
    fx.w(APB1ENR1, 0x7);
    fx.adv(2);
    let now = fx.h.now();
    fx.line_is("tim2_ker_ck", |p| &p.tim2_ker_ck, now, mhz4());
    fx.line_is("tim3_ker_ck", |p| &p.tim3_ker_ck, now, mhz4());
    fx.line_is("tim4_ker_ck", |p| &p.tim4_ker_ck, now, mhz4());
    fx.line_is("pclk1", |p| &p.pclk1, now, mhz4());
}

#[test]
fn rcc_044_systick_ref() {
    let fx = Fx::new("RCC-044-systick-ref-clock");
    fx.line_is("systick_ref_ck", |p| &p.systick_ref_ck, hc(0), hz(500_000));
}

#[test]
fn rcc_045_usart1_kernel_pclk2() {
    let mut fx = Fx::new("RCC-045-usart1-kernel-clock");
    fx.w(APB2ENR, 0x4000);
    fx.adv(2);
    let now = fx.h.now();
    fx.line_is("usart1_ker_ck", |p| &p.usart1_ker_ck, now, mhz4());
    fx.line_is("pclk2", |p| &p.pclk2, now, mhz4());
}

#[test]
fn rcc_050_lines_off_at_reset() {
    let mut fx = Fx::new("RCC-050-bus-clock-gating");
    fx.adv(100);
    for t in [hc(0), hc(100)] {
        for (name, line) in GATED {
            fx.line_is(name, line, t, None);
        }
    }
    fx.line_is("hclk", |p| &p.hclk, hc(100), mhz4());
    each_enable_bit_turns_on_its_own_lines_only();
}

/// Each enable bit alone (fresh model): only its own lines turn on, at 4 MHz.
fn each_enable_bit_turns_on_its_own_lines_only() {
    for (name, offset, bit, on) in ENABLES {
        let mut fx = Fx::new("RCC-050-bus-clock-gating");
        set_enable(&mut fx, offset, bit);
        fx.adv(10);
        let now = fx.h.now();
        for (line_name, line) in GATED {
            let want = if on.contains(&line_name) {
                mhz4()
            } else {
                None
            };
            fx.line_is(&format!("{line_name} (only {name} set)"), line, now, want);
        }
    }
}

#[test]
fn rcc_051_enable_latency() {
    for (name, offset, bit, lines) in ENABLES {
        let mut fx = Fx::new("RCC-051-clock-enable-latency");
        fx.adv(10);
        let t_w = set_enable(&mut fx, offset, bit);
        fx.adv(10);
        for line_name in lines {
            let l = line(line_name);
            fx.line_is(line_name, l, t_w, None);
            fx.line_is(line_name, l, plus_hc(t_w, 1), None);
            fx.line_is(line_name, l, plus_hc(t_w, 2), mhz4());
            let changes = fx.changes_from(l, t_w);
            assert_eq!(
                changes,
                [(plus_hc(t_w, 2), mhz4())],
                "RCC-051-clock-enable-latency: {name} {line_name}: expected one change at t_w + 2 hc"
            );
        }
    }
}

#[test]
fn rcc_052_disable_next_cycle() {
    for (name, offset, bit, lines) in ENABLES {
        let mut fx = Fx::new("RCC-052-clock-disable-latency");
        let v = fx.r(offset);
        fx.w(offset, v | 1 << bit);
        fx.adv(10);
        let t_w = fx.h.now();
        fx.w(offset, v);
        fx.adv(10);
        for line_name in lines {
            let l = line(line_name);
            fx.line_is(line_name, l, t_w, mhz4());
            fx.line_is(line_name, l, plus_hc(t_w, 1), None);
            let changes = fx.changes_from(l, t_w);
            assert_eq!(
                changes,
                [(plus_hc(t_w, 1), None)],
                "RCC-052-clock-disable-latency: {name} {line_name}: expected one change at t_w + 1 hc"
            );
        }
    }
}

#[test]
fn rcc_053_usart1_kernel_gated() {
    let mut fx = Fx::new("RCC-053-usart1-kernel-gate");
    fx.line_is("usart1_ker_ck at reset", |p| &p.usart1_ker_ck, hc(0), None);
    let t_w = fx.h.now();
    fx.w(APB2ENR, 0x4000);
    fx.adv(10);
    let t_x = fx.h.now();
    fx.w(APB2ENR, 0);
    fx.adv(10);
    let l = line("usart1_ker_ck");
    fx.line_is("usart1_ker_ck", l, plus_hc(t_w, 1), None);
    fx.line_is("usart1_ker_ck", l, plus_hc(t_w, 2), mhz4());
    fx.line_is("usart1_ker_ck", l, t_x, mhz4());
    fx.line_is("usart1_ker_ck", l, plus_hc(t_x, 1), None);
}
