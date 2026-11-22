//! Guest memory arena and the flat page table (specs/architecture/jit-memory.md "Dynamic addresses", "Code-write detection").
//!
//! Two page tables of one entry per guest page ([`PAGE_SIZE`] bytes), one for loads and one for stores, in one
//! allocation (the store table follows the load table, [`STORE_TABLE_OFFSET`] bytes on). An entry is the page's
//! base, the host address of the page minus its guest address (both page aligned, so the low [`PAGE_BITS`] bits are
//! free), OR-ed with flag bits of its access kind. A page with host memory has [`PAGE_MAPPED`] in both tables; a
//! page with neither host memory nor an image mapping has base 0 and no flag, so its entry is all zero and the
//! tables start out as zeroed memory (nothing is written when they are built; the OS maps the pages at their first
//! touch). A load entry carries only load flags (`MAPPED`, `SLOW_ACCESS`, `NEXT_SLOW_LOAD`, `IMAGE`), a store entry
//! only store flags (`MAPPED`, `READONLY`, `CODE`, `SLOW_ACCESS`, `SLOW_STORE`, `NEXT_SLOW_STORE`, `IMAGE`). An access takes the fast path when the entry has `MAPPED` and none of the
//! flags of its [`slow_mask`]; generated code tests the low byte of the entry for exactly `MAPPED` (all the flags
//! fit in it, [`FAST_BYTE`]), one compare as a test of the mask would be, and the host address is
//! `addr + entry - MAPPED` for both kinds, the `- MAPPED` folded into the access's offset.
//!
//! No page-crossing test: an access of up to 4 bytes may run into the next page. That is correct where the
//! next page continues the host memory (same base, which every page of a region has) and has nothing an
//! access of the kind must see on the slow path. Everywhere else the page carries the kind's `NEXT_*` flag
//! ([`NEXT_SLOW_LOAD`], [`NEXT_SLOW_STORE`]), kept up to date whenever the next page's flags or base change,
//! so a fast-path access never reaches a byte of another page that its kind must not touch directly.
//!
//! A page a peripheral window covers can map to a register image ([`ImageMapping`], add-only like the regions):
//! its entries hold the mapping's index plus one above the flag bits, never [`PAGE_MAPPED`], so every fast path
//! and every Rust reader of host memory sees no host memory there. A page several windows share chains their
//! mappings: the entry names the first, and each names the next on that page. Each slot of a mapping has a kind
//! byte ([`KIND_LOAD`], [`KIND_STORE`], [`KIND_FORMULA`], and [`KIND_PLACED`] beside a formula whose count goes in
//! a field) that generated code tests at a constant address;
//! [`PAGE_IMAGE`], set in a kind's table while a mapping on the page has a word of that kind there (a formula is a
//! load kind), tells the slow path whether to look. The kinds are the view's ([`ViewKinds`]): the current view's
//! bytes are in each mapping, at the addresses generated code compiled under its key bakes, and a parked view's are
//! swapped in with it, one swap of a pointer per mapping.
//! A counter register's formula record lives in its mapping and the run times in the memory, both boxed, so the host
//! addresses generated code bakes for a formula load stay valid as long as the memory.
//!
//! One page table per view, one view per table key ([`TableKey`], memory-access.md "Places and `within`"): the
//! machine bits, the kinds, and `PAGE_IMAGE` are the key's, while the regions, the image mappings, and `CODE` hold in every view's table. The
//! frame points at the current view's table; a switch of the key swaps the tables' owners ([`GuestMemory::switch`]),
//! so it rewrites no entry, and the page test of generated code stays one load and one compare. A table is never
//! freed while the memory lives (an evicted key's goes to the next new key), so the entry addresses a block bakes
//! stay valid; the block runs only under its key.
//!
//! ```text
//!  frame.table ─► current view (key K): page table ─┐
//!  parked views by slot: (key, page table, kinds) ... ├─ regions, mappings, CODE: in every table
//!  switch(L): swap the current view with L's slot ────┘  machine bits, kinds, PAGE_IMAGE: per view
//! ```

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use sim_types::Size;
use sim_types::image::{
    ALLOW_FORMULA, ALLOW_LOAD, ALLOW_STORE, ALLOW_VIEW, FORMULA_WORDS, FormulaRecord, ImagePage,
    KIND_FORMULA, KIND_LOAD, KIND_PLACED, KIND_STORE, MappedLayout, PAGE_WORDS, RUN_TIMES,
    RunTimes, formula_value, run_time,
};

use super::buf::{Bounded, RawArray, RawBuf};
use super::entries::EntryTables;
use crate::env::ImageKind;
use crate::lower::info;

/// log2 of the guest page size, the one page size of the engine and the machine.
///
/// jit-memory.md "Dynamic addresses" states the measured choice. At least 8, so that every flag fits the low byte
/// of an entry, and at most 12, so that a host allocation unit (4 KiB) holds whole pages and every page's
/// host address is page aligned.
pub const PAGE_BITS: u32 = 12;
/// Guest page size in bytes.
pub(crate) const PAGE_SIZE: u32 = 1 << PAGE_BITS;
/// Number of page-table entries (32-bit address space).
pub(super) const PAGE_COUNT: usize = 1 << (32 - PAGE_BITS);
/// The page-table flags as bytes: each lies in the low byte of an entry, so every combination does too, and
/// generated code tests the whole entry with one byte compare. The `usize` flags below widen them.
mod byte {
    pub(super) const PAGE_MAPPED: u8 = 1;
    pub(super) const PAGE_READONLY: u8 = 2;
    pub(super) const PAGE_CODE: u8 = 4;
    pub(super) const PAGE_SLOW_ACCESS: u8 = 8;
    pub(super) const PAGE_SLOW_STORE: u8 = 16;
    pub(super) const NEXT_SLOW_LOAD: u8 = 32;
    pub(super) const NEXT_SLOW_STORE: u8 = 64;
    pub(super) const PAGE_IMAGE: u8 = 128;
}

/// The page has host memory (RAM, flash), in both tables; never cleared (regions are add-only). Without it (MMIO,
/// unmapped) every access takes the slow path. The one flag of a fast-path entry: the zero entry is a page
/// without host memory.
pub(crate) const PAGE_MAPPED: usize = byte::PAGE_MAPPED as usize;
/// Host memory that guest stores must not write directly (flash: stores go to the bus).
pub(crate) const PAGE_READONLY: usize = byte::PAGE_READONLY as usize;
/// The page holds translated code: stores take the slow path (code-write detection).
pub(crate) const PAGE_CODE: usize = byte::PAGE_CODE as usize;
/// Machine bit (machine-description.md "JIT view"): the machine must see every access to the page (a tap interested
/// in accesses, a dynamic layer): loads, stores and instruction fetches take the slow path.
pub(crate) const PAGE_SLOW_ACCESS: usize = byte::PAGE_SLOW_ACCESS as usize;
/// Machine bit: the machine must see the page's stores (a tap interested in stores only).
pub(crate) const PAGE_SLOW_STORE: usize = byte::PAGE_SLOW_STORE as usize;
/// A load running into the next page needs the slow path there (no host memory, [`PAGE_SLOW_ACCESS`],
/// another base, or the end of the address space).
pub(crate) const NEXT_SLOW_LOAD: usize = byte::NEXT_SLOW_LOAD as usize;
/// A store running into the next page needs the slow path there (as [`NEXT_SLOW_LOAD`], or flash, code or
/// [`PAGE_SLOW_STORE`]).
pub(crate) const NEXT_SLOW_STORE: usize = byte::NEXT_SLOW_STORE as usize;
/// A mapping on the page has a word whose kind the slow path serves for the table's kind (a load or a store kind):
/// only the slow path reads it, to skip the image on every other page. Never with [`PAGE_MAPPED`].
pub(crate) const PAGE_IMAGE: usize = byte::PAGE_IMAGE as usize;
/// The machine bits; the other flags are the JIT's own.
pub(crate) const MACHINE_BITS: usize = PAGE_SLOW_ACCESS | PAGE_SLOW_STORE;
/// The page's own flags that send a load to the slow path (besides a missing [`PAGE_MAPPED`]).
pub(crate) const OWN_SLOW_LOAD: usize = PAGE_SLOW_ACCESS;
/// The page's own flags that send a store to the slow path (besides a missing [`PAGE_MAPPED`]).
pub(crate) const OWN_SLOW_STORE: usize =
    PAGE_READONLY | PAGE_CODE | PAGE_SLOW_ACCESS | PAGE_SLOW_STORE;
/// All the flags a load entry can carry besides [`PAGE_MAPPED`]. Where they are clear and `MAPPED` is set, the entry
/// is the base plus `MAPPED`.
pub(crate) const SLOW_ON_LOAD: usize = OWN_SLOW_LOAD | NEXT_SLOW_LOAD;
/// All the flags a store entry can carry besides [`PAGE_MAPPED`]; the same holds for a fast store.
pub(crate) const SLOW_ON_STORE: usize = OWN_SLOW_STORE | NEXT_SLOW_STORE;
/// The low byte of a fast-path entry (no flag of [`SLOW_ON_LOAD`] or [`SLOW_ON_STORE`]): every flag lies in the low
/// byte (`byte`), so generated code tests the whole entry with one byte compare.
pub(crate) const FAST_BYTE: u8 = byte::PAGE_MAPPED;

/// The low byte of an entry of the table of `store` whose only flag besides [`PAGE_MAPPED`] is the kind's `NEXT_*`
/// flag: fast for an access that stays in the page (the edge check of generated code; an entry of the kind
/// carries no other kind's flags).
pub(crate) const fn next_only_byte(store: bool) -> u8 {
    let next = if store {
        byte::NEXT_SLOW_STORE
    } else {
        byte::NEXT_SLOW_LOAD
    };
    byte::PAGE_MAPPED | next
}

