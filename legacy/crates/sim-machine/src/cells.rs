//! The machine's own cells (memory-access.md "Learned answers"): the values a walk reads that belong to no
//! model, as the readers of each ([`MachineCells`]). They are the grants of each deferred writer and the Watch's
//! taps ([`MachineCell`]). Their values stay where the machine keeps them (`Grants`, `Watch`); a walk records a read
//! of one in its frame ([`MachineCell::read`]), and a change of one flips its readers at once
//! ([`MachineCells::set`]). So no change of a machine cell enters the row of a model's operation, whatever operation
//! is open.
//!
//! ```text
//!  walk ──read──► frame: Read(Machine, id) ──Rows::close──► CellRef ──register──► MachineCells: id ──► entries
//!  a grant change, add_tap ──set(id)──► flip the entries ──► the cache
//! ```

use std::num::NonZeroU32;

use sim_periph::{
    CellId, CellRef, EntryIndex, EntryMasks, EntryReaders, EntrySink, Host, Instance,
};
use sim_types::track::{self, Read, Row, RowPlace, Table};

/// A cell of the machine's own table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MachineCell {
    /// The taps of the Watch.
    Watch,
    /// The grants of the deferred writer in this slot.
    Grant(usize),
}

impl MachineCell {
    /// The cell's id in the machine's table, the one numbering of every use (a read, a set, a listed reader): the
    /// Watch 0, then the grants of slot `s` at `s + 1`, so no layout is needed to number them. The ids stay below
    /// the reserved ones ([`track::RESERVED`]) and saturate at the last id before them: grants of slots that large
    /// (no machine has them: the named exception `slot-index-fits`, core-machine.md "Invariants not enforced by
    /// types") share that id, so a change of one also flips the readers of the others, never fewer entries; no
    /// cell but the Watch has id 0.
    fn id(self) -> u32 {
        const LAST: u32 = track::RESERVED - 1;
        match self {
            Self::Watch => 0,
            // invariant-not-enforced: slot-index-fits a machine has at most `Row::LAST` slots (the build's check),
            // so every slot index fits a `u32` id
            Self::Grant(s) => u32::try_from(s).map_or(LAST, |s| s.saturating_add(1).min(LAST)),
        }
    }

    /// Records a read of the cell in the frame of the walk that runs (outside a walk: nothing).
    pub(crate) fn read(self) {
        track::read_in(Table::Machine, self.id());
    }

    /// The cell as a walk's read set names it.
    pub(crate) fn cell_ref(self) -> CellRef {
        CellRef::machine(self.id())
    }
}

/// The rows of the machine's slots in the dirty buffer, by slot (the core first), as the build laid them out:
/// a walk records a read of a model's cell by its place, and the row of the slot it records for maps it back.
#[derive(Debug)]
pub(crate) struct Rows {
    /// The row of every slot with ids, indexed by its [`Row`] (`Row::LAST + 1` of them): a slot without an
    /// instance has none ([`RowPlace::UNPLACED`]), so every cell of its table is outside it.
    places: Box<[RowPlace]>,
    /// The word after the last row.
    next: NonZeroU32,
    /// The machine as the owner of the rows: the owner whose watch a thread's mirror holds.
    owner: u64,
}

impl Default for Rows {
    /// No row: the next one starts at word 1, after the scratch word.
    fn default() -> Self {
        Self {
            places: vec![RowPlace::UNPLACED; Row::LAST as usize + 1].into_boxed_slice(),
            next: NonZeroU32::MIN,
            owner: track::fresh_tag(),
        }
    }
}

impl Rows {
    /// The layout of a machine of the core `core` and the peripherals `slots` (slots 1 to n): their rows in slot
    /// order, consecutive from word 1, each instance's row moved there. The build accepts at most [`Row::LAST`]
    /// peripherals, so every instance has a row.
    pub(crate) fn of<H: Host>(
        core: &mut dyn Instance<H>,
        slots: &mut [Box<dyn Instance<H>>],
    ) -> Self {
        let mut rows = Self::default();
        let instances = std::iter::once(core).chain(slots.iter_mut().map(|slot| &mut **slot));
        for (row, instance) in Row::all().zip(instances) {
            rows.place(row, instance);
        }
        rows
    }

    /// Lays out the row of the slot of `row`, `instance`'s, after the rows so far, and moves its row there.
    pub(crate) fn place<H: Host>(&mut self, row: Row, instance: &mut dyn Instance<H>) {
        let place = instance.move_to(self.next, self.owner);
        self.next = self.next.saturating_add(place.words());
        self.places[row.index() as usize] = place;
    }

    /// The cells that a walk's recorded reads `walked` ([`sim_periph::route_walk`]) name, into `cells`: a read of
    /// a model's cell as the cell's index in its slot's table, mapped back by the slot's row ([`CellId::NONE`] for
    /// a cell outside the row: a cell without a place, or of another slot); a read of the machine's own table as
    /// it is.
    pub(crate) fn close(&self, walked: &[Read], cells: &mut Vec<CellRef>) {
        cells.extend(walked.iter().map(|&read| match read.table {
            Table::Machine => CellRef::machine(read.cell),
            Table::Slot(slot) => {
                CellRef::placed(slot, read.cell, self.places[slot.index() as usize])
            }
        }));
    }
}

