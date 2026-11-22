//! Unit tests of the GPIO port beyond its L3 requirement tests: the `IDR` read of a pad's level through the pin pair
//! (GPIO-046-idr-pin-level, D-GPIO-3, GPIO-015-reset-input: the levels are the wire's, not the port's state), the
//! pin drives and their timing (GPIO-041-push-pull-drive..GPIO-045-pull-drive, GPIO-048-idr-idle-value,
//! GPIO-042-drive-timing), the reset line's sampling, and the warnings of a read of a wire that isn't clean
//! (GPIO-046-idr-pin-level, for the pins of the lanes a read reads).

use super::{Gpio, GpioWarning, Model, PinNumber, Port};
use sim_iface::{DigitalLevel, Drive, Level};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::time::Timeline;
use sim_periph::{Freq, InputHandle, Instant, PinHandle, Reset, SimDuration, Size, Warning};

/// A party on one pad: it drives what its input says.
#[sim_regs_macro::model]
#[expect(
    unreachable_pub,
    reason = "a port is a `pub` item of `Model`; this party lives in the private test module"
)]
mod pad {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Polled};

    /// The party's description.
    pub struct Pad {}

    struct Model {
        pub drive: Polled<Drive>,
        pub pin: Pin<Polled<Level>>,
    }

    impl Model {
        /// The drive its input says.
        #[must_use]
        pub fn pin(&self) -> Drive {
            *self.drive
        }
    }
}

use pad::Pad;

const MODER: u32 = 0x00;
const OTYPER: u32 = 0x04;
const PUPDR: u32 = 0x0C;
const IDR: u32 = 0x10;
const ODR: u32 = 0x14;
const BSRR: u32 = 0x18;
const BRR: u32 = 0x28;
const SECCFGR: u32 = 0x30;

fn pin(y: usize) -> PinNumber {
    PinNumber::try_from(y).unwrap()
}

/// `n` 4 MHz port-clock cycles.
fn cycles(n: u64) -> SimDuration {
    SimDuration::from_ns(250 * n).unwrap()
}

/// `t` plus `n` cycles.
fn after(t: Instant, n: u64) -> Instant {
    t.checked_add(cycles(n)).unwrap()
}

/// A port built from `gpio`, with its clock at 4 MHz and no register written.
fn running(gpio: Gpio) -> Harness {
    let clock = gpio.clock();
    let mut h = Harness::of(gpio).unwrap();
    h.clock(&clock, Freq::hz(4_000_000).ok());
    h
}

/// A fresh port `port` with its clock at 4 MHz.
fn fresh(port: Port) -> Harness {
    running(Gpio::of(port).build())
}

fn w(h: &mut Harness, offset: u32, value: u32) {
    assert_eq!(
        h.access(Request::write(offset, value)),
        Reply::ok(0),
        "write {offset:#x}"
    );
}

fn r(h: &mut Harness, offset: u32) -> u32 {
    h.access(Request::read(offset)).into_result().unwrap()
}

/// What the port drives on pin `y` at `t`.
fn drive_at(h: &Harness, y: usize, t: Instant) -> Drive {
    h.inspect(|m: &Model| m.pin(pin(y)).value_at(t))
}

/// `gpio` with a pad party on pin `y`, its clock at 4 MHz; the party's drive handle.
fn with_pad(gpio: Gpio, y: usize) -> (Harness, InputHandle<Pad, Drive>) {
    let pad = Pad::default();
    let (clock, drive) = (gpio.clock(), pad.drive());
    gpio.pin(y).to(pad.pin());
    let mut h = Harness::default().at(0, gpio).join(pad).build().unwrap();
    h.clock(&clock, Freq::hz(4_000_000).ok());
    (h, drive)
}

#[test]
fn idr_reads_the_pad_level_and_0_while_the_pin_is_analog() {
    let (mut h, drive) = with_pad(Gpio::of(Port::C).build(), 3);
    h.drive(&drive, Drive::Strong(Level::High));
    h.advance(cycles(1));
    assert_eq!(r(&mut h, IDR), 0, "analog after reset");
    w(&mut h, MODER, !(3 << 6));
    assert_eq!(r(&mut h, IDR), 1 << 3, "input");
    h.drive(&drive, Drive::Strong(Level::Low));
    h.advance(cycles(1));
    assert_eq!(r(&mut h, IDR), 0);
}

