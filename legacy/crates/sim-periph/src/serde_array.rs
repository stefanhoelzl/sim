//! Serde for arrays of any length (`#[serde(with = "sim_periph::serde_array")]`).
//!
//! Serde itself covers lengths up to 32; this covers register storage words and the exception arrays of
//! `sim-cortex-m`. It writes a sequence; deserialization checks the length and fills each array in place, with no
//! allocation.

use serde::de::{Error, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::marker::PhantomData;

/// Serializes the elements as a sequence.
///
/// # Errors
/// The serializer's error.
pub fn serialize<S: Serializer, T: Serialize, const N: usize>(
    items: &[T; N],
    s: S,
) -> Result<S::Ok, S::Error> {
    s.collect_seq(items)
}

/// Deserializes a sequence of exactly `N` elements.
///
/// # Errors
/// The deserializer's error, or an invalid-length error.
pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default, const N: usize>(
    d: D,
) -> Result<[T; N], D::Error> {
    d.deserialize_seq(Elements(PhantomData))
}

/// The visitor of a sequence of exactly `N` elements, read into an array of defaults.
struct Elements<T, const N: usize>(PhantomData<T>);

impl<'de, T: Deserialize<'de> + Default, const N: usize> Visitor<'de> for Elements<T, N> {
    type Value = [T; N];

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "one element per array entry ({N})")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<[T; N], A::Error> {
        let mut items: [T; N] = std::array::from_fn(|_| T::default());
        for (n, item) in items.iter_mut().enumerate() {
            *item = seq
                .next_element()?
                .ok_or_else(|| A::Error::invalid_length(n, &self))?;
        }
        if seq.next_element::<IgnoredAny>()?.is_some() {
            return Err(A::Error::invalid_length(N + 1, &self));
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Block {
        #[serde(with = "super")]
        words: [u32; 40],
        #[serde(with = "super")]
        flags: [bool; 33],
    }

    #[test]
    fn long_arrays_round_trip() {
        let mut b = Block {
            words: [0; 40],
            flags: [false; 33],
        };
        b.words[39] = 7;
        b.flags[32] = true;
        let json = serde_json::to_string(&b).unwrap();
        assert_eq!(serde_json::from_str::<Block>(&json).unwrap(), b);
    }

    #[test]
    fn wrong_lengths_are_rejected() {
        let err = serde_json::from_str::<Block>(r#"{"words":[1,2],"flags":[]}"#).unwrap_err();
        assert!(err.to_string().contains("invalid length 2"), "{err}");
        let long = format!("[{}0]", "0,".repeat(40));
        let words = format!(r#"{{"words":{long},"flags":[]}}"#);
        let err = serde_json::from_str::<Block>(&words).unwrap_err();
        assert!(
            err.to_string()
                .contains("invalid length 41, expected one element per array entry (40)"),
            "{err}"
        );
        assert!(serde_json::from_str::<Block>(r#"{"words":5}"#).is_err());
        let err = serde_json::from_str::<Block>(r#"{"words":[true],"flags":[]}"#).unwrap_err();
        assert!(err.to_string().contains("invalid type: boolean"), "{err}");
        let broken = format!(r#"{{"words":[{}0,@],"flags":[]}}"#, "0,".repeat(39));
        let err = serde_json::from_str::<Block>(&broken).unwrap_err();
        assert!(err.to_string().contains("expected value"), "{err}");
    }

    #[test]
    fn reading_an_array_does_not_allocate() {
        let json = serde_json::to_string(&[8_u32; 40].as_slice()).unwrap();
        let mut d = serde_json::Deserializer::from_str(&json);
        let info = allocation_counter::measure(|| {
            let words: [u32; 40] = super::deserialize(&mut d).unwrap();
            assert_eq!(words, [8; 40]);
        });
        assert_eq!(info.count_total, 0, "{info:?}");
    }
}
