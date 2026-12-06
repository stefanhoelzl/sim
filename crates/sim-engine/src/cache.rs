//! The translation cache of the translator: the host address of each block by its key, in a table of its own
//! (specs/planned/vectors-and-speed/compile-buffers.md); and of the same type, the table of the blocks a stop compiles,
//! by their key and their count of instructions (specs/planned/lean-code/stop-blocks.md).
//!
//! The table is open addressing with linear probing over a power of two of slots, sized for twice the most blocks
//! it holds. A slot holds the key and the translation, a host address; a translation of 0 marks an empty slot, since
//! no block's code sits at host address 0. The table is an anonymous mapping, whose bytes are 0: the start writes no byte
//! of it, whatever the heap holds, and the OS gives each page on its first touch; it never grows, and its drop unmaps it.
//! It lists the slots it filled, so that a clear, at each change of the code, writes those alone.

use core::fmt;
use core::marker::PhantomData;
use core::num::NonZeroUsize;
use core::ops::Range;
use std::io;

use memmap2::MmapMut;
use sim::BlockKey;

use crate::native::named;

/// The name of a table's mapping in its error.
const MAPPING: &str = "the translation cache's mapping";

/// The key of a table: the pc of a block's first instruction and the rest of what tells its code apart.
pub(crate) trait Key: Copy + Eq {
    /// The bytes of a slot, all 0 in an empty slot.
    type Slot: Copy;

    /// The slot that holds the key and `translation`.
    fn encode(self, translation: usize) -> Self::Slot;

    /// The key and the translation that `slot` holds; of an empty slot a key nobody reads, and 0.
    fn decode(slot: Self::Slot) -> (Self, usize);

    /// The slots of the bytes of a table.
    fn slots(bytes: &[u8]) -> &[Self::Slot];

    /// The slots of the bytes of a table, to write.
    fn slots_mut(bytes: &mut [u8]) -> &mut [Self::Slot];

    /// The guest address of the block's first instruction.
    fn pc(self) -> u32;

    /// The rest of the key, mixed into its first slot.
    fn word(self) -> u64;
}

impl Key for BlockKey {
    /// The pc, the word, and the translation.
    type Slot = [u8; 16];

    fn encode(self, translation: usize) -> Self::Slot {
        let key = u128::from(self.pc) | u128::from(self.word) << 32;
        (key | (translation as u128) << 64).to_le_bytes()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "each cast takes its own bits of the slot; the host is 64-bit: its upper half is a usize"
    )]
    fn decode(slot: Self::Slot) -> (Self, usize) {
        let slot = u128::from_le_bytes(slot);
        let key = Self {
            pc: slot as u32,
            word: (slot >> 32) as u32,
        };
        (key, (slot >> 64) as usize)
    }

    fn slots(bytes: &[u8]) -> &[Self::Slot] {
        bytes.as_chunks().0
    }

    fn slots_mut(bytes: &mut [u8]) -> &mut [Self::Slot] {
        bytes.as_chunks_mut().0
    }

    fn pc(self) -> u32 {
        self.pc
    }

    fn word(self) -> u64 {
        u64::from(self.word)
    }
}

/// The first `count` instructions of the block at `key`, as a block of their own: the block a stop compiles where the
/// code doesn't hold the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    /// The key of the block whose instructions it holds.
    pub(crate) key: BlockKey,
    /// Its instructions, of that block's first ones.
    pub(crate) count: NonZeroUsize,
}

impl Key for Span {
    /// The count less one, so that each count a slot holds decodes, then the key's slot.
    type Slot = [u8; 24];

    fn encode(self, translation: usize) -> Self::Slot {
        let mut slot = [0; 24];
        slot[..8].copy_from_slice(&(self.count.get() - 1).to_le_bytes());
        slot[8..].copy_from_slice(&self.key.encode(translation));
        slot
    }

    fn decode(slot: Self::Slot) -> (Self, usize) {
        let [l0, l1, l2, l3, l4, l5, l6, l7, key @ ..] = slot;
        let less = usize::from_le_bytes([l0, l1, l2, l3, l4, l5, l6, l7]);
        let (key, translation) = BlockKey::decode(key);
        let count = NonZeroUsize::MIN.saturating_add(less);
        (Self { key, count }, translation)
    }

