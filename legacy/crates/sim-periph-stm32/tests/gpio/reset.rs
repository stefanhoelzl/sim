//! GPIO-010-moder-reset..GPIO-015-reset-input: reset values and the reset input (crates/sim-periph-stm32/spec/gpio/tests.md "Reset").

use crate::fixture::Fx;
use crate::regs::*;
use sim_periph::Reset;
use sim_periph_stm32::regs::gpio::GpioInstance;

/// Per port: the dirty value `reset ^ 1` of `offset` is stored (precondition), a reset restores `reset(n)`.
#[track_caller]
fn reset_check(id: &'static str, offset: u32, reset: fn(usize) -> u32) {
    for (n, port) in GpioInstance::ALL.into_iter().enumerate() {
        let mut fx = Fx::new(id, port);
        let want = reset(n);
        let dirty = want ^ 1;
        fx.w(offset, dirty);
        let stored = fx.r(offset);
        assert_eq!(
            stored, dirty,
            "{id}: precondition: port {port:?} {offset:#x} must store {dirty:#x}"
        );
        fx.sysreset();
        fx.is(offset, want);
    }
}

#[test]
fn gpio_010_reset_moder() {
    reset_check("GPIO-010-moder-reset", MODER, moder_reset);
}

#[test]
fn gpio_011_reset_ospeedr() {
    reset_check("GPIO-011-ospeedr-reset", OSPEEDR, ospeedr_reset);
}

#[test]
fn gpio_012_reset_pupdr() {
    reset_check("GPIO-012-pupdr-reset", PUPDR, pupdr_reset);
}

#[test]
fn gpio_013_reset_zero() {
    for (n, port) in GpioInstance::ALL.into_iter().enumerate() {
        let mut fx = Fx::new("GPIO-013-other-reset-zero", port);
        let mut registers = vec![OTYPER, ODR, LCKR, AFRL, HSLVR];
        for offset in &registers {
            fx.w(*offset, if *offset == ODR { 2 } else { 1 });
        }
        if n == 8 {
            // Port I: AFRH holds pins 8..15, all reserved (GPIO-004-reserved-bits).
            fx.w(AFRH, 1);
            fx.is(AFRH, 0);
        } else {
            fx.w(AFRH, 1);
            registers.push(AFRH);
        }
        for offset in &registers {
            let want = if *offset == ODR { 2 } else { 1 };
            fx.is(*offset, want);
        }
        fx.sysreset();
        for offset in registers.iter().chain(&[AFRH]) {
            fx.is(*offset, 0);
        }
    }
}

#[test]
fn gpio_014_seccfgr_raz_wi() {
    let mut fx = Fx::new("GPIO-014-seccfgr-tzen0", GpioInstance::Gpioa);
    fx.is(MODER, 0xABFF_FFFF);
    fx.is(SECCFGR, 0);
    fx.w(SECCFGR, 0xFFFF);
    fx.is(SECCFGR, 0);
    fx.is(MODER, 0xABFF_FFFF);
}

#[test]
fn gpio_015_reset_input() {
    // The register part: dirty values are restored by the reset input. The pin part (the drive changes at the
    // reset instant, `hist(5)`) needs the pin kinds (tests/DEFERRED.md).
    let mut fx = Fx::new("GPIO-015-reset-input", GpioInstance::Gpioa);
    fx.w(MODER, 0xABFF_F7FF);
    fx.w(ODR, 0x20);
    fx.w(PUPDR, 0x6400_0400);
    fx.w(AFRL, 0x0070_0000);
    fx.adv(2);
    fx.h.drive(&fx.reset, Reset::Asserted);
    fx.adv(10);
    fx.h.drive(&fx.reset, Reset::Released);
    fx.is(MODER, 0xABFF_FFFF);
    fx.is(ODR, 0);
    fx.is(PUPDR, 0x6400_0000);
    fx.is(AFRL, 0);
}
