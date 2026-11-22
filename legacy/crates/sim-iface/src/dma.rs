//! The request of a DMA handshake (ports.md "The DMA handshake"): the value a requester's `Requester<DmaRequest>`
//! gives and a DMA's `Handshake<DmaRequest>` takes, one per request line.

use serde::{Deserialize, Serialize};
use sim_types::Level;

/// A peripheral's DMA request: asserted while the line is high. The default is not requested, the value of an
/// unconnected request line.
///
/// ```
/// use sim_iface::DmaRequest;
/// use sim_types::Level;
///
/// let req = DmaRequest::from(Level::High);
/// assert!(req.is_requested());
/// assert_eq!(Level::from(req), Level::High);
/// assert!(!DmaRequest::default().is_requested());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmaRequest(Level);

impl DmaRequest {
    /// Whether the request is asserted.
    #[must_use]
    pub const fn is_requested(self) -> bool {
        self.0.is_high()
    }
}

/// A high line is a request.
impl From<Level> for DmaRequest {
    fn from(level: Level) -> Self {
        Self(level)
    }
}

/// The line's level.
impl From<DmaRequest> for Level {
    fn from(req: DmaRequest) -> Self {
        req.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_its_line_s_level_and_defaults_to_none() {
        assert!(DmaRequest::from(Level::High).is_requested());
        assert!(!DmaRequest::from(Level::Low).is_requested());
        assert_eq!(Level::from(DmaRequest::from(Level::High)), Level::High);
        assert_eq!(DmaRequest::default(), DmaRequest::from(Level::Low));
        let json = serde_json::to_string(&DmaRequest::from(Level::High)).unwrap_or_default();
        assert_eq!(
            serde_json::from_str::<DmaRequest>(&json).ok(),
            Some(DmaRequest::from(Level::High))
        );
    }
}
