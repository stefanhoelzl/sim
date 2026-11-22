//! The parts of the engine cache that every view shares (memory-access.md "Learned answers"): the CPU page tables as a
//! view, the per-master view, the image entries, the places' marks, and the counters.
//!
//! An entry holds while no cell its walk read changed. The walk records the cells its answers read (its read set:
//! `route_walk`, mapped by `Rows::close`), and the system lists the entry as a reader of each of them
//! (`register_walk`): in the cell table of a model's slot, or in the machine's own cells (`MachineCells`: the grants
//! and the Watch). A change of a cell hands its readers to the cache ([`Cache::flip`], an `EntrySink`), and the cell
//! forgets them: the pages turn slow at once, the per-master entries go, and the places are marked. A flip costs
//! O(entries that read the cell).
//!
//! The page view (memory-access.md "Three views of the one cache") has every page of every memory region
//! ([`Cache::chained`]), slow from the start but for the pages a port of the CPU reaches through a list with no step
//! (`system::learn_plain_pages`), and the place that serves a CPU access teaches its page in that access's direction
//! ([`Cache::learned_place_page`]): `Fast`, `SlowStore` with slow stores only, or `SlowAccess`; a flip makes the page
//! slow again.
//!
//! The page view and the image entries' kinds are per view of the CPU's table key, as the engine's page tables and
//! kind bytes are: the cache holds the engine's current view and parks the others, and follows each switch and
//! eviction of the engine's views once the engine made it ([`Cache::follow`]). A flip makes its pages slow and clears
//! its kinds in every view, a parked view's engine bits and bytes when it is current again; only the current view
//! learns. The pages a port of the CPU reaches through a list with no step are alike in every view: a switch takes them
//! from the view it leaves ([`Cache::plain_run`]). A flip of a selector's cell makes the selector stale
//! ([`Cache::take_selectors`]), for the chains to compute again.
//!
//! The per-master view (memory-access.md "Three views of the one cache"): the bus masters other than the CPU keep an
//! entry per whole JIT page of where their ports lead, direct-mapped by master and page ([`MASTERED_ENTRIES`]): its
//! guest memory ([`Mastered`], the walk's `Host` answer) or that it takes the generic path ([`MasterPage::Generic`],
//! so an access there walks without learning again); a flip clears the entries, so a lookup compares only the key.
//!
//! The image entries ([`ImageEntries`]): a place that lets the register image serve a word sets the word's kind in
//! the engine's image mapping, and the cells its walk read list the word's image entry; a flip of one clears the kind
//! ([`Cache::flip`]), and a forget-all clears every kind ([`Cache::clear_kinds`]).
//!
//! The places of the chains (memory-access.md "Places and `within`"): the cells a place's walk read list its id
//! (`EntryIndex::Place`); a flip of one marks the place stale ([`PlaceMarks`]), and the system drops the marked
//! places from the chains before their next access ([`Cache::take_places`]).

mod images;
mod pages;

use sim_engine::{PAGE_BITS, PageBits, TableKey};
use sim_periph::__private::PlaceId;
use sim_periph::{
    EntryIndex, EntryReaders, EntrySink, HOLD_OVER, Learn, MASTERED_ENTRIES, MasterId,
    MasteredIndex,
};
use sim_profile::Counter;
use sim_types::Instant;
use sim_types::image::FormulaRecord;

pub(crate) use images::{ImageEntries, ImageOff, MappedSite, Tried, takes_kinds};
pub(crate) use pages::{PageIndex, PageRun};

use crate::held::ListingId;
use crate::host::GuestMem;
use crate::recorder::Counts;
use pages::Placements;

/// The guest memory of a per-master entry: the accesses of its master to its page reach guest memory at their
/// address plus `delta` (stores only if `writable`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mastered {
    pub(crate) delta: u32,
    pub(crate) writable: bool,
}

/// What the per-master view knows about one JIT page of one master.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MasterPage {
    /// The page's guest memory.
    Host(Mastered),
    /// The page takes the generic path: a walk of it learned no guest memory for the whole page, and no cell it
    /// read changed since.
    Generic,
    /// Nothing: the master's first access to the page, another page took its entry, or a flip dropped it.
    Nothing,
}