#[test]
fn port_i_has_no_pins_8_to_15() {
    // D-GPIO-3: the fields of pins 8..15 don't exist: writes leave them 0, IDR reads 0 there.
    let (mut h, drive) = with_pad(Gpio::of(Port::I).build(), 9);
    h.drive(&drive, Drive::Strong(Level::High));
    w(&mut h, MODER, 0);
    w(&mut h, ODR, 0xFFFF);
    assert_eq!(r(&mut h, ODR), 0xFF);
    assert_eq!(r(&mut h, IDR), 0);
    assert_eq!(drive_at(&h, 9, after(h.now(), 2)), Drive::Released);
}

#[test]
fn a_reset_keeps_the_pin_levels() {
    let gpio = Gpio::of(Port::C).build();
    let reset = gpio.reset();
    let (mut h, drive) = with_pad(gpio, 0);
    h.drive(&drive, Drive::Strong(Level::High));
    w(&mut h, MODER, 0xFFFF_FFFC);
    h.drive(&reset, Reset::Asserted);
    h.advance(cycles(1));
    h.drive(&reset, Reset::Released);
    h.advance(cycles(1));
    // MODER is analog again (GPIO-010-moder-reset): nothing is read; in input mode the level is still there.
    assert_eq!(r(&mut h, IDR), 0);
    w(&mut h, MODER, 0xFFFF_FFFC);
    assert_eq!(r(&mut h, IDR), 1);
}

#[test]
fn seccfgr_reads_0_and_ignores_writes() {
    // GPIO-014-seccfgr-tzen0: RAZ/WI while TZEN = 0, though the SVD resets it to 0xFFFF.
    let mut h = fresh(Port::A);
    assert_eq!(r(&mut h, SECCFGR), 0);
    w(&mut h, SECCFGR, 0xFFFF);
    assert_eq!(r(&mut h, SECCFGR), 0);
}

#[test]
fn the_reset_drives_are_the_pulls_of_the_reset_values() {
    // GPIO-048-idr-idle-value: PA15 and PA13 pulled up, PA14 pulled down, the rest analog without a pull (a port after
    // power-on drives them from t = 0, without the lag of a write); PB4 pulled up; the other ports release everything.
    let h = fresh(Port::A);
    for y in 0..16 {
        let want = match y {
            13 | 15 => Drive::Weak(Level::High),
            14 => Drive::Weak(Level::Low),
            _ => Drive::Released,
        };
        assert_eq!(drive_at(&h, y, Instant::ZERO), want, "PA{y}");
    }
    let b = fresh(Port::B);
    assert_eq!(drive_at(&b, 4, Instant::ZERO), Drive::Weak(Level::High));
    let c = fresh(Port::C);
    assert!((0..16).all(|y| drive_at(&c, y, Instant::ZERO) == Drive::Released));
}

#[test]
fn a_write_changes_the_drive_one_cycle_later_and_not_before() {
    // GPIO-041-push-pull-drive, GPIO-042-drive-timing: MODER3 = output at t_w, ODR3 = 1 two cycles later: two drive
    // changes two cycles apart.
    let mut h = fresh(Port::C);
    h.advance(cycles(4));
    let t_w = h.now();
    w(&mut h, MODER, !(3 << 6) | 1 << 6);
    assert_eq!(drive_at(&h, 3, t_w), Drive::Released);
    assert_eq!(drive_at(&h, 3, after(t_w, 1)), Drive::Strong(Level::Low));
    h.advance(cycles(2));
    w(&mut h, ODR, 1 << 3);
    assert_eq!(drive_at(&h, 3, h.now()), Drive::Strong(Level::Low));
    assert_eq!(
        drive_at(&h, 3, after(h.now(), 1)),
        Drive::Strong(Level::High)
    );
    assert_eq!(drive_at(&h, 3, after(t_w, 2)), Drive::Strong(Level::Low));
    // The other pins stay analog and released.
    assert_eq!(drive_at(&h, 4, after(h.now(), 1)), Drive::Released);
}

#[test]
fn bsrr_and_brr_drive_like_odr() {
    // GPIO-031-bsrr-set, GPIO-032-bsrr-reset, GPIO-033-bsrr-set-wins, GPIO-037-brr-clear.
    let mut h = fresh(Port::C);
    w(&mut h, MODER, !(3 << 4) | 1 << 4);
    h.advance(cycles(1));
    w(&mut h, BSRR, 1 << 2);
    assert_eq!(
        drive_at(&h, 2, after(h.now(), 1)),
        Drive::Strong(Level::High)
    );
    h.advance(cycles(1));
    w(&mut h, BRR, 1 << 2);
    assert_eq!(
        drive_at(&h, 2, after(h.now(), 1)),
        Drive::Strong(Level::Low)
    );
    h.advance(cycles(1));
    w(&mut h, BSRR, 1 << 18 | 1 << 2);
    assert_eq!(r(&mut h, ODR), 1 << 2, "the set wins");
    w(&mut h, BSRR, 1 << 18);
    assert_eq!(r(&mut h, ODR), 0);
    w(&mut h, BSRR, 0);
    w(&mut h, BRR, 0);
    assert_eq!(r(&mut h, ODR), 0, "zeros change nothing");
}