/// Byte offset of the store table from the load table (generated code addresses both through one pointer): the
/// size of the load table.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "2^20 entries of at most 8 bytes"
)]
pub(crate) const STORE_TABLE_OFFSET: i32 = (PAGE_COUNT * size_of::<usize>()) as i32;

/// Whether an access of `size` at `addr` runs into the next page.
const fn crosses(addr: u32, size: Size) -> bool {
    (addr & (PAGE_SIZE - 1)) + size.bits() / 8 > PAGE_SIZE
}

/// The page-table flags that send an access of `size` at `addr` (a store if `store`) to the slow path: the page's
/// own and, if the access runs into the next page, that page's `NEXT_*` flag. Generated code tests exactly these
/// for constant addresses (its generic lookup tests the same in two steps, the edge check off the fast path), and
/// so does the interpreter for every access (specs/architecture/execution.md "Interpreted and compiled blocks").
pub(crate) const fn slow_mask(addr: u32, size: Size, store: bool) -> usize {
    let (own, next) = if store {
        (OWN_SLOW_STORE, NEXT_SLOW_STORE)
    } else {
        (OWN_SLOW_LOAD, NEXT_SLOW_LOAD)
    };
    if crosses(addr, size) { own | next } else { own }
}

const FLAG_BITS: usize = PAGE_SIZE as usize - 1;
const PAGE_BYTES: usize = PAGE_SIZE as usize;
/// The host allocation unit of a region: 4 KiB, aligned to 4 KiB, whatever the page size; a region is a whole
/// number of units, indexed by the page. A unit of the page size would be padded to its alignment below 4 KiB, so
/// a region's pages would not be contiguous; a unit holds whole pages instead ([`PAGE_BITS`] is at most 12).
pub(super) const UNIT_BYTES: usize = 4096;

/// One host allocation unit. A region's units are a zeroed mapping ([`RawBuf::zeroed`]), so nothing fills them
/// when a region is added, and a unit the guest never touches costs no host memory.
#[derive(Clone, Copy, bytemuck::Zeroable)]
#[repr(C, align(4096))]
pub(super) struct Unit([u8; UNIT_BYTES]);

/// What backs a region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    /// Read/write memory (SRAM).
    Ram,
    /// Memory guest stores cannot write directly (flash); the host (loader) may write it.
    Rom,
}

/// The machine bits of a page (machine-description.md "JIT view"): what the machine must see of the accesses to it.
/// The page-table entry carries them next to the JIT's own flags (`CODE`, `READONLY`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageBits {
    /// Nothing: host-memory accesses stay on the fast path.
    Fast,
    /// Stores take the slow path into the machine (`SLOW_STORE`).
    SlowStore,
    /// Every access takes the slow path into the machine, instruction fetches included (`SLOW_ACCESS`).
    SlowAccess,
}

impl PageBits {
    /// The entry flags.
    const fn flags(self) -> usize {
        match self {
            Self::Fast => 0,
            Self::SlowStore => PAGE_SLOW_STORE,
            Self::SlowAccess => PAGE_SLOW_ACCESS,
        }
    }

    /// The machine bits of page-table entry `e`.
    const fn of(e: usize) -> Self {
        if e & PAGE_SLOW_ACCESS != 0 {
            Self::SlowAccess
        } else if e & PAGE_SLOW_STORE != 0 {
            Self::SlowStore
        } else {
            Self::Fast
        }
    }
}

/// The key of a view of the CPU's (memory-access.md "Places and `within`"): it names a table key of the CPU's, the
/// tuple of its ports' current keys.
///
/// The machine names the keys, and a view goes when a port loses a key its tuple holds. The engine keeps one view per
/// key: its page table, its blocks, and the entry cells they chain through. A block compiled under one key runs only
/// under that key, since its loads at constant addresses read that key's page table.
///
/// The default is [`TableKey::UNSELECTED`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TableKey(u32);

impl TableKey {
    /// The key of a master port without a selector, the view an engine starts with.
    pub const UNSELECTED: Self = Self(0);
}

impl From<u32> for TableKey {
    fn from(raw: u32) -> Self {
        Self(raw)
    }
}

/// What a switch of the current view did ([`GuestMemory::switch`]): the slot of the parked views the
/// switched-out view went to and the switched-in view came from, and whether the switched-in view is fresh (its key
/// had no view), so the cache's and the entry cells' parts of that slot start over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Swap {
    pub(crate) slot: usize,
    pub(crate) fresh: bool,
}

/// Where the view of a key is ([`GuestMemory::view_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewAt {
    /// The current view.
    Current,
    /// The parked view in this slot.
    Parked(usize),
}

/// The entries of a page table: the load table, then the store table (module documentation).
type Entries = RawArray<usize, { 33 - PAGE_BITS }>;

/// One view's page table (module documentation).
struct PageTable {
    entries: Entries,
    /// The entries written so far: a test counts what a switch writes.
    #[cfg(test)]
    writes: usize,
}

impl PageTable {
    /// A table of zero entries (every page slow, nothing written: the OS maps the pages at their first touch).
    fn zeroed() -> Self {
        Self {
            entries: RawArray::zeroed(),
            #[cfg(test)]
            writes: 0,
        }
    }

    #[inline]
    fn get(&self, i: Bounded<{ 33 - PAGE_BITS }>) -> usize {
        self.entries.get(i)
    }

    #[inline]
    fn set(&mut self, i: Bounded<{ 33 - PAGE_BITS }>, e: usize) {
        #[cfg(test)]
        #[expect(
            clippy::semicolon_outside_block,
            reason = "a `cfg` takes a block here, and the block's statement keeps its semicolon"
        )]
        {
            self.writes += 1;
        }
        self.entries.set(i, e);
    }

    #[inline]
    fn as_ptr(&self) -> *mut usize {
        self.entries.as_ptr()
    }

    /// Replaces the flags `mask` of page `page` in the table of `store` by `value` and updates the previous page.
    fn set_flags(&mut self, page: usize, store: bool, mask: usize, value: usize) {
        let i = slot(page, store);
        let e = self.get(i);
        self.set(i, e & !mask | value);
        self.update_previous(page, store);
    }

    /// Recomputes the `NEXT_*` flag of page `page` in the table of `store` from the entry of the page after it.
    fn update_next(&mut self, page: usize, store: bool) {
        let e = self.get(slot(page, store));
        let next = (page + 1 < PAGE_COUNT).then(|| self.get(slot(page + 1, store)));
        let kept = e & !(NEXT_SLOW_LOAD | NEXT_SLOW_STORE);
        self.set(slot(page, store), kept | next_flag(e, next, store));
    }

    /// Recomputes the `NEXT_*` flag of the page before `page` in the table of `store` (whose flags or base
    /// changed). Page 0 has no previous page: the last page of the address space always has the flags
    /// (wrap-around).
    fn update_previous(&mut self, page: usize, store: bool) {
        if let Some(prev) = page.checked_sub(1) {
            self.update_next(prev, store);
        }
    }

    /// Starts this table over as a fresh view of the memory of `from` (this table itself for `None`): every entry
    /// of `from` with every page of host memory slow ([`started`]). Writes only the entries that differ, so a
    /// zeroed table maps only the pages of the entries it gets.
    fn start_from(&mut self, from: Option<&Self>) {
        for i in 0..Entries::LEN {
            let at = Bounded::masked(i);
            let e = from.map_or_else(|| self.get(at), |from| from.get(at));
            let started = started(e, i >= PAGE_COUNT);
            if self.get(at) != started {
                self.set(at, started);
            }
        }
    }
}

/// The entry of a fresh view for entry `e` of the table of `store`: a page of host memory is slow for every access
/// ([`PAGE_SLOW_ACCESS`]) until the machine says otherwise, as a CPU's page view starts (machine-description.md "JIT
/// view"), and so carries its kind's `NEXT_*` flag, since the page after it is slow too or has no host memory. Every
/// other entry stays, without [`PAGE_IMAGE`]: a fresh view's kinds are clear.
const fn started(e: usize, store: bool) -> usize {
    if e & PAGE_MAPPED == 0 {
        return e & !PAGE_IMAGE;
    }
    let next = if store {
        NEXT_SLOW_STORE
    } else {
        NEXT_SLOW_LOAD
    };
    e & !PAGE_SLOW_STORE | PAGE_SLOW_ACCESS | next
}

/// A view parked while another key's is current ([`GuestMemory::switch`]).
struct View {
    /// Its key; `None` for a view whose key was evicted, which the next new key takes.
    key: Option<TableKey>,
    table: PageTable,
    kinds: ViewKinds,
}

/// Why a region could not be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MapError {
    /// Base or size is not a multiple of 4 KiB (the host allocation unit), or the size is zero.
    #[error("region base and size must be non-zero multiples of 4 KiB")]
    Unaligned,
    /// The region leaves the 32-bit address space.
    #[error("region leaves the 32-bit address space")]
    Wraps,
    /// The region overlaps an existing region.
    #[error("region overlaps an existing region")]
    Overlap,
}

struct Region {
    base: u32,
    size: u32,
    kind: RegionKind,
    /// The region's host memory, which the page table points into (owned here; `size` bytes in whole units).
    pages: RawBuf<Unit>,
}

/// A region of guest memory and its host memory, which every region has: what a snapshot saves and restores. Made
/// only by [`GuestMemory::host_regions`], so its bytes are there to read.
pub struct HostRegion<'a>(&'a Region);

impl fmt::Debug for HostRegion<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostRegion")
            .field("base", &self.0.base)
            .field("size", &self.0.size)
            .finish_non_exhaustive()
    }
}