/// A per-master entry: what the view knows about JIT page `page` of the master in slot `slot`, on any of its ports
/// (`host: None`: the generic path). `slot: None`: empty.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    slot: Option<u32>,
    page: u32,
    host: Option<Mastered>,
}

/// A page of the page view: its number, its machine bits (`Fast`: not slow), and whether a place taught it fast for
/// stores (each direction's place teaches its own, [`Cache::learned_place_page`]).
#[derive(Clone, Copy, Debug)]
struct Slow {
    page: u32,
    bits: PageBits,
    stores: bool,
}

impl Slow {
    /// Whether the page is fast for loads, or for stores if `store`: for stores, also where a place taught them while
    /// the loads are still slow.
    const fn is_fast(self, store: bool) -> bool {
        if store {
            self.stores || matches!(self.bits, PageBits::Fast)
        } else {
            !matches!(self.bits, PageBits::SlowAccess)
        }
    }

    /// The page numbered `page`, fast.
    const fn fast(page: u32) -> Self {
        Self {
            page,
            bits: PageBits::Fast,
            stores: false,
        }
    }

    /// The page becomes slow for every access, unmarked; whether its bits changed.
    fn all_slow(&mut self) -> bool {
        let changed = self.bits != PageBits::SlowAccess;
        *self = Self {
            bits: PageBits::SlowAccess,
            ..Self::fast(self.page)
        };
        changed
    }
}

/// The per-master entry of `master` for JIT page `page`.
const fn mastered_index(master: MasterId, page: u32) -> MasteredIndex {
    MasteredIndex::of(page as usize ^ ((master.index() as usize) << 4))
}

/// What the flips marked stale in one slot of the chains' place stores: one place, by its id, or, where they marked
/// two generations of the slot, the slot, whatever place it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Marked {
    Place(PlaceId),
    Slot(PlaceId),
}

/// The places a flip marked stale since the last take ([`PlaceMarks::take`]): per slot of the chains' place stores
/// ([`PlaceId::slot_index`]), what was marked, and the slots marked. Both are sized at build to the slots of every
/// chain, so a mark and a take allocate nothing.
///
/// Generations wrap ([`PlaceId`]), so the marks can't tell which of two marked generations of a slot is the one in
/// it: they mark the slot, whose place goes whatever its generation. That costs at most a walk, never a stale answer.
#[derive(Debug, Default)]
pub(crate) struct PlaceMarks {
    ids: Vec<Option<Marked>>,
    marked: Vec<usize>,
}

impl PlaceMarks {
    /// No mark, for the places of `slots` slots.
    pub(crate) fn new(slots: usize) -> Self {
        Self {
            ids: vec![None; slots],
            marked: Vec::with_capacity(slots),
        }
    }

    /// Marks the place `id` stale.
    pub(crate) fn mark(&mut self, id: PlaceId) {
        let slot = id.slot_index() as usize;
        match &mut self.ids[slot] {
            Some(Marked::Slot(_)) => {}
            Some(Marked::Place(marked)) if *marked == id => {}
            Some(other) => *other = Marked::Slot(id),
            unmarked @ None => {
                *unmarked = Some(Marked::Place(id));
                self.marked.push(slot);
            }
        }
    }

    /// Hands what was marked since the last take to `drop`, once per slot, and forgets the marks.
    pub(crate) fn take(&mut self, drop: impl FnMut(Marked)) {
        let ids = &mut self.ids;
        (self.marked.drain(..))
            .filter_map(|slot| ids[slot].take())
            .for_each(drop);
    }
}

/// A change of the engine's views of the CPU's table keys, which the machine's views follow once the engine made it
/// ([`Cache::follow`]): during a run the engine switches and evicts when the run ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewChange {
    /// The engine switched to the view of the key.
    Switch(TableKey),
    /// The engine dropped the view of the key, a parked one.
    Evict(TableKey),
}

/// The page view of a CPU table key parked while another key's is current: its key, its pages, and the indices of
/// the pages whose engine bits a flip changed while it was parked, which the engine gets once the view is current
/// again (a parked view's engine table takes no write).
#[derive(Debug)]
struct ParkedPages {
    key: TableKey,
    slow: Vec<Slow>,
    pending: Vec<usize>,
}

