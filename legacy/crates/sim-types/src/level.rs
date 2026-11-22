//! The level of a line.

use serde::{Deserialize, Serialize};

/// The logic level of a line.
///
/// One type for the signals of the peripheral framework (IRQ line, DMA request, enable) and the lines of the
/// interfaces (docs/reference/interfaces/pin.md, "Definition"). The default is `Low`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Level {
    /// Low (logic 0; a UART start bit).
    #[default]
    Low,
    /// High (logic 1; a UART line's idle level).
    High,
}

impl Level {
    /// Whether the level is high.
    #[must_use]
    pub const fn is_high(self) -> bool {
        matches!(self, Self::High)
    }
}

/// `true` is high.
impl From<bool> for Level {
    fn from(high: bool) -> Self {
        if high { Self::High } else { Self::Low }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bool_converts_and_default_is_low() {
        assert_eq!(Level::from(true), Level::High);
        assert_eq!(Level::from(false), Level::Low);
        assert!(Level::High.is_high());
        assert!(!Level::Low.is_high());
        assert_eq!(Level::default(), Level::Low);
    }

    #[test]
    fn serde_round_trip() {
        for level in [Level::High, Level::Low] {
            let json = serde_json::to_string(&level).unwrap();
            assert_eq!(serde_json::from_str::<Level>(&json).unwrap(), level);
        }
        assert_eq!(format!("{:?}", Level::Low), "Low");
    }
}
