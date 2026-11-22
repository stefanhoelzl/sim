//! GPIO pin-level tests of the input side (crates/sim-periph-stm32/spec/gpio/tests.md "Pins", tests/DEFERRED.md
//! "Needs the pin kinds"): `IDR` reads the resolved level of each pin's net (GPIO-046-idr-pin-level, GPIO-047-idr-sampling-delay), parts of
//! `gpio_004` and `gpio_040` that need an external party. The model's own drive (`pin_drive`, GPIO-041-push-pull-drive..GPIO-045-pull-drive, GPIO-048-idr-idle-value) is
//! a timeline of `Drive` that each pin's wire resolves with the external party's, the test core's; the pins these
//! tests read are input, alternate function or analog mode without a pull, so the model releases them.
//!
//! A test binary of its own because the files of tests/gpio/ are frozen; it reuses their fixture.

#[path = "gpio/fixture.rs"]
#[expect(
    dead_code,
    reason = "shared fixture of the gpio test binary; this binary uses a part of it"
)]
mod fixture;
#[path = "gpio/regs.rs"]
#[expect(
    dead_code,
    reason = "shared register constants of the gpio test binary; this binary uses a part of them"
)]
mod regs;

use fixture::Fx;
use regs::{IDR, MODER};
use sim_iface::{Drive, Level};
use sim_periph::access::Request;
use sim_periph::{PinHandle, Warning};
use sim_periph_stm32::gpio::{Gpio, GpioWarning};
use sim_periph_stm32::regs::gpio::GpioInstance;

/// Port A with every pin analog except PA3 in mode `mode3` (no pulls apply: PUPDR3 = 00).
const fn moder_pa3(mode3: u32) -> u32 {
    !(3 << 6) | mode3 << 6
}

/// The fixture plus the pin pairs, on whose wires the test core is the external party (`ext(y, d)`, tests.md
/// "Fixture").
struct Pins {
    fx: Fx,
    pin: [PinHandle<Gpio, Drive>; 16],
}

impl Pins {
    fn new(id: &'static str, port: GpioInstance) -> Self {
        let (fx, pin) = Fx::with(id, port, |gpio| std::array::from_fn(|y| gpio.pin(y)));
        Self { fx, pin }
    }

    /// The external party on the wire of pin `y` drives `d` from now on.
    fn ext(&mut self, y: usize, d: Drive) {
        self.fx.h.drive(&self.pin[y], d);
    }

    /// `IDR` bit `y`.
    fn bit(&mut self, y: u32) -> u32 {
        self.fx.r(IDR) >> y & 1
    }

    /// The warnings raised so far.
    fn warnings(&self) -> Vec<Warning> {
        self.fx.h.warnings().to_vec()
    }
}

const HIGH: Drive = Drive::Strong(Level::High);
const LOW: Drive = Drive::Strong(Level::Low);

#[test]
fn gpio_004_reserved_bits_pins() {
    // All 16 pins driven High in input mode: IDR = 0xFFFF; port I samples pins 0..7 only (D-GPIO-3).
    for (port, want) in [(GpioInstance::Gpioa, 0xFFFF), (GpioInstance::Gpioi, 0x00FF)] {
        let mut p = Pins::new("GPIO-004-reserved-bits", port);
        p.fx.w(MODER, 0);
        for y in 0..16 {
            p.ext(y, HIGH);
        }
        p.fx.adv(1);
        p.fx.is(IDR, want);
        assert_eq!(
            p.warnings(),
            [],
            "GPIO-004-reserved-bits: {port:?}: every sampled pin is clean"
        );
    }
}

#[test]
fn gpio_040_idr_read_only_pin() {
    let mut p = Pins::new("GPIO-040-idr-read-only", GpioInstance::Gpioa);
    p.fx.w(MODER, 0);
    for y in 0..16 {
        p.ext(y, LOW);
    }
    p.ext(1, HIGH);
    p.fx.adv(1);
    p.fx.is(IDR, 0x2);
    p.fx.w(IDR, 0xFFFF);
    p.fx.is(IDR, 0x2);
}

