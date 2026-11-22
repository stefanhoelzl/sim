//! The cells of one slot: [`CellTable`], with its row in the dirty buffer, the cache entries that read its cells,
//! and the framework's cells it acts on ([`Logged`]).

use std::num::NonZeroU32;

use sim_types::BitSet;
use sim_types::track::{Row, RowPlace, Words};

use super::cell::{CellId, CellVisitor, Cells, FrameworkCells};
use super::entries::{EntryIndex, EntryMasks, EntryReaders};
use crate::regs::image::{ImageRegistry, Images};

/// The cells of one slot: their row, their number, the cache entries that read them, and which of the
/// framework's cells were written ([`Logged`]).
#[derive(Debug)]
pub(crate) struct CellTable {
    /// The slot's row of ids, and its row of the dirty buffer.
    row: Row,
    place: RowPlace,
    count: u32,
    /// The words an unplacing visit hands back ([`CellTable::unplace`], which needs none of them; kept for its
    /// capacity). [`CellTable::assign`] fills the caller's instead.
    changed: Words,
    /// The ids of the framework's cells, from the last visit, and their mask (one word per row word).
    framework: FrameworkCells,
    framework_mask: Vec<u64>,
    /// The stream cells among the framework's (one word per row word), each word with the stream cells of the words
    /// before it: a pushed stream cell's rank among them is one popcount.
    streams: Vec<(u64, u32)>,
    /// Each stream port with a cell, as (the cell's local id, the port), sorted by cell: the entry at a stream cell's
    /// rank names its port. Each port names its own cell, the place of its own `Stream`.
    stream_ports: Vec<(u32, u32)>,
    /// The framework's cells and those a cache entry read since the entries were last all flipped: a superset of
    /// the cells whose write the framework or a cache entry acts on (one word per row word).
    watch: Vec<u64>,
    logged: Logged,
    entries: EntryMasks,
    /// The images of the model's register blocks, in visit order: every placing visit registers a new block's image.
    images: ImageRegistry,
}

/// The framework's cells written since the framework last took them: the cell of a deferred writer's covered
/// ranges, and the stream outputs that pushed. After a handler, the framework acts only on these.
#[derive(Debug, Default)]
pub(crate) struct Logged {
    deferral: bool,
    /// The stream outputs that pushed, bit `n % 64` of word `n / 64` for stream port `n` of the model's port table,
    /// whose entry names its cell (the list keeps its capacity).
    pushed: Vec<u64>,
    /// Whether a framework cell was noted since the last clear.
    any: bool,
}

impl Logged {
    /// Whether the cell of the deferral's covered ranges was written.
    pub(crate) const fn deferral(&self) -> bool {
        self.deferral
    }

    /// Whether a stream output pushed (a write of its cell); if one did, `out`, the set of the model's stream ports,
    /// becomes the stream ports that pushed, and they are forgotten, while the deferral's write stays.
    pub(crate) fn take_pushed(&mut self, out: &mut BitSet) -> bool {
        // A push notes a framework cell (`any`): most handlers write none.
        if !self.any || self.pushed.iter().all(|&w| w == 0) {
            return false;
        }
        out.fill_with(|w| self.pushed.get(w).copied().unwrap_or(0));
        self.pushed.fill(0);
        self.any = self.deferral;
        true
    }

    /// Whether a stream output pushed, read without taking it (the tests' inspection seam, `light-catch-up`).
    #[cfg(test)]
    pub(crate) fn pushed(&self) -> bool {
        self.pushed.iter().any(|&w| w != 0)
    }

    /// Whether no framework cell was written.
    pub(crate) const fn is_empty(&self) -> bool {
        !self.any
    }

    /// Forgets every write, keeping the capacity.
    pub(crate) fn clear(&mut self) {
        if self.any {
            self.deferral = false;
            self.pushed.fill(0);
            self.any = false;
        }
    }

    /// Counts every framework cell as written, and each of the `streams` stream ports as pushed.
    fn mark_all(&mut self, streams: usize) {
        self.deferral = true;
        for n in 0..streams {
            self.push(n);
        }
        self.any = true;
    }

    /// Notes a write of `id`, one of `framework`'s cells other than a stream output's.
    fn mark(&mut self, framework: &FrameworkCells, id: CellId) {
        self.deferral |= framework.deferral() == id;
        self.any = true;
    }

    /// Notes a push of stream port `n`.
    fn push(&mut self, n: usize) {
        let w = n / 64;
        if self.pushed.len() <= w {
            self.pushed.resize(w + 1, 0);
        }
        self.pushed[w] |= 1 << (n % 64);
        self.any = true;
    }
}

