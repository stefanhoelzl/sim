//! GPIO-001-port-windows..GPIO-005-access-privilege: instances, register layout, sub-word access, reserved bits, access attributes
//! (crates/sim-periph-stm32/spec/gpio/tests.md "Instances, layout, access").

use crate::fixture::{DMA_MASTER, Fx, UNPRIVILEGED};
use crate::regs::*;
use sim_periph_stm32::regs::gpio::GpioInstance;

#[test]
fn gpio_001_bases() {
    // The secure aliases (base + 0x1000_0000) are mappings of the machine (tests/DEFERRED.md): the harness
    // runs one port window, so BSRR is written at the port's own base.
    for (n, port) in (0u32..).zip(GpioInstance::ALL) {
        assert_eq!(
            port.base(),
            0x4202_0000 + 0x400 * n,
            "GPIO-001-port-windows: base of port {port:?}"
        );
        let mut fx = Fx::new("GPIO-001-port-windows", port);
        let pins = if n == 8 { 0x00FF } else { 0xFFFF };
        let want = (0x0101 * (n + 1)) & pins;
        fx.w(ODR, 0x0101 * (n + 1));
        fx.is(ODR, want);
        fx.w(BSRR, 0x0080);
        fx.is(ODR, want | 0x80);
    }
}

#[test]
fn gpio_002_offsets() {
    let mut fx = Fx::new("GPIO-002-register-offsets", GpioInstance::Gpioa);
    for (offset, value) in [
        (MODER, 0x5555_5555),
        (OTYPER, 0x0000_00A5),
        (OSPEEDR, 0x5555_5555),
        (PUPDR, 0x5555_5555),
        (ODR, 0x0000_5A5A),
        (AFRL, 0x7654_3210),
        (AFRH, 0xFEDC_BA98),
        (HSLVR, 0x0000_0F0F),
        (LCKR, 0x0000_0001),
    ] {
        fx.w(offset, value);
        fx.is(offset, value);
    }
    fx.w(BSRR, 1);
    fx.is(ODR, 0x5A5B);
    fx.w(BRR, 1);
    fx.is(ODR, 0x5A5A);
}

#[test]
fn gpio_003_subword() {
    let mut fx = Fx::new("GPIO-003-access-widths", GpioInstance::Gpioa);
    fx.w(MODER, 0xFFFF_FFFF);
    fx.w8(MODER + 2, 0x55);
    fx.is(MODER, 0xFF55_FFFF);
    fx.w16(MODER, 0);
    fx.is(MODER, 0xFF55_0000);
    fx.w8(ODR + 1, 0xA5);
    fx.is(ODR, 0xA500);
    fx.w8(ODR, 0x5A);
    fx.is(ODR, 0xA55A);
    assert_eq!(
        fx.r16(ODR),
        0xA55A,
        "GPIO-003-access-widths: half-word read of ODR"
    );
    assert_eq!(
        fx.r8(ODR + 1),
        0xA5,
        "GPIO-003-access-widths: byte read of ODR lane 1"
    );
    bsrr_lanes();
}

/// BSRR byte lanes from ODR = 0x00FF: 0x18 = BS7..0, 0x19 = BS15..8, 0x1A = BR7..0, 0x1B = BR15..8.
fn bsrr_lanes() {
    let mut fx = Fx::new("GPIO-003-access-widths", GpioInstance::Gpioa);
    fx.w(ODR, 0x00FF);
    fx.w8(BSRR + 2, 0x20);
    fx.is(ODR, 0x00DF);
    fx.w8(BSRR + 1, 0x81);
    fx.is(ODR, 0x81DF);
    fx.w16(BSRR + 2, 0x8000);
    fx.is(ODR, 0x01DF);
    fx.w8(BSRR, 0);
    fx.is(ODR, 0x01DF);
}

#[test]
fn gpio_004_reserved_bits() {
    let mut fx = Fx::new("GPIO-004-reserved-bits", GpioInstance::Gpioa);
    fx.w(OTYPER, 0xFFFF_FFFF);
    fx.is(OTYPER, 0xFFFF);
    fx.w(ODR, 0xFFFF_0002);
    fx.is(ODR, 0x0002);
    fx.w(HSLVR, 0xFFFF_0004);
    fx.is(HSLVR, 0x0004);
    fx.w(ODR, 0xFFFF);
    fx.w(BRR, 0xFFFF_0002);
    fx.is(ODR, 0xFFFD);
    fx.w(LCKR, 0xFFFE_0001);
    fx.is(LCKR, 0x0001);
    let mut fx = Fx::new("GPIO-004-reserved-bits", GpioInstance::Gpioi);
    fx.w(MODER, 0xFFFF_FFFF);
    fx.is(MODER, 0x0000_FFFF);
    fx.w(ODR, 0xFFFF);
    fx.is(ODR, 0x00FF);
    fx.w(PUPDR, 0x5555_5555);
    fx.is(PUPDR, 0x0000_5555);
}

#[test]
fn gpio_005_access_attributes() {
    let mut fx = Fx::new("GPIO-005-access-privilege", GpioInstance::Gpioa);
    // The requests vary the privilege (`with_attrs`) and the master (`h.on(TestPort::P1)`); the security domain
    // stays the default one (TZEN = 0).
    fx.w_as(ODR, 0x10, UNPRIVILEGED);
    assert_eq!(
        fx.r_as(ODR, DMA_MASTER),
        0x10,
        "GPIO-005-access-privilege: unprivileged write, other master read"
    );
    fx.w_as(ODR, 0x20, DMA_MASTER);
    assert_eq!(
        fx.r_as(ODR, UNPRIVILEGED),
        0x20,
        "GPIO-005-access-privilege: other master write, unprivileged read"
    );
    fx.w_as(BSRR, 1, UNPRIVILEGED);
    fx.is(ODR, 0x21);
}
