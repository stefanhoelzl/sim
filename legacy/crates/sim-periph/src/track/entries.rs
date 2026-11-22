//! The cache entries that read a cell ([`EntryReaders`]), by their index in the engine cache ([`EntryIndex`]), and
//! the places of the chains that read it ([`EntryIndex::Place`]).
//!
//! Image entries, selectors, and places share one sorted list of numbers in a set and in a table's positions
//! ([`Other`]): an image entry by its index, a selector above every image entry by its index, a place above every
//! selector, by its slot and then its generation. So a set and a table carry selectors and places with the code they
//! run for image entries, and pay nothing more where none is listed.

use std::ops::RangeInclusive;

use sim_types::Members;
use sim_types::track::Words;

use super::cols::{Columns, add_to, overlapping, word_in};
use crate::walk::PlaceId;

/// An image entry, a selector, or a place as one number of a sorted list: an image entry by its index, a selector by
/// `SELECTOR | its index` above every image entry, a place by `PLACE | its bits` ([`PlaceId::to_bits`]): above every
/// selector, its slot's places side by side.
type Other = u64;

/// The bit of a place among the image entries, selectors, and places of a sorted list ([`Other`]).
const PLACE: Other = 1 << 63;

/// The bit of a selector among them: above the `u32` of every image entry, below every place.
const SELECTOR: Other = 1 << 32;

/// The bit of a run of pages among the pages of a sorted list of [`Positions`] ([`PageEntries::key`]): above every
/// page, whose number is its index.
const PAGE_RUN: Other = 1 << 62;

/// The image entry, the selector, or the place numbered `n` ([`Other`]).
fn entry_of(number: Other) -> EntryIndex {
    if number & PLACE != 0 {
        return EntryIndex::Place(PlaceId::from_bits(number & !PLACE));
    }
    if number & SELECTOR != 0 {
        return selector_of(number);
    }
    let [b0, b1, b2, b3, ..] = number.to_le_bytes();
    EntryIndex::Image(u32::from_le_bytes([b0, b1, b2, b3]))
}

/// The selector numbered `n` ([`entry_of`]). Out of line: a selector is rare among the image entries and places, so a
/// flip's walk of them keeps the shape it had without selectors.
#[cold]
#[inline(never)]
fn selector_of(number: Other) -> EntryIndex {
    let [b0, b1, b2, b3, ..] = number.to_le_bytes();
    EntryIndex::Selector(u32::from_le_bytes([b0, b1, b2, b3]))
}

/// The numbers of the places of the slot of `id`, whatever their generation.
const fn slot_others(id: PlaceId) -> std::ops::Range<Other> {
    let first = PLACE | id.to_bits() & !(u32::MAX as Other);
    first..first + (1 << 32)
}

/// The number of per-master entries of the engine cache.
pub const MASTERED_ENTRIES: usize = 64;

/// The index of a per-master entry, below [`MASTERED_ENTRIES`] by construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MasteredIndex(u8);

impl MasteredIndex {
    /// The entry that `hash` maps to: `hash` modulo [`MASTERED_ENTRIES`] (the cache is direct-mapped).
    #[must_use]
    pub const fn of(hash: usize) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the remainder is below MASTERED_ENTRIES = 64"
        )]
        Self((hash % MASTERED_ENTRIES) as u8)
    }

    /// The index, below [`MASTERED_ENTRIES`].
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }
}

/// The number of holds a set keeps as bits ([`HoldIndex`]); the holds past them are [`EntryIndex::HoldOver`].
pub const HOLD_BITS: usize = 63;

/// The bit of a set's hold mask that says it holds a hold past the bits ([`EntryIndex::HoldOver`]).
pub const HOLD_OVER: u64 = 1 << HOLD_BITS;

/// The index of a hold kept as a bit, below [`HOLD_BITS`] by construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HoldIndex(u8);

impl HoldIndex {
    /// The lowest index whose bit `used` doesn't hold, if one below [`HOLD_BITS`] is free.
    #[must_use]
    pub const fn free(used: u64) -> Option<Self> {
        let free = !used & !HOLD_OVER;
        if free == 0 {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the lowest bit of a nonzero mask without bit 63 is below HOLD_BITS = 63"
        )]
        Some(Self(free.trailing_zeros() as u8))
    }

    /// The bit of the index in a mask of holds: bit `index`, never bit 63 ([`HOLD_OVER`]).
    #[must_use]
    pub const fn bit(self) -> u64 {
        1 << self.0
    }
}

