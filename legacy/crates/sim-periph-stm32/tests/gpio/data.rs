//! GPIO-030-odr-readback..GPIO-040-idr-read-only: ODR, BSRR, BRR and IDR as registers (crates/sim-periph-stm32/spec/gpio/tests.md "Data registers"). The pin parts
//! (drive after an ODR change, IDR from the net) are in tests/DEFERRED.md.

use crate::fixture::{DMA_MASTER, Fx};
use crate::regs::*;
use sim_periph_stm32::regs::gpio::GpioInstance;

fn port_a(id: &'static str) -> Fx {
    Fx::new(id, GpioInstance::Gpioa)
}

#[test]
fn gpio_030_odr() {
    let mut fx = port_a("GPIO-030-odr-readback");
    fx.w(ODR, 0xFFFF_1234);
    fx.is(ODR, 0x1234);
    fx.w(BSRR, 0x0004_0001);
    fx.is(ODR, 0x1231);
    fx.w(ODR, 0xA5A5);
    fx.is(ODR, 0xA5A5);
}

#[test]
fn gpio_031_bsrr_set() {
    let mut fx = port_a("GPIO-031-bsrr-set");
    for y in 0..16 {
        fx.w(ODR, 0);
        fx.w(BSRR, 1 << y);
        fx.is(ODR, 1 << y);
    }
    fx.w(ODR, 0x20);
    fx.w(BSRR, 0x8001);
    fx.is(ODR, 0x8021);
}

#[test]
fn gpio_032_bsrr_reset() {
    let mut fx = port_a("GPIO-032-bsrr-reset");
    for y in 0..16 {
        fx.w(ODR, 0xFFFF);
        fx.w(BSRR, 1 << (16 + y));
        fx.is(ODR, 0xFFFF & !(1 << y));
    }
}

#[test]
fn gpio_033_bsrr_set_wins() {
    let mut fx = port_a("GPIO-033-bsrr-set-wins");
    for (from, write, want) in [
        (0x0000, 0x0005_0005, 0x0005),
        (0x00F0, 0x00F0_000F, 0x000F),
        (0x0020, 0x0020_0020, 0x0020),
    ] {
        fx.w(ODR, from);
        fx.w(BSRR, write);
        fx.is(ODR, want);
    }
}

#[test]
fn gpio_034_bsrr_zero() {
    let mut fx = port_a("GPIO-034-bsrr-zero-no-effect");
    fx.w(ODR, 0x55AA);
    fx.w(BSRR, 0);
    fx.is(ODR, 0x55AA);
    // Zero bits leave the other pins alone: BS0 sets only bit 0, BR8 clears only bit 8.
    fx.w(BSRR, 0x0000_0001);
    fx.is(ODR, 0x55AB);
    fx.w(BSRR, 0x0100_0000);
    fx.is(ODR, 0x54AB);
}

#[test]
fn gpio_035_bsrr_one_shot() {
    let mut fx = port_a("GPIO-035-bsrr-no-odr-lock");
    fx.w(BSRR, 1);
    fx.is(ODR, 1);
    fx.w(ODR, 0);
    fx.is(ODR, 0);
    fx.w(BSRR, 1);
    fx.is(ODR, 1);
    fx.w(ODR, 2);
    fx.is(ODR, 2);
}

#[test]
fn gpio_036_bsrr_brr_read_zero() {
    let mut fx = port_a("GPIO-036-bsrr-brr-read-zero");
    fx.w(BSRR, 0x21);
    fx.is(ODR, 0x21);
    fx.is(BSRR, 0);
    fx.w(BRR, 1);
    fx.is(ODR, 0x20);
    fx.is(BRR, 0);
}

#[test]
fn gpio_037_brr() {
    let mut fx = port_a("GPIO-037-brr-clear");
    fx.w(ODR, 0xFFFF);
    fx.w(BRR, 0x0021);
    fx.is(ODR, 0xFFDE);
    fx.w(BRR, 0xFFFF_0000);
    fx.is(ODR, 0xFFDE);
}

#[test]
fn gpio_038_odr_any_mode() {
    // PA5 is analog after reset; then input. The drive staying `Released` is in tests/DEFERRED.md.
    let mut fx = port_a("GPIO-038-odr-all-modes");
    fx.w(BSRR, 0x20);
    fx.is(ODR, 0x20);
    fx.w(MODER, 0xABFF_F3FF);
    fx.w(BRR, 0x20);
    fx.is(ODR, 0);
    fx.w(ODR, 0x20);
    fx.is(ODR, 0x20);
}

#[test]
fn gpio_039_dma_master_write() {
    let mut fx = port_a("GPIO-039-dma-writes");
    fx.w_as(BSRR, 0x20, DMA_MASTER);
    fx.is(ODR, 0x20);
    fx.w_as(ODR, 1, DMA_MASTER);
    fx.is(ODR, 1);
    fx.w_as(BSRR, 0x0001_0000, DMA_MASTER);
    fx.is(ODR, 0);
    // The bench S3 pattern: ten alternating BSRR words from the DMA master end with ODR5 low.
    for i in 0..10 {
        fx.w_as(
            BSRR,
            if i % 2 == 0 { 0x20 } else { 0x0020_0000 },
            DMA_MASTER,
        );
        fx.is(ODR, if i % 2 == 0 { 0x20 } else { 0 });
    }
}

#[test]
fn gpio_040_idr_read_only() {
    // The register part: a write to IDR changes nothing (port C analog: IDR reads 0). The part with an
    // external drive on the pin is in tests/DEFERRED.md.
    let mut fx = Fx::new("GPIO-040-idr-read-only", GpioInstance::Gpioc);
    fx.is(MODER, 0xFFFF_FFFF);
    fx.w(IDR, 0xFFFF);
    fx.is(IDR, 0);
    fx.is(MODER, 0xFFFF_FFFF);
}