impl ParkedPages {
    /// The page at index `i` becomes slow for every access (a flip, a tap), its stores' teaching gone; its engine bits
    /// wait for the view to be current, if they change.
    fn slow_index(&mut self, i: usize) {
        let s = &mut self.slow[i];
        s.stores = false;
        if s.bits != PageBits::SlowAccess {
            s.bits = PageBits::SlowAccess;
            self.pending.push(i);
        }
    }

    /// Every page becomes slow for every access, unmarked ([`Cache::all_slow`]).
    fn all_slow(&mut self) {
        for (i, slow) in self.slow.iter_mut().enumerate() {
            if slow.all_slow() {
                self.pending.push(i);
            }
        }
    }

    /// The page at index `i` becomes slow for stores and keeps what its loads are.
    fn slow_stores(&mut self, i: usize) {
        let s = &mut self.slow[i];
        s.stores = false;
        if s.bits == PageBits::Fast {
            s.bits = PageBits::SlowStore;
            self.pending.push(i);
        }
    }
}

/// The page view, the per-master view, the image entries, and the places' marks.
pub(crate) struct Cache {
    /// The places a flip marked stale since the chains last dropped them.
    places: PlaceMarks,
    /// The pages of the page view: the whole JIT pages of every memory region ([`Cache::chained`]).
    placements: Placements,
    /// Per page of the page view (by [`pages::PageIndex`]): its bits and mark, in the view of the CPU's table key
    /// `view`, the engine's current one.
    slow: Vec<Slow>,
    /// The engine key of the view `slow` and the image entries' kinds are of.
    view: TableKey,
    /// The page views of the CPU's other table keys, parked while `view` is current ([`Cache::follow`]).
    parked: Vec<ParkedPages>,
    /// Per page of the page view: whether a port of the CPU reaches it through a list with no step
    /// ([`Cache::plain_run`]), so it is alike in every view.
    plain: Vec<bool>,
    /// The changes of the engine's views the machine's views follow next ([`Cache::follow`]), in the engine's order.
    changes: Vec<ViewChange>,
    /// The selectors a flip made stale since the chains last took them (`EntryIndex::Selector`), each once.
    selectors: Vec<u32>,
    /// The per-master view.
    masters: [Entry; MASTERED_ENTRIES],
    /// The image entries: the kinds of the words of the engine's image mappings.
    pub(crate) images: ImageEntries,
    /// The run counters the cache counts in (its flips, the image kinds' flips, and its slowed pages).
    pub(crate) counts: Counts,
    /// The holds a flip woke, until the hold's next plan takes its mark (stale marks): bit `i` for `EntryIndex::Hold`
    /// `i`, bit 63 while `woken_over` holds one. A hold's end forgets its
    /// listing and its mark, so a mark names a live hold.
    woken: u64,
    /// The listing ids of the holds past the bits a flip woke (`EntryIndex::HoldOver`), sorted; a cleared list keeps
    /// its capacity.
    woken_over: Vec<u32>,
}

/// The engine cache with the guest memory whose page bits a flip changes: the sink of the flips of a section
/// (`EntrySink`).
pub(crate) struct Flips<'a> {
    pub(crate) cache: &'a mut Cache,
    pub(crate) mem: &'a mut dyn GuestMem,
}

impl EntrySink for Flips<'_> {
    fn flip(&mut self, entries: &EntryReaders) {
        self.cache.flip(entries, &mut *self.mem);
    }
}

impl Cache {
    /// Nothing marked; the page view has no page until the build gives it the memory regions ([`Cache::chained`]).
    pub(crate) fn new() -> Self {
        let placements = Placements::of_regions(&[]);
        Self {
            places: PlaceMarks::default(),
            slow: placements.numbers().map(Slow::fast).collect(),
            plain: vec![false; placements.numbers().count()],
            placements,
            view: TableKey::UNSELECTED,
            parked: Vec::new(),
            changes: Vec::new(),
            selectors: Vec::new(),
            images: ImageEntries::default(),
            masters: [Entry::default(); MASTERED_ENTRIES],
            counts: Counts::default(),
            woken: 0,
            woken_over: Vec::new(),
        }
    }

