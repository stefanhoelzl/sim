//! The bounded values of the ops: each type holds only the values its range allows, and its conversion from the raw
//! number is the one way in, so a request with a value outside a range fails to decode (README "Transport").

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

/// A value outside the range of its type.
///
/// ```
/// use fw_protocol::{OutOfRange, Pin};
///
/// assert_eq!(Pin::try_from(48), Err(OutOfRange));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the value is outside the range of its type")]
pub struct OutOfRange;

/// A number with a range: its type, the raw type, and the range's ends. The conversion from the raw type checks the
/// range; serde decodes through it.
macro_rules! bounded {
    ($(#[$doc:meta])* $name:ident($raw:ty, $serde:literal) in $min:literal..=$max:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = $serde, into = $serde)]
        pub struct $name($raw);

        impl $name {
            /// The smallest value.
            pub const MIN: Self = Self($min);
            /// The largest value.
            pub const MAX: Self = Self($max);

            /// The number.
            #[must_use]
            pub const fn get(self) -> $raw {
                self.0
            }
        }

        impl TryFrom<$raw> for $name {
            type Error = OutOfRange;

            fn try_from(value: $raw) -> Result<Self, OutOfRange> {
                if ($min..=$max).contains(&value) {
                    Ok(Self(value))
                } else {
                    Err(OutOfRange)
                }
            }
        }

        impl From<$name> for $raw {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

bounded! {
    /// A GPIO of the RP2350B, 0 to 47.
    ///
    /// ```
    /// use fw_protocol::Pin;
    ///
    /// assert_eq!(Pin::try_from(47).map(u8::from), Ok(47));
    /// assert!(Pin::try_from(48).is_err());
    /// ```
    Pin(u8, "u8") in 0..=47
}

impl Pin {
    /// The GPIO `N`, for a pin that the code names; a number above 47 fails the build.
    ///
    /// ```
    /// use fw_protocol::Pin;
    ///
    /// const SWCLK: Pin = Pin::new::<16>();
    /// assert_eq!(SWCLK.get(), 16);
    /// ```
    #[must_use]
    pub const fn new<const N: u8>() -> Self {
        const {
            // compile-time: a pin the code names is a literal, which no range type carries; the build checks it
            // when it evaluates the constructor (human 2026-11-16)
            assert!(N <= Self::MAX.0, "a GPIO of the RP2350B is 0 to 47");
        };
        Self(N)
    }
}

bounded! {
    /// A 7-bit I2C address, 0 to 0x7F.
    ///
    /// ```
    /// use fw_protocol::I2cAddr;
    ///
    /// assert!(I2cAddr::try_from(0x50).is_ok());
    /// assert!(I2cAddr::try_from(0x80).is_err());
    /// ```
    I2cAddr(u8, "u8") in 0..=0x7F
}

bounded! {
    /// A DMA channel of the RP2350, 0 to 15 (RP2350 Datasheet r8 §12.6); `SessionStart` reports which of them are
    /// bridge channels.
    ///
    /// ```
    /// use fw_protocol::Channel;
    ///
    /// assert_eq!(Channel::MAX.get(), 15);
    /// ```
    Channel(u8, "u8") in 0..=15
}

bounded! {
    /// One of the four DMA pacing timers, 0 to 3.
    ///
    /// ```
    /// use fw_protocol::Timer;
    ///
    /// assert!(Timer::try_from(4).is_err());
    /// ```
    Timer(u8, "u8") in 0..=3
}

/// The values that sets hold: every value from `MIN` to `MAX`, each the bit of its number.
macro_rules! member {
    ($($name:ident),*) => {
        $(
            impl crate::sets::Member for $name {
                fn all() -> impl Iterator<Item = Self> {
                    (Self::MIN.0..=Self::MAX.0).map(Self)
                }

                fn number(self) -> u8 {
                    self.0
                }
            }
        )*
    };
}

member!(Pin, Channel, Timer);

impl Timer {
    /// Every pacing timer, in ascending order.
    ///
    /// ```
    /// use fw_protocol::Timer;
    ///
    /// assert_eq!(Timer::all().map(Timer::get).collect::<Vec<_>>(), [0, 1, 2, 3]);
    /// ```
    pub fn all() -> impl Iterator<Item = Self> {
        <Self as crate::sets::Member>::all()
    }
}

impl Sm {
    /// Every state machine of a block, in ascending order.
    ///
    /// ```
    /// use fw_protocol::Sm;
    ///
    /// assert_eq!(Sm::all().map(Sm::get).collect::<Vec<_>>(), [0, 1, 2, 3]);
    /// ```
    pub fn all() -> impl Iterator<Item = Self> {
        (Self::MIN.0..=Self::MAX.0).map(Self)
    }
}

bounded! {
    /// A state machine of a PIO block, 0 to 3.
    ///
    /// ```
    /// use fw_protocol::Sm;
    ///
    /// assert_eq!(Sm::try_from(3).map(Sm::get), Ok(3));
    /// ```
    Sm(u8, "u8") in 0..=3
}

bounded! {
    /// A slot of a PIO block's instruction memory, 0 to 31.
    ///
    /// ```
    /// use fw_protocol::Slot;
    ///
    /// assert!(Slot::try_from(32).is_err());
    /// ```
    Slot(u8, "u8") in 0..=31
}

bounded! {
    /// The transfer count of a stream, 1 to 2^28 - 1.
    ///
    /// At least 1, because a zero-length transfer may not fire `CHAIN_TO` (RP2350-E8), and below 2^28, so the
    /// count's `MODE` bits stay 0 (RP2350 Datasheet r8 §12.6).
    ///
    /// ```
    /// use fw_protocol::Count;
    ///
    /// assert!(Count::try_from(0).is_err());
    /// assert_eq!(Count::MAX.get(), (1 << 28) - 1);
    /// ```
    Count(u32, "u32") in 1..=(1 << 28) - 1
}

bounded! {
    /// The length of a read, in bytes, 1 to 65535.
    ///
    /// ```
    /// use fw_protocol::Len;
    ///
    /// assert!(Len::try_from(0).is_err());
    /// ```
    Len(u16, "u16") in 1..=u16::MAX
}

/// The bytes of a write, at least one, borrowed from the request.
///
/// ```
/// use fw_protocol::Bytes;
///
/// assert_eq!(Bytes::try_from(&b"ab"[..]).map(<&[u8]>::from), Ok(&b"ab"[..]));
/// assert!(Bytes::try_from(&b""[..]).is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    /// The bytes.
    #[must_use]
    pub const fn get(self) -> &'a [u8] {
        self.0
    }
}

impl<'a> TryFrom<&'a [u8]> for Bytes<'a> {
    type Error = OutOfRange;

    fn try_from(bytes: &'a [u8]) -> Result<Self, OutOfRange> {
        if bytes.is_empty() {
            Err(OutOfRange)
        } else {
            Ok(Self(bytes))
        }
    }
}

impl<'a> From<Bytes<'a>> for &'a [u8] {
    fn from(bytes: Bytes<'a>) -> Self {
        bytes.0
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for Bytes<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(<&'a [u8]>::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

/// The longest build ID, in bytes: a SHA-256 tree hash in hex.
pub const MAX_BUILD_ID: usize = 64;

/// The build ID of the firmware, at most [`MAX_BUILD_ID`] bytes, borrowed from the response.
///
/// ```
/// use fw_protocol::BuildId;
///
/// assert_eq!(BuildId::try_from("unset").map(BuildId::get), Ok("unset"));
/// assert!(BuildId::try_from("0".repeat(65).as_str()).is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct BuildId<'a>(&'a str);

impl<'a> BuildId<'a> {
    /// The build ID `id`; a `const` evaluates it while it compiles, so a firmware with a longer build ID doesn't
    /// build.
    ///
    /// ```
    /// use fw_protocol::BuildId;
    ///
    /// const ID: Result<BuildId<'static>, fw_protocol::OutOfRange> = BuildId::new("4b825dc6");
    /// assert_eq!(ID.map(BuildId::get), Ok("4b825dc6"));
    /// ```
    ///
    /// # Errors
    ///
    /// [`OutOfRange`] if `id` is longer than [`MAX_BUILD_ID`] bytes.
    pub const fn new(id: &'a str) -> Result<Self, OutOfRange> {
        if id.len() <= MAX_BUILD_ID {
            Ok(Self(id))
        } else {
            Err(OutOfRange)
        }
    }

    /// The build ID.
    #[must_use]
    pub const fn get(self) -> &'a str {
        self.0
    }
}

impl<'a> TryFrom<&'a str> for BuildId<'a> {
    type Error = OutOfRange;

    fn try_from(id: &'a str) -> Result<Self, OutOfRange> {
        Self::new(id)
    }
}

impl<'a> From<BuildId<'a>> for &'a str {
    fn from(id: BuildId<'a>) -> Self {
        id.0
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for BuildId<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(<&'a str>::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

/// A duration in microseconds.
///
/// ```
/// use fw_protocol::Micros;
///
/// assert_eq!(u32::from(Micros::new(100)), 100);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Micros(u32);

impl Micros {
    /// `us` microseconds.
    #[must_use]
    pub const fn new(us: u32) -> Self {
        Self(us)
    }

    /// The duration in microseconds.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<Micros> for u32 {
    fn from(duration: Micros) -> Self {
        duration.get()
    }
}

#[cfg(test)]
mod tests;