impl CellTable {
    /// The table of the slot of `row`, its row in the dirty buffer from word 1 and sized by the cells of `model`;
    /// no cell has a place until [`CellTable::assign`].
    pub(crate) fn new<M: Cells + ?Sized>(row: Row, model: &mut M) -> Self {
        let mut table = Self {
            row,
            place: RowPlace::UNPLACED,
            count: 0,
            changed: Vec::new(),
            framework: FrameworkCells::default(),
            framework_mask: Vec::new(),
            streams: Vec::new(),
            stream_ports: Vec::new(),
            watch: Vec::new(),
            logged: Logged::default(),
            entries: EntryMasks::default(),
            images: ImageRegistry::default(),
        };
        table.unplace(model);
        table.place = RowPlace::new(NonZeroU32::MIN, table.count);
        table
    }

    /// The table's row moves to word `offset` of the dirty buffer; the next [`CellTable::assign`] places the cells
    /// there. Its row.
    pub(crate) fn move_to(&mut self, offset: NonZeroU32) -> RowPlace {
        self.place = RowPlace::new(offset, self.count);
        self.place
    }

    /// The row of the table's cell ids.
    pub(crate) const fn row(&self) -> Row {
        self.row
    }

    /// The table's row in the dirty buffer.
    pub(crate) const fn place(&self) -> RowPlace {
        self.place
    }

    /// Takes every cell of `model` out of the row: each writes the scratch word from now on (a model given back,
    /// or replaced). Counts the cells.
    pub(crate) fn unplace<M: Cells + ?Sized>(&mut self, model: &mut M) {
        let mut visitor = CellVisitor::new(
            (self.row, RowPlace::UNPLACED),
            &mut self.changed,
            &mut self.framework,
            Images::off(),
        );
        model.visit_cells(&mut visitor);
        self.count = visitor.count();
    }

    /// The images of the model's register blocks, in visit order.
    pub(crate) fn images(&self) -> &ImageRegistry {
        &self.images
    }

    /// Gives the cells of `model` their ids and places in declaration order, and puts the words of the cells whose
    /// place changed into `changed` (emptied first): the caller counts them as written.
    pub(crate) fn assign<M: Cells + ?Sized>(&mut self, model: &mut M, changed: &mut Words) {
        changed.clear();
        let mut visitor = CellVisitor::new(
            (self.row, self.place),
            &mut *changed,
            &mut self.framework,
            Images::placing(&mut self.images),
        );
        model.visit_cells(&mut visitor);
        self.count = visitor.count();
        let width = self.place.words() as usize;
        self.framework_mask.clear();
        self.framework_mask
            .resize(self.count.div_ceil(64) as usize, 0);
        for id in self.framework.ids() {
            // The visit just gave every id below its count, so the mask sized by that count holds each.
            let local = id.local();
            self.framework_mask[(local / 64) as usize] |= 1 << (local % 64);
        }
        // One word per row word: a cell beyond the row has no place, so no write of it reaches the framework.
        self.framework_mask.resize(width, 0);
        self.count_streams(width);
        if self.watch.len() != width {
            self.watch.clear();
            self.watch.resize(width, 0);
        }
        for (w, &f) in self.watch.iter_mut().zip(&self.framework_mask) {
            *w |= f;
        }
        let words = self.place.words();
        changed.retain(|&(w, _)| w < words);
    }

    /// The stream cells the last visit named for the port table's stream ports, by row word (`width` row words: the
    /// visit names only a cell with a place in the row), each word with the stream cells of the words before it, and
    /// the port of each by its rank.
    fn count_streams(&mut self, width: usize) {
        self.streams.clear();
        self.streams.resize(width, (0, 0));
        self.stream_ports.clear();
        let cells = self.framework.streams().iter().zip(0..);
        for (local, port) in cells.filter_map(|(id, port)| id.map(|id| (id.local(), port))) {
            self.streams[(local / 64) as usize].0 |= 1 << (local % 64);
            self.stream_ports.push((local, port));
        }
        self.stream_ports.sort_unstable();
        let mut before = 0;
        for (cells, earlier) in &mut self.streams {
            *earlier = before;
            before += cells.count_ones();
        }
    }

    /// The words of the table's row.
    pub(crate) fn width(&self) -> usize {
        self.place.words() as usize
    }

    /// Counts the cells of `dirty` (word, bits) as written: the framework's among them are noted, and their entries
    /// move into `flips`.
    pub(crate) fn written(&mut self, dirty: &[(u32, u64)], flips: &mut EntryReaders) {
        let row = self.row;
        for &(w, d) in dirty {
            let framework = d & self.framework_mask[w as usize];
            if framework == 0 {
                // Most written words hold no framework cell.
                continue;
            }
            let (streams, before) = self.streams[w as usize];
            push_streams(
                &mut self.logged,
                (framework & streams, (streams, before)),
                &self.stream_ports,
            );
            let mut effects = framework & !streams;
            while effects != 0 {
                let index = w * 64 + effects.trailing_zeros();
                effects &= effects - 1;
                self.logged.mark(&self.framework, CellId::of(row, index));
            }
        }
        self.entries.flip(dirty, flips);
    }

    /// Counts every cell as written.
    pub(crate) fn written_all(&mut self, flips: &mut EntryReaders) {
        self.logged.mark_all(self.framework.streams().len());
        self.entries.flip_all(flips);
        self.watch.copy_from_slice(&self.framework_mask);
    }