/// Whether every cell of `reads` can list readers: a cell the visit of its model can't reach (`CellId::NONE`)
/// can't, so nothing is kept for answers that read one.
pub(crate) fn readable(reads: &[CellRef]) -> bool {
    reads.iter().all(|r| r.cell != CellId::NONE)
}

/// The readers of the machine's own cells, by id ([`MachineCell`]).
#[derive(Debug, Default)]
pub(crate) struct MachineCells {
    readers: EntryMasks,
    /// The union handed to a sink (kept for its capacity).
    out: EntryReaders,
}

impl MachineCells {
    /// Cell `cell` changed: its readers go to `sink` at once, and the table forgets them.
    pub(crate) fn set(&mut self, cell: MachineCell, sink: &mut dyn EntrySink) {
        let id = cell.id();
        self.out.clear();
        self.readers
            .flip(&[(id / 64, 1 << (id % 64))], &mut self.out);
        if !self.out.is_empty() {
            sink.flip(&self.out);
        }
    }

    /// Lists cache entry `entry` as a reader of the cell numbered `id` (a walk read it); twice changes nothing.
    pub(crate) fn register_entry(&mut self, id: u32, entry: EntryIndex) {
        self.readers.register(id, entry);
    }

    /// The readers of `cell`, for the tests.
    #[cfg(test)]
    pub(crate) fn readers(&self, cell: MachineCell) -> EntryReaders {
        self.readers.readers_of(cell.id())
    }

    /// The cells `entry` is listed as a reader of, as (word, bits) pairs, for the tests.
    #[cfg(test)]
    pub(crate) fn mask_of(&self, entry: EntryIndex) -> &[(u32, u64)] {
        self.readers.mask_of(entry)
    }
}

#[cfg(test)]
mod tests {
    use sim_periph::MasteredIndex;

    use super::*;

    #[derive(Default)]
    struct Sink(Vec<EntryReaders>);

    impl EntrySink for Sink {
        fn flip(&mut self, entries: &EntryReaders) {
            self.0.push(entries.clone());
        }
    }

    #[test]
    fn a_set_flips_the_readers_of_its_cell_once_and_no_other() {
        let mut cells = MachineCells::default();
        cells.register_entry(
            MachineCell::Grant(1).id(),
            EntryIndex::Mastered(MasteredIndex::of(3)),
        );
        cells.register_entry(
            MachineCell::Grant(1).id(),
            EntryIndex::Mastered(MasteredIndex::of(3)),
        );
        cells.register_entry(MachineCell::Watch.id(), EntryIndex::Page(7));
        let mut sink = Sink::default();
        cells.set(MachineCell::Grant(9), &mut sink);
        assert!(sink.0.is_empty(), "no reader: no flip");
        cells.set(MachineCell::Grant(1), &mut sink);
        assert_eq!(sink.0.len(), 1);
        assert_eq!(
            sink.0[0].iter().collect::<Vec<_>>(),
            [EntryIndex::Mastered(MasteredIndex::of(3))]
        );
        assert_eq!(sink.0[0].changes(), 1);
        cells.set(MachineCell::Grant(1), &mut sink);
        assert_eq!(sink.0.len(), 1, "the cell forgot its readers");
        assert!(!cells.readers(MachineCell::Watch).is_empty());
    }

    /// The ids saturate: grants of slots from `track::RESERVED - 2` on share the last id below the reserved ones,
    /// which a read, a set and a reader agree on (a set of one flips the readers a read of another listed), and
    /// none of them is the Watch's.
    #[test]
    fn grants_of_huge_slots_share_the_last_id_and_never_the_watchs() {
        let last_id = track::RESERVED - 1;
        let (huge, last) = (
            MachineCell::Grant(usize::MAX),
            MachineCell::Grant(u32::MAX as usize),
        );
        assert_eq!((huge.id(), last.id()), (last_id, last_id));
        assert_eq!(MachineCell::Grant(last_id as usize - 2).id(), last_id - 1);
        let read = CellRef::machine(last_id);
        assert!(
            huge.cell_ref() == read
                && last.cell_ref() == read
                && MachineCell::Watch.cell_ref() != read
        );
        let mut cells = MachineCells::default();
        cells.register_entry(huge.id(), EntryIndex::Mastered(MasteredIndex::of(5)));
        let mut sink = Sink::default();
        cells.set(last, &mut sink);
        assert_eq!(sink.0.len(), 1, "one more flip, never one fewer");
        assert_eq!(
            sink.0[0].iter().collect::<Vec<_>>(),
            [EntryIndex::Mastered(MasteredIndex::of(5))]
        );
    }

    /// The grants of the slots whose `s + 1` is a reserved id (`MARK_CELL`, `ATTRS_CELL`, `REPLY_CELL`) or the last
    /// before them take the last id below the reserved ones, so a walk's read of a grant is never dropped as reserved.
    #[test]
    fn no_grant_names_a_reserved_cell() {
        for s in [u32::MAX - 4, u32::MAX - 3, u32::MAX - 2, u32::MAX - 1] {
            let id = MachineCell::Grant(s as usize).id();
            assert!(!track::reserved(id), "slot {s} has id {id}");
        }
    }

    #[test]
    fn the_cells_have_distinct_ids() {
        let ids = [
            MachineCell::Watch,
            MachineCell::Grant(0),
            MachineCell::Grant(1),
        ]
        .map(MachineCell::id);
        assert_eq!(ids, [0, 1, 2]);
    }
}