    fn slots(bytes: &[u8]) -> &[Self::Slot] {
        bytes.as_chunks().0
    }

    fn slots_mut(bytes: &mut [u8]) -> &mut [Self::Slot] {
        bytes.as_chunks_mut().0
    }

    fn pc(self) -> u32 {
        self.key.pc
    }

    /// The key's word, and the count above it.
    fn word(self) -> u64 {
        self.key.word() | (self.count.get() as u64) << 32
    }
}

/// The anonymous mapping of `bytes` bytes for a table's slots.
fn map_table(bytes: usize) -> io::Result<MmapMut> {
    MmapMut::map_anon(bytes).map_err(named(MAPPING))
}

/// The translations by key, of the code of one key of a core's code (`code::CodeKey`); the translator clears the cache
/// where it runs out of arena and where the key changes.
pub(crate) struct TranslationCache<K: Key = BlockKey> {
    /// The bytes of the slots ([`Key::Slot`]); a translation of 0 marks an empty slot.
    map: MmapMut,
    /// The type of the keys the slots hold.
    key: PhantomData<K>,
    /// The slots less one: their number is a power of two.
    mask: usize,
    /// The bits of the mask.
    bits: u32,
    /// The slots that hold a translation, in the order they were filled: at most `translations` between two clears, since
    /// the arena holds no more blocks, and the kept blocks' table takes none past its room.
    filled: Vec<usize>,
    /// The translations it holds with half of its slots free.
    room: usize,
}

/// The number of translations: the table's order is no part of a run.
#[expect(
    clippy::missing_fields_in_debug,
    reason = "the slots are many and their order is no part of a run: at the default arena, the cache's 2^21 of 16 bytes \
              (32 MiB), the kept blocks' 2^11 of 24 bytes (48 KiB)"
)]
impl<K: Key> fmt::Debug for TranslationCache<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranslationCache")
            .field("translations", &self.filled.len())
            .finish()
    }
}

impl<K: Key> TranslationCache<K> {
    /// An empty cache that holds `translations` with half of its slots free; it never grows, nor does its list of the
    /// filled slots up to `translations`.
    ///
    /// # Errors
    /// [`io::ErrorKind::InvalidInput`] for a table of more bytes than a `usize` counts; the error of the mapping.
    pub(crate) fn with_capacity(translations: usize) -> io::Result<Self> {
        let sizes = translations
            .checked_mul(2)
            .and_then(usize::checked_next_power_of_two)
            .and_then(|slots| {
                let bytes = slots.checked_mul(size_of::<K::Slot>());
                bytes.map(|bytes| (slots, bytes))
            });
        sizes
            .ok_or_else(|| named(MAPPING)(io::ErrorKind::InvalidInput.into()))
            .and_then(|(slots, bytes)| map_table(bytes).map(|map| (slots, map)))
            .map(|(slots, map)| Self {
                map,
                key: PhantomData,
                mask: slots - 1,
                bits: slots.trailing_zeros(),
                filled: Vec::with_capacity(translations),
                room: translations,
            })
    }