    /// The marks of the places of the chains, which have `slots` slots ([`PlaceMarks::new`]), set once the build
    /// made the chains.
    pub(crate) fn place_slots(&mut self, slots: usize) {
        self.places = PlaceMarks::new(slots);
    }

    /// The page view, set once the build made the chains: the whole JIT pages of every memory region of `regions`
    /// (base and size), all fast as the engine maps them, until the start makes them slow ([`Cache::all_slow`]) but
    /// for the pages of the lists with no step, which it teaches at once, and the places of the CPU's accesses teach
    /// the others ([`Cache::learned_place_page`]).
    pub(crate) fn chained(&mut self, regions: &[(u32, u32)]) {
        self.placements = Placements::of_regions(regions);
        self.slow = self.placements.numbers().map(Slow::fast).collect();
        self.plain = vec![false; self.slow.len()];
    }

    /// Every page of the page view becomes slow for every access, unmarked (the start, and a restore: no place holds
    /// then, and the pages of the lists with no step are taught right after), in every view. The numbers of the
    /// current view's pages whose bits changed go to `flipped`; a parked view's wait for it to be current.
    pub(crate) fn all_slow(&mut self, flipped: &mut Vec<u32>) {
        for slow in &mut self.slow {
            if slow.all_slow() {
                flipped.push(slow.page);
            }
        }
        for view in &mut self.parked {
            view.all_slow();
        }
    }

    /// The pages of `run` are on a list with no step of a port of the CPU (`system::learn_plain_pages`): their state
    /// is alike in every view of the CPU's table key, so a switch takes them from the current view ([`Cache::follow`]).
    pub(crate) fn plain_run(&mut self, run: PageRun) {
        for (i, _) in run.pages() {
            self.plain[i.get()] = true;
        }
    }

    /// What the place of a CPU access to the JIT page numbered `page` taught, a store's if `store`: the page is fast
    /// in that direction (`learn_place_page` checked the place and the memory's framework steps). Loads fast and
    /// stores taught give `Fast`, loads fast alone `SlowStore`; stores taught before loads keep the page slow until a
    /// load's place teaches it. The number of a page whose bits changed goes to `flipped`. The page is one of a run
    /// ([`PageRun::pages`]), whose entries the cells the place's walk read list next ([`PageRun::entries`]). The walk
    /// counts once for its whole run, where it walks (`system::learn_page_direction`), not once per page here.
    pub(crate) fn learned_place_page(
        &mut self,
        (i, page): (PageIndex, u32),
        store: bool,
        flipped: &mut Vec<u32>,
    ) {
        let slow = &mut self.slow[i.get()];
        let loads = !store || slow.bits != PageBits::SlowAccess;
        slow.stores |= store;
        let bits = match (loads, slow.stores) {
            (false, _) => PageBits::SlowAccess,
            (true, false) => PageBits::SlowStore,
            (true, true) => PageBits::Fast,
        };
        if slow.bits != bits {
            flipped.push(page);
        }
        slow.bits = bits;
    }

    /// The run of the one JIT page numbered `page` where the page view has it slow for loads, or for stores if
    /// `store`: a page a place can teach ([`Cache::learned_place_page`]); `None` for a page fast in that direction and
    /// for a page outside every placement (a page a region holds only in part), which is fast as the engine maps it.
    pub(crate) fn slow_run(&self, page: u32, store: bool) -> Option<PageRun> {
        let i = self.placements.index(page)?;
        (!self.slow[i.get()].is_fast(store)).then(|| PageRun::one(i, page))
    }

    /// The JIT page numbered `page` becomes slow for every access, as a flip makes it (a tap came or went on its bytes,
    /// `System::watch_changed`); a page outside the view stays as it is.
    pub(crate) fn slow_at(&mut self, page: u32, mem: &mut dyn GuestMem) {
        if let Some(i) = self.placements.index(page) {
            self.slow_parked(i.get());
            self.slow_index(i.get(), mem);
        }
    }