impl HostRegion<'_> {
    /// The guest address of the region's first byte.
    #[must_use]
    pub const fn base(&self) -> u32 {
        self.0.base
    }

    /// The region's size in bytes.
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.0.size
    }

    /// A copy of the region's bytes.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        // SAFETY: the units hold the region's `size` initialized bytes (`size / UNIT_BYTES` units) and live as long
        // as the region; the borrow of the `GuestMemory` excludes writes (generated code runs only under `&mut`).
        unsafe {
            std::slice::from_raw_parts(self.0.pages.as_ptr().cast::<u8>(), self.0.size as usize)
        }
        .to_vec()
    }
}

impl Region {
    #[cfg(test)]
    fn contains(&self, addr: u32, len: u32) -> bool {
        addr.checked_sub(self.base)
            .is_some_and(|off| u64::from(off) + u64::from(len) <= u64::from(self.size))
    }
}

/// The index of an image mapping of a [`GuestMemory`] ([`Engine::add_image`](crate::Engine::add_image) gives it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MappingId(u32);

impl MappingId {
    /// The mapping's index, in the order the mappings were added.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// The mapping of a page-table entry without host memory: the index above its flag bits, less one.
#[expect(
    clippy::cast_possible_truncation,
    reason = "an entry holds a mapping index that came from a `u32`"
)]
fn first_mapping(e: usize) -> Option<MappingId> {
    let index = (e & PAGE_MAPPED == 0).then_some(e >> PAGE_BITS)?;
    index.checked_sub(1).map(|i| MappingId(i as u32))
}

/// A slot of a mapping that the slow path served: the mapping, the slot, and what served it (a register's
/// stored word, its view slot, its counter formula, or a store).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageSlot {
    pub(crate) mapping: MappingId,
    pub(crate) slot: u16,
    pub(crate) kind: ImageKind,
}

/// What a constant-address word access on an image page bakes ([`GuestMemory::image_target`]): the host address
/// of the slot it reaches, the host address of the slot's kind byte, the register's store mask, and for a load of a
/// counter register the host addresses of its formula record and of the run times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageTarget {
    pub(crate) host: usize,
    pub(crate) kind: usize,
    pub(crate) mask: u32,
    pub(crate) formula: Option<FormulaTarget>,
}

/// The host addresses a constant-address load of a counter register computes its formula from: its record
/// ([`FORMULA_WORDS`] words) and the run times ([`RUN_TIMES`] words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FormulaTarget {
    pub(crate) record: usize,
    pub(crate) times: usize,
}

/// A counter formula record ([`formula_value`]): relaxed atomics, which the machine writes between two accesses
/// (generated code is not running then) and generated code reads at a baked host address.
type Record = [AtomicU64; FORMULA_WORDS];

/// The words of `record` of a slot whose kind byte says [`KIND_PLACED`]: all of them.
fn placed_words(record: &Record) -> [u64; FORMULA_WORDS] {
    std::array::from_fn(|k| record[k].load(Ordering::Relaxed))
}

/// The words of `record` of a slot whose kind byte says [`KIND_FORMULA`] alone: its count's (the first eight) as the
/// whole register's record, without a read of its place.
fn whole_words(record: &Record) -> [u64; FORMULA_WORDS] {
    let word = |k: usize| record[k].load(Ordering::Relaxed);
    let [first, period, kbase, s0, len, v0, base2, neg] = std::array::from_fn(word);
    [
        first,
        period,
        kbase,
        s0,
        len,
        v0,
        base2,
        neg,
        0,
        u64::from(u32::MAX),
        0,
    ]
}

/// One page of a mapping: how many of its slots on the page have a load kind and a store kind in the current view
/// (a parked view's are in its [`ViewKinds`]), and the next mapping on the page (several windows on one page).
#[derive(Clone, Copy, Debug, Default)]
struct MappedPage {
    counts: [u32; 2],
    next: Option<MappingId>,
}

/// The kinds of a parked view: per mapping, its kind bytes and, per page of the mapping's words, how many of its
/// slots there have a load kind and a store kind. The current view's are in the mappings ([`ImageMapping::kinds`],
/// [`MappedPage::counts`]), so the slow path's kind test is one load and a block bakes their addresses; a switch swaps
/// a parked view's into the mappings ([`GuestMemory::switch`]): one pointer per mapping, and the counts of its few
/// pages. One flat array per view instead costs the slow path a shift and a mask per load (`p1_uart_tx` +3.1 %, spike
/// SP4-PRIV).
struct ViewKinds {
    /// Per mapping: the kind bytes.
    kinds: Vec<RawArray<u8, 16>>,
    /// Per mapping, per page of its words: the counts.
    counts: Vec<Box<[[u32; 2]]>>,
}

impl ViewKinds {
    /// No mapping.
    const fn new() -> Self {
        Self {
            kinds: Vec::new(),
            counts: Vec::new(),
        }
    }

    /// The kinds of one mapping more, of `pages` pages, every kind clear.
    fn push(&mut self, pages: usize) {
        self.kinds.push(RawArray::zeroed());
        self.counts.push(vec![[0; 2]; pages].into_boxed_slice());
    }

    /// Every kind of the mappings `mappings` clear, as a fresh view's.
    fn clear(&mut self, mappings: &[ImageMapping]) {
        *self = Self::new();
        for m in mappings {
            self.push(m.pages.len());
        }
    }

    /// Swaps these kinds with the current view's in `mappings`.
    fn swap(&mut self, mappings: &mut [ImageMapping]) {
        for ((m, kinds), counts) in mappings
            .iter_mut()
            .zip(&mut self.kinds)
            .zip(&mut self.counts)
        {
            std::mem::swap(&mut m.kinds, kinds);
            for (page, count) in m.pages.iter_mut().zip(counts.iter_mut()) {
                std::mem::swap(&mut page.counts, count);
            }
        }
    }
}

/// A register block's image mapped at a window site (add-only, like a region): its clone of the image keeps the
/// words alive for the host addresses generated code bakes. Every slot its tables hold lies inside the image.
struct ImageMapping {
    /// The guest address of the window.
    base: u32,
    image: Arc<[ImagePage]>,
    layout: MappedLayout,
    /// Per word of the extent: the slot a word load there reads; `None` for a word without a register (or whose
    /// slots do not fit the image).
    loads: Box<[Option<u16>]>,
    /// Per register: its word of the extent (where the guest sees its view slot), `None` for a register at no word
    /// of the layout.
    words: Box<[Option<u16>]>,
    /// Per slot: the current view's kind byte (`KIND_*`), which generated code compiled under the view's key reads
    /// at a baked host address. One byte for every `u16` slot, 64 KiB of address space per mapping: every slot
    /// indexes it without a check (`Bounded::of_u16`), and its zeroed mapping commits only the pages whose bytes are
    /// written. A parked view's are in its [`ViewKinds`], swapped in with it.
    kinds: RawArray<u8, 16>,
    /// Per register: its formula record, `None` for a register whose allowance permits no formula.
    formula_of: Box<[Option<usize>]>,
    /// The formula records, one per register whose allowance permits a formula, at host addresses generated code
    /// bakes (a boxed slice never moves).
    records: Box<[Record]>,
    /// The guest page of the window's first word.
    first: usize,
    /// The pages of the window's words, from `first`.
    pages: Box<[MappedPage]>,
}

impl ImageMapping {
    /// The mapping of `image` laid out as `layout` at guest address `base`, every kind clear.
    fn new(base: u32, image: Arc<[ImagePage]>, layout: MappedLayout) -> Self {
        let block = layout.block();
        let slots = image.len() * PAGE_WORDS;
        let load = |word: u16| {
            let slot = layout.load_slot(word)?;
            (usize::from(slot.max(word)) < slots).then_some(slot)
        };
        let loads: Box<[Option<u16>]> = (0..block.extent_words()).map(load).collect();
        let mut words = vec![None; block.registers()].into_boxed_slice();
        for word in 0..block.extent_words() {
            if let Some(index) = block.register(usize::from(word))
                && let Some(at) = words.get_mut(index)
            {
                *at = Some(word);
            }
        }
        let end = u64::from(base) + 4 * u64::from(block.extent_words());
        let first = page_of(base);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a page index of the 32-bit address space"
        )]
        let count = (end.div_ceil(u64::from(PAGE_SIZE)) as usize).saturating_sub(first);
        let (formula_of, records) = formula_records(&layout);
        Self {
            base,
            image,
            layout,
            loads,
            words,
            kinds: RawArray::zeroed(),
            formula_of,
            records,
            first,
            pages: vec![MappedPage::default(); count].into_boxed_slice(),
        }
    }

    /// The word of the extent a word access at `addr` reaches and the slot a word load there reads, if it has a
    /// register. The word stays the index of the load table, as `GuestMemory::mapped` tests one per mapping on a
    /// page's chain; an access that needs it as a slot converts it.
    fn word(&self, addr: u32) -> Option<MappedWord> {
        let word = (addr.wrapping_sub(self.base) >> 2) as usize;
        let load = (*self.loads.get(word)?)?;
        Some(MappedWord { word, load })
    }

    /// The guest word whose page counts slot `slot`: the slot's word, or the word of the register whose view slot
    /// it is; `None` for a slot no mapped word reaches.
    fn word_of(&self, slot: u16) -> Option<u16> {
        let word = match slot.checked_sub(self.layout.block().extent_words()) {
            None => slot,
            Some(index) => (*self.words.get(usize::from(index))?)?,
        };
        let mapped = self
            .loads
            .get(usize::from(word))
            .is_some_and(Option::is_some);
        mapped.then_some(word)
    }

    /// The kind bits slot `slot` of mapped word `word` can hold: the load kinds if a word load of `word` reads the
    /// slot (its load slot), the store kind if a word store writes it (the stored word).
    fn serves(&self, slot: u16, word: u16) -> u8 {
        let load = if self.loads[usize::from(word)] == Some(slot) {
            KIND_LOAD | KIND_FORMULA | KIND_PLACED
        } else {
            0
        };
        let store = if slot == word { KIND_STORE } else { 0 };
        load | store
    }

    /// The allowance of the register at mapped word `word`.
    fn allowance(&self, word: usize) -> u8 {
        let index = self.layout.block().register(word);
        index.map_or(0, |i| self.layout.allowance(i))
    }

    /// The store mask of the register at mapped word `word`.
    fn mask(&self, word: usize) -> u32 {
        let block = self.layout.block();
        block.register(word).map_or(0, |i| block.mask(i))
    }

    /// The kind byte of slot `slot`.
    #[inline]
    fn kind(&self, slot: u16) -> u8 {
        self.kinds.get(Bounded::of_u16(slot))
    }

    /// The word at slot `slot` (a slot of the mapping's tables: inside the image).
    #[inline]
    fn get(&self, slot: u16) -> u32 {
        let s = usize::from(slot);
        self.image[s / PAGE_WORDS].word(s)
    }

    /// Sets the word at slot `slot` (a slot of the mapping's tables: inside the image).
    fn set(&self, slot: u16, value: u32) {
        let s = usize::from(slot);
        self.image[s / PAGE_WORDS].set_word(s, value);
    }

    /// Host address of the word at slot `slot`: the image's pages are one allocation of `repr(C)` pages of
    /// words.
    fn word_address(&self, slot: u16) -> usize {
        let words = Arc::as_ptr(&self.image).cast::<AtomicU32>();
        words.wrapping_add(usize::from(slot)) as usize
    }

    /// Host address of the kind byte of slot `slot`.
    fn kind_address(&self, slot: u16) -> usize {
        self.kinds.as_ptr().wrapping_add(usize::from(slot)) as usize
    }

    /// The mapping's page `page` (a page of its words).
    fn page(&self, page: usize) -> &MappedPage {
        &self.pages[page - self.first]
    }

    /// The formula record of register `index`, if its allowance permits a formula.
    fn record_of(&self, index: usize) -> Option<&Record> {
        let r = (*self.formula_of.get(index)?)?;
        self.records.get(r)
    }

    /// The formula record of the register whose view slot is `slot`, if it has one.
    fn record(&self, slot: u16) -> Option<&Record> {
        let index = usize::from(slot).checked_sub(self.loads.len());
        index.and_then(|index| self.record_of(index))
    }
}

