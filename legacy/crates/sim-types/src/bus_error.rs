//! The bus error of the neutral memory system (`sim_periph::access`), here so that the recorder's timed slot
//! ([`crate::track::put_timed`]) holds a whole answer.

use serde::{Deserialize, Serialize};

/// A bus error: the machine turns it into a bus fault on the accessing master (guest error, not a host error).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum BusError {
    /// No device or memory responds at the address.
    #[error("no device at this address")]
    Unmapped,
    /// The device does not support this access size or alignment.
    #[error("access size or alignment not supported")]
    BadAccess,
    /// The device refuses the access (e.g. privilege or security), or the machine refuses it because it would run a
    /// handler inside a handler of the same model: a bus master's access into its own window, whose slot is out
    /// meanwhile, stays a bus fault.
    #[error("access denied")]
    Denied,
    /// The marker of a timed answer of a register access: the answer and its completion wait in the recorder's
    /// timed slot for the master that issued the access.
    #[doc(hidden)]
    #[error("timed answer")]
    #[serde(skip)]
    Timed(TimedMark),
}

/// The mark of [`BusError::Timed`]: only the timed slot makes one ([`crate::track::put_timed`]), so a marker
/// follows a put. It has no serde form, so no reader builds one.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedMark(pub(crate) ());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_errors_describe_themselves() {
        assert_eq!(BusError::Unmapped.to_string(), "no device at this address");
        assert_eq!(
            BusError::BadAccess.to_string(),
            "access size or alignment not supported"
        );
        assert_eq!(BusError::Denied.to_string(), "access denied");
        assert_eq!(BusError::Timed(TimedMark(())).to_string(), "timed answer");
    }

    /// Serde builds no marker: only a put makes one.
    #[test]
    fn no_reader_builds_the_timed_marker() {
        for text in ["\"Timed\"", "{\"Timed\":null}", "{\"Timed\":[]}"] {
            assert!(serde_json::from_str::<BusError>(text).is_err(), "{text}");
        }
        assert_eq!(
            serde_json::from_str::<BusError>("\"Denied\"").ok(),
            Some(BusError::Denied)
        );
    }
}