#[test]
fn a_bsrr_or_brr_write_acts_on_each_pin_it_names_and_on_no_other() {
    // GPIO-031-bsrr-set, GPIO-032-bsrr-reset, GPIO-033-bsrr-set-wins, GPIO-037-brr-clear: one write, several pins.
    let mut h = fresh(Port::C);
    w(&mut h, MODER, 0x5555_5555);
    h.advance(cycles(1));
    w(&mut h, ODR, 0x00F0);
    h.advance(cycles(1));
    w(&mut h, BSRR, 0x0003_0F00);
    assert_eq!(
        r(&mut h, ODR),
        0x0FF0,
        "pins 0 and 1 stay low, 8 to 11 rise"
    );
    h.advance(cycles(1));
    w(&mut h, BSRR, 0x00F0_0010);
    assert_eq!(r(&mut h, ODR), 0x0F10, "the set of pin 4 wins");
    assert_eq!(
        drive_at(&h, 4, after(h.now(), 1)),
        Drive::Strong(Level::High),
        "pin 4 keeps its drive"
    );
    assert_eq!(
        drive_at(&h, 5, after(h.now(), 1)),
        Drive::Strong(Level::Low)
    );
    h.advance(cycles(1));
    w(&mut h, BRR, 0xFFFF_0100);
    assert_eq!(r(&mut h, ODR), 0x0E10, "the reserved half clears nothing");
}

/// When pin `y` of `h` steps: the edge of its last drive step.
fn step_at(h: &Harness, y: usize) -> Option<Instant> {
    h.inspect(|m: &Model| m.step[pin(y)].at)
}

#[test]
fn one_odr_write_steps_every_pin_whose_drive_it_changes_at_one_edge() {
    // GPIO-041-push-pull-drive, GPIO-042-drive-timing: pins 0 to 7 outputs, 8 to 15 analog; ODR = 0x0F0F changes the
    // drives of pins 0 to 3 only, and they step together one cycle after the write.
    let mut h = fresh(Port::C);
    w(&mut h, MODER, 0xFFFF_5555);
    h.advance(cycles(1));
    let t = h.now();
    w(&mut h, ODR, 0x0F0F);
    for y in 0..4 {
        assert_eq!(drive_at(&h, y, t), Drive::Strong(Level::Low), "pin {y}");
        let high = drive_at(&h, y, after(t, 1));
        assert_eq!(high, Drive::Strong(Level::High), "pin {y}");
        assert_eq!(step_at(&h, y), Some(after(t, 1)), "pin {y}");
    }
    assert_eq!(drive_at(&h, 4, after(t, 1)), Drive::Strong(Level::Low));
    assert_eq!(
        step_at(&h, 4),
        step_at(&h, 7),
        "pins 4 to 7 keep their step"
    );
    assert_eq!(step_at(&h, 8), None, "an analog pin's bit changes no drive");
    assert_eq!(r(&mut h, ODR), 0x0F0F);
}

#[test]
fn a_sub_word_odr_write_sets_and_clears_only_the_pins_of_its_lanes() {
    // GPIO-003-access-widths, GPIO-041-push-pull-drive: the byte lanes a write doesn't address keep their bits and
    // their drives.
    let mut h = fresh(Port::C);
    w(&mut h, MODER, 0x5555_5555);
    w(&mut h, ODR, 0x00FF);
    let low_lane = step_at(&h, 0);
    h.advance(cycles(1));
    let t = h.now();
    let byte =
        h.access(Request::write(ODR + 1, 0x0F).with_size(Size::Byte, Size::Byte.lanes_at(ODR + 1)));
    assert_eq!(byte, Reply::ok(0));
    assert_eq!(r(&mut h, ODR), 0x0FFF);
    assert_eq!(step_at(&h, 0), low_lane, "lane 0 isn't written");
    assert_eq!(step_at(&h, 8), Some(after(t, 1)));
    h.advance(cycles(1));
    let t = h.now();
    let half =
        h.access(Request::write(ODR, 0x8000).with_size(Size::Half, Size::Half.lanes_at(ODR)));
    assert_eq!(half, Reply::ok(0));
    assert_eq!(r(&mut h, ODR), 0x8000);
    assert_eq!(drive_at(&h, 0, after(t, 1)), Drive::Strong(Level::Low));
    assert_eq!(drive_at(&h, 8, after(t, 1)), Drive::Strong(Level::Low));
    assert_eq!(drive_at(&h, 15, after(t, 1)), Drive::Strong(Level::High));
}