/// The holds of a set ([`EntryReaders::iter`]): those kept as bits by bit, then those past the bits by id. One
/// iterator, so a set's iterator stays one level shorter (`s3_dma` callgrind, gate profile: the engine cache's flip
/// cost 4.3 k Ir per iteration more with the two parts chained).
struct Holds<'a> {
    /// The bits not handed out yet (bit 63 never is one).
    bits: u64,
    over: std::slice::Iter<'a, u32>,
}

impl Iterator for Holds<'_> {
    type Item = EntryIndex;

    fn next(&mut self) -> Option<EntryIndex> {
        let bits = self.bits & !HOLD_OVER;
        if bits == 0 {
            return self.over.next().copied().map(EntryIndex::HoldOver);
        }
        let b = bits.trailing_zeros();
        self.bits = bits & (bits - 1);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a bit of a mask without bit 63 is below HOLD_BITS = 63"
        )]
        Some(EntryIndex::Hold(HoldIndex(b as u8)))
    }
}

/// An entry of the engine cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntryIndex {
    /// A per-master entry.
    Mastered(MasteredIndex),
    /// The page entry of an engine page, named by its index in the engine cache's page view (`PageIndex`), not by
    /// its page number.
    Page(u32),
    /// The page entries of a run of engine pages that read the same cells, listed as one entry with one mask
    /// ([`EntryIndex::pages`]): a flip of one of its cells reaches every page of the run.
    Pages(PageEntries),
    /// An image entry: one direction of one word of an engine image mapping, whose kind it set, by its index in
    /// the machine's table of image entries.
    Image(u32),
    /// The key of a selector of the machine's interconnects (memory-access.md "Selectors"), by its index in the
    /// machine's selectors: a flip makes the key stale, and the machine computes it again before the CPU's view or a
    /// table may follow it.
    Selector(u32),
    /// A place of a chain of the machine's interconnects, by its id: a flip marks it stale, and the machine drops it
    /// before the next access of the chains, if it's still in its slot.
    Place(PlaceId),
    /// The held access of a master, by its listing's bit, unique among the live holds: a change of a cell its
    /// attempts read wakes the hold.
    Hold(HoldIndex),
    /// The held access of a master past the [`HOLD_BITS`] holds kept as bits, by its listing's id, unique among the
    /// live holds past them.
    HoldOver(u32),
}

impl EntryIndex {
    /// The page entries of the pages numbered `pages` (by their index in the engine cache's page view), as few as name
    /// them: a lone page as its [`EntryIndex::Page`], more as runs of at most [`PageEntries::MAX`] pages
    /// ([`EntryIndex::Pages`]); none for no page.
    pub fn pages(pages: RangeInclusive<u32>) -> impl Iterator<Item = Self> {
        let end = *pages.end();
        let mut next = (!pages.is_empty()).then_some(*pages.start());
        std::iter::from_fn(move || {
            let first = next?;
            // A run names at most `PageEntries::MAX` pages: its first and up to `u16::MAX` more.
            let more = u16::try_from(end - first).unwrap_or(u16::MAX);
            let last = first + u32::from(more);
            next = (last < end).then(|| last + 1);
            Some(if more == 0 {
                Self::Page(first)
            } else {
                Self::Pages(PageEntries { first, more })
            })
        })
    }
}

/// A run of page entries listed as one ([`EntryIndex::Pages`]).
///
/// The run is the page numbered `first` (its index in the engine cache's page view) and the `more` pages after it.
/// Packed, so an [`EntryIndex`] takes no more room than one of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(C, packed)]
pub struct PageEntries {
    first: u32,
    more: u16,
}

impl PageEntries {
    /// The most pages one run names.
    pub const MAX: u32 = 1 << u16::BITS;

    /// The indices of the run's pages.
    #[must_use]
    pub fn pages(self) -> RangeInclusive<u32> {
        let first = self.first;
        first..=first + u32::from(self.more)
    }

