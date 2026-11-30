//! The translation cache of the translator: the host address of each block by its key, in a table of its own
//! (specs/planned/vectors-and-speed/compile-buffers.md).
//!
//! The table is open addressing with linear probing over a power of two of slots, sized for twice the most blocks
//! its arena holds. A slot holds the key's pc and word and the translation, a host address; a translation of 0 marks
//! an empty slot, since no block's code sits at host address 0. The table is allocated zeroed, so the start writes no
//! byte of it and the OS gives each page on its first touch; it never grows.

use core::fmt;

use sim::BlockKey;

/// The translations by key. Code runs only from read-only regions, so a translation stays valid; the translator,
/// whose translations live in an arena it can run out of, clears the cache.
pub(crate) struct TranslationCache {
    /// The pc, the word, and the translation of each slot; a translation of 0 marks an empty slot.
    slots: Vec<(u32, u32, usize)>,
    /// The slots less one: their number is a power of two.
    mask: usize,
    /// The translations held.
    len: usize,
}

/// The number of translations: the table's order is no part of a run.
#[expect(
    clippy::missing_fields_in_debug,
    reason = "the slots are 2^21 of 16 bytes (32 MiB) for the default arena, and their order is no part of a run"
)]
impl fmt::Debug for TranslationCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranslationCache")
            .field("translations", &self.len)
            .finish()
    }
}

impl TranslationCache {
    /// An empty cache that holds `translations` with half of its slots free; it never grows.
    pub(crate) fn with_capacity(translations: usize) -> Self {
        let slots = (2 * translations).next_power_of_two();
        Self {
            slots: vec![(0, 0, 0); slots],
            mask: slots - 1,
            len: 0,
        }
    }

    /// The slot of `key`, or the empty slot where its probe ends; none if every slot holds another key.
    fn slot(&self, key: BlockKey) -> Option<usize> {
        let word = u64::from(key.word) << 32 | u64::from(key.pc);
        // A fixed multiplicative hash (Fibonacci hashing): the same run probes the same way in every process.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the host is 64-bit (sim builds only for x86-64): a u64 is a usize"
        )]
        let start = word.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(32) as usize;
        (0..self.slots.len())
            .map(|probe| start.wrapping_add(probe) & self.mask)
            .find(|&s| {
                let (pc, word, translation) = self.slots[s];
                translation == 0 || (pc, word) == (key.pc, key.word)
            })
    }

    /// Keeps `translation`, a host address and so not 0, as the one of `key`, in place of any before. A table whose
    /// every slot holds another key keeps it not: the block is compiled again at its next use.
    pub(crate) fn insert(&mut self, key: BlockKey, translation: usize) {
        if let Some(s) = self.slot(key) {
            self.len += usize::from(self.slots[s].2 == 0);
            self.slots[s] = (key.pc, key.word, translation);
        }
    }

    /// The translation of `key`, if the cache holds one.
    pub(crate) fn get(&self, key: BlockKey) -> Option<usize> {
        self.slot(key)
            .map(|s| self.slots[s].2)
            .filter(|&translation| translation != 0)
    }

    /// Forgets every translation: rewrites the table, which a flush does rarely.
    pub(crate) fn clear(&mut self) {
        self.slots.fill((0, 0, 0));
        self.len = 0;
    }

    /// Each key and its translation, in the table's order, which its one caller sorts away.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (BlockKey, usize)> {
        self.slots
            .iter()
            .filter(|&&(_, _, translation)| translation != 0)
            .map(|&(pc, word, translation)| (BlockKey { pc, word }, translation))
    }
}

#[cfg(test)]
mod tests {
    use sim::BlockKey;

    use super::TranslationCache;

    const fn key(pc: u32, word: u32) -> BlockKey {
        BlockKey { pc, word }
    }

    #[test]
    fn the_cache_keeps_each_key_s_last_translation() {
        let mut cache = TranslationCache::with_capacity(2);
        assert_eq!(cache.get(key(1, 0)), None);
        cache.insert(key(1, 0), 10);
        cache.insert(key(2, 0), 20);
        cache.insert(key(1, 0), 11);
        assert_eq!(
            (cache.get(key(1, 0)), cache.get(key(2, 0))),
            (Some(11), Some(20))
        );
        assert_eq!(format!("{cache:?}"), "TranslationCache { translations: 2 }");
    }

    #[test]
    fn a_cleared_cache_forgets_every_translation() {
        let mut cache = TranslationCache::with_capacity(2);
        cache.insert(key(7, 0), 7);
        cache.clear();
        assert_eq!(cache.get(key(7, 0)), None);
        cache.insert(key(7, 0), 8);
        assert_eq!(cache.get(key(7, 0)), Some(8));
    }

    /// The word of a key tells two blocks at one pc apart, and the key of pc 0 and word 0 is a key like any other; a
    /// cleared cache lists no translation.
    #[test]
    fn the_word_tells_keys_at_one_pc_apart_and_a_clear_empties_the_list() {
        let mut cache = TranslationCache::with_capacity(4);
        cache.insert(key(0, 0), 5);
        assert_eq!(cache.get(key(0, 0)), Some(5));
        cache.insert(key(1, 0), 10);
        cache.insert(key(1, 0x100), 12);
        assert_eq!(
            (cache.get(key(1, 0)), cache.get(key(1, 0x100))),
            (Some(10), Some(12))
        );
        cache.clear();
        assert_eq!(cache.iter().count(), 0);
    }

    /// Keys that probe from one slot each take the next free one, and each is found past the others; the table
    /// lists each key with its translation.
    #[test]
    fn colliding_keys_each_keep_their_translation() {
        let mut cache = TranslationCache::with_capacity(8);
        let start = |k: BlockKey| cache.slot(k);
        let first = start(key(0, 0));
        let colliding: Vec<BlockKey> = (1..100_000)
            .map(|pc| key(pc, 0))
            .filter(|&k| start(k) == first)
            .take(4)
            .collect();
        assert_eq!(colliding.len(), 4);
        for (k, at) in colliding.iter().zip(1..) {
            cache.insert(*k, at);
        }
        for (k, at) in colliding.iter().zip(1..) {
            assert_eq!(cache.get(*k), Some(at), "{k:?}");
        }
        let mut listed: Vec<(BlockKey, usize)> = cache.iter().collect();
        listed.sort_by_key(|&(_, at)| at);
        assert_eq!(listed, colliding.into_iter().zip(1..).collect::<Vec<_>>());
    }

    /// A cache sized for an arena's most blocks holds them all; past every slot, a new key is not kept and every
    /// held one stays.
    #[test]
    fn a_full_arena_s_worth_of_entries_fits_and_a_full_table_keeps_what_it_holds() {
        let most = (64 << 20) / 64;
        let mut cache = TranslationCache::with_capacity(most);
        for pc in 0..most {
            cache.insert(key(u32::try_from(pc).unwrap_or(u32::MAX), 1), pc + 1);
        }
        assert!(
            (0..most)
                .all(|pc| cache.get(key(u32::try_from(pc).unwrap_or(u32::MAX), 1)) == Some(pc + 1))
        );
        let mut full = TranslationCache::with_capacity(1);
        full.insert(key(1, 0), 1);
        full.insert(key(2, 0), 2);
        full.insert(key(3, 0), 3);
        assert_eq!(
            [1, 2, 3].map(|pc| full.get(key(pc, 0))),
            [Some(1), Some(2), None]
        );
        assert_eq!(format!("{full:?}"), "TranslationCache { translations: 2 }");
    }
}