    /// The JIT page numbered `page` becomes slow for stores and keeps what its loads are (a tap that wants only stores
    /// came on its bytes, `System::watch_changed`); a page outside the view stays as it is. So it does in every parked
    /// view.
    pub(crate) fn slow_stores_at(&mut self, page: u32, mem: &mut dyn GuestMem) {
        let Some(i) = self.placements.index(page) else {
            return;
        };
        for view in &mut self.parked {
            view.slow_stores(i.get());
        }
        let s = &mut self.slow[i.get()];
        s.stores = false;
        if s.bits == PageBits::Fast {
            s.bits = PageBits::SlowStore;
            mem.set_page_bits(s.page << PAGE_BITS, PageBits::SlowStore);
            self.counts.count(Counter::CacheSlowed, 1);
        }
    }

    /// Whether the page view has the JIT page numbered `page`, wholly inside a memory region, fast for loads: the
    /// CPU's fetch and its constant addresses read its guest memory directly (`System::memory_range`).
    pub(crate) fn loads_fast_in_view(&self, page: u32) -> bool {
        (self.placements.index(page))
            .is_some_and(|i| self.slow[i.get()].bits != PageBits::SlowAccess)
    }

    /// Whether the page view has the JIT page numbered `page` fast for loads, or for stores if `store`: for stores,
    /// also where a place taught them while the loads are still slow ([`Cache::learned_place_page`]). A page outside the
    /// view is fast, as the engine maps it.
    pub(crate) fn is_fast(&self, page: u32, store: bool) -> bool {
        self.page(page).is_fast(store)
    }

    /// A cell that the entries `entries` read changed: the pages become slow (`mem` is told),
    /// the per-master ones go, the image ones clear their kinds (`mem` gets the kind bytes), and the places are
    /// marked stale, and the holds marked woken. One flip counts per cell change ([`EntryReaders::changes`]). The
    /// members are visited part by part (`for_each`, not a loop of `next` through every part of the chain).
    pub(crate) fn flip(&mut self, entries: &EntryReaders, mem: &mut dyn GuestMem) {
        self.counts
            .count(Counter::CacheFlips, u64::from(entries.changes()));
        entries.iter().for_each(|entry| match entry {
            EntryIndex::Mastered(i) => self.masters[usize::from(i.index())] = Entry::default(),
            EntryIndex::Page(i) => self.slow_page(i, mem),
            EntryIndex::Pages(run) => run.pages().for_each(|i| self.slow_page(i, mem)),
            EntryIndex::Image(id) => self.clear_kind(id, mem),
            EntryIndex::Selector(id) => self.stale_selector(id),
            EntryIndex::Place(id) => self.places.mark(id),
            EntryIndex::Hold(i) => self.woken |= i.bit(),
            EntryIndex::HoldOver(id) => self.wake_over(id),
        });
        if !self.parked.is_empty() {
            self.flip_parked(entries);
        }
    }

    /// The pages of `entries` turn slow in every parked view too ([`Cache::flip`]): the cells a place read are the same
    /// whichever key's table it is in. Out of line, one test per flip: only a CPU whose selector switched its view has
    /// a parked one (`s3_dma` callgrind, gate profile: a test per page in the flip's closure cost +0.13 %).
    #[cold]
    #[inline(never)]
    fn flip_parked(&mut self, entries: &EntryReaders) {
        entries.iter().for_each(|entry| {
            if let EntryIndex::Page(i) = entry {
                self.slow_parked(i as usize);
            }
        });
    }

    /// Marks the selector `id` stale, for the chains to compute again ([`Cache::take_selectors`]). Out of line: it
    /// is rare.
    #[cold]
    #[inline(never)]
    pub(crate) fn stale_selector(&mut self, id: u32) {
        if !self.selectors.contains(&id) {
            self.selectors.push(id);
        }
    }

    /// Whether a flip made a selector stale since the last [`Cache::take_selectors`]: the one test of the points
    /// where the machine computes the selectors again.
    #[inline]
    pub(crate) fn has_stale_selectors(&self) -> bool {
        !self.selectors.is_empty()
    }

    /// Hands each selector a flip made stale since the last call to `stale`, and forgets them.
    pub(crate) fn take_selectors(&mut self, stale: impl FnMut(u32)) {
        self.selectors.drain(..).for_each(stale);
    }