    /// Its number in the sorted list of pages of [`Positions`]: above every page ([`PAGE_RUN`]).
    const fn key(self) -> Other {
        PAGE_RUN | (self.first as Other) << u16::BITS | self.more as Other
    }
}

/// A set of cache entries: the readers of one cell, or the union a drain hands to the engine cache.
///
/// Per-master entries are bits, and so are the holds below [`HOLD_BITS`]; pages are sorted runs, and a page
/// next to or inside a listed run joins it; image entries and places are one sorted list of the ones listed
/// ([`Other`]), and the holds past the bits another, which a union joins only while bit 63 of the other set's hold
/// mask says it holds one; so a set holds only the few a flip reaches. Registering an entry twice changes nothing. A
/// union also counts the cell changes whose readers a flip handed to it ([`EntryMasks::flip`],
/// [`EntryReaders::changes`]); two sets of the same members and change count are equal. A cleared set keeps its
/// capacity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryReaders {
    mastered: u64,
    pages: Vec<RangeInclusive<u32>>,
    /// The image entries and places ([`Other`]).
    images: Vec<Other>,
    /// The holds: bit `i` for [`EntryIndex::Hold`] `i`, bit 63 while `over` holds one.
    holds: u64,
    /// The holds past the bits ([`EntryIndex::HoldOver`]), by their listings' ids, sorted.
    over: Vec<u32>,
    changes: u32,
}

/// Where the cache entries that read a changed cell go: the engine cache, which flips them.
///
/// A page goes slow, and a per-master entry goes. A drain of an operation hands over the
/// union of the readers of the cells it wrote, and the cells forget them.
pub trait EntrySink {
    /// Flips every member of `entries`.
    fn flip(&mut self, entries: &EntryReaders);
}

impl EntryReaders {
    /// The cell changes whose readers a flip handed to this union since it was cleared: one flip each.
    #[must_use]
    pub const fn changes(&self) -> u32 {
        self.changes
    }