#[test]
fn open_drain_drives_low_only_and_the_pull_applies_otherwise() {
    // GPIO-043-open-drain-drive, GPIO-045-pull-drive: open-drain with ODR = 1 falls back to the pull.
    let mut h = fresh(Port::C);
    w(&mut h, MODER, !(3 << 2) | 1 << 2);
    w(&mut h, OTYPER, 1 << 1);
    w(&mut h, PUPDR, 1 << 2);
    let later = after(h.now(), 1);
    assert_eq!(drive_at(&h, 1, later), Drive::Strong(Level::Low));
    h.advance(cycles(1));
    w(&mut h, ODR, 1 << 1);
    assert_eq!(drive_at(&h, 1, after(h.now(), 1)), Drive::Weak(Level::High));
}

#[test]
fn input_alternate_and_analog_pins_drive_only_their_pull() {
    // GPIO-044-no-drive-non-output, GPIO-045-pull-drive: the pull-up is disabled in analog mode, the pull-down is not;
    // code 11 is no pull.
    let mut h = fresh(Port::C);
    w(&mut h, ODR, 0xFFFF);
    // Pins 0..3: modes input, AF, analog, analog; pulls up, down, up, down.
    w(&mut h, MODER, 0xFFFF_FF00 | 0b11_11_10_00);
    w(&mut h, PUPDR, 0b10_01_10_01);
    let t = after(h.now(), 1);
    let drives: Vec<_> = (0..4).map(|y| drive_at(&h, y, t)).collect();
    assert_eq!(
        drives,
        [
            Drive::Weak(Level::High),
            Drive::Weak(Level::Low),
            Drive::Released,
            Drive::Weak(Level::Low)
        ]
    );
    w(&mut h, PUPDR, 0b11);
    assert_eq!(drive_at(&h, 0, after(h.now(), 1)), Drive::Released);
}

#[test]
fn a_write_that_changes_no_drive_sets_no_step() {
    let mut h = fresh(Port::C);
    w(&mut h, ODR, 0x55);
    assert_eq!(h.inspect(|m: &Model| *m.drive_at), None);
}

#[test]
fn a_write_in_the_cycle_of_a_pending_change_replaces_it() {
    // Two writes in one instant (two masters): the second starts from the drive that is still in effect.
    let mut h = fresh(Port::C);
    h.advance(cycles(1));
    let t = h.now();
    h.same_instant(|s| {
        s.access(Request::write(MODER, !(3 << 2) | 1 << 2));
        s.access(Request::write(ODR, 1 << 1));
    });
    assert_eq!(drive_at(&h, 1, t), Drive::Released);
    assert_eq!(drive_at(&h, 1, after(t, 1)), Drive::Strong(Level::High));
}

#[test]
fn a_reset_drives_the_reset_values_at_once() {
    // GPIO-015-reset-input: no lag after a reset, which is taken 1 ps after the line asserts (spec.md "Ports").
    let gpio = Gpio::of(Port::C).build();
    let reset = gpio.reset();
    let mut h = running(gpio);
    w(&mut h, MODER, !(3 << 2) | 1 << 2);
    h.advance(cycles(2));
    h.drive(&reset, Reset::Asserted);
    assert_eq!(
        r(&mut h, MODER),
        !(3 << 2) | 1 << 2,
        "not in the line's instant"
    );
    h.advance(SimDuration::from_ps(1));
    assert_eq!(r(&mut h, MODER), 0xFFFF_FFFF);
    assert_eq!(drive_at(&h, 1, h.now()), Drive::Released);
    h.advance(cycles(1));
    h.drive(&reset, Reset::Released);
    h.advance(cycles(1));
    w(&mut h, ODR, 1);
    h.advance(cycles(1));
    assert_eq!(r(&mut h, ODR), 1, "the release resets nothing");
}

