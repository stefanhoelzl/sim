//! The translation cache of the translator: the host address of each block by its key.

#![expect(
    clippy::disallowed_types,
    reason = "a run looks the map up by key only; it is iterated only by the profile's block map \
              (sim_engine::__private::blocks), sorted, and Debug shows its length, so its order can't reach a run; \
              the key is only Hash. Its hasher has a fixed seed, so a run's host work repeats (the speed check's \
              instruction counts)"
)]

use core::fmt;
use core::hash::Hash;
use std::collections::HashMap;

use foldhash::fast::FixedState;

/// The translations by key. Code runs only from read-only regions, so a translation stays valid; the translator,
/// whose translations live in an arena it can run out of, clears the cache.
///
/// The map's hasher is foldhash with a fixed seed: the same run probes the same way in every process.
pub(crate) struct TranslationCache<K, T> {
    map: HashMap<K, T, FixedState>,
}

/// The number of translations: the map's order is no part of a run.
impl<K, T> fmt::Debug for TranslationCache<K, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranslationCache")
            .field("translations", &self.map.len())
            .finish()
    }
}

impl<K: Copy + Eq + Hash, T> TranslationCache<K, T> {
    /// An empty cache.
    pub(crate) fn new() -> Self {
        Self {
            map: HashMap::with_hasher(FixedState::default()),
        }
    }

    /// Keeps `translation` as the one of `key`, in place of any before.
    pub(crate) fn insert(&mut self, key: K, translation: T) {
        self.map.insert(key, translation);
    }

    /// The translation of `key`, if the cache holds one.
    pub(crate) fn get(&self, key: K) -> Option<&T> {
        self.map.get(&key)
    }

    /// Forgets every translation.
    pub(crate) fn clear(&mut self) {
        self.map.clear();
    }

    /// Each key and its translation, in the map's order, which its one caller sorts away.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&K, &T)> {
        self.map.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::TranslationCache;

    #[test]
    fn the_cache_keeps_each_key_s_last_translation() {
        let mut cache = TranslationCache::new();
        assert_eq!(cache.get(1), None);
        cache.insert(1, 10);
        cache.insert(2, 20);
        cache.insert(1, 11);
        assert_eq!((cache.get(1), cache.get(2)), (Some(&11), Some(&20)));
        assert_eq!(format!("{cache:?}"), "TranslationCache { translations: 2 }");
    }

    #[test]
    fn a_cleared_cache_forgets_every_translation() {
        let mut cache = TranslationCache::new();
        cache.insert(7, "seven");
        cache.clear();
        assert_eq!(cache.get(7), None);
        cache.insert(7, "again");
        assert_eq!(cache.get(7), Some(&"again"));
    }
}