    /// A superset of the cells whose write the framework or a cache entry acts on, one word per row word: the
    /// framework's, and those a cache entry read.
    pub(crate) fn watch_words(&self) -> &[u64] {
        &self.watch
    }

    /// Word `w` of [`CellTable::watch_words`].
    pub(crate) fn watch(&self, w: usize) -> u64 {
        self.watch[w]
    }

    /// The framework's cells written since [`Logged::clear`].
    pub(crate) const fn logged(&self) -> &Logged {
        &self.logged
    }

    /// The framework's cells written, to take them.
    pub(crate) const fn logged_mut(&mut self) -> &mut Logged {
        &mut self.logged
    }

    /// Lists `entry` as a reader of `id`; listing it twice changes nothing. A cell beyond the table: nothing. The
    /// owner's watch of the cell's word besides this table's is `others`: a bit that becomes watched forgets its
    /// writes so far. The word and the bits the owner's watch gained, for its mirror.
    pub(crate) fn register_entry(
        &mut self,
        id: CellId,
        entry: EntryIndex,
        others: impl Fn(usize) -> u64,
    ) -> Option<(u32, u64)> {
        let local = id.local();
        if local < self.count && (local / 64) < self.place.words() {
            self.entries.register(local, entry);
            let w = (local / 64) as usize;
            let bit = 1 << (local % 64);
            let new = bit & !(self.watch[w] | others(w));
            self.watch[w] |= bit;
            sim_types::track::unwatch(self.place, local / 64, new);
            return Some((local / 64, new));
        }
        None
    }

    /// Lists `entry` as a reader of the cells of `bits` in word `w` of the table's row, cells the owner's watch
    /// holds already: those a green memo read (its read watch). So the watch gains nothing, and no write of them is
    /// forgotten.
    pub(crate) fn register_watched(&mut self, w: u32, bits: u64, entry: EntryIndex) {
        self.entries.register_word(w, bits, entry);
        self.watch[w as usize] |= bits;
    }

    /// Whether the framework acts on a write of one of the cells `bits` of word `w` (local ids, `id / 64`) or a
    /// cache entry listed now read one ([`EntryMasks::reads`]): exactly, not by the watch's superset. Cells beyond
    /// the table: no.
    pub(crate) fn read_by_entry(&self, w: u32, bits: u64) -> bool {
        let framework = (self.framework_mask.get(w as usize)).is_some_and(|&f| f & bits != 0);
        framework || self.entries.reads(w, bits)
    }

    /// Forgets cache entry `entry` as a reader of the table's cells ([`EntryMasks::forget`]). The watch keeps its
    /// bits: a write it lists finds no reader.
    pub(crate) fn forget_entry(&mut self, entry: EntryIndex) {
        self.entries.forget(entry);
    }

    /// The number of cache entries listed in the table.
    pub(crate) fn listed_entries(&self) -> usize {
        self.entries.listed()
    }

    /// The mask of cache entry `entry` in the table: the cells of the table it read ([`EntryMasks::mask_of`]), for
    /// the tests of the listings.
    #[cfg(test)]
    pub(crate) fn mask_of(&self, entry: EntryIndex) -> &[(u32, u64)] {
        self.entries.mask_of(entry)
    }

    /// The number of the register image's entries that read a cell of the table ([`EntryMasks::image_entries`]).
    pub(crate) fn image_entries(&self) -> usize {
        self.entries.image_entries()
    }

    /// The entries that read `id`, for the tests of the flips.
    #[cfg(test)]
    pub(crate) fn entries(&self, id: CellId) -> EntryReaders {
        self.entries.readers_of(id.local())
    }
}

/// Notes in `logged` a push of each stream cell of `pushed`, in a row word whose stream cells are `cells`, with
/// `before` stream cells in the words before it: its port is the one `ports` (sorted by cell) holds at its rank
/// among the stream cells.
fn push_streams(
    logged: &mut Logged,
    (mut pushed, (cells, before)): (u64, (u64, u32)),
    ports: &[(u32, u32)],
) {
    while pushed != 0 {
        let below = cells & (pushed.isolate_lowest_one() - 1);
        logged.push(ports[(before + below.count_ones()) as usize].1 as usize);
        pushed &= pushed - 1;
    }
}

/// The table of slot 0 without cells, unplaced: the table of the tests' memos that read no cell.
#[cfg(test)]
impl Default for CellTable {
    fn default() -> Self {
        Self {
            row: Row::FIRST,
            place: RowPlace::UNPLACED,
            count: 0,
            changed: Vec::new(),
            framework: FrameworkCells::default(),
            framework_mask: Vec::new(),
            streams: Vec::new(),
            stream_ports: Vec::new(),
            watch: Vec::new(),
            logged: Logged::default(),
            entries: EntryMasks::default(),
            images: ImageRegistry::default(),
        }
    }
}
