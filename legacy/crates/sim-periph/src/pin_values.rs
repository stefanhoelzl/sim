//! The digital values of a pin (docs/reference/interfaces/pin.md, "Definition" and "Resolution"): [`Drive`] is what
//! one party contributes to a pin net, [`DigitalLevel`] what the net resolves to, and [`Resolved`] what it delivers to
//! every party. The resolution is a pure function of the parties' drives ([`DigitalLevel::resolve`]) and doesn't
//! depend on their order.
//!
//! They live in the peripheral API because a pin pair's input half keeps the wire's [`Resolved`]
//! ([`crate::model::Pin::resolved`]); `sim_iface::pin` re-exports them with the pin interface's other types.
//!
//! The values are digital only: a drive is a strong level, a pull, or released, and a resolution is a digital level;
//! no drive is a waveform or a pattern, and no resolution has an analog view. [`Drive`] and [`Resolved`] are
//! `#[non_exhaustive]`.

use serde::{Deserialize, Serialize};
use sim_types::{Instant, Level};

use crate::Resolve;

/// What one party contributes to a pin net (the net's `Contribution`); the default is [`Drive::Released`] (a
/// party that has not driven yet).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Drive {
    /// Actively driven (push-pull, or open-drain pulling low).
    Strong(Level),
    /// A pull resistor (internal or external).
    Weak(Level),
    /// Not driving (input, open-drain "1", high impedance).
    #[default]
    Released,
}

/// `true` drives High, `false` drives Low, strongly (push-pull).
impl From<bool> for Drive {
    fn from(high: bool) -> Self {
        Self::Strong(Level::from(high))
    }
}

/// A level drives strongly (push-pull): the drive of a push-pull pin that outputs `level`.
///
/// ```
/// use sim_periph::Drive;
/// use sim_types::Level;
///
/// assert_eq!(Drive::from(Level::High), Drive::Strong(Level::High));
/// assert_eq!(Drive::from(Level::Low), Drive::Strong(Level::Low));
/// ```
impl From<Level> for Drive {
    fn from(level: Level) -> Self {
        Self::Strong(level)
    }
}

/// What a pin net resolved to, digitally.
///
/// A non-clean variant carries `last`, the last clean level: reading a non-clean level returns it
/// (deterministic instead of random); the reader traces the warning (pin.md "Resolution").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DigitalLevel {
    /// A defined level.
    Clean(Level),
    /// Conflicting strong drives: a short circuit (an error in the trace).
    Contention {
        /// The last clean level.
        last: Level,
    },
    /// Only weak drives, High and Low at once.
    Undefined {
        /// The last clean level.
        last: Level,
    },
    /// Nobody drives.
    Floating {
        /// The last clean level.
        last: Level,
    },
}

/// The level of a net nobody has driven yet: floating, last clean level Low.
impl Default for DigitalLevel {
    fn default() -> Self {
        Self::Floating { last: Level::Low }
    }
}

impl DigitalLevel {
    /// The clean level, else the last clean one (initially Low).
    #[must_use]
    pub const fn read(&self) -> Level {
        match *self {
            Self::Clean(level)
            | Self::Contention { last: level }
            | Self::Undefined { last: level }
            | Self::Floating { last: level } => level,
        }
    }

    /// Whether [`read`](Self::read) is High.
    #[must_use]
    pub const fn is_high(&self) -> bool {
        self.read().is_high()
    }

    /// Resolves the drives of all parties on a net (pin.md "Resolution", digital rows); `last` is the last
    /// clean level before (the previous result's [`read`](Self::read); initially Low). The order of the drives
    /// does not matter, equal drives count once.
    ///
    /// Strong drives decide (weak ones are ignored): all equal give `Clean`, High and Low `Contention`. Without
    /// a strong drive the weak ones decide the same way, except that High and Low give `Undefined`. With
    /// nothing but `Released` (or no drive at all) the net is `Floating`.
    ///
    /// ```
    /// use sim_periph::{DigitalLevel, Drive, Level};
    /// let pulled_up = [Drive::Weak(Level::High), Drive::Released];
    /// assert_eq!(DigitalLevel::resolve(pulled_up, Level::Low), DigitalLevel::Clean(Level::High));
    /// // A push-pull driver overrides the pull-up.
    /// let driven = [Drive::Weak(Level::High), Drive::from(false)];
    /// assert_eq!(DigitalLevel::resolve(driven, Level::Low), DigitalLevel::Clean(Level::Low));
    /// ```
    #[must_use]
    pub fn resolve(drives: impl IntoIterator<Item = Drive>, last: Level) -> Self {
        let (mut strong, mut weak) = (Seen::default(), Seen::default());
        for drive in drives {
            match drive {
                Drive::Strong(level) => strong.add(level),
                Drive::Weak(level) => weak.add(level),
                Drive::Released => {}
            }
        }
        match (strong.tally(), weak.tally()) {
            (Tally::Both, _) => Self::Contention { last },
            (Tally::One(level), _) | (Tally::None, Tally::One(level)) => Self::Clean(level),
            (Tally::None, Tally::Both) => Self::Undefined { last },
            (Tally::None, Tally::None) => Self::Floating { last },
        }
    }
}

/// Which levels a class of drives (strong or weak) contains.
#[derive(Clone, Copy, Default)]
struct Seen {
    low: bool,
    high: bool,
}

/// What [`Seen`] amounts to.
enum Tally {
    None,
    One(Level),
    Both,
}

impl Seen {
    fn add(&mut self, level: Level) {
        match level {
            Level::Low => self.low = true,
            Level::High => self.high = true,
        }
    }

    const fn tally(self) -> Tally {
        match (self.low, self.high) {
            (false, false) => Tally::None,
            (true, false) => Tally::One(Level::Low),
            (false, true) => Tally::One(Level::High),
            (true, true) => Tally::Both,
        }
    }
}

/// What a pin net delivers to every party (the net's resolved `Level`).
///
/// Its digital level (docs/reference/interfaces/pin.md "Definition"); the struct is `#[non_exhaustive]`: build values
/// with [`Resolved::new`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Resolved {
    /// The level at delivery, for digital readers (GPIO input, EXTI, peripherals).
    pub digital: DigitalLevel,
}

impl Resolved {
    /// A net result with this digital level.
    #[must_use]
    pub const fn new(digital: DigitalLevel) -> Self {
        Self { digital }
    }

    /// The digital level at time `t` (a GPIO `IDR` read: the pin's `resolved().level_at(now)`): every drive is
    /// static, so it is [`digital`](Self::digital) at every `t`.
    #[must_use]
    pub const fn level_at(&self, _t: Instant) -> DigitalLevel {
        self.digital
    }
}

/// A pin net resolves the drives of its parties with [`DigitalLevel::resolve`] (after the last clean level of
/// its previous result) and delivers [`Resolved`]; a contention is a level value like Floating and Undefined, which
/// the reader traces (pin.md "Resolution").
impl Resolve for Drive {
    type Level = Resolved;

    fn resolve(drives: &[Self], last: &Resolved) -> Resolved {
        Resolved::new(DigitalLevel::resolve(
            drives.iter().copied(),
            last.digital.read(),
        ))
    }
}

/// A `#[model]` reader of a pin (`Pin<Sampled<Level>>`, `Pin<Polled<Level>>`, an observer's level input) reads the
/// clean level, else the last clean one ([`DigitalLevel::read`]); a non-clean level is traced by its readers.
impl From<Resolved> for Level {
    fn from(resolved: Resolved) -> Self {
        resolved.digital.read()
    }
}
