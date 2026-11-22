//! GPIO-048-idr-idle-value: `IDR` with nothing connected (crates/sim-periph-stm32/spec/gpio/tests.md "Pins"). A pin
//! no external party drives resolves the port's own drive, its reset pull (decisions.md D-GPIO-4).

use crate::fixture::Fx;
use crate::regs::{IDR, MODER};
use sim_iface::{Drive, Level};
use sim_periph::Warning;
use sim_periph_stm32::gpio::GpioWarning;
use sim_periph_stm32::regs::gpio::GpioInstance;

const ID: &str = "GPIO-048-idr-idle-value";

/// A fresh port with nothing connected, one cycle after power-on: its `IDR` and the warnings of that one read.
fn idle_read(port: GpioInstance) -> (Fx, u32, Vec<Warning>) {
    let mut fx = Fx::new(ID, port);
    fx.adv(1);
    let idr = fx.r(IDR);
    let warnings = fx.h.warnings().to_vec();
    (fx, idr, warnings)
}

#[test]
fn gpio_048_idr_after_reset() {
    // Port A: MODER 0xABFF_FFFF puts PA13..PA15 in alternate function, PUPDR 0x6400_0000 pulls PA15 and PA13 up
    // and PA14 down (RM0456 r7 §13.4.1 p.633, §13.4.4 p.635, §13.3.1 p.624); every other pin is analog and reads 0
    // (§13.3.12 p.629).
    let (_, idr, warnings) = idle_read(GpioInstance::Gpioa);
    assert_eq!(
        idr, 0x0000_A000,
        "{ID}: port A IDR: expected 0x0000a000, got {idr:#010x}"
    );
    assert_eq!(
        warnings,
        [],
        "{ID}: port A: PA13..PA15 are pulled, so the read is clean"
    );

    // Port B: MODER 0xFFFF_FEBF puts PB3 and PB4 in alternate function, PUPDR 0x0000_0100 pulls PB4 up; PB3 has no
    // pull and floats (§13.3.1 p.624: "PB3: JTDO/TRACESWO in floating state"), so its bit reads the last clean level,
    // initially low, and the read warns once for pin 3 (GPIO-046-idr-pin-level).
    let (_, idr, warnings) = idle_read(GpioInstance::Gpiob);
    assert_eq!(
        idr, 0x0000_0010,
        "{ID}: port B IDR: expected 0x00000010, got {idr:#010x}"
    );
    assert_eq!(
        warnings,
        [Warning::from(GpioWarning::Pin3Floating)],
        "{ID}: port B: one floating warning for PB3 for the one read"
    );

    // Ports C..I: every pin analog after reset (§13.4.1 p.633), so IDR reads 0; the MODER anchor tells the reset
    // port from an unimplemented model.
    for port in &GpioInstance::ALL[2..] {
        let (mut fx, idr, _) = idle_read(*port);
        assert_eq!(
            idr, 0,
            "{ID}: port {port:?} IDR: expected 0x00000000, got {idr:#010x}"
        );
        let want = if *port == GpioInstance::Gpioi {
            0x0000_FFFF
        } else {
            0xFFFF_FFFF
        };
        fx.is(MODER, want);
    }

    // PA0 is analog after reset: an external High on its wire still reads 0 (§13.3.12 p.629).
    let (mut fx, pa0) = Fx::with(ID, GpioInstance::Gpioa, |gpio| gpio.pin(0));
    fx.h.drive(&pa0, Drive::Strong(Level::High));
    fx.adv(1);
    let idr = fx.r(IDR);
    assert_eq!(
        idr, 0x0000_A000,
        "{ID}: port A with PA0 driven High: expected 0x0000a000 (bit 0 = 0), got {idr:#010x}"
    );
}