#[test]
fn the_drive_is_the_same_whether_or_not_it_is_observed() {
    // Lazy == eager: a port whose pin 3 a pad party taps, read after every write, and a lone port read only at the
    // end see the same drive at every instant, because the drive is a function of time, not a scheduled event.
    let script = [
        (MODER, !(3 << 6) | 1 << 6),
        (ODR, 1 << 3),
        (PUPDR, 2 << 6),
        (ODR, 0),
    ];
    let (mut watched, _) = with_pad(Gpio::of(Port::C).build(), 3);
    let mut quiet = fresh(Port::C);
    let mut instants = Vec::new();
    let mut seen = Vec::new();
    for (offset, value) in script {
        watched.advance(cycles(3));
        quiet.advance(cycles(3));
        w(&mut watched, offset, value);
        w(&mut quiet, offset, value);
        instants.push(watched.now());
        let _ = drive_at(&watched, 3, after(watched.now(), 1));
        watched.advance(cycles(1));
        quiet.advance(cycles(1));
        seen.push(r(&mut watched, IDR));
    }
    for t in instants.iter().flat_map(|&t| [t, after(t, 1)]) {
        assert_eq!(drive_at(&watched, 3, t), drive_at(&quiet, 3, t), "at {t:?}");
    }
    // Push-pull output: low, then the ODR bit high, kept over the pull-down, then low (GPIO-041-push-pull-drive).
    assert_eq!(
        seen,
        [0, 1 << 3, 1 << 3, 0],
        "IDR one cycle after each write"
    );
    assert_eq!(r(&mut quiet, IDR), r(&mut watched, IDR), "IDR at the end");
    assert_eq!(quiet.warnings(), watched.warnings());
}

/// Advances four cycles, then writes `MODER` so that pin 3 is an output (it drives low one cycle later); the write
/// instant.
fn write_pin3_output(h: &mut Harness) -> Instant {
    h.advance(cycles(4));
    let t_w = h.now();
    w(h, MODER, !(3 << 6) | 1 << 6);
    t_w
}

#[test]
fn a_port_clock_gated_off_before_the_lag_cycle_still_delivers_the_drive() {
    // GPIO-042-drive-timing: the port keeps its drive while its clock is off; the write's one-cycle lag is counted on
    // the clock of the write, so the new drive is there at the end of that cycle, during the off time and after the
    // switch-on.
    let gpio = Gpio::of(Port::C).build();
    let clock = gpio.clock();
    let mut h = running(gpio);
    let t_w = write_pin3_output(&mut h);
    h.advance(SimDuration::from_ns(100).unwrap());
    h.clock(&clock, None);
    assert_eq!(drive_at(&h, 3, h.now()), Drive::Released, "inside the lag");
    h.advance(cycles(10));
    assert_eq!(drive_at(&h, 3, after(t_w, 1)), Drive::Strong(Level::Low));
    assert_eq!(drive_at(&h, 3, h.now()), Drive::Strong(Level::Low), "off");
    h.clock(&clock, Freq::hz(4_000_000).ok());
    assert_eq!(drive_at(&h, 3, h.now()), Drive::Strong(Level::Low), "on");
}

#[test]
fn a_port_clock_gated_off_after_the_lag_cycle_keeps_the_new_drive() {
    let gpio = Gpio::of(Port::C).build();
    let clock = gpio.clock();
    let mut h = running(gpio);
    let t_w = write_pin3_output(&mut h);
    h.advance(cycles(2));
    h.clock(&clock, None);
    h.advance(cycles(10));
    assert_eq!(drive_at(&h, 3, t_w), Drive::Released);
    assert_eq!(drive_at(&h, 3, h.now()), Drive::Strong(Level::Low));
}

#[test]
fn a_frequency_change_in_the_lag_cycle_neither_brings_back_the_old_drive_nor_moves_the_lag() {
    let gpio = Gpio::of(Port::C).build();
    let clock = gpio.clock();
    let mut h = running(gpio);
    let t_w = write_pin3_output(&mut h);
    h.advance(SimDuration::from_ns(100).unwrap());
    h.clock(&clock, Freq::hz(1_000_000).ok());
    assert_eq!(drive_at(&h, 3, h.now()), Drive::Released, "inside the lag");
    assert_eq!(drive_at(&h, 3, after(t_w, 1)), Drive::Strong(Level::Low));
    h.advance(cycles(1));
    assert_eq!(drive_at(&h, 3, h.now()), Drive::Strong(Level::Low));
}