/// A word of a mapping's extent with a register ([`ImageMapping::word`]): its index in the load table, and the slot
/// a word load there reads.
#[derive(Clone, Copy, Debug)]
struct MappedWord {
    word: usize,
    load: u16,
}

/// Up to the last register of `layout` whose allowance permits a formula, per register its formula record (`None`
/// for a register without), and the records, all zero; a layout without such a register allocates nothing (the
/// image sizes of a board's build, `s4_startup`).
fn formula_records(layout: &MappedLayout) -> (Box<[Option<usize>]>, Box<[Record]>) {
    let formula = |index: usize| layout.allowance(index) & ALLOW_FORMULA != 0;
    let Some(last) = (0..layout.block().registers()).rposition(formula) else {
        return (Box::default(), Box::default());
    };
    let mut count = 0;
    let formula_of = (0..=last)
        .map(|index| {
            let record = formula(index).then_some(count);
            count += usize::from(record.is_some());
            record
        })
        .collect();
    let records = (0..count).map(|_| Record::default()).collect();
    (formula_of, records)
}

/// Host allocations for the guest's RAM and flash regions plus the page tables (load and store) that map them.
///
/// Regions are add-only: their host memory lives as long as the `GuestMemory`, so host pointers handed to
/// generated code never dangle. So are image mappings, which hold their own clone of each image.
pub struct GuestMemory {
    /// The page table of the current view, the one of the key [`GuestMemory::key`]: the frame points at it.
    table: PageTable,
    /// The key of the current view.
    key: TableKey,
    /// The views parked while another key's is current, by slot ([`GuestMemory::switch`]).
    views: Vec<View>,
    regions: Vec<Region>,
    /// The image mappings, in the order they were added (module documentation).
    mappings: Vec<ImageMapping>,
    /// The run times ([`RUN_TIMES`]: `ok`, the run's first cycle plus its budget, the cycle times) that counter
    /// formulas compute an access's instant from, written before each run; generated code reads them at a baked
    /// host address (a box never moves).
    times: Box<[AtomicU64; RUN_TIMES]>,
    /// Target of [`GuestMemory::alias_page_to_scratch`].
    #[cfg(test)]
    scratch: RawBuf<Unit>,
}

impl fmt::Debug for GuestMemory {
    /// The regions as (base, size, kind); the page tables and the host pages are left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let regions: Vec<_> = self
            .regions
            .iter()
            .map(|r| (r.base, r.size, r.kind))
            .collect();
        f.debug_struct("GuestMemory")
            .field("regions", &regions)
            .finish_non_exhaustive()
    }
}

/// Page-table index of `addr`.
const fn page_of(addr: u32) -> usize {
    (addr >> PAGE_BITS) as usize
}

/// Index of page `page` in the combined table, in the store table if `store`.
const fn slot(page: usize, store: bool) -> Bounded<{ 33 - PAGE_BITS }> {
    Bounded::masked(if store { PAGE_COUNT + page } else { page })
}

/// Whether page-table entry `e` lets an access whose slow-path flags are `mask` take the fast path: the page has
/// host memory ([`PAGE_MAPPED`]) and none of the flags of `mask`. The test of every Rust reader; generated code
/// tests the same ([`FAST_BYTE`] for the whole mask of a kind).
pub(super) const fn passes(e: usize, mask: usize) -> bool {
    e & (mask | PAGE_MAPPED) == PAGE_MAPPED
}

/// Base of page-table entry `e` (host minus guest address of the page; 0 without host memory).
const fn base(e: usize) -> usize {
    e & !FLAG_BITS
}

/// The `NEXT_*` flag of a page with entry `e` in the table of `store` whose next page has entry `next` in the
/// same table (`None`: the page is the last one of the address space, where guest addresses wrap but host
/// addresses do not): set if an access of the kind running into the next page needs the slow path there, i.e.
/// the next page has another base, no host memory or an own flag of the kind. A page without host memory has
/// none (every access to it is slow anyway).
pub(super) const fn next_flag(e: usize, next: Option<usize>, store: bool) -> usize {
    let (own, flag) = if store {
        (OWN_SLOW_STORE, NEXT_SLOW_STORE)
    } else {
        (OWN_SLOW_LOAD, NEXT_SLOW_LOAD)
    };
    if !passes(e, 0) {
        return 0;
    }
    match next {
        Some(n) if base(n) == base(e) && passes(n, own) => 0,
        _ => flag,
    }
}

/// The per-page pieces `(guest address, length)` of `addr .. addr + len` (addresses wrap at 4 GiB).
fn pieces(addr: u32, len: usize) -> impl Iterator<Item = (u32, usize)> {
    let mut done = 0;
    std::iter::from_fn(move || {
        (done < len).then(|| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "guest addresses wrap at 4 GiB"
            )]
            let a = addr.wrapping_add(done as u32);
            let n = ((PAGE_SIZE - (a & (PAGE_SIZE - 1))) as usize).min(len - done);
            done += n;
            (a, n)
        })
    })
}

impl GuestMemory {
    /// An empty map: every page is slow (no host memory, zero entries).
    #[must_use]
    pub(super) fn new() -> Self {
        Self {
            table: PageTable::zeroed(),
            key: TableKey::UNSELECTED,
            views: Vec::new(),
            regions: Vec::new(),
            mappings: Vec::new(),
            times: Box::default(),
            #[cfg(test)]
            scratch: RawBuf::zeroed(1),
        }
    }

    /// Adds a zero-filled region at `base` of `size` bytes.
    ///
    /// # Errors
    /// Unaligned or empty, wrapping, or overlapping regions.
    pub(super) fn add_region(
        &mut self,
        base: u32,
        size: u32,
        kind: RegionKind,
    ) -> Result<(), MapError> {
        if size == 0 || (base as usize | size as usize) & (UNIT_BYTES - 1) != 0 {
            return Err(MapError::Unaligned);
        }
        if base.checked_add(size - 1).is_none() {
            return Err(MapError::Wraps);
        }
        let last = base + (size - 1);
        if self
            .regions
            .iter()
            .any(|r| base <= r.base + (r.size - 1) && r.base <= last)
        {
            return Err(MapError::Overlap);
        }
        let count = (size >> PAGE_BITS) as usize;
        let pages = RawBuf::zeroed(size as usize / UNIT_BYTES);
        let store_flags = match kind {
            RegionKind::Ram => 0,
            RegionKind::Rom => PAGE_READONLY,
        };
        let entry = (pages.as_ptr() as usize).wrapping_sub(base as usize) | PAGE_MAPPED;
        let first = page_of(base);
        self.each_table(|table| {
            for page in first..first + count {
                // The flags of an unmapped page survive its mapping: translated code that spans into it (a block
                // cut by the failed fetch) keeps `PAGE_CODE`, the machine keeps its bits.
                let (load, store) = (slot(page, false), slot(page, true));
                let kept_load = table.get(load) & PAGE_SLOW_ACCESS;
                let kept_store = table.get(store) & (PAGE_CODE | MACHINE_BITS);
                table.set(load, entry | kept_load);
                table.set(store, entry | store_flags | kept_store);
            }
            for page in first.saturating_sub(1)..first + count {
                table.update_next(page, false);
                table.update_next(page, true);
            }
        });
        self.regions.push(Region {
            base,
            size,
            kind,
            pages,
        });
        Ok(())
    }

