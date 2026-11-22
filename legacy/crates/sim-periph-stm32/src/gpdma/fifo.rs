//! The FIFO of a channel: a fixed ring of items, so a transfer and a reset allocate nothing (zero allocation in
//! the run loop, coding-guidelines.md).

use serde::{Deserialize, Serialize};

/// The most items a channel holds: `H` = 16 bytes of byte items on channels 12..15 (the source rule `L ≤ H − sw`,
/// GPDMA-051-slot-offers; RM0456 r7 §17.3.1 Table 135 p.687).
const CAPACITY: usize = 16;

/// The items read and not yet written, oldest first (each one source read, right-aligned).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Fifo {
    items: [u32; CAPACITY],
    /// Index of the oldest item.
    head: usize,
    /// Number of items.
    len: usize,
}

impl Fifo {
    /// The number of items (`FIFOL`, GPDMA-030-sr-flags).
    pub(super) fn len(&self) -> u32 {
        u32::try_from(self.len).unwrap_or(u32::MAX)
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The oldest item.
    pub(super) const fn front(&self) -> Option<u32> {
        if self.len == 0 {
            None
        } else {
            Some(self.items[self.head])
        }
    }

    /// Appends `item`; the caller keeps the level within `CAPACITY` (the source rule of GPDMA-051-slot-offers).
    pub(super) const fn push(&mut self, item: u32) {
        self.items[(self.head + self.len) % CAPACITY] = item;
        self.len += 1;
    }

    /// Drops the oldest item (after its write). The ring stays canonical (a dropped slot reads 0, an empty FIFO
    /// starts at slot 0), so its state is a function of its items and not of the order of pushes and pops: a batch
    /// that makes many of them in one step leaves the same state (dma-batch.md "Determinism and snapshot/restore").
    pub(super) const fn pop(&mut self) {
        self.items[self.head] = 0;
        self.head = (self.head + 1) % CAPACITY;
        self.len -= 1;
        if self.len == 0 {
            self.head = 0;
        }
    }

    /// Drops every item.
    pub(super) const fn clear(&mut self) {
        *self = Self {
            items: [0; CAPACITY],
            head: 0,
            len: 0,
        };
    }
}
