use sim_engine::{PAGE_BITS, PageBits};
use sim_periph::{EntryIndex, EntryMasks, EntryReaders, Learn, MasterId};
use sim_types::mem::AttrSet;

use std::ops::Range;

use super::{Cache, Flips, MasterPage, Mastered, PageRun, mastered_index};
use crate::cells::{MachineCell, MachineCells};
use crate::host::{GuestMem, page_bits};
use crate::recorder::Counts;
use sim_profile::Counter;

/// One JIT page.
const P: u32 = 1 << PAGE_BITS;
/// The JIT page of RAM at `0x2000_0000`.
const RAM_PAGE: u32 = 0x2000_0000 >> PAGE_BITS;

/// A cache whose page view has the JIT pages 0 to 0x2F (a memory region from address 0), all fast as the engine
/// maps them.
fn cache() -> Cache {
    let mut cache = Cache::new();
    cache.chained(&[(0, 0x30 << PAGE_BITS)]);
    cache
}

/// [`cache`] with every page slow, as the start makes them, and then the pages of `fast` taught fast by a load's and
/// a store's place.
fn taught(fast: &[u32]) -> Cache {
    let mut cache = cache();
    cache.all_slow(&mut Vec::new());
    for &page in fast {
        learned(&mut cache, page, false, &mut Vec::new());
        learned(&mut cache, page, true, &mut Vec::new());
    }
    cache
}

/// The run of the JIT pages numbered `pages` of the page view of `cache`, inside one placement.
fn run(cache: &Cache, pages: Range<u32>) -> PageRun {
    let mut k = 0;
    while let Some(placement) = cache.placement(k) {
        if placement.start() <= pages.start && pages.end <= placement.end() {
            return placement.split_at(pages.start).1.split_at(pages.end).0;
        }
        k += 1;
    }
    panic!("pages {pages:?} outside every placement");
}

/// memory-access.md "Three views of the one cache": the machine bits of the pages a learn flipped go to `mem` as the
/// page view has them (none: fast).
#[test]
fn page_bits_go_to_the_pages_of_guest_memory_by_the_page_view() {
    let mut cache = Cache::new();
    cache.chained(&[(0x2000_0000, 0x1000)]);
    let mut mem = Bits::default();
    cache.all_slow(&mut Vec::new());
    page_bits(&cache, &mut mem, &[RAM_PAGE]);
    learned(&mut cache, RAM_PAGE, false, &mut Vec::new());
    learned(&mut cache, RAM_PAGE, true, &mut Vec::new());
    page_bits(&cache, &mut mem, &[RAM_PAGE]);
    assert_eq!(
        mem.0,
        [
            (0x2000_0000, PageBits::SlowAccess),
            (0x2000_0000, PageBits::Fast)
        ]
    );
}

/// Guest memory that records the page bits it is handed.
#[derive(Default)]
struct Bits(Vec<(u32, PageBits)>);

impl GuestMem for Bits {
    fn read(&self, _: u32, _: &mut [u8]) -> bool {
        false
    }

    fn write(&mut self, _: u32, _: &[u8]) -> bool {
        false
    }

    fn set_page_bits(&mut self, page: u32, bits: PageBits) {
        self.0.push((page, bits));
    }
}

/// The readers `entries` as one cell change hands them over.
fn changed(entries: &[EntryIndex]) -> EntryReaders {
    let mut cell = EntryMasks::default();
    for &e in entries {
        cell.register(0, e);
    }
    let mut union = EntryReaders::default();
    cell.flip(&[(0, 1)], &mut union);
    union
}

/// The page entry of the JIT page numbered `page` of the page view of `cache` (by its index in the view).
fn page_entry(cache: &Cache, page: u32) -> EntryIndex {
    let one = run(cache, page..page + 1);
    let entries: Vec<_> = one.entries().collect();
    assert_eq!(entries.len(), 1, "a lone page's entry");
    assert_eq!(
        run(cache, page..page).entries().count(),
        0,
        "an empty run's none"
    );
    entries[0]
}