    /// The first slot of `key`'s probe: the keys of neighbouring halfwords take neighbouring slots, so that a search back
    /// from a pc reads one piece of the table. The bits of the pc above the table's halfwords and the word, mixed by an odd
    /// constant (Fibonacci hashing), move an image or a word to a run of its own. Fixed: the same run probes the same way
    /// in every process.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the host is 64-bit (sim builds only for x86-64): a u64 is a usize"
    )]
    fn start(&self, key: K) -> usize {
        let halfword = u64::from(key.pc() >> 1);
        let image = halfword >> self.bits;
        let mixed = (image << 32 ^ key.word()).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (halfword as usize).wrapping_add(mixed.rotate_left(32) as usize) & self.mask
    }

    /// The slot of `key` and its translation, or the empty slot where its probe ends and 0; none if every slot holds
    /// another key.
    fn probe(&self, key: K) -> Option<(usize, usize)> {
        let start = self.start(key);
        let slots = K::slots(&self.map);
        (0..=self.mask).find_map(|probe| {
            let s = start.wrapping_add(probe) & self.mask;
            let (held, translation) = K::decode(slots[s]);
            (translation == 0 || held == key).then_some((s, translation))
        })
    }

    /// The slot of [`Self::probe`].
    fn slot(&self, key: K) -> Option<usize> {
        self.probe(key).map(|(s, _)| s)
    }

    /// Keeps `translation`, a host address and so not 0, as the one of `key`, in place of any before; whether it
    /// does. A table whose every slot holds another key keeps it not: the block is compiled again at its next use.
    pub(crate) fn insert(&mut self, key: K, translation: usize) -> bool {
        self.slot(key).is_some_and(|s| {
            let slot = &mut K::slots_mut(&mut self.map)[s];
            if K::decode(*slot).1 == 0 {
                self.filled.push(s);
            }
            *slot = key.encode(translation);
            true
        })
    }

    /// The host addresses of the slots: the test seam of the pages the cache costs.
    pub(crate) fn host_range(&self) -> Range<usize> {
        let slots = self.map.as_ptr_range();
        slots.start.addr()..slots.end.addr()
    }

    /// The translation of `key`, if the cache holds one.
    pub(crate) fn get(&self, key: K) -> Option<usize> {
        self.probe(key)
            .map(|(_, translation)| translation)
            .filter(|&translation| translation != 0)
    }

    /// Whether the cache holds the translations it was made for, with half of its slots free: a table whose keys
    /// are not bounded by its arena keeps no more, so that a probe stays short.
    pub(crate) const fn is_full(&self) -> bool {
        self.filled.len() >= self.room
    }

    /// Whether the cache holds no translation.
    pub(crate) const fn is_empty(&self) -> bool {
        self.filled.is_empty()
    }

    /// Forgets every translation: writes zero bytes in the slots it filled.
    pub(crate) fn clear(&mut self) {
        let bytes = size_of::<K::Slot>();
        for s in self.filled.drain(..) {
            self.map[s * bytes..][..bytes].fill(0);
        }
    }

    /// Each key and its translation, in the order their slots were filled, which its one caller sorts away.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (K, usize)> {
        let slots = K::slots(&self.map);
        self.filled.iter().map(|&s| K::decode(slots[s]))
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use sim::BlockKey;

    use super::{Span, TranslationCache, map_table};

    const fn key(pc: u32, word: u32) -> BlockKey {
        BlockKey { pc, word }
    }

    #[test]
    fn the_cache_keeps_each_key_s_last_translation() {
        let mut cache = TranslationCache::with_capacity(2).expect("a cache of 2 translations maps");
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
        let mut cache = TranslationCache::with_capacity(2).expect("a cache of 2 translations maps");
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
        let mut cache = TranslationCache::with_capacity(4).expect("a cache of 4 translations maps");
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
        let mut cache = TranslationCache::with_capacity(8).expect("a cache of 8 translations maps");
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

    /// A cache sized for the most blocks of an arena of 256 KiB, the smallest, holds them all; past every slot, a
    /// new key is not kept and every held one stays.
    #[test]
    fn a_full_arena_s_worth_of_entries_fits_and_a_full_table_keeps_what_it_holds() {
        let most = (256 << 10) / 64;
        let mut cache = TranslationCache::with_capacity(most)
            .expect("a cache of an arena's worth of entries maps");
        // A block starts at a halfword.
        let at = |k: usize| key(u32::try_from(2 * k).unwrap_or(u32::MAX), 1);
        for k in 0..most {
            cache.insert(at(k), k + 1);
        }
        assert!((0..most).all(|k| cache.get(at(k)) == Some(k + 1)));
        let mut full = TranslationCache::with_capacity(1).expect("a cache of 1 translation maps");
        full.insert(key(1, 0), 1);
        full.insert(key(2, 0), 2);
        full.insert(key(3, 0), 3);
        assert_eq!(
            [1, 2, 3].map(|pc| full.get(key(pc, 0))),
            [Some(1), Some(2), None]
        );
        assert_eq!(format!("{full:?}"), "TranslationCache { translations: 2 }");
    }

    /// How many slots past its first one the key's is.
    fn probes(cache: &TranslationCache, k: BlockKey) -> usize {
        cache.slot(k).map_or(usize::MAX, |slot| {
            slot.wrapping_sub(cache.start(k)) & cache.mask
        })
    }

    /// The word of a block outside an IT block in Thumb state, and the pcs of a dense run of 16-bit instructions: each is
    /// in its first slot, and the halfwords before one are in its neighbours, so that a search back through them reads one
    /// piece of the table.
    #[test]
    fn a_dense_run_of_blocks_takes_neighbouring_slots() {
        let mut cache =
            TranslationCache::with_capacity(1 << 20).expect("a cache of 2^20 translations maps");
        let pcs = || (0..4096).map(|k| key(0x0800_0000 + 2 * k, 0x100));
        for (k, at) in pcs().zip(1..) {
            cache.insert(k, at);
        }
        assert!(pcs().all(|k| probes(&cache, k) == 0));
        assert!(
            pcs()
                .zip(pcs().skip(1))
                .all(|(a, b)| cache.start(b) == cache.start(a) + 1)
        );
    }

    /// Images a multiple of the table's 4 MiB of halfwords apart, as the flash at `0x0800_0000` and the RAM at `0x2000_0000`,
    /// and keys at one pc whose words differ don't share their runs.
    #[test]
    fn images_4_mib_apart_and_the_words_of_a_pc_take_runs_of_their_own() {
        let mut cache =
            TranslationCache::with_capacity(1 << 20).expect("a cache of 2^20 translations maps");
        let bases = [
            0x0800_0000,
            0x0840_0000,
            0x0C00_0000,
            0x1000_0000,
            0x2000_0000,
            0x2040_0000,
        ];
        let words = [0x100, 0x104, 0x108, 0x1FF];
        let keys = || {
            bases.into_iter().flat_map(move |base| {
                words
                    .into_iter()
                    .flat_map(move |word| (0..32).map(move |k| key(base + 2 * k, word)))
            })
        };
        for (k, at) in keys().zip(1..) {
            cache.insert(k, at);
        }
        let most = keys().map(|k| probes(&cache, k)).max();
        assert_eq!(most, Some(0));
        assert!(keys().zip(1..).all(|(k, at)| cache.get(k) == Some(at)));
    }

    /// A table of the blocks a stop compiles tells spans of one key by their counts, and lists each span it holds with
    /// its translation.
    #[test]
    fn a_table_of_spans_tells_their_counts_apart_and_lists_each() {
        let span = |count| Span {
            key: key(0x0800_0000, 0x100),
            count: core::num::NonZeroUsize::new(count).expect("a span of at least one block"),
        };
        let mut table = TranslationCache::with_capacity(4).expect("a cache of 4 translations maps");
        assert!(table.insert(span(1), 10));
        assert!(table.insert(span(48), 20));
        assert_eq!((table.get(span(1)), table.get(span(2))), (Some(10), None));
        let mut listed: Vec<(Span, usize)> = table.iter().collect();
        listed.sort_by_key(|&(_, at)| at);
        assert_eq!(listed, [(span(1), 10), (span(48), 20)]);
    }

    /// A table's mapping names itself in its error: a mapping larger than the address space, and a table of more bytes
    /// than a `usize` counts, for which there's no mapping to fail.
    #[test]
    fn an_error_of_a_table_names_its_mapping() {
        let mapping =
            map_table(usize::MAX).expect_err("a table of usize::MAX translations fails to map");
        let errors = [usize::MAX, usize::MAX / 2, usize::MAX / 32].map(|translations| {
            TranslationCache::<BlockKey>::with_capacity(translations)
                .expect_err("a cache of that many translations fails to map")
        });
        let kinds = errors.each_ref().map(io::Error::kind);
        assert_eq!(kinds, [io::ErrorKind::InvalidInput; 3]);
        for error in errors.iter().chain([&mapping]) {
            let text = error.to_string();
            assert!(
                text.starts_with("the translation cache's mapping: "),
                "{text}"
            );
        }
    }
}
