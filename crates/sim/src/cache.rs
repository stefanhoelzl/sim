//! The translation cache of an executor.

#![expect(
    clippy::disallowed_types,
    reason = "the map is looked up by key only, never iterated (Debug shows its length), so its order can't reach a \
              run; the key is only Hash. Its hasher has a fixed seed, so a run's host work repeats (the speed check's \
              instruction counts)"
)]

use core::fmt;
use core::hash::Hash;
use std::collections::hash_map::{Entry, HashMap};

use foldhash::fast::FixedState;

/// An executor's translations by key. Code runs only from read-only regions, so a translation stays valid; an executor
/// whose translations live in a resource it can run out of clears the cache.
///
/// The map's hasher is foldhash with a fixed seed: the same run probes the same way in every process.
///
/// ```
/// use sim::TranslationCache;
///
/// let mut cache = TranslationCache::new();
/// assert_eq!(cache.get_or_translate(7, || Ok::<_, ()>("seven")), Ok(&"seven"));
/// assert_eq!(cache.get_or_translate(7, || Err(())), Ok(&"seven"));
/// ```
pub struct TranslationCache<K, T> {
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
    #[must_use]
    pub fn new() -> Self {
        Self {
            map: HashMap::with_hasher(FixedState::default()),
        }
    }

    /// The translation of `key`; on a miss, `translate`'s, which the cache keeps. A failed translation isn't kept.
    ///
    /// # Errors
    /// The error of `translate`.
    pub fn get_or_translate<E>(
        &mut self,
        key: K,
        translate: impl FnOnce() -> Result<T, E>,
    ) -> Result<&T, E> {
        match self.map.entry(key) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => Ok(entry.insert(translate()?)),
        }
    }

    /// The translation of `key`, if the cache holds one.
    #[must_use]
    pub fn get(&self, key: K) -> Option<&T> {
        self.map.get(&key)
    }

    /// Forgets every translation.
    ///
    /// ```
    /// use sim::TranslationCache;
    ///
    /// let mut cache = TranslationCache::new();
    /// assert_eq!(cache.get_or_translate(7, || Ok::<_, ()>("seven")), Ok(&"seven"));
    /// assert_eq!(cache.get(7), Some(&"seven"));
    /// cache.clear();
    /// assert_eq!(cache.get(7), None);
    /// assert_eq!(cache.get_or_translate(7, || Ok::<_, ()>("again")), Ok(&"again"));
    /// ```
    pub fn clear(&mut self) {
        self.map.clear();
    }
}

impl<K: Copy + Eq + Hash, T> Default for TranslationCache<K, T> {
    fn default() -> Self {
        Self::new()
    }
}
