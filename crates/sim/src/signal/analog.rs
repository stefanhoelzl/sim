//! The voltage over time, in a closed form that answers it at any instant, and what a net carries: a digital signal or a
//! voltage (specs/architecture/pads.md).

use super::{Digital, Level, MicroVolts};
use crate::time::{Instant, SimDuration};

/// A voltage over time: constant, or linear from one voltage to another and constant before and after.
///
/// A [`Pad`](super::Pad) that reads it with a threshold sees one edge at most, known ahead.
///
/// ```
/// use sim::signal::{Analog, Digital, Level, MicroVolts, Pad};
/// use sim::time::{Instant, SimDuration};
///
/// let ps = Instant::from_ps;
/// // From 0 V to 3.3 V in 1 ms.
/// let (low, high) = (MicroVolts::ZERO, MicroVolts::from_mv(3_300));
/// let ramp = Analog::ramp(low, high, ps(0), SimDuration::from_ps(1_000_000_000));
/// assert_eq!(ramp.at(ps(500_000_000)), MicroVolts::from_uv(1_650_000));
/// assert_eq!(ramp.at(ps(9_000_000_000)), high);
/// // A pin with a threshold of 1.65 V is high where the voltage is above it.
/// let mut pin = Pad::new(high, MicroVolts::from_mv(1_650));
/// pin.reads_own(&pin.drive_voltage(ramp), ps(0));
/// assert_eq!(pin.signal().next_edge(ps(0)), Some((ps(500_000_304), Level::High)));
/// assert_eq!(Analog::hold(high).at(ps(7)), high);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Analog {
    from: MicroVolts,
    to: MicroVolts,
    start: Instant,
    length: SimDuration,
}

impl Analog {
    /// `voltage` until the next change.
    #[must_use]
    pub const fn hold(voltage: MicroVolts) -> Self {
        Self::ramp(
            voltage,
            voltage,
            Instant::from_ps(0),
            SimDuration::from_ps(0),
        )
    }

    /// `from` up to `start`, then linear, and `to` from `start + length` on. A `length` of 0 is a step at `start`.
    #[must_use]
    pub const fn ramp(
        from: MicroVolts,
        to: MicroVolts,
        start: Instant,
        length: SimDuration,
    ) -> Self {
        Self {
            from,
            to,
            start,
            length,
        }
    }

    /// The voltage from `t` on, rounded to a whole microvolt toward `from`.
    #[must_use]
    pub fn at(&self, t: Instant) -> MicroVolts {
        let Some(passed) = t.as_ps().checked_sub(self.start.as_ps()) else {
            return self.from;
        };
        if passed >= self.length.as_ps() {
            return self.to;
        }
        let (from, to) = (self.from.as_uv(), self.to.as_uv());
        let span = u128::from(from.abs_diff(to));
        #[expect(
            clippy::cast_possible_truncation,
            reason = "at most `span`: `passed` is below the length"
        )]
        let moved = (span * u128::from(passed) / u128::from(self.length.as_ps())) as u32;
        // #[gamma::skip(relational.gt_to_ge, reason = "equal voltages move by 0")]
        MicroVolts::from_uv(if to > from {
            from + moved
        } else {
            from - moved
        })
    }

    /// The voltage just before `t`: a step at `t` isn't in it.
    pub(super) fn before(&self, t: Instant) -> MicroVolts {
        let before = t.as_ps().checked_sub(1);
        before.map_or(self.from, |before| self.at(Instant::from_ps(before)))
    }

    /// High where the voltage is above `threshold`, else low: a level, or a signal of the one edge where the voltage
    /// crosses it. A crossing past the last instant is no edge.
    pub(super) fn above(&self, threshold: MicroVolts) -> Digital {
        let (before, after) = (self.from > threshold, self.to > threshold);
        if before == after {
            return Level::from(before).into();
        }
        // A rise has to pass the threshold by 1 µV, a fall only to reach it.
        let need = u64::from(self.from.as_uv().abs_diff(threshold.as_uv())) + u64::from(after);
        let span = self.from.as_uv().abs_diff(self.to.as_uv());
        // The first picosecond at which the voltage has moved by `need`, which is at most `span`.
        let moves = u128::from(need) * u128::from(self.length.as_ps());
        let edge = u128::from(self.start.as_ps()) + moves.div_ceil(u128::from(span));
        u64::try_from(edge).map_or_else(
            |_| Level::from(before).into(),
            |edge| Digital::step(Instant::from_ps(edge), after.into()),
        )
    }
}

/// What a net carries: a digital signal, whose high is its driver's supply, or a voltage.
///
/// ```
/// use sim::signal::{Digital, Net, Waveform};
///
/// // A net that nothing drove yet.
/// assert_eq!(Net::<2>::new().signal(), Waveform::Digital(Digital::LOW));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Waveform {
    /// A digital signal.
    Digital(Digital),
    /// A voltage.
    Analog(Analog),
}