/// What a place of a CPU access to the JIT page numbered `page` of the page view of `cache` taught, a store's if
/// `store` ([`Cache::learned_place_page`]).
fn learned(cache: &mut Cache, page: u32, store: bool, flipped: &mut Vec<u32>) {
    let one = run(cache, page..page + 1).pages().next().unwrap();
    cache.learned_place_page(one, store, flipped);
}

/// memory-access.md "Invalidation": a flip costs O(the entries a changed cell lists): the pages slow at once, the
/// per-master ones go; one flip counts per cell change.
#[test]
fn a_flip_reaches_exactly_the_entries_it_names() {
    let (mut cache, mut mem) = (taught(&[0x10, 0x11]), Bits::default());
    cache.counts = Counts::counting();
    let master = MasterId::new(2);
    let learn = Learn::new();
    let kept = cache.learned_mastered((master, 3), Some((0x100, true)), &learn);
    assert_eq!(kept, Some(EntryIndex::Mastered(mastered_index(master, 3))));
    cache.flip(&changed(&[]), &mut mem);
    assert!(mem.0.is_empty(), "an empty set flips nothing");
    cache.flip(&changed(&[page_entry(&cache, 0x11)]), &mut mem);
    assert_eq!(
        mem.0,
        [(0x11 << PAGE_BITS, PageBits::SlowAccess)],
        "only the page it names"
    );
    assert_eq!(
        (cache.bits(0x11), cache.bits(0x10)),
        (PageBits::SlowAccess, PageBits::Fast)
    );
    a_flip_drops_a_per_master_entry_and_counts_once((cache, mem), master);
}

/// The second half of [`a_flip_reaches_exactly_the_entries_it_names`]: the per-master entry goes, a page slow
/// already tells `mem` nothing, and the two flips counted one each.
fn a_flip_drops_a_per_master_entry_and_counts_once(
    (mut cache, mut mem): (Cache, Bits),
    master: MasterId,
) {
    assert!(matches!(cache.mastered(master, 3), MasterPage::Host(_)));
    let mastered = EntryIndex::Mastered(mastered_index(master, 3));
    cache.flip(&changed(&[mastered, page_entry(&cache, 0x11)]), &mut mem);
    assert_eq!(cache.mastered(master, 3), MasterPage::Nothing);
    assert_eq!(mem.0.len(), 1, "a slow page tells mem nothing");
    assert_eq!(
        (
            cache.counts.get(Counter::CacheFlips),
            cache.counts.get(Counter::CacheSlowed)
        ),
        (2, 1)
    );
}

/// The per-master view keeps what holds: guest memory for answers that read no attribute, the generic path for
/// others, nothing for an answer that holds once; a generic-path entry never replaces a guest-memory entry.
#[test]
fn a_per_master_entry_keeps_only_answers_that_hold() {
    let mut cache = cache();
    let master = MasterId::new(1);
    let mut once = Learn::new();
    once.once();
    assert_eq!(
        cache.learned_mastered((master, 5), Some((0x100, true)), &once),
        None
    );
    assert_eq!(cache.mastered(master, 5), MasterPage::Nothing);
    let mut attrs = Learn::new();
    attrs.read(AttrSet::PRIVILEGE);
    assert!(
        cache
            .learned_mastered((master, 7), Some((0x100, true)), &attrs)
            .is_some()
    );
    assert_eq!(cache.mastered(master, 7), MasterPage::Generic);
    let memory = Some((0x100, true));
    assert!(
        cache
            .learned_mastered((master, 3), memory, &Learn::new())
            .is_some()
    );
    let other = 3 ^ (1 << 6);
    assert_eq!(mastered_index(master, other), mastered_index(master, 3));
    assert_eq!(
        cache.learned_mastered((master, other), None, &Learn::new()),
        None
    );
    assert_eq!(
        cache.mastered(master, 3),
        MasterPage::Host(Mastered {
            delta: 0x100,
            writable: true
        })
    );
    cache.clear();
    assert_eq!(
        cache.mastered(master, 3),
        MasterPage::Nothing,
        "a clear drops it"
    );
}