    /// Adds `entry`.
    #[expect(
        clippy::inline_always,
        reason = "s3_dma callgrind, gate profile: with the holds kept as bits, out of line it costs +15 k Ir per \
                  iteration in the flips of the tables"
    )]
    #[inline(always)]
    pub fn insert(&mut self, entry: EntryIndex) {
        match entry {
            EntryIndex::Mastered(i) => self.mastered |= 1 << i.0,
            EntryIndex::Page(p) => self.add_run(p..=p),
            EntryIndex::Pages(run) => self.add_run(run.pages()),
            EntryIndex::Image(id) => insert_sorted(&mut self.images, Other::from(id)),
            EntryIndex::Selector(i) => insert_sorted(&mut self.images, SELECTOR | Other::from(i)),
            EntryIndex::Place(id) => insert_sorted(&mut self.images, PLACE | id.to_bits()),
            EntryIndex::Hold(i) => self.holds |= i.bit(),
            EntryIndex::HoldOver(id) => self.insert_over(id),
        }
    }

    /// Whether `entry` is a member.
    #[must_use]
    pub fn contains(&self, entry: EntryIndex) -> bool {
        match entry {
            EntryIndex::Mastered(i) => self.mastered & (1 << i.0) != 0,
            EntryIndex::Page(p) => self.pages.iter().any(|r| r.contains(&p)),
            EntryIndex::Pages(run) => {
                let run = run.pages();
                (self.pages.iter()).any(|r| r.contains(run.start()) && r.contains(run.end()))
            }
            EntryIndex::Image(id) => self.images.binary_search(&Other::from(id)).is_ok(),
            EntryIndex::Selector(i) => self
                .images
                .binary_search(&(SELECTOR | Other::from(i)))
                .is_ok(),
            EntryIndex::Place(id) => self.images.binary_search(&(PLACE | id.to_bits())).is_ok(),
            EntryIndex::Hold(i) => self.holds & i.bit() != 0,
            EntryIndex::HoldOver(id) => self.over.binary_search(&id).is_ok(),
        }
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mastered == 0 && self.pages.is_empty() && self.images.is_empty() && self.holds == 0
    }

    /// Adds the hold past the bits `id`; bit 63 of the mask says the list holds one. Out of line: it is rare.
    #[cold]
    #[inline(never)]
    fn insert_over(&mut self, id: u32) {
        self.holds |= HOLD_OVER;
        insert_sorted(&mut self.over, id);
    }

    /// The members: per-master entries in index order, then the pages run by run (a lone page as
    /// its entry, more as few runs as name them, [`EntryIndex::pages`]), then the image entries in index order, then
    /// the places by slot and generation, then the holds by bit, then those past the bits by id. It visits the set
    /// bits only, not every index.
    pub fn iter(&self) -> impl Iterator<Item = EntryIndex> + '_ {
        let mastered = Members::over(std::slice::from_ref(&self.mastered)).map(MasteredIndex::of);
        let pages = (self.pages.iter()).flat_map(|r| EntryIndex::pages(r.clone()));
        mastered
            .map(EntryIndex::Mastered)
            .chain(pages)
            .chain(self.images.iter().copied().map(entry_of))
            .chain(Holds {
                bits: self.holds,
                over: self.over.iter(),
            })
    }

    /// Adds every member of `other`.
    pub fn union_with(&mut self, other: &Self) {
        self.mastered |= other.mastered;
        for run in &other.pages {
            self.add_run(run.clone());
        }
        for &n in &other.images {
            insert_sorted(&mut self.images, n);
        }
        self.holds |= other.holds;
        if other.holds & HOLD_OVER != 0 {
            for &id in &other.over {
                insert_sorted(&mut self.over, id);
            }
        }
    }

    /// Removes every member, keeping the capacity.
    pub fn clear(&mut self) {
        self.mastered = 0;
        self.pages.clear();
        self.images.clear();
        self.holds = 0;
        self.over.clear();
        self.changes = 0;
    }

    /// Joins `run` with every listed run it overlaps or touches, or lists it: the runs stay sorted, apart, and
    /// not touching, so a set of members has one list of runs.
    fn add_run(&mut self, run: RangeInclusive<u32>) {
        let (mut start, mut end) = run.into_inner();
        // `saturating_add` is exact here: a page above `u32::MAX` would bound nothing more.
        let first = self
            .pages
            .partition_point(|r| r.end().saturating_add(1) < start);
        let past = first
            + self.pages[first..]
                .iter()
                .take_while(|r| *r.start() <= end.saturating_add(1))
                .count();
        if first == past {
            self.pages.insert(first, start..=end);
            return;
        }
        start = start.min(*self.pages[first].start());
        end = end.max(*self.pages[past - 1].end());
        self.pages[first] = start..=end;
        self.pages.drain(first + 1..past);
    }
}

/// Adds `n` to the sorted list `list` ([`EntryReaders::insert`]). Out of line, so a flip's insertion of a
/// per-master entry or a hold stays inline.
#[inline(never)]
fn insert_sorted<T: Ord>(list: &mut Vec<T>, n: T) {
    if let Err(at) = list.binary_search(&n) {
        list.insert(at, n);
    }
}

/// The cache entries that read cells of one table, each with the mask of the cells it read as a sorted list of
/// (word, bits) pairs: what a change of the table's cells flips.
///
/// An entry listed twice has one mask, the union. A place listed where an earlier place of its slot is listed takes
/// that one's position with an empty mask: the earlier place went, and a mark of it would drop nothing, so a table
/// lists at most one place per slot of the chains' place stores. A flip hands every entry whose mask overlaps the
/// changed cells to a union of [`EntryReaders`] and forgets it; it visits only the entries that read a changed word.
#[derive(Clone, Debug, Default)]
pub struct EntryMasks {
    entries: Vec<EntryIndex>,
    /// The mask of each entry, in the order of `entries`.
    masks: Vec<Words>,
    /// The masks of forgotten entries, emptied, for the next ones (kept for their capacity).
    spare: Vec<Words>,
    /// Per word: the positions of the entries whose mask has a bit in it.
    cols: Columns,
    /// Per word: a superset of the bits the entries' masks have in it (a bit stays until `flip_all`), so a flip of
    /// cells no entry read visits no entry.
    read: Vec<u64>,
    /// The position of each entry in `entries`.
    index: Positions,
    /// The positions a flip hands over (kept for its capacity).
    hit: Vec<usize>,
}