#[test]
fn a_write_after_a_frequency_change_counts_its_lag_on_the_clock_it_finds() {
    // GPIO-042-drive-timing: the clock of an earlier write, kept across a frequency change for that write's lag, is
    // not the clock of a later write; its lag is one cycle of the clock at the later write.
    let gpio = Gpio::of(Port::C).build();
    let clock = gpio.clock();
    let mut h = running(gpio);
    let _ = write_pin3_output(&mut h);
    h.clock(&clock, Freq::hz(1_000_000).ok());
    h.advance(SimDuration::from_ns(10_000).unwrap());
    let t2 = h.now();
    w(&mut h, ODR, 1 << 3);
    let ns = |n| t2.checked_add(SimDuration::from_ns(n).unwrap()).unwrap();
    assert_eq!(
        drive_at(&h, 3, ns(300)),
        Drive::Strong(Level::Low),
        "a 4 MHz cycle later"
    );
    assert_eq!(drive_at(&h, 3, ns(2_000)), Drive::Strong(Level::High));
    h.advance(SimDuration::from_ns(3_000).unwrap());
    w(&mut h, ODR, 1 << 3);
    assert_eq!(
        drive_at(&h, 3, ns(2_000)),
        Drive::Strong(Level::High),
        "an equal write changes no drive"
    );
}

#[test]
fn a_later_write_in_the_instant_keeps_the_edge_of_the_first_across_a_clock_change() {
    // GPIO-042-drive-timing: the edge of an instant's drive steps is the one after its first write that changed a
    // drive, as the clock ran at that write; a clock change later in the instant doesn't move it for a second write.
    let gpio = Gpio::of(Port::C).build();
    let clock = gpio.clock();
    let mut h = running(gpio);
    let t_w = write_pin3_output(&mut h);
    h.clock(&clock, Freq::hz(1_000_000).ok());
    w(&mut h, MODER, !(0xF << 6) | 0b0101 << 6);
    assert_eq!(h.now(), t_w, "one instant");
    let edge = after(t_w, 1);
    for y in [3, 4] {
        assert_eq!(drive_at(&h, y, t_w), Drive::Released, "pin {y} before");
        assert_eq!(
            drive_at(&h, y, edge),
            Drive::Strong(Level::Low),
            "pin {y} at the first write's edge"
        );
    }
}

/// Port `port` with its clock at 4 MHz, every pin in input mode, and the test core's party on every pin.
fn with_parties(port: Port) -> (Harness, [PinHandle<Gpio, Drive>; 16]) {
    let gpio = Gpio::of(port).build();
    let (clock, pins) = (gpio.clock(), std::array::from_fn(|y| gpio.pin(y)));
    let mut h = Harness::of(gpio).unwrap();
    h.clock(&clock, Freq::hz(4_000_000).ok());
    w(&mut h, MODER, 0);
    (h, pins)
}

/// `GpioWarning` `w` as the harness keeps it.
fn warned(w: GpioWarning) -> Warning {
    Warning::from(w)
}

#[test]
fn every_wire_that_isn_t_clean_reads_its_last_clean_level_and_warns() {
    // GPIO-046-idr-pin-level: pin 1 floats after High, pin 2 is undefined (a weak High against the port's pull-down)
    // after High, pin 4 and pin 15 are in contention with the port's output after High and after Low.
    let (mut h, pins) = with_parties(Port::A);
    for (y, pin) in pins.iter().enumerate() {
        let level = Level::from(matches!(y, 1 | 2 | 4));
        h.drive(pin, Drive::Strong(level));
    }
    w(&mut h, ODR, 1 << 15);
    w(&mut h, PUPDR, 0b10 << 4);
    w(&mut h, MODER, 0b01 << 8 | 0b01 << 30);
    h.advance(cycles(2));
    h.drive(&pins[1], Drive::Released);
    h.drive(&pins[2], Drive::Weak(Level::High));
    h.advance(cycles(1));
    assert_eq!(r(&mut h, IDR), 0b1_0110);
    let want = [
        GpioWarning::Pin1Floating,
        GpioWarning::Pin2Undefined,
        GpioWarning::Pin4Contention,
        GpioWarning::Pin15Contention,
    ]
    .map(warned);
    assert_eq!(h.warnings(), want);
}

