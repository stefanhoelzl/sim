//! The store kinds of the register image on the instance's side ([`InlineStores`]): the field cells whose stores
//! the image may serve inline, each with the image entries that set a store kind on it, and the entries a new reader
//! of their cell ends.
//!
//! An inline store writes the image word without the tracking, so it lists nothing. That is the call's effect
//! only while no one reads its field cells: no framework cell, cache entry, or green memo, and no direct memo of the
//! model. So the instance lists an entry when its owner sets a store kind ([`InlineStores::add`]), and a reader that
//! comes to the cell afterwards (a cache entry's registration, a memo that turns green with the cell in its mask)
//! or a memo that turns direct hands the entry over to be flipped, before any generated code runs again.
//!
//! ```text
//!  store kind set ──► add(cell, entry) ──► cells: bit of the cell
//!  register_entry, a memo green on the cell ──► read(w, bits) ──► lost ──► the flips ──► kind cleared
//!  a memo turns direct ──► lose_all ──► lost
//! ```

use super::entries::{EntryIndex, EntryReaders};

/// The store entries of an instance's field cells and those lost since the last hand-over.
///
/// The bits are a superset: an entry its owner flipped on another path (a cell its route read) stays listed until
/// a reader comes, and flipping it again clears nothing.
#[derive(Debug, Default)]
pub(crate) struct InlineStores {
    /// Per word of the local cell ids (`id / 64`): the cells with a listed entry.
    cells: Vec<u64>,
    /// The listed entries as (cell, image entry), sorted, without repeats.
    entries: Vec<(u32, u32)>,
    /// The image entries lost since the last hand-over.
    lost: Vec<u32>,
}

impl InlineStores {
    /// Lists image entry `entry`, which set a store kind on the word whose cell has local id `cell`.
    pub(crate) fn add(&mut self, cell: u32, entry: u32) {
        let w = (cell / 64) as usize;
        if self.cells.len() <= w {
            self.cells.resize(w + 1, 0);
        }
        self.cells[w] |= 1 << (cell % 64);
        if let Err(at) = self.entries.binary_search(&(cell, entry)) {
            self.entries.insert(at, (cell, entry));
        }
    }

    /// The cells `bits` of word `w` gained a reader: their entries are lost.
    #[inline]
    pub(crate) fn read(&mut self, w: u32, bits: u64) {
        let Some(listed) = self.cells.get_mut(w as usize) else {
            return;
        };
        let lost = *listed & bits;
        if lost != 0 {
            *listed &= !lost;
            self.lose(w, lost);
        }
    }

    /// The cells of `masks` (word, bits) gained a reader, a memo that turned green: their entries are lost
    /// ([`InlineStores::read`]). Out of line, so that a recording of an instance without listed entries pays one
    /// test ([`InlineStores::is_empty`]).
    #[inline(never)]
    pub(crate) fn read_masks(&mut self, masks: &[(u32, u64)]) {
        for &(w, bits) in masks {
            self.read(w, bits);
        }
    }

    /// Whether no entry is listed.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries of the cells `bits` of word `w` are lost. Out of line: a reader rarely comes to such a cell.
    #[inline(never)]
    fn lose(&mut self, w: u32, mut bits: u64) {
        while bits != 0 {
            let cell = w * 64 + bits.trailing_zeros();
            bits &= bits - 1;
            let from = self.entries.partition_point(|&(c, _)| c < cell);
            let to = from
                + (self.entries[from..].iter())
                    .take_while(|&&(c, _)| c == cell)
                    .count();
            self.lost
                .extend(self.entries[from..to].iter().map(|&(_, e)| e));
            self.entries.drain(from..to);
        }
    }

    /// Every listed entry is lost (a memo of the model turned direct: it reads every cell).
    pub(crate) fn lose_all(&mut self) {
        if !self.entries.is_empty() {
            self.lost.extend(self.entries.iter().map(|&(_, e)| e));
            self.entries.clear();
            self.cells.fill(0);
        }
    }

    /// Whether an entry was lost since the last hand-over.
    #[inline]
    pub(crate) fn any_lost(&self) -> bool {
        !self.lost.is_empty()
    }

    /// Moves the lost entries into `out`, to be flipped.
    pub(crate) fn hand_over(&mut self, out: &mut EntryReaders) {
        for &id in &self.lost {
            out.insert(EntryIndex::Image(id));
        }
        self.lost.clear();
    }
}

#[cfg(test)]
#[path = "inline_tests.rs"]
mod tests;