    /// The engine key of the view of the CPU's table key whose pages and kinds the cache holds: the engine's current
    /// one, once the cache followed it ([`Cache::follow`]).
    pub(crate) const fn view(&self) -> TableKey {
        self.view
    }

    /// The engine's views changed by `change` (the chains handed it over, [`Chains::hand_over`]); the cache follows
    /// it once the engine made it ([`Cache::follow`]).
    ///
    /// [`Chains::hand_over`]: crate::path::Chains::hand_over
    pub(crate) fn queue(&mut self, change: ViewChange) {
        self.changes.push(change);
    }

    /// Whether a change of the engine's views waits for the cache to follow it.
    #[inline]
    pub(crate) fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    /// The page view and the image entries follow the changes of the engine's views since the last call, in their
    /// order, once the engine of `mem` made them (between runs at once, during a run when it ends): a switch parks
    /// the current view and takes the key's, whose pages and kinds that a flip changed while it was parked `mem` gets
    /// now, or a fresh one, every page slow and every kind clear, as the engine's fresh view; an evicted view, a
    /// parked one ([`Cache::evict_view`]), goes.
    pub(crate) fn follow(&mut self, mem: &mut dyn GuestMem) {
        let mut changes = std::mem::take(&mut self.changes);
        for change in changes.drain(..) {
            match change {
                ViewChange::Switch(key) => self.switch_view(key, mem),
                ViewChange::Evict(key) => self.evict_view(key),
            }
        }
        self.changes = changes;
    }

    /// The pages of a fresh view: every page of the view slow, unmarked.
    fn fresh_pages(&self) -> Vec<Slow> {
        let slow = |page| Slow {
            bits: PageBits::SlowAccess,
            ..Slow::fast(page)
        };
        self.placements.numbers().map(slow).collect()
    }

    /// The cache's views switch to the view of `key` ([`Cache::follow`]); the current key's changes nothing, as the
    /// engine's switch does. The pages of the lists with no step come over from the current view
    /// ([`Cache::plain_run`]).
    fn switch_view(&mut self, key: TableKey, mem: &mut dyn GuestMem) {
        if key == self.view {
            return;
        }
        let (mut slow, mut pending) = match self.parked.iter().position(|v| v.key == key) {
            Some(at) => {
                let view = self.parked.swap_remove(at);
                (view.slow, view.pending)
            }
            None => (self.fresh_pages(), Vec::new()),
        };
        // A page of a list with no step is alike in every view, as a flip or a tap slows it in each: the view takes
        // it as the current one has it, the engine its bits where they differ.
        for (i, _) in self.plain.iter().enumerate().filter(|(_, plain)| **plain) {
            let current = self.slow[i];
            if slow[i].bits != current.bits {
                pending.push(i);
            }
            slow[i] = current;
        }
        let current = std::mem::replace(&mut self.slow, slow);
        let was = std::mem::replace(&mut self.view, key);
        for &i in &pending {
            let s = self.slow[i];
            mem.set_page_bits(s.page << PAGE_BITS, s.bits);
        }
        // The pending list goes with the view parked now, so a flip while it is parked allocates nothing.
        pending.clear();
        self.parked.push(ParkedPages {
            key: was,
            slow: current,
            pending,
        });
        self.images.switch(key, mem);
    }

    /// The view of `key`, a parked one, goes with its pages and kinds ([`Cache::follow`]). The chains never evict the
    /// current view: its tuple holds each CPU port's current key, which no table of the port loses (`path.rs`); the
    /// views they evict follow the switch they are handed over after.
    fn evict_view(&mut self, key: TableKey) {
        self.parked.retain(|v| v.key != key);
        self.images.evict(key);
    }

    /// Marks the hold past the bits `id` woken. Out of line: it is rare.
    #[cold]
    #[inline(never)]
    fn wake_over(&mut self, id: u32) {
        self.woken |= HOLD_OVER;
        if let Err(at) = self.woken_over.binary_search(&id) {
            self.woken_over.insert(at, id);
        }
    }

