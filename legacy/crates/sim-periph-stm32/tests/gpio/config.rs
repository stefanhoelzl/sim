//! GPIO-020-moder-storage..GPIO-025-hslvr-storage: configuration registers (crates/sim-periph-stm32/spec/gpio/tests.md "Configuration registers"). The pin-drive parts
//! of GPIO-022-ospeedr-storage and GPIO-025-hslvr-storage ("the drive does not change") need the pin kinds (tests/DEFERRED.md).

use crate::fixture::Fx;
use crate::regs::*;
use sim_periph_stm32::regs::gpio::GpioInstance;

#[test]
fn gpio_020_moder_rmw() {
    let mut fx = Fx::new("GPIO-020-moder-storage", GpioInstance::Gpioa);
    let v = fx.r(MODER);
    assert_eq!(
        v, 0xABFF_FFFF,
        "GPIO-020-moder-storage: reset value of MODER"
    );
    fx.w(MODER, (v & !(3 << 10)) | 1 << 10);
    fx.is(MODER, 0xABFF_F7FF);
    for pin in [0u32, 15] {
        for code in 0u32..4 {
            let mut fx = Fx::new("GPIO-020-moder-storage", GpioInstance::Gpioc);
            let v = fx.r(MODER);
            let want = (v & !(3 << (2 * pin))) | code << (2 * pin);
            fx.w(MODER, want);
            fx.is(MODER, want);
        }
    }
}

#[test]
fn gpio_021_otyper() {
    let mut fx = Fx::new("GPIO-021-otyper-storage", GpioInstance::Gpioa);
    fx.w(OTYPER, 0x8001);
    fx.is(OTYPER, 0x8001);
    fx.w(OTYPER, 0x0020);
    fx.is(OTYPER, 0x0020);
}

#[test]
fn gpio_022_ospeedr_no_effect() {
    let mut fx = Fx::new("GPIO-022-ospeedr-storage", GpioInstance::Gpioa);
    fx.w(OSPEEDR, 0x1B1B_1B1B);
    fx.is(OSPEEDR, 0x1B1B_1B1B);
}

#[test]
fn gpio_023_pupdr_storage() {
    let mut fx = Fx::new("GPIO-023-pupdr-storage", GpioInstance::Gpioa);
    for value in [0x5555_5555, 0xAAAA_AAAA, 0x0000_0C00] {
        fx.w(PUPDR, value);
        fx.is(PUPDR, value);
    }
}

#[test]
fn gpio_024_afr() {
    let mut fx = Fx::new("GPIO-024-afr-storage", GpioInstance::Gpioa);
    fx.w(AFRL, 0x7654_3210);
    fx.is(AFRL, 0x7654_3210);
    fx.w(AFRH, 0xFEDC_BA98);
    fx.is(AFRH, 0xFEDC_BA98);
    fx.is(AFRL, 0x7654_3210);
}

#[test]
fn gpio_025_hslvr_no_effect() {
    let mut fx = Fx::new("GPIO-025-hslvr-storage", GpioInstance::Gpioa);
    fx.w(HSLVR, 0x5A5A);
    fx.is(HSLVR, 0x5A5A);
}
