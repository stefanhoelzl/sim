//! The boundaries of the stepping versions of the arena's blocks (specs/architecture/exceptions.md, "The stepping
//! version"), where a run that starts inside a block enters its version: a table keyed by the boundary's whole key, the
//! pc and the architecture's word, whose slot holds the place of the boundary's check in the arena and the cycles of the
//! block's charge still left there. Its room is reserved up front, one boundary per [`BYTES`] of arena, more than the
//! arena can hold: every boundary costs more arena than that, so the arena fills first and its flush empties the table,
//! which never grows.

use std::io;

use sim::{BlockCycles, BlockKey, BlockOut};

use crate::arena::ALIGN;
use crate::cache::TranslationCache;

/// The bytes of the arena the table has room for one boundary for: the gate's 20 benchmarks take 130 on the whole and
/// 65.0 at the least (nettle-sha256), with each block at a 64-byte line, which this leaves a quarter of margin below
/// (specs/planned/lean-code/spikes/block-alignment/ at 983c36404). The fewest bytes a boundary takes are a `NOP`'s,
/// whose version has no code but the boundary's check, 55 a boundary, measured on 48 of them in 2 639 bytes besides
/// their block's 133 (connections feature 7's diff read): so the arena fills before the table, which needs no test of
/// its own room.
const BYTES: usize = 48;

/// Where a run enters a stepping version at a boundary: the offset in the arena of the boundary's check, and the cycles
/// of the block's charge still left there, which the entry takes off the budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) code: usize,
    pub(crate) charge: u32,
}

/// The boundaries of the stepping versions of an arena, and where each version starts, for the block map.
#[derive(Debug)]
pub(crate) struct Boundaries {
    table: TranslationCache,
    /// The offset in the arena of each version and the pc of its block, in the order they were placed.
    versions: Vec<(usize, u32)>,
}

impl Boundaries {
    /// An empty table for an arena of `bytes`.
    ///
    /// # Errors
    /// The error of the table's mapping.
    pub(crate) fn with_capacity(bytes: usize) -> io::Result<Self> {
        TranslationCache::with_capacity(bytes / BYTES).map(|table| Self {
            table,
            versions: Vec::with_capacity(bytes / ALIGN),
        })
    }

    /// Keeps the boundaries of the stepping version `out` last wrote, placed at the offset `start` of the arena, but those
    /// whose cycles are the most there are: they may be more, so what the rest of the block costs isn't known there.
    pub(crate) fn push(&mut self, start: usize, out: &BlockOut) {
        let max = out.max().get();
        let boundaries = out.boundaries();
        for b in boundaries.iter().filter(|b| b.cycles < BlockCycles::MAX) {
            let key = BlockKey {
                pc: b.pc,
                word: b.word,
            };
            let entry = Entry {
                code: start + b.code as usize,
                charge: max - b.cycles.get(),
            };
            self.table.insert(key, entry.into());
        }
        if let Some(first) = boundaries.first() {
            self.versions.push((start, first.pc));
        }
    }

    /// Where a run that starts at `key` enters a stepping version, if a boundary of one is there.
    pub(crate) fn at(&self, key: BlockKey) -> Option<Entry> {
        self.table.get(key).map(Entry::from)
    }

    /// The offset in the arena of each version and the pc of its block.
    pub(crate) fn versions(&self) -> impl Iterator<Item = (usize, u32)> + '_ {
        self.versions.iter().copied()
    }

    /// Forgets every boundary and every version.
    pub(crate) fn clear(&mut self) {
        self.table.clear();
        self.versions.clear();
    }
}

/// The slot's translation: the offset in its low 32 bits, never 0 since the stubs come first, the charge above them.
impl From<Entry> for usize {
    fn from(entry: Entry) -> Self {
        entry.code | (entry.charge as Self) << 32
    }
}

impl From<usize> for Entry {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "each cast takes its own bits of the translation; the host is 64-bit: a usize holds both"
    )]
    fn from(translation: usize) -> Self {
        Self {
            code: translation & 0xFFFF_FFFF,
            charge: (translation >> 32) as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Entry;

    /// An entry's offset and charge come back from its slot: an arena's offsets are below 2 GiB and a charge below 2^23.
    #[test]
    fn an_entry_comes_back_from_its_slot() {
        for (code, charge) in [(64, 0), (0x7FFF_FFC0, (1 << 23) - 1), (0x1_0040, 121)] {
            let entry = Entry { code, charge };
            assert_eq!(Entry::from(usize::from(entry)), entry);
        }
    }
}
