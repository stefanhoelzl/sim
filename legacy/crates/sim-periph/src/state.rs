//! The snapshot format: postcard.
//!
//! The bytes of a model's state in a machine snapshot ([`crate::Instance::save_state`]) and of the other snapshot
//! parts of a machine (its core, pin nets and own fields). Not self-describing: bytes are read back only as the
//! type that wrote them (a machine checks its description's fingerprint first).

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Bytes that do not read back as the state they should hold (a snapshot of another description or version, or
/// damaged bytes).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the state of {what} does not read back: {reason}")]
pub struct StateError {
    /// The type the bytes should hold.
    pub what: &'static str,
    /// What the format found.
    pub reason: String,
}

/// The bytes of `value` in the snapshot format.
///
/// # Panics
/// If `value` does not serialize: every snapshot type's serde must round-trip (a model with a field serde cannot
/// write is a bug of the model; sim-periph README "Invariants not enforced by types").
#[must_use]
pub fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: state-serde-round-trips a snapshot type's serde writes and reads back"
    )]
    postcard::to_stdvec(value).expect("the state does not serialize")
}

/// The `T` that `bytes` hold (written by [`encode`]); every byte must be used.
///
/// # Errors
/// [`StateError`] if the bytes do not read back as a `T` or are longer than one.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, StateError> {
    let (value, rest) = take(bytes)?;
    finished::<T>(rest).map(|()| value)
}

/// The first `T` that `bytes` hold, and the bytes after it.
///
/// # Errors
/// [`StateError`] if the bytes do not begin with a `T`.
pub(crate) fn take<T: DeserializeOwned>(bytes: &[u8]) -> Result<(T, &[u8]), StateError> {
    postcard::take_from_bytes(bytes).map_err(|e| StateError {
        what: std::any::type_name::<T>(),
        reason: e.to_string(),
    })
}

/// Whether `rest`, the bytes left after reading a `T`, is empty.
///
/// # Errors
/// [`StateError`] for bytes left over.
pub(crate) fn finished<T>(rest: &[u8]) -> Result<(), StateError> {
    if rest.is_empty() {
        Ok(())
    } else {
        Err(StateError {
            what: std::any::type_name::<T>(),
            reason: format!("{} bytes left over", rest.len()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_back_as_their_type() {
        let bytes = encode(&(7_u32, String::from("x")));
        assert_eq!(decode::<(u32, String)>(&bytes), Ok((7, String::from("x"))));
    }

    #[test]
    fn short_or_long_bytes_are_refused() {
        // The type of `values_read_back_as_their_type`: one instantiation takes every path.
        type Pair = (u32, String);
        let short = decode::<Pair>(&encode(&7_u32)).unwrap_err();
        assert_eq!(short.what, std::any::type_name::<Pair>());
        let long = decode::<Pair>(&encode(&(7_u32, "x", 1_u8))).unwrap_err();
        assert_eq!(long.reason, "1 bytes left over");
        assert!(long.to_string().starts_with("the state of (u32, "));
    }

    /// A type whose serde refuses to write.
    struct Unwritable;

    impl Serialize for Unwritable {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("no"))
        }
    }

    #[test]
    #[should_panic(expected = "does not serialize")]
    fn a_state_that_does_not_serialize_panics() {
        drop(encode(&Unwritable));
    }
}
