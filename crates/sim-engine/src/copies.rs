//! The cold copies of the arena's instructions (specs/planned/connections/agenda.md, Decision 18): a table keyed by the
//! instruction's pc, its key word, and its block's cycles before it, whose slot names the copy's entries in a list of
//! them, one after each access of the instruction, and the max of its block. Its room is reserved up front, one entry
//! per [`ALIGN`] of arena; a copy whose entries don't fit flushes the arena before it is placed, so neither grows.

use std::io;

use sim::BlockKey;

use crate::arena::ALIGN;
use crate::cache::TranslationCache;

/// A copy's key: its instruction's pc and key word, its block's cycles before it, and its block's max.
pub(crate) type CopyKey = (u32, u32, u32, u32);

/// The bits of a copy's key word: EPSR.T and ITSTATE.
const WORD_BITS: u32 = 9;

/// The cold copies of an arena.
#[derive(Debug)]
pub(crate) struct Copies {
    table: TranslationCache,
    /// The offset in the arena of each entry of each copy, the copies in the order they were placed.
    entries: Vec<u32>,
}

/// A copy's slot: the index of its first entry in the list, their count, and its block's max.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    start: usize,
    len: usize,
    max: u32,
}

impl Copies {
    /// An empty table for an arena of `bytes`.
    ///
    /// # Errors
    /// The error of the table's mapping.
    pub(crate) fn with_capacity(bytes: usize) -> io::Result<Self> {
        TranslationCache::with_capacity(bytes / ALIGN).map(|table| Self {
            table,
            entries: Vec::with_capacity(bytes / ALIGN),
        })
    }

    /// Whether `count` entries fit after those it holds.
    pub(crate) const fn fits(&self, count: usize) -> bool {
        self.entries.len() + count <= self.entries.capacity()
    }

    /// The offsets in the arena of the entries of the copy `key` names, if the table holds it.
    pub(crate) fn get(&self, (pc, word, cycles, max): CopyKey) -> Option<&[u32]> {
        self.table
            .get(table_key(pc, word, cycles))
            .map(Slot::from)
            .filter(|slot| slot.max == max)
            .and_then(|slot| self.entries.get(slot.start..slot.start + slot.len))
    }

    /// Keeps `entries`, the offsets in the arena of the entries of the copy `key` names, which [`Copies::fits`]; they
    /// come back, also where the table, crowded, keeps them not, so the copy is compiled again at its next use.
    pub(crate) fn insert(
        &mut self,
        (pc, word, cycles, max): CopyKey,
        entries: impl ExactSizeIterator<Item = u32>,
    ) -> &[u32] {
        let (start, len) = (self.entries.len(), entries.len());
        self.entries.extend(entries);
        let slot = Slot { start, len, max };
        let _ = self.table.insert(table_key(pc, word, cycles), slot.into());
        self.entries.get(start..).unwrap_or_default()
    }

    /// Forgets every copy.
    pub(crate) fn clear(&mut self) {
        self.table.clear();
        self.entries.clear();
    }
}

/// The table's key of a copy: the key word in its low bits, the cycles above them.
const fn table_key(pc: u32, word: u32, cycles: u32) -> BlockKey {
    BlockKey {
        pc,
        word: word | cycles << WORD_BITS,
    }
}

/// The slot's translation: the index of the first entry plus 1, never 0, in the low 32 bits, the count in the next 8,
/// the max above them.
impl From<Slot> for usize {
    fn from(slot: Slot) -> Self {
        (slot.start + 1) | slot.len << 32 | (slot.max as Self) << 40
    }
}

impl From<usize> for Slot {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "each cast takes its own bits of the translation; the host is 64-bit"
    )]
    fn from(translation: usize) -> Self {
        Self {
            start: (translation & 0xFFFF_FFFF) - 1,
            len: (translation >> 32) & 0xFF,
            max: (translation >> 40) as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Copies, Slot};

    /// A slot comes back from its translation: an arena's entries below 2^31, at most 255 of a copy, a max below 2^23.
    #[test]
    fn a_slot_comes_back_from_its_translation() {
        for (start, len, max) in [(0, 1, 0), ((1 << 31) - 2, 255, (1 << 23) - 1), (17, 3, 121)] {
            let slot = Slot { start, len, max };
            assert_eq!(Slot::from(usize::from(slot)), slot);
        }
    }

    /// A copy comes back by its whole key; another max, or other cycles before it, is another copy; a clear forgets it.
    #[test]
    fn a_copy_comes_back_by_its_whole_key() {
        let mut copies = Copies::with_capacity(1 << 20).expect("the table maps");
        let key = (0x0800_0100, 0x100, 12, 40);
        assert!(copies.fits(2));
        assert_eq!(copies.insert(key, [64, 96].into_iter()), [64, 96]);
        assert_eq!(copies.get(key), Some(&[64, 96][..]));
        assert_eq!(copies.get((0x0800_0100, 0x100, 12, 41)), None);
        assert_eq!(copies.get((0x0800_0100, 0x100, 13, 40)), None);
        copies.clear();
        assert_eq!(copies.get(key), None);
        assert!(!copies.fits((1 << 20) / super::ALIGN + 1));
    }

    /// A clear forgets both the table and the entries: the whole room fits again, and a copy placed after the clear
    /// is not reached by a key from before it, whose stale slot would name the new copy's entries.
    #[test]
    fn a_clear_forgets_the_table_and_the_entries() {
        let mut copies = Copies::with_capacity(1 << 20).expect("the table maps");
        let (old, new) = ((0x0800_0100, 0x100, 12, 40), (0x0800_0200, 0x100, 12, 40));
        let _ = copies.insert(old, [64, 96].into_iter());
        copies.clear();
        assert!(copies.fits((1 << 20) / super::ALIGN));
        assert_eq!(copies.insert(new, [128, 160].into_iter()), [128, 160]);
        assert_eq!(copies.get(old), None);
        assert_eq!(copies.get(new), Some(&[128, 160][..]));
    }
}
