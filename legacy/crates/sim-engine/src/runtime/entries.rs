//! The entry table chained blocks jump through (crates/sim-engine/README.md "Block chaining").
//!
//! Two levels: `top[pc >> 16]` is null or the address of the cells of that 64 KiB chunk of guest addresses,
//! one cell per halfword (`cells[(pc & 0xFFFF) >> 1]`); odd PCs have no cell. Chunks are created only where code
//! is translated or where translated code jumps to (a direct exit bakes its target cell's address), and live as
//! long as the table, so baked cell addresses never dangle.
//!
//! A cell is never 0 while code runs: it holds the host entry of a finalized block of the owning code
//! module's current generation, or the entry of that generation's *unlinked stub* (a function that returns the
//! exit word it is given, so generated code tail-calls every cell without a null check). `CodeModule` keeps
//! that invariant: it installs the stub with the generation's first block ([`EntryTable::set_unlinked`]),
//! links only handles of its current generation, and resets every cell when it frees its code
//! ([`EntryTable::clear`]). Until a generation has its stub, no code can run, and its cells hold 0 (a link
//! then would be overwritten by the stub, [`EntryTable::set_unlinked`]). Generated code only reads cells; Rust
//! code writes them while generated code is suspended, through raw pointers ([`RawArray`]).

use std::collections::BTreeMap;

use super::buf::{Bounded, RawArray};
use super::memory::{Swap, ViewAt};

/// Guest address bits covered by one chunk.
const CHUNK_BITS: u32 = 16;

/// Index of `pc`'s chunk.
const fn chunk_of(pc: u32) -> u16 {
    (pc >> CHUNK_BITS) as u16
}

/// Index of the cell of halfword-aligned `pc` in its chunk; `None` for an odd `pc`.
const fn cell_of(pc: u32) -> Option<Bounded<{ CHUNK_BITS - 1 }>> {
    if pc & 1 == 0 {
        Some(Bounded::masked(
            ((pc & ((1 << CHUNK_BITS) - 1)) >> 1) as usize,
        ))
    } else {
        None
    }
}

/// The cells of one chunk.
type Cells = RawArray<usize, { CHUNK_BITS - 1 }>;

pub(super) struct EntryTable {
    /// Per chunk: 0 or the address of its cells (the first element of its buffer in `chunks`).
    top: RawArray<usize, { 32 - CHUNK_BITS }>,
    chunks: BTreeMap<u16, Cells>,
    /// What a cell holds that links no block: the entry of the current generation's unlinked stub, 0 until the
    /// generation has one. In a buffer of its own, so that generated code which tells linked cells from unlinked
    /// ones (exact block statistics) reads it from a constant address.
    unlinked: RawArray<usize, 0>,
}

impl EntryTable {
    /// A table without chunks (every lookup by generated code finds a null chunk).
    pub(super) fn new() -> Self {
        Self {
            top: RawArray::zeroed(),
            chunks: BTreeMap::new(),
            unlinked: RawArray::filled(0),
        }
    }

    /// Host address of the top level (`2^16` addresses, valid as long as the table).
    pub(super) fn top_address(&self) -> usize {
        self.top.as_ptr() as usize
    }

    /// The entry of the unlinked stub of the current generation (what an unlinked cell holds), 0 if it has
    /// none yet.
    pub(super) fn unlinked(&self) -> usize {
        self.unlinked.get(Bounded::FIRST)
    }

    /// Host address of the slot that holds [`EntryTable::unlinked`] (valid as long as the table).
    pub(super) fn unlinked_address(&self) -> usize {
        self.unlinked.as_ptr() as usize
    }

    /// The cells of `pc`'s chunk, created (all unlinked) if missing.
    fn chunk_mut(&mut self, pc: u32) -> &mut Cells {
        let hi = chunk_of(pc);
        let (top, unlinked) = (&mut self.top, self.unlinked.get(Bounded::FIRST));
        self.chunks.entry(hi).or_insert_with(|| {
            let cells = RawArray::filled(unlinked);
            top.set(Bounded::of_u16(hi), cells.as_ptr() as usize);
            cells
        })
    }

    /// Host address of the cell of halfword-aligned `pc` (its chunk is created if missing; the address stays
    /// valid as long as the table); `None` for an odd `pc` (instructions are halfword aligned).
    pub(super) fn cell_address(&mut self, pc: u32) -> Option<usize> {
        let i = cell_of(pc)?;
        let cells = self.chunk_mut(pc);
        // The address of element `i` of the chunk's buffer (`RawBuf` elements are contiguous).
        Some(cells.as_ptr() as usize + i.get() * size_of::<usize>())
    }

