//! The logical "ready" state of a flow-control line (docs/reference/interfaces/uart.md "Types").

use serde::{Deserialize, Serialize};

/// "Ready to receive" / "clear to send" as a logical state; electrical polarity belongs to the pins. The
/// default is not ready: the unconnected value of a `cts` input (uart.md "Types").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready(pub bool);

/// `true` is ready.
impl From<bool> for Ready {
    fn from(ready: bool) -> Self {
        Self(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_defaults_to_not_ready() {
        assert_eq!(Ready::default(), Ready(false));
        assert_eq!(Ready::from(true), Ready(true));
        let json = serde_json::to_string(&Ready(true)).unwrap_or_default();
        assert_eq!(serde_json::from_str::<Ready>(&json).ok(), Some(Ready(true)));
    }
}