/// A guest-memory entry replaces a generic-path entry at its index (for GPDMA1, master 6, the SRAM1 page 0x20021
/// takes the entry of the GPIOA page 0x42021): the generic-path page then knows nothing.
#[test]
fn a_guest_memory_entry_replaces_a_generic_path_entry_at_its_index() {
    let mut cache = cache();
    let master = MasterId::new(6);
    let (memory, window) = (0x20021, 0x42021);
    assert_eq!(
        mastered_index(master, memory),
        mastered_index(master, window)
    );
    cache.learned_mastered((master, window), None, &Learn::new());
    assert_eq!(cache.mastered(master, window), MasterPage::Generic);
    let kept = cache.learned_mastered((master, memory), Some((0x100, true)), &Learn::new());
    assert_eq!(
        kept,
        Some(EntryIndex::Mastered(mastered_index(master, memory)))
    );
    assert_eq!(
        cache.mastered(master, memory),
        MasterPage::Host(Mastered {
            delta: 0x100,
            writable: true
        })
    );
    assert_eq!(
        cache.mastered(master, window),
        MasterPage::Nothing,
        "replaced"
    );
}

/// memory-access.md "Invalidation": a flip that reaches a page already slow tells `mem` nothing and counts no slowed
/// page. The page lists a machine cell as a place taught it, then a tap made it slow, and the cell changes.
#[test]
fn a_flip_of_a_page_slow_already_tells_mem_nothing() {
    let (mut cache, mut mem) = (taught(&[0x10]), Bits::default());
    cache.counts = Counts::counting();
    let mut cells = MachineCells::default();
    let line = MachineCell::Grant(0);
    cells.register_entry(line.cell_ref().cell.index(), page_entry(&cache, 0x10));
    cache.slow_at(0x10, &mut mem);
    mem.0.clear();
    cache.counts = Counts::counting();
    cells.set(
        line,
        &mut Flips {
            cache: &mut cache,
            mem: &mut mem,
        },
    );
    assert_eq!(cache.bits(0x10), PageBits::SlowAccess);
    assert!(mem.0.is_empty(), "the bits did not change");
    assert_eq!(
        (
            cache.counts.get(Counter::CacheFlips),
            cache.counts.get(Counter::CacheSlowed)
        ),
        (1, 0)
    );
}

/// A page view of three memory regions: pages 1 to 3, 9 and 10, and 0x201 (the one whole page of the bytes from
/// half a page before it to its end).
fn three_placements() -> Cache {
    let mut cache = Cache::new();
    cache.chained(&[(P, 3 * P), (9 * P, 2 * P), (0x201 * P - P / 2, P + P / 2)]);
    cache
}

/// The page view has the whole JIT pages of every memory region, each apart: the first and last page of a
/// region, none of a gap or of a partial page, and a page outside the view is fast.
#[test]
fn the_page_view_has_the_whole_pages_of_every_placement() {
    let mut cache = three_placements();
    let spans: Vec<_> = (0..4)
        .map(|k| cache.placement(k).map(|p| p.start()..p.end()))
        .collect();
    assert_eq!(spans, [Some(1..4), Some(9..11), Some(0x201..0x202), None]);
    cache.all_slow(&mut Vec::new());
    let viewed =
        |c: &Cache| [1, 3, 4, 5, 9, 10, 0x200, 0x201].map(|p| c.slow_run(p, false).is_some());
    assert_eq!(
        viewed(&cache),
        [true, true, false, false, true, true, false, true]
    );
    let mut flipped = Vec::new();
    for page in [1, 2, 9, 0x201] {
        learned(&mut cache, page, false, &mut flipped);
    }
    assert_eq!(flipped, [1, 2, 9, 0x201]);
    let slow = |c: &Cache| [1, 2, 3, 9, 10, 0x201].map(|p| c.bits(p) == PageBits::SlowAccess);
    assert_eq!(
        slow(&cache),
        [false, false, true, false, true, false],
        "each page apart"
    );
    for outside in [0, 4, 5, 0x200, u32::MAX >> PAGE_BITS] {
        assert_eq!(cache.bits(outside), PageBits::Fast);
    }
}