    /// Sets the cell of halfword-aligned `pc` to `entry` (the caller guarantees the cell invariant); an odd `pc`
    /// has no cell, so nothing changes.
    pub(super) fn link(&mut self, pc: u32, entry: usize) {
        if let Some(i) = cell_of(pc) {
            self.chunk_mut(pc).set(i, entry);
        }
    }

    /// Unlinks the cell of `pc`, if it has one: generated code then enters the unlinked stub, which returns to
    /// the dispatcher, instead of a block there. Always sound.
    pub(super) fn unlink(&mut self, pc: u32) {
        let unlinked = self.unlinked();
        if let Some(i) = cell_of(pc)
            && let Some(cells) = self.chunks.get_mut(&chunk_of(pc))
        {
            cells.set(i, unlinked);
        }
    }

    /// Starts a generation's use of the table: `stub` (its unlinked stub) becomes the value of every cell. No
    /// cell is linked yet (a generation links only after its stub is installed).
    pub(super) fn set_unlinked(&mut self, stub: usize) {
        self.unlinked.set(Bounded::FIRST, stub);
        for cells in self.chunks.values_mut() {
            cells.fill(stub);
        }
    }

    /// Ends the generation: no cell refers to its code (the stub and the blocks, about to be freed) any more.
    pub(super) fn clear(&mut self) {
        // Without a stub nothing was linked and every cell is 0 already.
        if self.unlinked() != 0 {
            self.set_unlinked(0);
        }
    }

    /// The cell of `pc` (0 for odd PCs and missing chunks).
    #[cfg(test)]
    pub(super) fn cell(&self, pc: u32) -> usize {
        match (self.chunks.get(&chunk_of(pc)), cell_of(pc)) {
            (Some(cells), Some(i)) => cells.get(i),
            _ => 0,
        }
    }
}

/// The entry tables of a code module, one per view of its guest memory (`GuestMemory::switch`): the current view's,
/// which the blocks of the current table key chain through (they bake its cell addresses), and the parked views', by
/// the views' slots. So a block chains only to blocks of its own key. Every table keeps the cell invariant of the
/// module's current generation: [`EntryTables::set_unlinked`] and [`EntryTables::clear`] reach each, and a table
/// that joins ([`EntryTables::swap`]) starts with the current stub.
pub(super) struct EntryTables {
    current: EntryTable,
    parked: Vec<EntryTable>,
}

impl EntryTables {
    /// One table, the current view's, without chunks.
    pub(super) fn new() -> Self {
        Self {
            current: EntryTable::new(),
            parked: Vec::new(),
        }
    }

    /// The current view's table.
    pub(super) const fn current(&self) -> &EntryTable {
        &self.current
    }

    /// The current view's table, mutable.
    pub(super) const fn current_mut(&mut self) -> &mut EntryTable {
        &mut self.current
    }

    /// [`EntryTable::set_unlinked`] in every table.
    pub(super) fn set_unlinked(&mut self, stub: usize) {
        for table in self.all_mut() {
            table.set_unlinked(stub);
        }
    }

    /// [`EntryTable::clear`] in every table.
    pub(super) fn clear(&mut self) {
        for table in self.all_mut() {
            table.clear();
        }
    }

    /// Unlinks the cell of `pc` in the table of the view at `at` (a view's blocks are linked in its own table).
    pub(super) fn unlink(&mut self, at: ViewAt, pc: u32) {
        match at {
            ViewAt::Current => self.current.unlink(pc),
            ViewAt::Parked(slot) => self.parked[slot].unlink(pc),
        }
    }