impl EntryMasks {
    /// Lists `entry` as a reader of cell `id`; listing it twice changes nothing.
    #[inline]
    pub fn register(&mut self, id: u32, entry: EntryIndex) {
        self.register_word(id / 64, 1 << (id % 64), entry);
    }

    /// Lists `entry` as a reader of the cells of `bits` in word `w`; listing it twice changes nothing.
    pub(crate) fn register_word(&mut self, w: u32, bits: u64, entry: EntryIndex) {
        let i = self.index.get(entry).unwrap_or_else(|| self.add(entry));
        add_to(&mut self.masks[i], w, bits);
        self.cols.insert(w, i);
        if self.read.len() <= w as usize {
            self.read.resize(w as usize + 1, 0);
        }
        self.read[w as usize] |= bits;
    }

    /// The mask of `entry`: the cells it read, as sorted (word, bits) pairs; empty for an entry not listed. The
    /// read-only inspection seam of the tests of the listings, in this crate and in `sim-machine`: no product code
    /// asks it.
    #[must_use]
    pub fn mask_of(&self, entry: EntryIndex) -> &[(u32, u64)] {
        self.index.get(entry).map_or(&[], |i| &self.masks[i])
    }

    /// The number of image entries listed now (`EntryIndex::Image`): only those that read a cell of the table.
    #[must_use]
    pub fn image_entries(&self) -> usize {
        self.index.images.partition_point(|&(n, _)| n < SELECTOR)
    }

    /// Whether an entry listed now read one of the cells `bits` of word `w`: exactly, by the masks of the entries
    /// that read the word.
    #[must_use]
    pub fn reads(&self, w: u32, bits: u64) -> bool {
        if self.read.get(w as usize).is_none_or(|&r| r & bits == 0) {
            return false;
        }
        (self.cols.of(w).iter().enumerate())
            .any(|(g, &col)| overlapping(&self.masks, g, col, (w, bits)).0 != 0)
    }

    /// Lists `entry` with an empty mask; its position.
    fn add(&mut self, entry: EntryIndex) -> usize {
        if let EntryIndex::Place(id) = entry {
            return self.add_place(id);
        }
        self.push(entry)
    }

    /// Lists the place `id` with an empty mask, in the position of an earlier place of its slot if one is listed;
    /// its position. Out of line, so a table without places adds as it did before them.
    #[inline(never)]
    fn add_place(&mut self, id: PlaceId) -> usize {
        match self.index.place_of_slot(id) {
            Some(k) => self.replace(k, id),
            None => self.push(EntryIndex::Place(id)),
        }
    }