/// A flip names a page by its index in the page view and reaches that page's number: page 10 is the fifth page of
/// [`three_placements`], index 4.
#[test]
fn a_flip_reaches_a_page_by_its_index_in_the_view() {
    let mut cache = three_placements();
    cache.all_slow(&mut Vec::new());
    for page in [3, 9, 10] {
        learned(&mut cache, page, false, &mut Vec::new());
        learned(&mut cache, page, true, &mut Vec::new());
    }
    let mut mem = Bits::default();
    assert_eq!(page_entry(&cache, 10), EntryIndex::Page(4));
    cache.flip(&changed(&[EntryIndex::Page(4)]), &mut mem);
    assert_eq!(mem.0, [(10 << PAGE_BITS, PageBits::SlowAccess)]);
    let slowed = |c: &Cache| [3, 9, 10].map(|p| c.bits(p) == PageBits::SlowAccess);
    assert_eq!(slowed(&cache), [false, false, true], "page 10 alone");
}

/// A clear (a restore) keeps the page bits.
#[test]
fn a_clear_keeps_the_page_bits() {
    let (mut cache, mut mem) = (taught(&[0x10]), Bits::default());
    let page = page_entry(&cache, 0x10);
    cache.flip(&changed(&[page]), &mut mem);
    cache.clear();
    assert_eq!(
        [cache.bits(0x20), cache.bits(0x10)],
        [PageBits::SlowAccess; 2],
        "the page bits stay"
    );
}

/// A target of a chain without steps that answers every access with 0.
struct Zero;