#[test]
fn a_byte_read_reads_its_lane_and_warns_for_the_pins_of_its_lane() {
    // GPIO-003-access-widths: every pin floating but pin 9: a read of byte 1 gives pin 9's level. GPIO-046: a sub-word
    // read warns only for the pins whose bits lie in the lanes it reads, so for pins 8 to 15 but 9, also when the
    // memo serves the read again.
    let (mut h, pins) = with_parties(Port::C);
    h.drive(&pins[9], Drive::Strong(Level::High));
    h.advance(cycles(1));
    let lane1: Vec<_> = (8..16)
        .filter(|&y| y != 9)
        .map(|y| warned(super::FLOATING[y]))
        .collect();
    for _ in 0..2 {
        let byte =
            h.access(Request::read(IDR + 1).with_size(Size::Byte, Size::Byte.lanes_at(IDR + 1)));
        assert_eq!(byte, Reply::ok(0x02));
    }
    assert_eq!(h.warnings(), [&lane1[..], &lane1[..]].concat());
}

#[test]
fn each_read_of_a_wire_that_isn_t_clean_warns_and_a_clean_one_doesn_t() {
    let (mut h, pins) = with_parties(Port::C);
    for pin in &pins[1..] {
        h.drive(pin, Drive::Strong(Level::Low));
    }
    h.advance(cycles(1));
    for _ in 0..4 {
        assert_eq!(r(&mut h, IDR), 0);
    }
    assert_eq!(
        h.warnings(),
        [warned(GpioWarning::Pin0Floating); 4],
        "four reads"
    );
    h.drive(&pins[0], Drive::Strong(Level::Low));
    h.advance(cycles(1));
    assert_eq!(r(&mut h, IDR), 0);
    assert_eq!(h.warnings().len(), 4, "a clean read warns nothing");
}

#[test]
fn a_wire_that_floats_at_its_clean_level_warns_on_the_next_read() {
    // The level stays High, the resolution changes: the read's memo went stale on `resolved()`.
    let (mut h, pins) = with_parties(Port::C);
    for pin in &pins {
        h.drive(pin, Drive::Strong(Level::High));
    }
    h.advance(cycles(1));
    assert_eq!(r(&mut h, IDR), 0xFFFF);
    assert_eq!(h.warnings(), [], "clean");
    h.drive(&pins[5], Drive::Released);
    h.advance(cycles(1));
    assert_eq!(r(&mut h, IDR), 0xFFFF, "the last clean level");
    assert_eq!(h.warnings(), [warned(GpioWarning::Pin5Floating)]);
}

#[test]
fn the_warning_of_a_wire_is_its_pin_s_and_its_kind_s() {
    let last = Level::High;
    let of = |y, digital| GpioWarning::of(pin(y), digital);
    assert_eq!(of(0, DigitalLevel::Clean(last)), None);
    assert_eq!(
        of(7, DigitalLevel::Floating { last }),
        Some(GpioWarning::Pin7Floating)
    );
    assert_eq!(
        of(8, DigitalLevel::Undefined { last }),
        Some(GpioWarning::Pin8Undefined)
    );
    assert_eq!(
        of(15, DigitalLevel::Contention { last }),
        Some(GpioWarning::Pin15Contention)
    );
}

#[test]
fn a_floating_pin_in_analog_mode_reads_0_and_warns_nothing() {
    // GPIO-046-idr-pin-level: "while MODER[y] = 11 it shall read 0 whatever the pin", and "While MODER[y] is not 11,
    // if the resolved level is not clean [..], the bit shall read the last clean level [..] and the GPIO shall emit a
    // trace warning for that read; while MODER[y] = 11 the GPIO shall emit no warning for pin y" (spec/gpio/spec.md,
    // D-GPIO-7; RM0456 r7 §13.3.12 p.629). Port C after reset: every pin analog, none pulled, none driven.
    let gpio = Gpio::of(Port::C).build();
    let (clock, pins) = (
        gpio.clock(),
        std::array::from_fn::<_, 16, _>(|y| gpio.pin(y)),
    );
    let mut h = Harness::of(gpio).unwrap();
    h.clock(&clock, Freq::hz(4_000_000).ok());
    h.drive(&pins[2], Drive::Strong(Level::High));
    h.advance(cycles(1));
    h.drive(&pins[2], Drive::Released);
    h.advance(cycles(1));
    assert_eq!(
        r(&mut h, IDR),
        0,
        "GPIO-046-idr-pin-level: analog pins read 0"
    );
    assert_eq!(
        h.warnings(),
        [],
        "GPIO-046-idr-pin-level: analog pins warn nothing, floating or not"
    );
    w(&mut h, MODER, !(3 << 4));
    h.advance(cycles(2));
    assert_eq!(
        r(&mut h, IDR),
        1 << 2,
        "GPIO-046-idr-pin-level: pin 2 in input mode reads its last clean level"
    );
    assert_eq!(
        h.warnings(),
        [warned(GpioWarning::Pin2Floating)],
        "GPIO-046-idr-pin-level: the input-mode read of the floating pin 2 warns once"
    );
}