    /// Lists `entry`, which isn't listed, with an empty mask at the end; its position.
    #[expect(
        clippy::inline_always,
        reason = "s3_dma callgrind, gate profile: out of line (its two callers, `add` and `add_place`) it costs \
                  +16 k Ir per iteration over the inlined `register_word` of a table without places"
    )]
    #[inline(always)]
    fn push(&mut self, entry: EntryIndex) -> usize {
        self.index.insert(entry, self.entries.len());
        self.entries.push(entry);
        self.masks.push(self.spare.pop().unwrap_or_default());
        self.entries.len() - 1
    }

    /// Hands every entry whose mask overlaps `dirty` (the cells changed, as (word, bits)) to `out`, and forgets
    /// them; counts one change per changed cell that one of them read.
    pub fn flip(&mut self, dirty: &[(u32, u64)], out: &mut EntryReaders) {
        self.hit.clear();
        let mut changes = 0;
        for &(w, d) in dirty {
            if self.read.get(w as usize).is_none_or(|&r| r & d == 0) {
                continue;
            }
            let mut read = 0;
            for (g, &col) in self.cols.of(w).iter().enumerate() {
                let (hit, bits) = overlapping(&self.masks, g, col, (w, d));
                read |= bits;
                self.hit.extend(Members::over(&[hit]).map(|b| g * 64 + b));
            }
            changes += read.count_ones();
        }
        if self.hit.is_empty() {
            return;
        }
        let mut hit = std::mem::take(&mut self.hit);
        hit.sort_unstable_by(|a, b| b.cmp(a));
        hit.dedup();
        for &e in &hit {
            out.insert(self.entries[e]);
            self.remove(e);
        }
        out.changes += changes;
        self.hit = hit;
    }

    /// Hands every entry to `out` and forgets them all; counts one change per cell of the table that one of them
    /// read.
    pub fn flip_all(&mut self, out: &mut EntryReaders) {
        for &e in &self.entries {
            out.insert(e);
        }
        for (w, members) in self.cols.words() {
            let mut read = 0;
            for (g, &col) in members.iter().enumerate() {
                read |= overlapping(&self.masks, g, col, (w, u64::MAX)).1;
            }
            out.changes += read.count_ones();
        }
        self.entries.clear();
        for mut mask in self.masks.drain(..) {
            mask.clear();
            self.spare.push(mask);
        }
        self.cols.clear();
        self.read.fill(0);
        self.index.clear();
    }

    /// Puts the place `id` in the position of the earlier place of its slot, the `k`-th number of the sorted list of
    /// image entries and places: the earlier place's listing goes, and `id` starts with an empty mask. Its number
    /// takes the earlier one's in the list, whose order it keeps (a slot's places sort side by side, and one is
    /// listed). Its position.
    fn replace(&mut self, k: usize, id: PlaceId) -> usize {
        let (number, i) = &mut self.index.images[k];
        *number = PLACE | id.to_bits();
        let i = *i;
        for &(w, _) in &self.masks[i] {
            self.cols.remove(w, i);
        }
        self.masks[i].clear();
        self.entries[i] = EntryIndex::Place(id);
        i
    }

    #[expect(
        clippy::inline_always,
        reason = "s3_dma callgrind, gate profile: out of line (its callers `flip` and `forget`) it costs +21 k Ir per \
                  iteration over the inlined `flip`"
    )]
    #[inline(always)]
    fn remove(&mut self, i: usize) {
        let last = self.entries.len() - 1;
        for &(w, _) in &self.masks[i] {
            self.cols.remove(w, i);
        }
        if i != last {
            for &(w, _) in &self.masks[last] {
                self.cols.remove(w, last);
                self.cols.insert(w, i);
            }
        }
        self.index.remove(self.entries[i]);
        self.entries.swap_remove(i);
        let mut mask = self.masks.swap_remove(i);
        mask.clear();
        self.spare.push(mask);
        if i != last {
            self.index.insert(self.entries[i], i);
        }
    }

    /// Forgets `entry` if it is listed: it reads no cell of the table any more (a hold that ended).
    pub fn forget(&mut self, entry: EntryIndex) {
        if let Some(i) = self.index.get(entry) {
            self.remove(i);
        }
    }

    /// The number of entries listed now, for the tests of a bound.
    #[must_use]
    pub fn listed(&self) -> usize {
        self.entries.len()
    }

    /// The entries that read cell `id`.
    #[must_use]
    pub fn readers_of(&self, id: u32) -> EntryReaders {
        let mut out = EntryReaders::default();
        let (w, bit) = (id / 64, 1 << (id % 64));
        for (mask, &e) in self.masks.iter().zip(&self.entries) {
            if word_in(mask, w) & bit != 0 {
                out.insert(e);
            }
        }
        out
    }
}

/// The position of each entry of an [`EntryMasks`]: per-master entries and the holds kept as bits in a
/// dense table, pages, image entries and places ([`Other`]), and the holds past the bits, in sorted lists, so a table
/// holds only the image entries and places that read its cells (no allocation once warm).
#[derive(Clone, Debug, Default)]
struct Positions {
    dense: Vec<Option<usize>>,
    pages: Sorted,
    images: Sorted,
    holds: Sorted,
}

/// A sorted list of positions of [`Positions`], by the number of the entry (a page; an image entry or a place; a
/// hold past the bits).
type Sorted = Vec<(Other, usize)>;