impl sim_periph::__private::Parts<sim_periph::access::Neutral> for Zero {
    fn run<R>(
        &mut self,
        _: usize,
        _: impl FnOnce(&mut dyn std::any::Any, &mut sim_periph::model::Effects<'_>) -> R,
    ) -> Result<R, sim_periph::BusError> {
        Err(sim_periph::BusError::Denied)
    }

    fn rules(
        &mut self,
        _: usize,
        _: &sim_periph::access::Request<sim_periph::access::Neutral>,
    ) -> Option<Result<u32, sim_periph::BusError>> {
        None
    }

    fn answer(
        &mut self,
        _: usize,
        _: &sim_periph::access::Request<sim_periph::access::Neutral>,
        _: u32,
    ) -> sim_periph::model::Reply<u32, sim_periph::BusError> {
        sim_periph::model::Reply::ok(0)
    }
}

/// A flip that meets a place, alone or as one entry among others, marks it: the next take hands it over.
#[test]
fn a_flip_marks_the_places_it_names() {
    use sim_periph::access::Request;
    let mut chain = sim_periph::__private::Chain::new(Vec::new(), 0, 0);
    let read = Request::read(4);
    let (_, kept) = chain.access(
        &mut Zero,
        (0, 0),
        (&read, sim_types::Instant::ZERO),
        0..0x100,
    );
    let id = kept.kept().unwrap().0;
    let (mut cache, mut mem) = (taught(&[0x10]), Bits::default());
    cache.place_slots(usize::from(sim_periph::__private::PLACES));
    let page = page_entry(&cache, 0x10);
    cache.flip(&changed(&[page, EntryIndex::Place(id)]), &mut mem);
    cache.flip(&changed(&[EntryIndex::Place(id)]), &mut mem);
    let mut taken = Vec::new();
    cache.take_places(|marked| taken.push(marked));
    assert_eq!(taken, [super::Marked::Place(id)]);
    assert_eq!(
        cache.bits(0x10),
        PageBits::SlowAccess,
        "the page entry beside it"
    );
}

/// A flip marks the holds it names: a hold kept as a bit by its bit, one past the bits by its id (each once, however
/// often a flip names it); a take hands the mark over once, and only its own hold's.
#[test]
fn a_flip_marks_the_holds_it_names_each_by_its_own_name() {
    use crate::held::ListingId;
    let (mut cache, mut mem) = (cache(), Bits::default());
    let (a, b) = (
        sim_periph::HoldIndex::free(0).unwrap(),
        sim_periph::HoldIndex::free(1).unwrap(),
    );
    cache.flip(
        &changed(&[EntryIndex::Hold(a), EntryIndex::HoldOver(7)]),
        &mut mem,
    );
    cache.flip(
        &changed(&[EntryIndex::HoldOver(7), EntryIndex::HoldOver(3)]),
        &mut mem,
    );
    assert!(!cache.take_woken(ListingId::Bit(b)), "not named");
    assert!(cache.take_woken(ListingId::Bit(a)));
    assert!(!cache.take_woken(ListingId::Bit(a)), "taken once");
    assert!(!cache.take_woken(ListingId::Over(5)), "not named");
    assert!(cache.take_woken(ListingId::Over(7)));
    assert!(!cache.take_woken(ListingId::Over(7)), "taken once");
    assert!(cache.take_woken(ListingId::Over(3)));
    assert!(!cache.take_woken(ListingId::Over(3)), "none left");
    assert!(mem.0.is_empty(), "a hold tells guest memory nothing");
}

/// The page view of a core whose ports an interconnect attaches: the whole JIT pages of every memory region, in
/// order of their bases whatever the order of the regions (a region of SRAM's three pages given before the flash's
/// one page, and the part of a page a region holds only in part outside the view), all fast as the engine maps
/// them, until the start makes every page slow.
#[test]
fn the_chained_page_view_has_the_whole_pages_of_every_region_and_starts_slow() {
    let mut cache = cache();
    cache.chained(&[(0x2000_0000, 3 * P), (0x0800_0000, P + P / 2)]);
    let flash = 0x0800_0000 >> PAGE_BITS;
    assert_eq!(
        cache.placement(0).map(|r| (r.start(), r.end())),
        Some((flash, flash + 1))
    );
    assert_eq!(
        cache.placement(1).map(|r| (r.start(), r.end())),
        Some((RAM_PAGE, RAM_PAGE + 3))
    );
    assert_eq!(
        cache.placement(2),
        None,
        "no page of the old view's RAM at 0"
    );
    assert_eq!(cache.bits(RAM_PAGE), PageBits::Fast);
    let mut flipped = Vec::new();
    cache.all_slow(&mut flipped);
    assert_eq!(flipped, [flash, RAM_PAGE, RAM_PAGE + 1, RAM_PAGE + 2]);
    assert_eq!(cache.bits(RAM_PAGE + 2), PageBits::SlowAccess);
    flipped.clear();
    cache.all_slow(&mut flipped);
    assert!(flipped.is_empty(), "slow already: no bits change");
}

/// memory-access.md "Three views of the one cache", on places: each direction's place teaches its own. A load makes
/// a page `SlowStore`, a store then `Fast`; a store first keeps the page slow until a load teaches it, then `Fast`. A
/// page fast in a direction reads as such ([`Cache::is_fast`]); a page slow in a direction is a run of one page a place
/// can teach, and a page fast in it or outside the view is none ([`Cache::slow_run`]).
#[test]
fn each_direction_s_place_teaches_its_own_half_of_a_page() {
    let mut cache = cache();
    cache.chained(&[(0x2000_0000, 2 * P)]);
    let mut flipped = Vec::new();
    cache.all_slow(&mut flipped);
    flipped.clear();
    let (a, b) = (RAM_PAGE, RAM_PAGE + 1);
    let slow = |cache: &Cache, page, store| {
        (cache.slow_run(page, store)).map(|run| (run.start(), run.len()))
    };
    assert_eq!(slow(&cache, a, false), Some((a, 1)), "a slow page: its run");
    learned(&mut cache, a, false, &mut flipped);
    assert_eq!(
        (slow(&cache, a, false), slow(&cache, a, true)),
        (None, Some((a, 1))),
        "fast for loads: no run to teach them"
    );
    assert_eq!(
        (
            cache.bits(a),
            cache.is_fast(a, false),
            cache.is_fast(a, true)
        ),
        (PageBits::SlowStore, true, false)
    );
    learned(&mut cache, a, true, &mut flipped);
    assert_eq!(cache.bits(a), PageBits::Fast);
    learned(&mut cache, b, true, &mut flipped);
    assert_eq!(
        (
            cache.bits(b),
            cache.is_fast(b, true),
            cache.is_fast(b, false)
        ),
        (PageBits::SlowAccess, true, false)
    );
    learned(&mut cache, b, false, &mut flipped);
    assert_eq!(cache.bits(b), PageBits::Fast);
    assert_eq!(
        flipped,
        [a, a, b],
        "the store before the load changed no bits"
    );
    assert_eq!(
        (slow(&cache, 0x30, false), slow(&cache, 0x30, true)),
        (None, None),
        "outside the view: nothing to teach"
    );
    assert!(
        cache.is_fast(0x30, true),
        "outside the view: as the engine maps it"
    );
}

/// memory-access.md "Invalidation", on places: a flip of a cell a page's place read, and a tap on its bytes
/// ([`Cache::slow_at`]), make the page slow for every access at once and forget what the places taught for its
/// stores, so a load alone teaches it `SlowStore` again; a tap on a page outside the view changes nothing.
#[test]
fn a_flip_or_a_tap_slows_a_chained_page_and_forgets_its_stores() {
    let (mut cache, mut mem) = (cache(), Bits::default());
    cache.chained(&[(0x2000_0000, 2 * P)]);
    let (a, b) = (RAM_PAGE, RAM_PAGE + 1);
    let mut flipped = Vec::new();
    for page in [a, b] {
        learned(&mut cache, page, true, &mut flipped);
        learned(&mut cache, page, false, &mut flipped);
    }
    cache.flip(&changed(&[page_entry(&cache, a)]), &mut mem);
    cache.slow_at(b, &mut mem);
    cache.slow_at(0x30, &mut mem);
    let slow = |page: u32| (page << PAGE_BITS, PageBits::SlowAccess);
    assert_eq!(mem.0, [slow(a), slow(b)]);
    for page in [a, b] {
        assert!(!cache.is_fast(page, true), "the stores forgotten");
        learned(&mut cache, page, false, &mut flipped);
        assert_eq!(cache.bits(page), PageBits::SlowStore);
    }
}

/// A tap that wants only stores ([`Cache::slow_stores_at`]) makes a fast page slow for stores and keeps its loads, and
/// forgets what a place taught for the stores of a page whose loads are slow, which tells `mem` nothing; a page
/// outside the view changes nothing.
#[test]
fn a_tap_on_stores_slows_only_the_stores_of_a_chained_page() {
    let (mut cache, mut mem) = (cache(), Bits::default());
    cache.chained(&[(0x2000_0000, 2 * P)]);
    let (a, b) = (RAM_PAGE, RAM_PAGE + 1);
    let mut flipped = Vec::new();
    cache.all_slow(&mut flipped);
    for (page, store) in [(a, true), (a, false), (b, true)] {
        learned(&mut cache, page, store, &mut flipped);
    }
    for page in [a, b, 0x30] {
        cache.slow_stores_at(page, &mut mem);
    }
    assert_eq!(mem.0, [(a << PAGE_BITS, PageBits::SlowStore)]);
    let state = |page| (cache.bits(page), cache.is_fast(page, true));
    assert_eq!(
        [state(a), state(b)],
        [(PageBits::SlowStore, false), (PageBits::SlowAccess, false)]
    );
}

/// A switch to the current view's key changes nothing, as the engine's does: the view's pages keep what its places
/// taught, and no view is parked.
#[test]
fn a_switch_to_the_current_key_keeps_the_view() {
    let (mut cache, mut mem) = (cache(), Bits::default());
    cache.chained(&[(0x2000_0000, P)]);
    let mut flipped = Vec::new();
    learned(&mut cache, RAM_PAGE, true, &mut flipped);
    learned(&mut cache, RAM_PAGE, false, &mut flipped);
    assert!(cache.is_fast(RAM_PAGE, true), "taught");
    cache.queue(super::ViewChange::Switch(cache.view()));
    cache.follow(&mut mem);
    assert!(cache.is_fast(RAM_PAGE, true), "still taught");
    assert_eq!(cache.parked_views(), (0, 0), "nothing parked");
}
