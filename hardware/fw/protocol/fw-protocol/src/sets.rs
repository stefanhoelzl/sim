//! Sets of pins, DMA channels, and pacing timers, each a bit mask: bit `n` holds member `n`.

use crate::{Channel, OutOfRange, Pin, Timer};
use serde::{Deserialize, Serialize};

/// A value that a set holds: one of a range of numbers below 64, each the bit of its number.
pub(crate) trait Member: Copy {
    /// Every value of the type, in ascending order.
    fn all() -> impl Iterator<Item = Self>;

    /// The number, which is the value's bit in a set.
    fn number(self) -> u8;
}

/// The members of the bit mask `bits`, in ascending order.
fn members<T: Member>(bits: u64) -> impl Iterator<Item = T> {
    T::all().filter(move |member| bits >> member.number() & 1 == 1)
}

/// A set of pins.
///
/// ```
/// use fw_protocol::{Pin, Pins};
///
/// let pins: Pins = [Pin::try_from(6)?, Pin::try_from(7)?].into_iter().collect();
/// assert_eq!(u64::from(pins), 0xC0);
/// assert_eq!(pins.iter().map(Pin::get).collect::<Vec<_>>(), [6, 7]);
/// assert_eq!(Pins::ALL.iter().count(), 48);
/// # Ok::<(), fw_protocol::OutOfRange>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(try_from = "u64", into = "u64")]
pub struct Pins(u64);

/// The bits of every pin, 0 to `Pin::MAX`.
const PIN_BITS: u64 = u64::MAX >> (63 - Pin::MAX.get());

impl Pins {
    /// Every pin.
    pub const ALL: Self = Self(PIN_BITS);

    /// The pins, in ascending order.
    pub fn iter(self) -> impl Iterator<Item = Pin> {
        members(self.0)
    }
}

impl FromIterator<Pin> for Pins {
    fn from_iter<I: IntoIterator<Item = Pin>>(pins: I) -> Self {
        Self(pins.into_iter().fold(0, |bits, pin| bits | 1 << pin.get()))
    }
}

impl TryFrom<u64> for Pins {
    type Error = OutOfRange;

    fn try_from(bits: u64) -> Result<Self, OutOfRange> {
        if bits & !PIN_BITS == 0 {
            Ok(Self(bits))
        } else {
            Err(OutOfRange)
        }
    }
}

impl From<Pins> for u64 {
    fn from(pins: Pins) -> Self {
        pins.0
    }
}

/// A set of DMA channels.
///
/// ```
/// use fw_protocol::{Channel, Channels};
///
/// let channels = Channels::from(0b101);
/// assert_eq!(channels.iter().map(Channel::get).collect::<Vec<_>>(), [0, 2]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Channels(u16);

impl Channels {
    /// The number of channels in the set.
    pub(crate) const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// The channels, in ascending order.
    pub fn iter(self) -> impl Iterator<Item = Channel> {
        members(self.0.into())
    }
}

impl FromIterator<Channel> for Channels {
    fn from_iter<I: IntoIterator<Item = Channel>>(channels: I) -> Self {
        Self(
            channels
                .into_iter()
                .fold(0, |bits, ch| bits | 1 << ch.get()),
        )
    }
}

impl From<u16> for Channels {
    fn from(bits: u16) -> Self {
        Self(bits)
    }
}

impl From<Channels> for u16 {
    fn from(channels: Channels) -> Self {
        channels.0
    }
}

/// A set of DMA pacing timers.
///
/// ```
/// use fw_protocol::{Timer, Timers};
///
/// let timers = Timers::try_from(0b1111)?;
/// assert_eq!(timers.iter().count(), 4);
/// assert!(Timers::try_from(0b1_0000).is_err());
/// # Ok::<(), fw_protocol::OutOfRange>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Timers(u8);

/// The bits of every timer, 0 to `Timer::MAX`.
const TIMER_BITS: u64 = u64::MAX >> (63 - Timer::MAX.get());

impl Timers {
    /// The timers, in ascending order.
    pub fn iter(self) -> impl Iterator<Item = Timer> {
        members(self.0.into())
    }
}

impl FromIterator<Timer> for Timers {
    fn from_iter<I: IntoIterator<Item = Timer>>(timers: I) -> Self {
        Self(
            timers
                .into_iter()
                .fold(0, |bits, timer| bits | 1 << timer.get()),
        )
    }
}

impl TryFrom<u8> for Timers {
    type Error = OutOfRange;

    fn try_from(bits: u8) -> Result<Self, OutOfRange> {
        if u64::from(bits) & !TIMER_BITS == 0 {
            Ok(Self(bits))
        } else {
            Err(OutOfRange)
        }
    }
}

impl From<Timers> for u8 {
    fn from(timers: Timers) -> Self {
        timers.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn pin(n: u8) -> Pin {
        Pin::try_from(n).expect("pin n exists")
    }

    #[test]
    fn a_pin_set_holds_pins_0_to_47_only() {
        let pins: Pins = [pin(0), pin(47)].into_iter().collect();
        assert_eq!(u64::from(pins), 1 << 47 | 1);
        assert_eq!(Pins::try_from(PIN_BITS), Ok(Pins(PIN_BITS)));
        assert_eq!(Pins::try_from(1 << 48), Err(OutOfRange));
        assert_eq!(pins.iter().map(Pin::get).collect::<Vec<_>>(), [0, 47]);
    }

    #[test]
    fn the_set_of_every_pin_holds_pins_0_to_47() {
        assert_eq!(u64::from(Pins::ALL), (1 << 48) - 1);
        assert!(Pins::ALL.iter().map(Pin::get).eq(0..48));
    }

    #[test]
    fn a_channel_set_holds_every_channel_and_counts_them() {
        let all = Channels::from(u16::MAX);
        assert_eq!(all.len(), 16);
        assert!(all.iter().map(Channel::get).eq(0..16));
        assert_eq!(Channels::default().len(), 0);
        let ends: Channels = [Channel::MIN, Channel::MAX].into_iter().collect();
        assert_eq!(u16::from(ends), 0x8001);
        assert_eq!(
            ends.iter().collect::<Vec<_>>(),
            [Channel::MIN, Channel::MAX]
        );
    }

    #[test]
    fn a_timer_set_holds_timers_0_to_3_only() {
        let timers: Timers = [Timer::MAX].into_iter().collect();
        assert_eq!(u8::from(timers), 0b1000);
        assert_eq!(Timers::try_from(0b1111).map(u8::from), Ok(0b1111));
        assert_eq!(Timers::try_from(0b1_0000), Err(OutOfRange));
        assert_eq!(timers.iter().collect::<Vec<_>>(), [Timer::MAX]);
    }
}