/// Where [`Positions`] keeps the position of an entry.
#[derive(Clone, Copy)]
enum Key {
    /// A per-master entry or a hold kept as a bit: its index in the dense table.
    Dense(usize),
    /// A page entry or a run of them: the page's number or the run's key ([`PageEntries::key`]), in the sorted list of
    /// pages.
    Page(Other),
    /// An image entry or a place: its number ([`Other`]), in the sorted list of image entries and places.
    Image(Other),
    /// A hold past the bits: its listing's id, in the sorted list of holds.
    Hold(Other),
}

/// Where [`Positions`] keeps the position of a [`Key`], to change it.
enum Place<'a> {
    /// A per-master entry or a hold kept as a bit: its index in the dense table.
    Dense(usize),
    /// A page, an image entry, or a place: its sorted list and the number it is sorted by.
    Sorted(&'a mut Sorted, Other),
}

impl Positions {
    const fn key(entry: EntryIndex) -> Key {
        match entry {
            EntryIndex::Mastered(i) => Key::Dense(i.0 as usize),
            EntryIndex::Page(p) => Key::Page(p as Other),
            EntryIndex::Pages(run) => Key::Page(run.key()),
            EntryIndex::Image(id) => Key::Image(id as Other),
            EntryIndex::Selector(i) => Key::Image(SELECTOR | i as Other),
            EntryIndex::Place(id) => Key::Image(PLACE | id.to_bits()),
            EntryIndex::Hold(i) => Key::Dense(MASTERED_ENTRIES + i.0 as usize),
            EntryIndex::HoldOver(id) => Key::Hold(id as Other),
        }
    }

    /// Where the sorted list of image entries and places holds the place listed in the slot of `id`, whatever its
    /// generation, if one is.
    fn place_of_slot(&self, id: PlaceId) -> Option<usize> {
        let slot = slot_others(id);
        let k = self.images.partition_point(|&(n, _)| n < slot.start);
        let &(n, _) = self.images.get(k)?;
        slot.contains(&n).then_some(k)
    }

    /// Where the position of `key` lives: a dense key's index, or the sorted list of a page or an image entry with
    /// the number it is sorted by.
    fn place_mut(&mut self, key: Key) -> Place<'_> {
        match key {
            Key::Dense(d) => Place::Dense(d),
            Key::Page(p) => Place::Sorted(&mut self.pages, p),
            Key::Image(id) => Place::Sorted(&mut self.images, id),
            Key::Hold(id) => Place::Sorted(&mut self.holds, id),
        }
    }

    #[expect(
        clippy::inline_always,
        reason = "s3_dma callgrind, gate profile: with the holds kept as bits, out of line it costs +13 k Ir per \
                  iteration over the inlined `register_word`"
    )]
    #[inline(always)]
    fn get(&self, entry: EntryIndex) -> Option<usize> {
        let (list, k) = match Self::key(entry) {
            Key::Dense(d) => return self.dense.get(d).copied().flatten(),
            Key::Page(p) => (&self.pages, p),
            Key::Image(id) => (&self.images, id),
            Key::Hold(id) => (&self.holds, id),
        };
        let i = list.binary_search_by_key(&k, |&(k, _)| k).ok()?;
        Some(list[i].1)
    }

    fn insert(&mut self, entry: EntryIndex, at: usize) {
        match self.place_mut(Self::key(entry)) {
            Place::Dense(d) => {
                if self.dense.is_empty() {
                    self.dense = vec![None; MASTERED_ENTRIES + HOLD_BITS];
                }
                self.dense[d] = Some(at);
            }
            Place::Sorted(list, k) => match list.binary_search_by_key(&k, |&(k, _)| k) {
                Ok(i) => list[i].1 = at,
                Err(i) => list.insert(i, (k, at)),
            },
        }
    }

    /// Forgets `entry`, which is listed: an [`EntryMasks`] removes only its own entries.
    fn remove(&mut self, entry: EntryIndex) {
        match self.place_mut(Self::key(entry)) {
            Place::Dense(d) => self.dense[d] = None,
            Place::Sorted(list, k) => {
                let i = list.partition_point(|&(n, _)| n < k);
                list.remove(i);
            }
        }
    }

    fn clear(&mut self) {
        self.dense.fill(None);
        self.pages.clear();
        self.images.clear();
        self.holds.clear();
    }
}

#[cfg(test)]
#[path = "entries_tests.rs"]
mod tests;
