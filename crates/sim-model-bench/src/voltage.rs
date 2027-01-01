//! A voltage on a net: an external source that drives it by a list of points, and an ADC of the chip that reads it.
//!
//! They are for the tests of pads and nets (specs/architecture/pads.md), on no bench machine, and no real parts.
//!
//! ```text
//!  Source ──► net ──► Adc's pad: the voltage just before a read ──► DR
//! ```

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, Width};
use sim::signal::{Analog, Input, MicroVolts, Outputs, Pad, PadInput, PadOutput};
use sim::time::Instant;

/// A point of a [`Source`]'s voltage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// Its instant.
    pub at: Instant,
    /// The voltage there.
    pub voltage: MicroVolts,
}

/// The external model that drives a net through a list of points.
///
/// The voltage is linear between two points, the first point's before it, and the last point's after it. Two points at
/// one instant are a step. The source wakes once per distinct instant of its points after 0, and sets the ramp from
/// there to the next point.
///
/// Its slot is empty when the bus starts, so it also consumes its own net: the delivery at instant 0 makes it act on
/// the points at 0 and set its first wake-up. A later delivery works out the same ramp and the same wake-up again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    outs: Outputs<PadOutput, 1>,
    pad: Pad,
    points: &'static [Point],
}

impl Source {
    /// The source of `points`, in the order of their instants, its pad on `supply`; with no point it holds 0 V.
    #[must_use]
    pub fn new(supply: MicroVolts, points: &'static [Point]) -> Self {
        // Nothing asks the pad for a level.
        let pad = Pad::new(supply, MicroVolts::ZERO);
        let first = points.first().map_or(MicroVolts::ZERO, |p| p.voltage);
        Self {
            outs: Outputs::new([pad.drive_voltage(Analog::hold(first))]),
            pad,
            points,
        }
    }

    /// Its output, for the board's producer.
    #[inline]
    pub const fn outputs(&mut self) -> &mut Outputs<PadOutput, 1> {
        &mut self.outs
    }

    /// The input from its net, for its consumer, whose reaction is [`Source::on_net`].
    #[inline]
    pub const fn input(&mut self) -> &mut Input<PadInput> {
        self.pad.input()
    }

    /// The reaction to a change of its net at `at`.
    pub fn on_net(&mut self, view: &mut View<'_>, at: Instant) {
        self.go_on(view, at);
    }

    /// The wake-up at `at`, a point's instant.
    pub fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        self.go_on(view, at);
    }

    /// Sets the voltage from the last point at or before `at` to the next one, and the wake-up there.
    fn go_on(&mut self, view: &mut View<'_>, at: Instant) {
        let passed = self.points.partition_point(|point| point.at <= at);
        let (passed, ahead) = self.points.split_at(passed);
        let next = ahead.first();
        // Before the first point, the output is `new`'s.
        if let Some(last) = passed.last() {
            let voltage = next.map_or_else(
                || Analog::hold(last.voltage),
                |next| Analog::ramp(last.voltage, next.voltage, last.at, next.at - last.at),
            );
            self.outs.set(0, self.pad.drive_voltage(voltage));
        }
        view.wake_at(next.map(|next| next.at));
    }
}

/// The code of the voltage just before a read; a write does nothing.
pub const DR: u32 = 0x00;

/// The codes of the ADC, of 12 bits.
const CODES: u64 = 1 << 12;

/// The ADC: one pad on a net, and one register, [`DR`]. A conversion takes no time.
///
/// It is a target of the chip, with no bytes; a read takes a word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adc {
    pad: Pad,
    reference: MicroVolts,
}

impl Adc {
    /// The ADC on `reference`, the voltage one step above its last code.
    #[must_use]
    pub const fn new(reference: MicroVolts) -> Self {
        // Nothing asks the pad for a level.
        Self {
            pad: Pad::new(reference, MicroVolts::ZERO),
            reference,
        }
    }

    /// The input from its net, for its consumer, which needs no reaction.
    #[inline]
    pub const fn input(&mut self) -> &mut Input<PadInput> {
        self.pad.input()
    }

    /// The code of `voltage`, the whole 4 096ths of the reference in it: the last one, 4 095, at and above the
    /// reference, and for every voltage on a reference of 0 V.
    #[must_use]
    pub fn code(&self, voltage: MicroVolts) -> u32 {
        let scaled = CODES * u64::from(voltage.as_uv());
        let reference = u64::from(self.reference.as_uv());
        // #[gamma::skip(expr.decrement, expr.increment, reason = "the last code bounds it after")]
        let code = scaled.checked_div(reference).unwrap_or(CODES);
        code.min(CODES - 1) as u32
    }
}

impl MemoryView for Adc {
    const SIZE: u32 = DR + 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: DR,
        end: DR + 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        if access.width() != Width::W32 {
            return Err(BusFault::new());
        }
        Ok(self.code(self.pad.voltage(access.instant().into())))
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}
