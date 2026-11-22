//! Frequencies: [`Hz`] for any frequency.

use serde::{Deserialize, Serialize};

/// A frequency in hertz, 0 included.
///
/// ```
/// use fw_protocol::Hz;
///
/// const CRYSTAL: Hz = Hz::new(12_000_000);
/// assert_eq!(u32::from(CRYSTAL), 12_000_000);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Hz(u32);

impl Hz {
    /// `hz` hertz.
    #[must_use]
    pub const fn new(hz: u32) -> Self {
        Self(hz)
    }

    /// The frequency in hertz.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<Hz> for u32 {
    fn from(hz: Hz) -> Self {
        hz.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frequency_may_be_zero() {
        assert_eq!(Hz::new(0).get(), 0);
        assert_eq!(u32::from(Hz::new(144_000_000)), 144_000_000);
    }
}