    /// Makes the parked table of the slot of `swap` the current one and parks the current one there, as the memory
    /// swaps its views (the same slot). A fresh view's table links no block: a new slot gets a table without chunks,
    /// and the slot of an evicted key still holds the entries of the key's killed blocks (they unlinked nothing
    /// there once its view went, `MemoryMut::unlink`), so every cell of either is set to the current unlinked value
    /// here.
    pub(super) fn swap(&mut self, swap: Swap) {
        if swap.fresh {
            if swap.slot == self.parked.len() {
                self.parked.push(EntryTable::new());
            }
            let stub = self.current.unlinked();
            self.parked[swap.slot].set_unlinked(stub);
        }
        std::mem::swap(&mut self.current, &mut self.parked[swap.slot]);
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut EntryTable> {
        std::iter::once(&mut self.current).chain(&mut self.parked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_per_halfword_and_chunks_are_created_on_demand() {
        let mut t = EntryTable::new();
        assert_eq!(t.cell(0x2000_0000), 0);
        let a = t.cell_address(0x2000_0002).unwrap();
        let b = t.cell_address(0x2000_0004).unwrap();
        assert_eq!(b - a, size_of::<usize>());
        assert_eq!(t.chunks.len(), 1);
        // The top level points at the chunk the cell address lies in.
        let top = t.top.get(Bounded::of_u16(0x2000));
        assert_eq!(a, top + size_of::<usize>());
        // Chunk edges: the last halfword of a chunk and the first of the next.
        let last = t.cell_address(0x2000_FFFE).unwrap();
        assert_eq!(last, top + (Cells::LEN - 1) * size_of::<usize>());
        assert_eq!(Cells::LEN, 0x8000);
        t.cell_address(0x2001_0000);
        assert_eq!(t.chunks.len(), 2);
        assert_ne!(t.top.get(Bounded::of_u16(0x2001)), 0);
        assert_eq!(t.top.get(Bounded::of_u16(0x2002)), 0);
    }

    const STUB: usize = 0x5757;

    /// Unlinked cells hold the stub: those of chunks that exist when the stub is set, all cells of them, and
    /// those of chunks created afterwards.
    #[test]
    fn unlinked_cells_hold_the_stub() {
        let mut t = EntryTable::new();
        t.cell_address(0x0800_0000);
        t.set_unlinked(STUB);
        assert_eq!(t.unlinked(), STUB);
        // SAFETY: the address of the table's slot, which holds a `usize` while `t` lives.
        let slot = unsafe { (t.unlinked_address() as *const usize).read() };
        assert_eq!(slot, STUB);
        t.cell_address(0xFFFF_FFFE);
        assert_eq!((t.cell(0x0800_0000), t.cell(0xFFFF_FFFE)), (STUB, STUB));
        assert_eq!(t.cell(0x0800_7FFE), STUB);
    }

    /// Linking and unlinking go between a block and the stub.
    #[test]
    fn link_and_unlink_exchange_a_block_and_the_stub() {
        let mut t = EntryTable::new();
        t.set_unlinked(STUB);
        t.link(0x0800_0000, 0x1234);
        t.link(0xFFFF_FFFE, 0x5678);
        assert_eq!((t.cell(0x0800_0000), t.cell(0xFFFF_FFFE)), (0x1234, 0x5678));
        t.unlink(0x0800_0000);
        assert_eq!((t.cell(0x0800_0000), t.cell(0xFFFF_FFFE)), (STUB, 0x5678));
        // Odd PCs and PCs without a chunk have no cell; unlinking them does nothing.
        t.unlink(0x0800_0001);
        t.unlink(0x3000_0000);
        assert_eq!((t.cell(0x0800_0001), t.cell(0x3000_0000)), (0, 0));
        assert_eq!(t.cell(0x0800_0002), STUB);
    }

    /// A clear takes the stub away from every cell (the table does not remember which cells were linked); the
    /// next generation starts from the same chunks.
    #[test]
    fn clear_empties_every_cell_and_the_next_stub_fills_them() {
        let mut t = EntryTable::new();
        t.set_unlinked(STUB);
        t.link(0x0800_0000, 0x1234);
        t.cell_address(0xFFFF_FFFE);
        t.clear();
        assert_eq!(t.unlinked(), 0);
        assert_eq!((t.cell(0x0800_0000), t.cell(0xFFFF_FFFE)), (0, 0));
        assert_eq!(t.cell(0x0800_0002), 0);
        t.set_unlinked(STUB + 8);
        assert_eq!(t.cell(0x0800_0000), STUB + 8);
        assert_eq!(t.cell(0xFFFF_FFFE), STUB + 8);
        // Clearing twice (a reset without a stub in between) changes nothing.
        t.clear();
        t.clear();
        assert_eq!(t.cell(0x0800_0000), 0);
    }

    /// A link before the generation has its stub is lost when the stub comes: every cell then holds the stub.
    #[test]
    fn a_link_before_the_stub_is_replaced_by_the_stub() {
        let mut t = EntryTable::new();
        t.link(0x0800_0000, 1);
        assert_eq!((t.cell(0x0800_0000), t.cell(0x0800_0002)), (1, 0));
        t.set_unlinked(STUB);
        assert_eq!(t.cell(0x0800_0000), STUB);
    }

    /// An odd PC has no cell: linking it changes no cell and creates no chunk.
    #[test]
    fn odd_pcs_are_not_linked() {
        let mut t = EntryTable::new();
        t.set_unlinked(8);
        t.link(0x0800_0001, 1);
        assert!(t.chunks.is_empty());
        t.cell_address(0x0800_0000);
        t.link(0x0800_0001, 1);
        assert_eq!((t.cell(0x0800_0000), t.cell(0x0800_0002)), (8, 8));
    }

    #[test]
    fn odd_pcs_have_no_cell_address() {
        let mut t = EntryTable::new();
        assert_eq!(t.cell_address(0x0800_0001), None);
        assert!(t.chunks.is_empty());
        assert_eq!(cell_of(0x0800_0003), None);
        assert_eq!(cell_of(0x0800_0002), Some(Bounded::masked(1)));
    }
}
