//! The maps a plan keeps what it found once in: what the tables and the translator say of a word ([`super::words`]),
//! the facts of a combination's word, and of a field and the word before it, its edges, its choices, and whether the
//! word with it at another choice executes. A key is one number: a word, or a field's bits and a word ([`key`]). Only lookups read the maps, never an iteration, so no order is
//! seen and a `HashMap` of a fixed hash serves, cheaper per lookup than a tree's search.

use std::hash::{BuildHasherDefault, Hasher};

/// A plan's memo: a `HashMap` of [`KeyHasher`], read only by lookups.
#[expect(
    clippy::disallowed_types,
    reason = "the memos are read only by lookups, never iterated, so the map's order is never seen (coding \
              guidelines, Determinism hygiene)"
)]
pub(super) type Map<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<KeyHasher>>;

/// The key of the field of the bits `field` and the word `word`.
pub(super) fn key(field: u32, word: u32) -> u64 {
    u64::from(field) << 32 | u64::from(word)
}

/// The multiplier of the hash: `FxHash`'s.
const SEED: u64 = 0xf135_7aea_2e62_a9c5;

/// The hash of a memo's key, one multiply per number, its well-mixed high bits rotated to the low ones the map's slots
/// are chosen by: fixed, the same on every run.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0 ^ n).wrapping_mul(SEED);
    }
}

#[cfg(test)]
mod tests;