#[test]
fn a_lone_pin_reads_its_pull_or_its_odr_bit_and_warns_nothing() {
    // A lone pin, GPIO-045-pull-drive, GPIO-041-push-pull-drive, GPIO-046-idr-pin-level: with nothing connected,
    // a pin's wire is its own drive. Pins 0 and 1 inputs pulled up and down, pin 3 an output of ODR = 1, the rest
    // analog.
    let mut h = fresh(Port::C);
    w(&mut h, PUPDR, 0b10_01);
    w(&mut h, ODR, 1 << 3);
    w(&mut h, MODER, !(0b11_11 | 3 << 6) | 1 << 6);
    h.advance(cycles(2));
    assert_eq!(r(&mut h, IDR), 0b1001);
    assert_eq!(h.warnings(), [], "every wire is clean");
    w(&mut h, PUPDR, 0);
    h.advance(cycles(2));
    assert_eq!(
        r(&mut h, IDR),
        0b1001,
        "pin 0 floats at its last clean level"
    );
    assert_eq!(
        h.warnings(),
        [
            warned(GpioWarning::Pin0Floating),
            warned(GpioWarning::Pin1Floating)
        ],
        "released with no pull: floating, as before"
    );
}

#[test]
fn ports_a_and_b_read_their_reset_pulls_with_nothing_connected() {
    // GPIO-048-idr-idle-value (lone pins): PA13 and PA15 pulled up, PA14 pulled down, PB4 pulled up.
    let mut a = fresh(Port::A);
    a.advance(cycles(1));
    assert_eq!(r(&mut a, IDR), 0x0000_A000);
    let mut b = fresh(Port::B);
    b.advance(cycles(1));
    assert_eq!(r(&mut b, IDR), 0x0000_0010);
    assert_eq!(a.warnings(), [], "PA13 to PA15 are pulled");
    assert_eq!(
        b.warnings(),
        [warned(GpioWarning::Pin3Floating)],
        "PB3 is alternate without a pull: it floats"
    );
}

/// The state of the port's model: each pin's drive step, the instant of the last write, the instant of the drive's
/// step, each pin's level and resolution, and `MODER` and `ODR`.
fn state(h: &mut Harness) -> String {
    let cells = h.inspect(|m: &Model| {
        let steps: Vec<_> = m.step.iter().map(|(_, s)| **s).collect();
        let pins: Vec<_> = m.pin.iter().map(|(_, p)| (**p, p.resolved())).collect();
        format!("{steps:?} {:?} {:?} {pins:?}", *m.written, *m.drive_at)
    });
    format!("{cells} {:#x} {:#x}", r(h, MODER), r(h, ODR))
}

/// Pin 3 of `h` an output, then `ODR3 = 1`; a snapshot taken between the write and the drive's step one cycle later
/// (GPIO-042-drive-timing) and restored after the step: the model's state after the restore and `IDR` at four
/// instants after it, two before the step and two after. A lone pin resolves lazily: the restore
/// leaves its resolution as the snapshot kept it, so the state is taken after an `IDR` read resolved it.
fn restored_history(mut h: Harness) -> (String, Vec<u32>) {
    w(&mut h, MODER, !(3 << 6) | 1 << 6);
    h.advance(cycles(2));
    w(&mut h, ODR, 1 << 3);
    h.advance(SimDuration::from_ns(100).unwrap());
    let snapshot = h.snapshot().unwrap();
    h.advance(cycles(3));
    h.restore(&snapshot).unwrap();
    let _ = r(&mut h, IDR);
    let state = state(&mut h);
    let history = [50, 50, 100, 100].map(|ns| {
        h.advance(SimDuration::from_ns(ns).unwrap());
        r(&mut h, IDR)
    });
    (state, history.to_vec())
}

#[test]
fn a_restored_lone_pin_follows_its_drive_as_the_pin_alone_in_a_net_does() {
    // Pin 3 lone, and pin 3 in a net with a released pad.
    let lone = restored_history(fresh(Port::C));
    let (netted, _) = with_pad(Gpio::of(Port::C).build(), 3);
    let net = restored_history(netted);
    assert_eq!(
        lone.1,
        [0, 0, 1 << 3, 1 << 3],
        "the step one cycle after the write"
    );
    assert_eq!(lone, net, "equal model states and equal levels");
}