    /// Maps the register image `image`, laid out as `layout`, at the window at guest address `base`: on each page
    /// of the window's words without host memory, the first mapping goes into both entries and a later one onto
    /// the end of the page's chain. Every kind starts clear, so every access still takes the call path.
    pub(super) fn add_image(
        &mut self,
        base: u32,
        image: Arc<[ImagePage]>,
        layout: MappedLayout,
    ) -> MappingId {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a mapping per window site, far below `u32::MAX`"
        )]
        let id = MappingId(self.mappings.len() as u32);
        let mapping = ImageMapping::new(base, image, layout);
        let pages = mapping.first..mapping.first + mapping.pages.len();
        for view in &mut self.views {
            view.kinds.push(mapping.pages.len());
        }
        self.mappings.push(mapping);
        for page in pages {
            self.map_page(page, id);
        }
        id
    }

    /// Maps page `page` to mapping `id`: into its entries if it has no mapping yet, at the end of its chain if it
    /// has one; not at all if it has host memory.
    fn map_page(&mut self, page: usize, id: MappingId) {
        let load = self.table.get(slot(page, false));
        if load & PAGE_MAPPED != 0 {
            return;
        }
        if let Some(first) = first_mapping(load) {
            let last = self.chain(page, first).last().unwrap_or(first);
            let at = &mut self.mappings[last.index()];
            at.pages[page - at.first].next = Some(id);
            return;
        }
        self.each_table(|table| {
            for store in [false, true] {
                let i = slot(page, store);
                let e = table.get(i);
                table.set(i, e & FLAG_BITS | (id.index() + 1) << PAGE_BITS);
            }
        });
    }

    /// Runs `f` on the page table of every view with a key: the current one, then the parked ones. What the regions,
    /// the image mappings, and the translated code say of a page holds in each (a view whose key was evicted starts
    /// over from the current one when a key takes it, [`PageTable::start_from`]). A closure, so that the current
    /// table's work inlines as it did with one table (`s4_startup` callgrind: an iterator over the tables cost
    /// 19 k Ir/iter in `set_code` and `add_region`).
    #[inline]
    fn each_table(&mut self, mut f: impl FnMut(&mut PageTable)) {
        f(&mut self.table);
        for view in &mut self.views {
            if view.key.is_some() {
                f(&mut view.table);
            }
        }
    }

    /// The key of the current view.
    #[must_use]
    pub(crate) const fn key(&self) -> TableKey {
        self.key
    }

    /// Where the view of `key` is; `None` for a key without a view (never seen, or evicted), which has no page
    /// table, no live block, and no entry cell.
    pub(super) fn view_of(&self, key: TableKey) -> Option<ViewAt> {
        if key == self.key {
            return Some(ViewAt::Current);
        }
        let slot = self.views.iter().position(|v| v.key == Some(key))?;
        Some(ViewAt::Parked(slot))
    }

    /// Makes the view of `key` the current one by a swap of the page tables and of the kinds, which rewrites no entry
    /// and no kind byte: the current view is parked in the slot the view of `key` comes from. A key without a view
    /// gets a fresh one ([`PageTable::start_from`] the current one, every kind clear) in the slot of an evicted key's
    /// view, or in a new slot. `None` where `key` is current already. The caller points the frame at the new current
    /// table.
    pub(super) fn switch(&mut self, key: TableKey) -> Option<Swap> {
        let (slot, fresh) = match self.view_of(key) {
            Some(ViewAt::Current) => return None,
            Some(ViewAt::Parked(slot)) => (slot, false),
            None => (self.free_slot(), true),
        };
        let view = &mut self.views[slot];
        if fresh {
            view.table.start_from(Some(&self.table));
            view.kinds.clear(&self.mappings);
        }
        std::mem::swap(&mut self.table, &mut view.table);
        view.kinds.swap(&mut self.mappings);
        view.key = Some(std::mem::replace(&mut self.key, key));
        Some(Swap { slot, fresh })
    }

    /// The slot of a view whose key was evicted, or a new slot of a zeroed table.
    fn free_slot(&mut self) -> usize {
        if let Some(slot) = self.views.iter().position(|v| v.key.is_none()) {
            return slot;
        }
        self.views.push(View {
            key: None,
            table: PageTable::zeroed(),
            kinds: ViewKinds::new(),
        });
        self.views.len() - 1
    }

    /// The view of `key` goes: a parked one frees its slot for the next new key; the current one starts over in
    /// place ([`PageTable::start_from`] itself), its kinds clear. A key without a view has nothing to drop. The
    /// caller invalidates the key's blocks.
    pub(super) fn evict(&mut self, key: TableKey) {
        match self.view_of(key) {
            Some(ViewAt::Current) => {
                self.table.start_from(None);
                let mut cleared = ViewKinds::new();
                cleared.clear(&self.mappings);
                cleared.swap(&mut self.mappings);
            }
            Some(ViewAt::Parked(slot)) => self.views[slot].key = None,
            None => {}
        }
    }

    /// The mappings on page `page`, from its first one `first` along the page's chain.
    fn chain(&self, page: usize, first: MappingId) -> impl Iterator<Item = MappingId> + '_ {
        std::iter::successors(Some(first), move |m| {
            self.mappings[m.index()].page(page).next
        })
    }

    /// The mapping and word a word access at `addr` reaches on a page with entry `e`: the first mapping on the
    /// page's chain with a register there.
    #[inline]
    fn mapped(&self, e: usize, addr: u32) -> Option<(MappingId, MappedWord)> {
        let first = first_mapping(e)?;
        let page = page_of(addr);
        self.chain(page, first)
            .find_map(|m| Some((m, self.mappings[m.index()].word(addr)?)))
    }

    /// The slow path's image test of a load at `addr` with the slow path's `info` word (its size, whether generated
    /// code decided, [`info::IMAGE_DECIDED`]) and the run's `budget` left at the access's block, whose page has
    /// load-table entry `e`: the word of the slot a word load there reads, if its kind byte says [`KIND_LOAD`], or
    /// the value of its counter formula if it says [`KIND_FORMULA`] and the run has run times. Only on a page with
    /// [`PAGE_IMAGE`] in the load table and no machine bit of loads, and unless generated code decided (tested the
    /// kind byte already); the page test is inline, so every other slow load pays only it.
    #[expect(
        clippy::inline_always,
        reason = "p1_uart_tx callgrind, gate profile: with `#[inline]` LLVM keeps the image test out of the load \
                  trampoline (image_load 692 929 Ir/iter, P1 +9.0 % over the tree without images); inlined behind \
                  the handler's one page test, P1 +0.6 %"
    )]
    #[inline(always)]
    pub(crate) fn image_load(
        &self,
        e: usize,
        addr: u32,
        (info, budget): (u64, i64),
    ) -> Option<(u32, ImageSlot)> {
        if e & PAGE_IMAGE == 0 {
            return None;
        }
        self.serve_load(e, addr, (info, budget))
    }

    /// [`GuestMemory::image_load`] on a page with an image word of loads: a load kind serves the slot's word after
    /// one test of the kind byte; a formula computes the access's cycle (`budget` + the instruction's `rest`) out of
    /// line ([`GuestMemory::formula_served`]). The size and the decision come from `info`, so that every argument
    /// is in a register (`p1_uart_tx` callgrind, gate profile: with two more on the stack and kept live, 6 Ir more per
    /// served load, P1 +3.6 %).
    fn serve_load(
        &self,
        e: usize,
        addr: u32,
        (info, budget): (u64, i64),
    ) -> Option<(u32, ImageSlot)> {
        let sub_word = info::size(info) != Size::Word || addr & 3 != 0;
        if info::image_decided(info) || e & PAGE_SLOW_ACCESS != 0 || sub_word {
            return None;
        }
        let (id, word) = self.mapped(e, addr)?;
        let mapping = &self.mappings[id.index()];
        let slot = word.load;
        let kind = mapping.kind(slot);
        if kind & KIND_LOAD != 0 {
            let kind = if usize::from(slot) == word.word {
                ImageKind::Load
            } else {
                ImageKind::View
            };
            let served = ImageSlot {
                mapping: id,
                slot,
                kind,
            };
            return Some((mapping.get(slot), served));
        }
        if kind & KIND_FORMULA == 0 {
            return None;
        }
        let left = (budget + info::rest(info).cast_signed()).cast_unsigned();
        if kind & KIND_PLACED != 0 {
            return self.placed_formula_served(id, slot, left);
        }
        self.formula_served(id, slot, left)
    }

    /// The value of the counter formula of slot `slot` of mapping `id` at the access `left` cycles before the run's
    /// budget ends, from the run times, and the slot it served; `None` in a run without them (a step) or for a slot
    /// without a record, or whose words form none (a slot gets `KIND_FORMULA` only with its record,
    /// [`GuestMemory::set_formula`]). Out of line, so the image test of every other slow-path load stays small
    /// (inline, LLVM moved the whole image test out of the load trampoline: P1 +15 %, measured when the formula
    /// path was built, execution.md "Register image"). A whole register's formula: it reads its count's words alone.
    #[cold]
    #[inline(never)]
    fn formula_served(&self, id: MappingId, slot: u16, left: u64) -> Option<(u32, ImageSlot)> {
        self.formula_of((id, slot, left), whole_words)
    }

    /// [`GuestMemory::formula_served`] of a slot whose kind byte says [`KIND_PLACED`]: its record has a place.
    #[cold]
    #[inline(never)]
    fn placed_formula_served(
        &self,
        id: MappingId,
        slot: u16,
        left: u64,
    ) -> Option<(u32, ImageSlot)> {
        self.formula_of((id, slot, left), placed_words)
    }

    /// The body of [`GuestMemory::formula_served`] with the record's words `words` reads, inlined into each copy so
    /// that a whole register's reads no place word.
    #[expect(
        clippy::inline_always,
        reason = "p2_timebase callgrind, gate profile: each shape's copy reads only its own words"
    )]
    #[inline(always)]
    fn formula_of(
        &self,
        (id, slot, left): (MappingId, u16, u64),
        words: fn(&Record) -> [u64; FORMULA_WORDS],
    ) -> Option<(u32, ImageSlot)> {
        let times = RunTimes::new(std::array::from_fn(|k| {
            self.times[k].load(Ordering::Relaxed)
        }))?;
        let record = (self.mappings[id.index()].record(slot))
            .map(words)
            .and_then(FormulaRecord::new)?;
        let t = run_time(&times, times.n0().wrapping_sub(left));
        let served = ImageSlot {
            mapping: id,
            slot,
            kind: ImageKind::Formula,
        };
        Some((formula_value(&record, t), served))
    }

    /// The slow path's image test of a store of `size` at `addr`, whose page has store-table entry `e`: writes
    /// `value` under the register's store mask into the stored word a word store there reaches, if its kind byte
    /// says [`KIND_STORE`]; the slot it wrote. Only on a page with [`PAGE_IMAGE`] in the store table and no machine
    /// bit, and unless generated code `decided`; the page test is inline, as in [`GuestMemory::image_load`].
    #[expect(clippy::inline_always, reason = "as `image_load`")]
    #[inline(always)]
    pub(crate) fn image_store(
        &self,
        e: usize,
        (addr, size): (u32, Size),
        value: u32,
        decided: bool,
    ) -> Option<ImageSlot> {
        if e & PAGE_IMAGE == 0 {
            return None;
        }
        self.serve_store(e, (addr, size), (value, decided))
    }

    /// [`GuestMemory::image_store`] on a page with an image word of stores.
    fn serve_store(
        &self,
        e: usize,
        (addr, size): (u32, Size),
        (value, decided): (u32, bool),
    ) -> Option<ImageSlot> {
        if decided || e & MACHINE_BITS != 0 || size != Size::Word || addr & 3 != 0 {
            return None;
        }
        let (id, word) = self.mapped(e, addr)?;
        let mapping = &self.mappings[id.index()];
        // The stored word's slot: the word, a `u16` below the extent; the store needs its kind.
        let stores = |slot: &u16| mapping.kind(*slot) & KIND_STORE != 0;
        // invariant-not-enforced: image-store-slot a mapped word lies below the `u16` extent, so it converts
        let slot = u16::try_from(word.word).ok().filter(stores)?;
        let mask = mapping.mask(word.word);
        mapping.set(slot, mapping.get(slot) & !mask | value & mask);
        Some(ImageSlot {
            mapping: id,
            slot,
            kind: ImageKind::Store,
        })
    }

    /// For a word access at constant address `addr` (a store if `store`): what generated code bakes, if a mapping
    /// on the page has a register there whose allowance permits a kind of the direction (a load, a view or a
    /// formula; a store), and the page has no machine bit of the direction.
    pub(crate) fn image_target(&self, addr: u32, size: Size, store: bool) -> Option<ImageTarget> {
        let e = self.entry(addr, store);
        let (deny, wanted) = if store {
            (MACHINE_BITS, ALLOW_STORE)
        } else {
            (PAGE_SLOW_ACCESS, ALLOW_LOAD | ALLOW_VIEW | ALLOW_FORMULA)
        };
        if size != Size::Word || addr & 3 != 0 || e & deny != 0 {
            return None;
        }
        let (id, MappedWord { word, load }) = self.mapped(e, addr)?;
        let mapping = &self.mappings[id.index()];
        // A store's slot is the word, a `u16` below the extent; the access needs the register's allowance.
        let slot = if store {
            // invariant-not-enforced: image-store-slot a mapped word lies below the `u16` extent, so it converts
            u16::try_from(word).ok()
        } else {
            Some(load)
        };
        let slot = slot.filter(|_| mapping.allowance(word) & wanted != 0)?;
        Some(ImageTarget {
            host: mapping.word_address(slot),
            kind: mapping.kind_address(slot),
            mask: mapping.mask(word),
            formula: mapping.record(slot).map(|record| FormulaTarget {
                record: record.as_ptr() as usize,
                times: self.times.as_ptr() as usize,
            }),
        })
    }

    /// Sets the kind byte of slot `slot` of mapping `mapping` to `kind` ([`GuestMemory::put_kind`]), except
    /// [`KIND_FORMULA`], which it keeps where the byte has it and never sets: only [`GuestMemory::set_formula`]
    /// sets it, together with the record generated code divides by. [`KIND_PLACED`] follows the record: it stays
    /// while [`KIND_FORMULA`] stays, and `kind` never sets it. Generated code reads the byte at every access, so no
    /// block is invalidated.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this memory.
    pub(crate) fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        let old = self.mappings[mapping.index()].kind(slot);
        let formula = kind & old & KIND_FORMULA;
        let placed = if formula == 0 { 0 } else { old & KIND_PLACED };
        let rest = kind & !(KIND_FORMULA | KIND_PLACED);
        self.put_kind(mapping, slot, rest | formula | placed);
    }

    /// Sets the kind byte of slot `slot` of mapping `mapping` to the bits of `kind` the slot serves (a load kind
    /// where a word load reads the slot, the store kind where a word store writes it) and keeps the counts and
    /// [`PAGE_IMAGE`] of the page of its guest word; a slot no mapped word reaches changes nothing.
    fn put_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        let m = &self.mappings[mapping.index()];
        let Some(word) = m.word_of(slot) else {
            return;
        };
        let kind = kind & m.serves(slot, word);
        let old = m.kind(slot);
        m.kinds.put(Bounded::of_u16(slot), kind);
        let page = page_of(m.base.wrapping_add(4 * u32::from(word)));
        for (store, bits) in [(false, KIND_LOAD | KIND_FORMULA), (true, KIND_STORE)] {
            let (was, is) = (old & bits != 0, kind & bits != 0);
            if was != is {
                self.count(mapping, page, store, is);
            }
        }
    }

    /// Sets the word of slot `slot` of mapping `mapping` to `value` (a view slot gets its register's view before
    /// its kind); a slot no mapped word reaches changes nothing.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this memory.
    pub(crate) fn set_image_word(&self, mapping: MappingId, slot: u16, value: u32) {
        let m = &self.mappings[mapping.index()];
        if m.word_of(slot).is_some() {
            m.set(slot, value);
        }
    }

    /// Sets the formula record of the register whose view slot is `slot` in mapping `mapping` to `record`, then the
    /// slot's kind byte to [`KIND_FORMULA`], with [`KIND_PLACED`] for a record with a place
    /// ([`GuestMemory::put_kind`]); a slot without a record changes nothing.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this memory.
    pub(crate) fn set_formula(&mut self, mapping: MappingId, slot: u16, record: &FormulaRecord) {
        let Some(r) = self.mappings[mapping.index()].record(slot) else {
            return;
        };
        for (word, value) in r.iter().zip(record.words()) {
            word.store(value, Ordering::Relaxed);
        }
        let placed = if record.has_place() { KIND_PLACED } else { 0 };
        self.put_kind(mapping, slot, KIND_FORMULA | placed);
    }

    /// Sets the run times of the next run ([`RUN_TIMES`]) to the words of `times` (`ok` 1); `None` (a step, a run
    /// without a run clock) sets them to 0, so no formula is computed and every formula load takes the call path.
    #[inline]
    pub(crate) fn set_run_times(&mut self, times: Option<RunTimes>) {
        let words = times.map_or([0; RUN_TIMES], |w| w.words());
        for (word, value) in self.times.iter().zip(words) {
            word.store(value, Ordering::Relaxed);
        }
    }

    /// Sets the per-run words of the run times ([`RUN_TIMES`]) of the next run: `ok` 1 and `n0` (the run's first
    /// cycle plus its budget) for `Some(n0)`, `ok` 0 for `None` (a step, a run without a run clock). The cycle
    /// times keep what [`GuestMemory::set_run_times`] last wrote; while it wrote none (`None`), every word stays 0,
    /// so no formula is computed over cycle times of 0. The words themselves say which: `num` (word 4) is nonzero
    /// in the words of a [`RunTimes`] and 0 after `None` or before any write.
    #[inline]
    pub(crate) fn set_run_start(&mut self, n0: Option<u64>) {
        if self.times[4].load(Ordering::Relaxed) == 0 {
            return;
        }
        self.times[0].store(u64::from(n0.is_some()), Ordering::Relaxed);
        self.times[1].store(n0.unwrap_or(0), Ordering::Relaxed);
    }

    /// Counts one slot more (`more`) or less with a kind of `store`'s direction on page `page` of mapping
    /// `mapping`, and refreshes the page's [`PAGE_IMAGE`].
    fn count(&mut self, mapping: MappingId, page: usize, store: bool, more: bool) {
        let m = &mut self.mappings[mapping.index()];
        let count = &mut m.pages[page - m.first].counts[usize::from(store)];
        *count = if more { *count + 1 } else { *count - 1 };
        self.refresh_image(page, store);
    }

    /// Sets [`PAGE_IMAGE`] of page `page` in the current view's table of `store` while a mapping on its chain has a
    /// word of the kind there in the current view, and clears it otherwise.
    fn refresh_image(&mut self, page: usize, store: bool) {
        let i = slot(page, store);
        let e = self.table.get(i);
        let counted = |m: MappingId| self.mappings[m.index()].page(page).counts[usize::from(store)];
        let any =
            first_mapping(e).is_some_and(|first| self.chain(page, first).any(|m| counted(m) > 0));
        let flag = if any { PAGE_IMAGE } else { 0 };
        self.table.set(i, e & !PAGE_IMAGE | flag);
    }

    /// The mapping and slot a word load at `addr` reads, whatever its kind and the page's flags: a read-only
    /// inspection seam for the tests of the register image.
    #[doc(hidden)]
    #[must_use]
    pub fn image_at(&self, addr: u32) -> Option<(MappingId, u16)> {
        let (id, word) = self.mapped(self.entry(addr, false), addr)?;
        Some((id, word.load))
    }

    /// Host bytes of the page tables (the load and the store table of each view, parked ones included; the host
    /// commits their pages on first use).
    #[must_use]
    pub fn page_table_bytes(&self) -> usize {
        (1 + self.views.len()) * Entries::LEN * size_of::<usize>()
    }

    /// The regions as `(base, size, kind)`, in insertion order.
    pub fn regions(&self) -> impl Iterator<Item = (u32, u32, RegionKind)> + '_ {
        self.regions.iter().map(|r| (r.base, r.size, r.kind))
    }

    /// The regions with their host memory, in insertion order.
    pub fn host_regions(&self) -> impl Iterator<Item = HostRegion<'_>> + '_ {
        self.regions.iter().map(HostRegion)
    }

    /// Sets the bytes of the regions, in insertion order, to `contents`: as many bytes of each as both have.
    pub(super) fn fill_regions<B: AsRef<[u8]>>(&mut self, contents: impl IntoIterator<Item = B>) {
        for (region, bytes) in self.regions.iter_mut().zip(contents) {
            let bytes = bytes.as_ref();
            let n = bytes.len().min(region.size as usize);
            // SAFETY: `n` bytes fit the region's pages (as in `HostRegion::bytes`); `&mut self` excludes other access
            // and generated code is suspended; `bytes` is a distinct Rust buffer.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    region.pages.as_ptr().cast::<u8>(),
                    n,
                );
            };
        }
    }

    /// The raw page-table entry of the page holding `addr`, in the store table if `store`.
    #[must_use]
    #[inline]
    pub(crate) fn entry(&self, addr: u32, store: bool) -> usize {
        self.table.get(slot(page_of(addr), store))
    }

    /// Host address of the page-table entry for `addr` in the table of `store` (for code that checks the entry at
    /// run time).
    #[must_use]
    pub(crate) fn entry_address(&self, addr: u32, store: bool) -> usize {
        // SAFETY: `slot(..) < 2 * PAGE_COUNT`, the table length; the result stays in bounds.
        unsafe { self.table.as_ptr().add(slot(page_of(addr), store).get()) as usize }
    }

    /// The load table; the store table follows it [`STORE_TABLE_OFFSET`] bytes on.
    pub(super) fn table_ptr(&self) -> *const usize {
        self.table.as_ptr()
    }

    /// Host address of guest byte `addr` if the page has host memory.
    #[must_use]
    pub(crate) fn host_address(&self, addr: u32) -> Option<usize> {
        let e = self.entry(addr, false);
        passes(e, 0).then(|| base(e).wrapping_add(addr as usize))
    }

    /// Sets or clears [`PAGE_CODE`] on the page holding `addr` (a store flag only) and updates the previous page's
    /// `NEXT_*` flag, in every view: a store under any key must reach the code cache, whatever key the code was
    /// translated under.
    pub(super) fn set_code(&mut self, addr: u32, on: bool) {
        let value = if on { PAGE_CODE } else { 0 };
        self.each_table(|table| table.set_flags(page_of(addr), true, PAGE_CODE, value));
    }

    /// Sets the machine bits of the page holding `addr` to `bits` (`SLOW_ACCESS` in both tables, `SLOW_STORE` in
    /// the store table) in the current view, and updates the previous page's `NEXT_*` flags.
    pub(super) fn set_machine_bits(&mut self, addr: u32, bits: PageBits) {
        let (flags, page) = (bits.flags(), page_of(addr));
        let table = &mut self.table;
        table.set_flags(page, false, PAGE_SLOW_ACCESS, flags & PAGE_SLOW_ACCESS);
        table.set_flags(page, true, MACHINE_BITS, flags);
    }

    /// The machine bits of the page holding `addr`.
    #[must_use]
    pub fn page_bits(&self, addr: u32) -> PageBits {
        PageBits::of(self.entry(addr, true))
    }

    /// Whether an access of `len` bytes from `addr` (a store if `store`) touches a page whose machine bits
    /// say that the machine must see it: [`PageBits::SlowAccess`], or [`PageBits::SlowStore`] for a store.
    #[must_use]
    pub fn machine_sees(&self, addr: u32, len: u32, store: bool) -> bool {
        let bits = if store {
            MACHINE_BITS
        } else {
            PAGE_SLOW_ACCESS
        };
        (0..len).any(|i| self.entry(addr.wrapping_add(i), store) & bits != 0)
    }

    /// Whether a page holding one of the `len` bytes (at least one) from `addr` holds translated code
    /// ([`PAGE_CODE`]): a write there must reach the code cache at once (e.g. the machine keeps deferred writers
    /// off such pages, machine-description.md "Deferred writers"). Saturates at the end of the address space.
    #[must_use]
    pub fn has_code(&self, addr: u32, len: u32) -> bool {
        let last = addr.saturating_add(len.saturating_sub(1));
        (page_of(addr)..=page_of(last))
            .any(|page| self.table.get(slot(page, true)) & PAGE_CODE != 0)
    }

    /// Whether all `len` bytes from `addr` have host memory (and are writable by guest stores if `store`).
    #[must_use]
    #[inline]
    pub(crate) fn is_host_backed(&self, addr: u32, len: u32, store: bool) -> bool {
        let deny = if store { PAGE_READONLY } else { 0 };
        (0..len).all(|i| passes(self.entry(addr.wrapping_add(i), store), deny))
    }

    /// Reads host-backed guest memory (RAM and flash) into `out`; `false` (and `out` untouched) if any byte
    /// has no host memory. Addresses wrap at 4 GiB.
    pub fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        // SAFETY: `small` returns the host address of `out.len()` bytes within one live page (as in
        // `read_chunked`); byte arrays need no alignment; `out` is a distinct Rust buffer.
        unsafe {
            match (self.small(addr, out.len()), &mut *out) {
                (Some(host), [a]) => *a = host.read(),
                (Some(host), [a, b]) => [*a, *b] = host.cast::<[u8; 2]>().read(),
                (Some(host), [a, b, c, d]) => {
                    [*a, *b, *c, *d] = host.cast::<[u8; 4]>().read();
                }
                _ => return self.read_chunked(addr, out),
            }
        }
        true
    }

    /// [`GuestMemory::read`] for any length, page by page.
    fn read_chunked(&self, addr: u32, out: &mut [u8]) -> bool {
        let Some(chunks) = self.chunks(addr, out.len()) else {
            return false;
        };
        let mut rest = out;
        for (host, n) in chunks {
            let (now, later) = rest.split_at_mut(n);
            // SAFETY: `host .. host + n` lies within one live page (from the page table, which only holds
            // pointers into `self.regions` or the scratch page; `chunks` never crosses a page); `now` is a
            // distinct Rust buffer of `n` bytes.
            unsafe { std::ptr::copy_nonoverlapping(host, now.as_mut_ptr(), n) };
            rest = later;
        }
        true
    }

    /// Writes host-backed guest memory (RAM and flash, as the loader or DMA would); `false` (and nothing
    /// written) if any byte has no host memory. Does not touch the code flags: callers invalidate code.
    pub(super) fn write(&mut self, addr: u32, data: &[u8]) -> bool {
        // SAFETY: as in `read`; `&mut self` excludes other Rust access and generated code is suspended.
        unsafe {
            match (self.small(addr, data.len()), data) {
                (Some(host), &[a]) => host.write(a),
                (Some(host), &[a, b]) => host.cast::<[u8; 2]>().write([a, b]),
                (Some(host), &[a, b, c, d]) => host.cast::<[u8; 4]>().write([a, b, c, d]),
                _ => return self.write_chunked(addr, data),
            }
        }
        true
    }

    /// [`GuestMemory::write`] for any length, page by page.
    fn write_chunked(&mut self, addr: u32, data: &[u8]) -> bool {
        let Some(chunks) = self.chunks(addr, data.len()) else {
            return false;
        };
        let mut rest = data;
        for (host, n) in chunks {
            let (now, later) = rest.split_at(n);
            // SAFETY: as in `read`; `&mut self` excludes other Rust access and generated code is suspended.
            unsafe { std::ptr::copy_nonoverlapping(now.as_ptr(), host, n) };
            rest = later;
        }
        true
    }

    /// The host address of the `len` bytes at `addr` if there are at most four, none lies outside the page of
    /// `addr` and the page has host memory: the shape of a bus access (one lookup, then a sized load or store).
    fn small(&self, addr: u32, len: usize) -> Option<*mut u8> {
        let inside = (addr & (PAGE_SIZE - 1)) as usize + len <= PAGE_BYTES;
        if len > 4 || !inside {
            return None;
        }
        self.host_address(addr).map(|host| host as *mut u8)
    }

    /// The host address of the `size` bytes at `addr` for the interpreter's fast path, unless the page-table
    /// entry of the kind (`store`) has a flag of `mask` (what the access must not meet on the fast path,
    /// [`slow_mask`]). Whatever `mask`, `None` also if the bytes are not host memory of one base: the page has
    /// none, or the access runs into the next page while the entry's `NEXT_*` flag of the kind is set (which it
    /// is unless the next page has host memory of the same base, see [`next_flag`]; the last page of the address
    /// space always has it).
    fn fast_host(&self, addr: u32, size: Size, (mask, store): (usize, bool)) -> Option<*mut u8> {
        let e = self.entry(addr, store);
        let next = match (crosses(addr, size), store) {
            (false, _) => 0,
            (true, false) => NEXT_SLOW_LOAD,
            (true, true) => NEXT_SLOW_STORE,
        };
        passes(e, mask | next).then(|| base(e).wrapping_add(addr as usize) as *mut u8)
    }

    /// The interpreter's fast-path load (the page test of generated code): the little-endian value of the
    /// `size` bytes at `addr`, or `None` if the entry has a flag of `mask` or the bytes are not host memory of one
    /// base ([`GuestMemory::fast_host`]).
    #[must_use]
    pub(crate) fn load(&self, addr: u32, size: Size, mask: usize) -> Option<u32> {
        let host = self.fast_host(addr, size, (mask, false))?;
        // SAFETY: `fast_host` returned the host address of `size` bytes of one live page or of two pages of one
        // region (regions live as long as `self`); byte arrays need no alignment; generated code is not running.
        Some(unsafe {
            match size {
                Size::Byte => u32::from(host.read()),
                Size::Half => u32::from(u16::from_le_bytes(host.cast::<[u8; 2]>().read())),
                Size::Word => u32::from_le_bytes(host.cast::<[u8; 4]>().read()),
            }
        })
    }

    /// The direct memory path's load (machine-description.md "Access path"): [`GuestMemory::load`]
    /// with the page test of generated code for the access ([`slow_mask`]), so `None` wherever a load of
    /// generated code would take the slow path.
    #[must_use]
    pub fn fast_load(&self, addr: u32, size: Size) -> Option<u32> {
        self.load(addr, size, slow_mask(addr, size, false))
    }

    /// The interpreter's fast-path store of the low `size` bytes of `value` at `addr`; `false` (nothing
    /// written) under the conditions of [`GuestMemory::load`].
    pub(super) fn store(&mut self, addr: u32, size: Size, mask: usize, value: u32) -> bool {
        let Some(host) = self.fast_host(addr, size, (mask, true)) else {
            return false;
        };
        let [b0, b1, b2, b3] = value.to_le_bytes();
        // SAFETY: as in `load`; `&mut self` excludes other Rust access to the memory.
        unsafe {
            match size {
                Size::Byte => host.write(b0),
                Size::Half => host.cast::<[u8; 2]>().write([b0, b1]),
                Size::Word => host.cast::<[u8; 4]>().write([b0, b1, b2, b3]),
            }
        }
        true
    }

    /// The direct memory path's store (machine-description.md "Access path"): the interpreter's
    /// fast-path store with the page test of generated code for the access ([`slow_mask`]: also `READONLY`,
    /// `CODE` and `SLOW_STORE`), so nothing is written (`false`) wherever a store of generated code would take
    /// the slow path, a store to a page with translated code included (its code-write detection stays there).
    pub(super) fn fast_store(&mut self, addr: u32, size: Size, value: u32) -> bool {
        self.store(addr, size, slow_mask(addr, size, true), value)
    }

    /// The host memory behind `addr .. addr + len` as per-page `(host pointer, length)` pieces; `None` if
    /// any page has no host memory. Allocation free (slow paths of the run loop use it).
    fn chunks(&self, addr: u32, len: usize) -> Option<impl Iterator<Item = (*mut u8, usize)>> {
        let host = move || {
            pieces(addr, len).map(move |(a, n)| Some((self.host_address(a)? as *mut u8, n)))
        };
        host().all(|c| c.is_some()).then(|| host().flatten())
    }

    /// Test oracle of the page table (the `GuestMemory` property test): whether `host .. host + size` is exactly where guest bytes `addr .. addr + size` live,
    /// byte by byte from the regions (not from the page table, which is what is checked). An access may run
    /// into the next page, which is correct only where the host memory continues there; guest addresses
    /// wrapping at 4 GiB never continue it.
    #[must_use]
    #[cfg(test)]
    pub(super) fn check_host(&self, addr: u32, host: usize, size: u32) -> bool {
        (0..size).all(|i| {
            let (Some(a), Some(h)) = (addr.checked_add(i), host.checked_add(i as usize)) else {
                return false;
            };
            self.regions.iter().any(|r| {
                r.contains(a, 1) && r.pages.byte_ptr() as usize + (a - r.base) as usize == h
            })
        })
    }

    /// Test hook: points the page holding `addr` at a private scratch page (memory
    /// safe, but inconsistent with the regions, which [`GuestMemory::check_host`] detects).
    #[cfg(test)]
    pub(super) fn alias_page_to_scratch(&mut self, addr: u32) {
        let page = page_of(addr);
        let guest = addr & !(PAGE_SIZE - 1);
        let entry = (self.scratch.as_ptr() as usize).wrapping_sub(guest as usize) | PAGE_MAPPED;
        for store in [false, true] {
            self.table.set(slot(page, store), entry);
            self.table.update_next(page, store);
            self.table.update_previous(page, store);
        }
    }

    /// Test hook: the page-table entries written so far, in every view's table.
    #[cfg(test)]
    pub(crate) fn table_writes(&self) -> usize {
        let parked: usize = self.views.iter().map(|v| v.table.writes).sum();
        self.table.writes + parked
    }
}