    /// Hands what a flip marked stale since the last call to `drop`, which drops it from its chain if it's still
    /// there, and forgets the marks.
    #[inline]
    pub(crate) fn take_places(&mut self, drop: impl FnMut(Marked)) {
        // One test where nothing is marked: the place index's hit path.
        if !self.places.marked.is_empty() {
            self.places.take(drop);
        }
    }

    /// Whether a flip marked a place stale since the last take, for the tests.
    #[cfg(test)]
    pub(crate) const fn marks_places(&self) -> bool {
        !self.places.marked.is_empty()
    }

    /// The number of parked page views and of parked views of the image entries, for the tests of their eviction.
    #[cfg(test)]
    pub(crate) const fn parked_views(&self) -> (usize, usize) {
        (self.parked.len(), self.images.parked_views())
    }

    /// Whether a flip woke the hold of listing `id` since it was last asked; the mark goes. A hold that ends takes
    /// its mark too, so the next hold of its bit or id starts unmarked.
    pub(crate) fn take_woken(&mut self, id: ListingId) -> bool {
        match id {
            ListingId::Bit(i) => {
                let woken = self.woken & i.bit() != 0;
                self.woken &= !i.bit();
                woken
            }
            ListingId::Over(id) => self.woken & HOLD_OVER != 0 && self.take_over(id),
        }
    }

    /// [`Cache::take_woken`] of the hold past the bits `id`, while one is marked.
    #[cold]
    #[inline(never)]
    fn take_over(&mut self, id: u32) -> bool {
        let Ok(at) = self.woken_over.binary_search(&id) else {
            return false;
        };
        self.woken_over.remove(at);
        if self.woken_over.is_empty() {
            self.woken &= !HOLD_OVER;
        }
        true
    }

    /// Sets the load kind of image entry `id` (`mem` gets its slot's kind byte); one kind flip if the byte changed.
    pub(crate) fn set_load_kind(&mut self, id: u32, mem: &mut dyn GuestMem) {
        if self.images.set_load(id, mem) {
            self.counts.count(Counter::KindFlips, 1);
        }
    }

    /// Sets the store kind of image entry `id` (`mem` gets its slot's kind byte); one kind flip if the byte changed.
    pub(crate) fn set_store_kind(&mut self, id: u32, mem: &mut dyn GuestMem) {
        if self.images.set_store(id, mem) {
            self.counts.count(Counter::KindFlips, 1);
        }
    }

    /// Makes image entry `id` a view of `value` until `expiry`, if it has one (`mem` gets the value and the kind
    /// byte); one kind flip if the byte changed.
    pub(crate) fn set_view(
        &mut self,
        id: u32,
        view: (u32, Option<Instant>),
        mem: &mut dyn GuestMem,
    ) {
        if self.images.set_view(id, view, mem) {
            self.counts.count(Counter::KindFlips, 1);
        }
    }

    /// Makes image entry `id` a formula of `record` (`mem` gets the record and the kind byte); one kind flip if the
    /// byte changed.
    pub(crate) fn set_formula(&mut self, id: u32, record: &FormulaRecord, mem: &mut dyn GuestMem) {
        if self.images.set_formula(id, record, mem) {
            self.counts.count(Counter::KindFlips, 1);
        }
    }

    /// Clears the timed views whose expiry is at or before `at` (`mem` gets the bytes); one kind flip per byte that
    /// changed.
    pub(crate) fn expire_views(&mut self, at: Instant, mem: &mut dyn GuestMem) {
        let changed = self.images.expire(at, mem);
        self.counts.count(Counter::KindFlips, changed);
    }

    /// Clears the kind of image entry `id` (a cell its place's walk read changed; `mem` gets the byte); one kind flip
    /// if the byte changed.
    fn clear_kind(&mut self, id: u32, mem: &mut dyn GuestMem) {
        if self.images.clear(id, mem) {
            self.counts.count(Counter::KindFlips, 1);
        }
    }

    /// Clears the kind of every image entry (`mem` gets the bytes); one kind flip per byte that changed.
    pub(crate) fn clear_kinds(&mut self, mem: &mut dyn GuestMem) {
        let changed = self.images.clear_all(mem);
        self.counts.count(Counter::KindFlips, changed);
    }