#[test]
fn gpio_046_idr_reads_pin() {
    let mut p = Pins::new("GPIO-046-idr-pin-level", GpioInstance::Gpioa);
    // Input mode samples the pin.
    p.fx.w(MODER, moder_pa3(0b00));
    p.fx.adv(2);
    p.ext(3, HIGH);
    p.fx.adv(1);
    assert_eq!(p.bit(3), 1, "GPIO-046-idr-pin-level: input, external High");
    p.ext(3, LOW);
    p.fx.adv(1);
    assert_eq!(p.bit(3), 0, "GPIO-046-idr-pin-level: input, external Low");
    // Alternate function mode samples the pin.
    p.fx.w(MODER, moder_pa3(0b10));
    p.ext(3, HIGH);
    p.fx.adv(2);
    assert_eq!(p.bit(3), 1, "GPIO-046-idr-pin-level: AF, external High");
    // Analog mode reads 0 whatever the pin, without a warning.
    p.fx.w(MODER, moder_pa3(0b11));
    p.fx.adv(2);
    assert_eq!(p.bit(3), 0, "GPIO-046-idr-pin-level: analog, external High");
    assert_eq!(
        p.warnings(),
        [],
        "GPIO-046-idr-pin-level: clean and analog reads do not warn"
    );
    // Non-clean: after a clean High the external party leaves; the floating pin reads the last clean level and
    // warns once for that read.
    p.fx.w(MODER, moder_pa3(0b00));
    p.fx.adv(2);
    p.ext(3, Drive::Released);
    p.fx.adv(1);
    assert_eq!(
        p.bit(3),
        1,
        "GPIO-046-idr-pin-level: floating reads the last clean level"
    );
    let floating = Warning::from(GpioWarning::Pin3Floating);
    assert_eq!(
        p.warnings(),
        [floating],
        "GPIO-046-idr-pin-level: one warning for the read"
    );
}

#[test]
fn gpio_046_idr_lanes() {
    const ID: &str = "GPIO-046-idr-pin-level";
    // Port C, every pin input without pull (PUPDR resets to 0 on port C, GPIO-012-pupdr-reset): every pin floats
    // at its initial last clean level, low, but pin 9, which the external party drives High.
    let mut p = Pins::new(ID, GpioInstance::Gpioc);
    p.fx.w(MODER, 0);
    p.ext(9, HIGH);
    p.fx.adv(1);
    // A byte read of lane 1 (pins 8..15) warns only for the floating pins of its lane: 8 and 10..15.
    let byte = p.fx.r8(IDR + 1);
    assert_eq!(
        byte, 0x02,
        "{ID}: byte read of IDR lane 1: expected 0x02, got {byte:#04x}"
    );
    let got = p.warnings();
    let want: Vec<Warning> = [
        GpioWarning::Pin8Floating,
        GpioWarning::Pin10Floating,
        GpioWarning::Pin11Floating,
        GpioWarning::Pin12Floating,
        GpioWarning::Pin13Floating,
        GpioWarning::Pin14Floating,
        GpioWarning::Pin15Floating,
    ]
    .into_iter()
    .map(Warning::from)
    .collect();
    assert!(
        got.len() == want.len() && want.iter().all(|w| got.contains(w)),
        "{ID}: byte read of lane 1: expected one floating warning each for pins 8 and 10..15, none for pins 0..7, \
         got {got:?}"
    );
}

#[test]
fn gpio_047_idr_latency() {
    let mut p = Pins::new("GPIO-047-idr-sampling-delay", GpioInstance::Gpioa);
    p.fx.w(MODER, moder_pa3(0b00));
    p.ext(3, LOW);
    p.fx.adv(2);
    assert_eq!(
        p.bit(3),
        0,
        "GPIO-047-idr-sampling-delay: read at t_e - 1 c"
    );
    p.fx.adv(1);
    // At t_e the bus read runs in the instant's single pass, before its commit resolves the net: the old level.
    let port = p.pin[3].clone();
    let same = p.fx.h.same_instant(|h| {
        h.access(Request::read(IDR));
        h.drive(&port, HIGH);
    });
    assert_eq!(
        same[0].into_result().map(|idr| idr >> 3 & 1),
        Ok(0),
        "GPIO-047-idr-sampling-delay: read at t_e"
    );
    for n in 1..=2 {
        p.fx.adv(1);
        assert_eq!(
            p.bit(3),
            1,
            "GPIO-047-idr-sampling-delay: read at t_e + {n} c"
        );
    }
    let same = p.fx.h.same_instant(|h| {
        h.access(Request::read(IDR));
        h.drive(&port, LOW);
    });
    assert_eq!(
        same[0].into_result().map(|idr| idr >> 3 & 1),
        Ok(1),
        "GPIO-047-idr-sampling-delay: read at t_f"
    );
    p.fx.adv(1);
    assert_eq!(
        p.bit(3),
        0,
        "GPIO-047-idr-sampling-delay: read at t_f + 1 c"
    );
}