/// Mutable access to the guest memory of a [`Runtime`](super::Runtime), and to the entry cells of its
/// chained blocks (code-write detection unlinks the blocks it invalidates).
///
/// A view instead of `&mut GuestMemory`: translated code bakes host pointers into the memory and into the
/// entry table, so neither may be moved out of its runtime or swapped with another one. The view
/// dereferences to `&GuestMemory` only, so `std::mem::swap` cannot exchange the memories of two runtimes,
/// and it can only unlink entry cells (always sound), never set them.
pub(crate) struct MemoryMut<'a> {
    mem: &'a mut GuestMemory,
    entries: &'a mut EntryTables,
}

impl<'a> MemoryMut<'a> {
    pub(super) const fn new(mem: &'a mut GuestMemory, entries: &'a mut EntryTables) -> Self {
        Self { mem, entries }
    }

    /// A shorter-lived view (to pass the memory on and keep using it).
    pub(crate) const fn reborrow(&mut self) -> MemoryMut<'_> {
        MemoryMut {
            mem: self.mem,
            entries: self.entries,
        }
    }

    /// Unlinks the entry cell of `pc` in the view of `key`: its blocks whose exit reaches `pc` enter the unlinked
    /// stub, which returns to the dispatcher, instead of the block linked there (block chaining, engine.md).
    pub(crate) fn unlink(&mut self, key: TableKey, pc: u32) {
        // A key without a view (evicted) links nothing: the next key to take its slot starts with every cell of the
        // slot's entry table unlinked (`EntryTables::swap`).
        if let Some(at) = self.mem.view_of(key) {
            self.entries.unlink(at, pc);
        }
    }

    /// The view of `key` goes ([`GuestMemory::evict`]); the caller invalidates its blocks.
    pub(crate) fn evict(&mut self, key: TableKey) {
        self.mem.evict(key);
    }

    /// Adds a zero-filled region at `base` of `size` bytes.
    ///
    /// # Errors
    /// Unaligned or empty, wrapping, or overlapping regions.
    pub(crate) fn add_region(
        &mut self,
        base: u32,
        size: u32,
        kind: RegionKind,
    ) -> Result<(), MapError> {
        self.mem.add_region(base, size, kind)
    }

    /// Maps a register image ([`GuestMemory::add_image`]).
    pub(crate) fn add_image(
        &mut self,
        base: u32,
        image: Arc<[ImagePage]>,
        layout: MappedLayout,
    ) -> MappingId {
        self.mem.add_image(base, image, layout)
    }

    /// Sets the kind byte of a mapping's slot ([`GuestMemory::set_word_kind`]).
    pub(crate) fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        self.mem.set_word_kind(mapping, slot, kind);
    }

    /// Sets the word of a mapping's slot ([`GuestMemory::set_image_word`]).
    pub(crate) fn set_image_word(&self, mapping: MappingId, slot: u16, value: u32) {
        self.mem.set_image_word(mapping, slot, value);
    }

    /// Sets a formula record of a mapping and its slot's kind ([`GuestMemory::set_formula`]).
    pub(crate) fn set_formula(&mut self, mapping: MappingId, slot: u16, record: &FormulaRecord) {
        self.mem.set_formula(mapping, slot, record);
    }

    /// Sets the run times of the next run ([`GuestMemory::set_run_times`]).
    #[inline]
    pub(crate) fn set_run_times(&mut self, times: Option<RunTimes>) {
        self.mem.set_run_times(times);
    }

    /// Sets the per-run words of the run times of the next run ([`GuestMemory::set_run_start`]).
    #[inline]
    pub(crate) fn set_run_start(&mut self, n0: Option<u64>) {
        self.mem.set_run_start(n0);
    }

    /// Sets or clears [`PAGE_CODE`] on the page holding `addr`.
    pub(crate) fn set_code(&mut self, addr: u32, on: bool) {
        self.mem.set_code(addr, on);
    }

    /// Sets the machine bits of the page holding `addr`.
    pub(crate) fn set_machine_bits(&mut self, addr: u32, bits: PageBits) {
        self.mem.set_machine_bits(addr, bits);
    }

    /// Writes host-backed guest memory (RAM and flash, as the loader or DMA would); `false` (and nothing
    /// written) if any byte has no host memory. Does not touch the code flags: callers invalidate code.
    pub(crate) fn write(&mut self, addr: u32, data: &[u8]) -> bool {
        self.mem.write(addr, data)
    }

    /// [`GuestMemory::fill_regions`] (the cells of translated code stay: the caller frees the code).
    pub(crate) fn fill_regions<B: AsRef<[u8]>>(&mut self, contents: impl IntoIterator<Item = B>) {
        self.mem.fill_regions(contents);
    }

    /// The direct memory path's store ([`GuestMemory::fast_store`]).
    pub(crate) fn fast_store(&mut self, addr: u32, size: Size, value: u32) -> bool {
        self.mem.fast_store(addr, size, value)
    }
}

impl std::ops::Deref for MemoryMut<'_> {
    type Target = GuestMemory;

    fn deref(&self) -> &GuestMemory {
        self.mem
    }
}

#[cfg(test)]
#[path = "image_tests.rs"]
mod image_tests;