    /// The page of the page view at index `i` (its entry or one of a run of them, [`PageRun::entries`], which the cells
    /// its walks read list) becomes slow for every access unless it is (`mem` is told, the counters count it); a flip
    /// reached it either way.
    fn slow_page(&mut self, i: u32, mem: &mut dyn GuestMem) {
        self.slow_index(i as usize, mem);
    }

    /// [`Cache::slow_page`] of the page at position `i` of the view; a place's teaching of its stores goes too. The
    /// caller slows it in the parked views ([`Cache::slow_parked`]).
    fn slow_index(&mut self, i: usize, mem: &mut dyn GuestMem) {
        let s = &mut self.slow[i];
        s.stores = false;
        if s.bits != PageBits::SlowAccess {
            s.bits = PageBits::SlowAccess;
            mem.set_page_bits(s.page << PAGE_BITS, PageBits::SlowAccess);
            self.counts.count(Counter::CacheSlowed, 1);
        }
    }

    /// The page at position `i` of the view turns slow in every parked view too ([`Cache::slow_index`]): the cells a
    /// place read are the same whichever key's table it is in.
    fn slow_parked(&mut self, i: usize) {
        for view in &mut self.parked {
            view.slow_index(i);
        }
    }

    /// What the per-master view knows about JIT page `page` of the addresses of `master`.
    #[inline]
    pub(crate) fn mastered(&self, master: MasterId, page: u32) -> MasterPage {
        let e = self.masters[usize::from(mastered_index(master, page).index())];
        if e.slot != Some(master.index()) || e.page != page {
            return MasterPage::Nothing;
        }
        e.host.map_or(MasterPage::Generic, MasterPage::Host)
    }

    /// What a walk of the table of `master` for JIT page `page` of its addresses taught: `host` the delta from
    /// the page's addresses to the guest memory they reach and whether it is writable (`None`: the page reaches
    /// no guest memory as a whole, or a deferred writer other than `master` covers a byte of it); `learn` what the
    /// answers read. Kept if the answers hold for more than one access: as the page's guest memory if they read no
    /// attribute, otherwise as the generic path. A generic-path entry never replaces a guest-memory entry at its
    /// index (that page keeps its fast entry; this one learns again at its next access); a guest-memory entry
    /// replaces any. The entry kept, which the cells the walk read list next (`None`: nothing kept).
    pub(crate) fn learned_mastered(
        &mut self,
        (master, page): (MasterId, u32),
        host: Option<(u32, bool)>,
        learn: &Learn,
    ) -> Option<EntryIndex> {
        if !learn.kept() {
            return None;
        }
        let host = host
            .filter(|_| learn.attrs().is_empty())
            .map(|(delta, writable)| Mastered { delta, writable });
        let i = mastered_index(master, page);
        let entry = &mut self.masters[usize::from(i.index())];
        if host.is_none() && entry.host.is_some() {
            return None;
        }
        *entry = Entry {
            slot: Some(master.index()),
            page,
            host,
        };
        Some(EntryIndex::Mastered(i))
    }

    /// The run of all pages of the page view's placement `k` (by page number); `None` past the last.
    pub(crate) fn placement(&self, k: usize) -> Option<PageRun> {
        self.placements.placement(k)
    }

    /// The state of the JIT page numbered `page` (a page outside every placement: fast, unmarked).
    fn page(&self, page: u32) -> Slow {
        self.placements
            .index(page)
            .map_or(Slow::fast(page), |i| self.slow[i.get()])
    }

    /// The machine bits the page view gives the JIT page numbered `page`.
    pub(crate) fn bits(&self, page: u32) -> PageBits {
        self.page(page).bits
    }

    /// Forgets what the views learned (a restore, `System::tables_changed`): the per-master view keeps nothing. The
    /// page bits `mem` holds (`slow`, learned again at once by the caller) and the counters stay; the cells keep their
    /// readers, which only means a learn again at a flip. The places' marks stay too: the
    /// chains are no view of the cache, and drop the marked places at their next access.
    pub(crate) fn clear(&mut self) {
        self.masters = [Entry::default(); MASTERED_ENTRIES];
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
