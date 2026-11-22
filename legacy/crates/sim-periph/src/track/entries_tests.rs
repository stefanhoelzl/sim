//! The masks of the cache entries that read a table's cells: who reads a cell, what a flip hands over and forgets,
//! and the steady state of a flip.

use super::*;

/// A per-master entry other than [`mastered`]'s: an entry of the dense table.
const MASTER: EntryIndex = EntryIndex::Mastered(MasteredIndex::of(1));
const PAGE: EntryIndex = EntryIndex::Page(5);

fn mastered() -> EntryIndex {
    EntryIndex::Mastered(MasteredIndex::of(3))
}

#[test]
fn the_readers_of_a_cell_are_the_entries_whose_mask_has_it() {
    let mut masks = EntryMasks::default();
    masks.register(0, MASTER);
    masks.register(64, PAGE);
    let readers = masks.readers_of(64);
    assert_eq!(readers.iter().collect::<Vec<_>>(), [PAGE]);
    assert!(masks.readers_of(1).is_empty());
}

#[test]
fn a_flip_of_one_entry_moves_the_last_into_its_place_and_finds_it_there() {
    let mut masks = EntryMasks::default();
    masks.register(0, MASTER);
    masks.register(64, PAGE);
    let mut out = EntryReaders::default();
    masks.flip(&[(0, 1)], &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [MASTER]);
    masks.register(65, PAGE);
    out.clear();
    masks.flip(&[(1, 0b11)], &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [PAGE]);
    assert_eq!(out.changes(), 2, "both cells it read");
    assert!(masks.readers_of(64).is_empty(), "forgotten");
}

#[test]
fn a_flip_of_cells_no_entry_read_hands_over_nothing_and_keeps_the_entries() {
    let mut masks = EntryMasks::default();
    masks.register(0, MASTER);
    masks.register(64, PAGE);
    let mut out = EntryReaders::default();
    masks.flip(&[(0, 0b10), (1, 0b100), (7, 1)], &mut out);
    assert!(
        out.is_empty(),
        "other cells of the read words, and a word beyond them"
    );
    assert_eq!(out.changes(), 0);
    assert_eq!(masks.readers_of(0).iter().collect::<Vec<_>>(), [MASTER]);
    assert_eq!(masks.readers_of(64).iter().collect::<Vec<_>>(), [PAGE]);
}

#[test]
fn a_flip_after_every_entry_went_finds_none_of_the_cells_they_read() {
    let mut masks = EntryMasks::default();
    masks.register(0, MASTER);
    let mut out = EntryReaders::default();
    masks.flip_all(&mut out);
    out.clear();
    masks.register(64, PAGE);
    masks.flip(&[(0, 1)], &mut out);
    assert!(out.is_empty(), "cell 0's reader went");
    masks.flip(&[(1, 1)], &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [PAGE]);
}

#[test]
fn a_warmed_flip_into_a_kept_union_allocates_nothing() {
    let mut masks = EntryMasks::default();
    let mut out = EntryReaders::default();
    let mut round = || {
        masks.register(0, MASTER);
        masks.register(64, PAGE);
        masks.register(64, mastered());
        masks.register(130, EntryIndex::Page(9));
        out.clear();
        masks.flip(&[(1, 1)], &mut out);
        masks.flip_all(&mut out);
        out.iter().count()
    };
    assert_eq!(round(), 4);
    let _ = round();
    let info = allocation_counter::measure(|| {
        let _ = round();
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_flip_of_one_page_entry_forgets_that_page_only() {
    let mut masks = EntryMasks::default();
    let later = EntryIndex::Page(9);
    masks.register(0, PAGE);
    masks.register(64, later);
    let mut out = EntryReaders::default();
    masks.flip(&[(1, 1)], &mut out);
    masks.register(128, later);
    for (dirty, entry) in [((2, 1), later), ((0, 1), PAGE)] {
        out.clear();
        masks.flip(&[dirty], &mut out);
        assert_eq!(out.iter().collect::<Vec<_>>(), [entry]);
    }
}

fn pages(pages: impl IntoIterator<Item = u32>) -> EntryReaders {
    let mut set = EntryReaders::default();
    for p in pages {
        set.insert(EntryIndex::Page(p));
    }
    set
}

#[test]
fn a_run_that_bridges_two_listed_runs_joins_them_into_one() {
    let mut set = pages([3, 5]);
    set.union_with(&pages([4]));
    let listed: Vec<_> = set.iter().collect();
    assert_eq!(listed, [run(3, 2)], "each page once, as one run");
    let mut wide = pages([1, 7, 10]);
    wide.union_with(&pages([2, 3, 4, 5, 6]));
    assert_eq!(
        wide,
        pages([1, 2, 3, 4, 5, 6, 7, 10]),
        "three runs into one"
    );
}

#[test]
fn two_sets_of_the_same_pages_are_equal_whatever_the_order_of_their_inserts() {
    assert_eq!(pages([5, 1]), pages([1, 5]));
    assert_eq!(pages([9, 2, 3, 8]), pages([2, 8, 9, 3]));
    assert_ne!(pages([1, 5]), pages([1, 6]));
}

#[test]
fn a_set_lists_its_mastered_entries_in_index_order_then_its_pages() {
    let mut set = pages([7]);
    let master = |i| EntryIndex::Mastered(MasteredIndex::of(i));
    for entry in [master(63), master(31), master(0)] {
        set.insert(entry);
    }
    let listed: Vec<_> = set.iter().collect();
    assert_eq!(
        listed,
        [master(0), master(31), master(63), EntryIndex::Page(7)]
    );
}

#[test]
fn a_set_lists_its_image_entries_last_in_index_order_each_once() {
    let mut set = pages([7]);
    for id in [9, 2, 9, 40_000] {
        set.insert(EntryIndex::Image(id));
    }
    let mut other = EntryReaders::default();
    other.insert(EntryIndex::Image(5));
    other.insert(EntryIndex::Image(2));
    set.union_with(&other);
    let listed: Vec<_> = set.iter().collect();
    let mut expected = vec![EntryIndex::Page(7)];
    expected.extend([2, 5, 9, 40_000].map(EntryIndex::Image));
    assert_eq!(listed, expected);
    assert!(set.contains(EntryIndex::Image(5)) && !set.contains(EntryIndex::Image(6)));
    set.clear();
    assert!(set.is_empty());
    set.insert(EntryIndex::Image(1));
    assert!(!set.is_empty(), "an image entry alone is a member");
}

/// The place of chain 0 in slot `slot` of the generation `generation`.
fn place(slot: u8, generation: u32) -> EntryIndex {
    EntryIndex::Place(crate::walk::PlaceId::of(0, slot, generation))
}

#[test]
fn a_set_lists_its_places_last_in_id_order_each_once() {
    let mut set = EntryReaders::default();
    set.insert(EntryIndex::Image(4));
    for p in [place(3, 0), place(1, 2), place(3, 0), place(1, 1)] {
        set.insert(p);
    }
    let mut other = EntryReaders::default();
    other.insert(place(3, 0));
    other.insert(place(2, 0));
    set.union_with(&other);
    let listed: Vec<_> = set.iter().collect();
    let expected = [
        EntryIndex::Image(4),
        place(1, 1),
        place(1, 2),
        place(2, 0),
        place(3, 0),
    ];
    assert_eq!(listed, expected);
    assert!(set.contains(place(1, 1)) && !set.contains(place(1, 3)));
    set.clear();
    assert!(set.is_empty());
    set.insert(place(0, 0));
    assert!(!set.is_empty(), "a place alone is a member");
}

/// A selector's key lists between the image entries and the places, each once, and is no image entry of a table; a
/// flip of a cell it read hands it out.
#[test]
fn a_set_lists_its_selectors_between_the_image_entries_and_the_places() {
    let mut set = EntryReaders::default();
    for entry in [
        place(0, 1),
        EntryIndex::Selector(7),
        EntryIndex::Image(u32::MAX),
    ] {
        set.insert(entry);
    }
    set.insert(EntryIndex::Selector(2));
    set.insert(EntryIndex::Selector(7));
    let listed: Vec<_> = set.iter().collect();
    let expected = [
        EntryIndex::Image(u32::MAX),
        EntryIndex::Selector(2),
        EntryIndex::Selector(7),
        place(0, 1),
    ];
    assert_eq!(listed, expected);
    assert!(set.contains(EntryIndex::Selector(2)) && !set.contains(EntryIndex::Selector(3)));
    let mut masks = EntryMasks::default();
    masks.register(4, EntryIndex::Selector(0));
    masks.register(6, EntryIndex::Image(1));
    assert_eq!(masks.image_entries(), 1, "a selector is no image entry");
    let mut out = EntryReaders::default();
    masks.flip(&[(0, 1 << 4)], &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [EntryIndex::Selector(0)]);
}

#[test]
fn a_place_listed_again_replaces_the_earlier_place_of_its_slot() {
    let mut masks = EntryMasks::default();
    masks.register(3, place(1, 0));
    masks.register(5, place(1, 0));
    masks.register(9, place(2, 0));
    masks.register(7, place(1, 1));
    masks.register(11, EntryIndex::Image(4));
    assert_eq!(masks.image_entries(), 1, "the places are no image entries");
    assert_eq!(
        masks.mask_of(place(1, 1)),
        [(0, 1 << 7)],
        "the later place's own cells"
    );
    assert!(
        masks.mask_of(place(1, 0)).is_empty(),
        "the earlier place is no longer listed"
    );
    let mut out = EntryReaders::default();
    masks.flip(&[(0, 1 << 3 | 1 << 5)], &mut out);
    assert!(
        out.is_empty(),
        "the cells only the earlier place read list no one"
    );
    masks.flip(&[(0, 1 << 7 | 1 << 9)], &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [place(1, 1), place(2, 0)]);
}

#[test]
fn an_image_entry_on_two_words_flips_once_through_either_and_its_warm_round_allocates_nothing() {
    let image = EntryIndex::Image(77);
    let mut masks = EntryMasks::default();
    let mut out = EntryReaders::default();
    let mut round = |word: u32| {
        masks.register(3, image);
        masks.register(130, image);
        out.clear();
        masks.flip(&[(word, if word == 0 { 1 << 3 } else { 1 << 2 })], &mut out);
        let left = masks.readers_of(3).is_empty() && masks.readers_of(130).is_empty();
        (out.iter().eq([image]), out.changes(), left)
    };
    assert_eq!(round(0), (true, 1, true), "through the first word");
    assert_eq!(round(2), (true, 1, true), "through the other word");
    let info = allocation_counter::measure(|| {
        for i in 0..1_000 {
            let (once, changes, left) = round(if i % 2 == 0 { 0 } else { 2 });
            assert!(once && changes == 1 && left);
        }
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_table_lists_only_the_image_entries_that_read_its_cells() {
    let mut masks = EntryMasks::default();
    for id in [4, 1, 3] {
        masks.register(id, EntryIndex::Image(id * 1_000));
    }
    masks.register(64, MASTER);
    assert_eq!(masks.index.images.len(), 3);
    let mut out = EntryReaders::default();
    masks.flip(&[(0, 1 << 3)], &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [EntryIndex::Image(3_000)]);
    assert_eq!(
        masks
            .index
            .images
            .iter()
            .map(|&(id, _)| id)
            .collect::<Vec<_>>(),
        [1_000, 4_000]
    );
    assert_eq!(
        masks.readers_of(1).iter().collect::<Vec<_>>(),
        [EntryIndex::Image(1_000)]
    );
    masks.flip_all(&mut out);
    assert_eq!(masks.index.images, []);
}

/// Whether a listed entry read a cell is exact: an entry a flip forgot no longer counts, though the word's superset
/// of read bits keeps its bit, and an entry on another cell of the word counts for that cell only.
#[test]
fn whether_an_entry_reads_a_cell_counts_only_the_entries_listed_on_it_now() {
    let flipped = mastered();
    let mut masks = EntryMasks::default();
    masks.register(1, flipped);
    masks.register(2, PAGE);
    assert!(masks.reads(0, 1 << 1), "listed");
    let mut out = EntryReaders::default();
    masks.flip(&[(0, 1 << 1)], &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [flipped]);
    assert!(!masks.reads(0, 1 << 1), "the flipped entry went");
    assert!(masks.reads(0, 1 << 2), "the other cell's entry stays");
    assert!(!masks.reads(0, 1), "a cell no entry read");
    assert!(!masks.reads(5, 1), "a word beyond the table");
}

/// The mask of an entry is the cells it read as sorted (word, bits) pairs; an entry not listed has none.
#[test]
fn the_mask_of_an_entry_is_the_cells_it_read_by_word() {
    let mut masks = EntryMasks::default();
    masks.register(130, MASTER);
    masks.register(3, MASTER);
    masks.register(5, MASTER);
    masks.register(3, PAGE);
    assert_eq!(masks.mask_of(MASTER), [(0, 1 << 3 | 1 << 5), (2, 1 << 2)]);
    assert_eq!(masks.mask_of(PAGE), [(0, 1 << 3)]);
    assert_eq!(masks.mask_of(mastered()), []);
}

/// The hold kept as bit `i`.
const fn hold(i: u8) -> EntryIndex {
    EntryIndex::Hold(HoldIndex(i))
}

#[test]
fn a_set_lists_its_holds_after_its_places_in_id_order_each_once() {
    let mut set = EntryReaders::default();
    set.insert(hold(7));
    set.insert(place(1, 0));
    set.insert(hold(2));
    let mut other = EntryReaders::default();
    other.insert(hold(7));
    other.insert(hold(5));
    set.union_with(&other);
    let listed: Vec<_> = set.iter().collect();
    let holds = [2, 5, 7].map(hold);
    assert_eq!(listed, [&[place(1, 0)][..], &holds].concat());
    assert!(set.contains(hold(5)) && !set.contains(hold(6)));
    set.clear();
    set.insert(hold(0));
    assert!(!set.is_empty(), "a hold alone is a member");
}

/// A hold index is the lowest bit a mask of holds doesn't hold, below 63: bit 63 of a set's mask says it holds a
/// hold past the bits.
#[test]
fn a_hold_index_is_the_lowest_free_bit_below_63() {
    assert_eq!(HoldIndex::free(0), Some(HoldIndex(0)));
    assert_eq!(HoldIndex::free(0b1011), Some(HoldIndex(2)));
    assert_eq!(HoldIndex::free(u64::MAX >> 2), Some(HoldIndex(62)));
    assert_eq!(HoldIndex::free(u64::MAX >> 1), None, "bit 63 is no hold");
    assert_eq!(HoldIndex::free(u64::MAX), None);
    assert_eq!(HoldIndex(62).bit(), 1 << 62);
    assert_eq!(HOLD_OVER, 1 << HOLD_BITS);
}

/// The holds past the bits: a set lists them after the holds kept as bits, by id, each once; bit 63 of its mask
/// says it holds one; a union takes them, and a clear forgets them.
#[test]
fn a_set_lists_its_holds_past_the_bits_by_id_after_the_bits() {
    let mut set = EntryReaders::default();
    set.insert(EntryIndex::HoldOver(9));
    set.insert(hold(62));
    assert_eq!(set.holds, HOLD_OVER | 1 << 62);
    let mut other = EntryReaders::default();
    other.insert(hold(1));
    set.union_with(&other);
    assert_eq!(set.over, [9], "a union without one takes none");
    other.insert(EntryIndex::HoldOver(4));
    other.insert(EntryIndex::HoldOver(9));
    set.union_with(&other);
    assert_eq!(set.over, [4, 9]);
    let listed: Vec<_> = set.iter().collect();
    let over = [4, 9].map(EntryIndex::HoldOver);
    assert_eq!(listed, [&[hold(1), hold(62)][..], &over].concat());
    assert!(set.contains(EntryIndex::HoldOver(4)) && !set.contains(EntryIndex::HoldOver(5)));
    set.clear();
    assert!(set.is_empty() && set.over.is_empty());
    set.insert(EntryIndex::HoldOver(0));
    assert!(!set.is_empty(), "a hold past the bits alone is a member");
}

/// A table forgets a hold that ended on every cell it read, and only that hold; forgetting an entry that isn't
/// listed changes nothing. Holds kept as bits and holds past them are apart, whatever their numbers.
#[test]
fn a_forgotten_hold_flips_no_more() {
    let mut masks = EntryMasks::default();
    masks.register(3, hold(1));
    masks.register(70, hold(1));
    masks.register(3, hold(2));
    masks.register(4, EntryIndex::HoldOver(1));
    masks.register(70, EntryIndex::HoldOver(2));
    assert_eq!(masks.listed(), 4);
    masks.forget(hold(1));
    masks.forget(hold(9));
    masks.forget(EntryIndex::HoldOver(2));
    masks.forget(EntryIndex::HoldOver(9));
    assert_eq!(masks.listed(), 2);
    let mut out = EntryReaders::default();
    masks.flip(&[(0, 1 << 3 | 1 << 4), (1, 1 << 6)], &mut out);
    let flipped = [hold(2), EntryIndex::HoldOver(1)];
    assert_eq!(out.iter().collect::<Vec<_>>(), flipped);
    assert_eq!(masks.listed(), 0, "a flip forgets what it hands over");
}

/// The entry of the run of the page `first` and the `more` pages after it.
const fn run(first: u32, more: u16) -> EntryIndex {
    EntryIndex::Pages(PageEntries { first, more })
}

/// The pages of a range are as few entries as name them: none for no page, a lone page as its own entry, more as runs
/// of at most `PageEntries::MAX` pages, each naming its pages, up to the last page index.
#[test]
fn a_range_of_pages_is_as_few_entries_as_name_it() {
    let entries = |pages| EntryIndex::pages(pages).collect::<Vec<_>>();
    let mut spent = 7..=7;
    spent.next();
    assert_eq!(entries(spent), [], "no page");
    assert_eq!(entries(7..=7), [EntryIndex::Page(7)], "a lone page");
    assert_eq!(entries(5..=8), [run(5, 3)], "a run");
    let max = PageEntries::MAX;
    let longest = run(0, u16::MAX);
    assert_eq!(entries(0..=max - 1), [longest], "the longest run");
    assert_eq!(
        entries(0..=max + 1),
        [longest, run(PageEntries::MAX, 1)],
        "past it: two"
    );
    assert_eq!(
        entries(u32::MAX - 1..=u32::MAX),
        [run(u32::MAX - 1, 1)],
        "to the last index"
    );
    assert_eq!(
        entries(u32::MAX - max..=u32::MAX),
        [run(u32::MAX - max, u16::MAX), EntryIndex::Page(u32::MAX)],
        "a lone last page after the longest run"
    );
    let EntryIndex::Pages(r) = longest else {
        unreachable!("a run")
    };
    assert_eq!(r.pages(), 0..=PageEntries::MAX - 1);
    assert_eq!(
        std::mem::size_of::<EntryIndex>(),
        8,
        "no more room than a page's entry"
    );
}

/// A run listed as one reader of a cell has one mask, apart from a lone page's entry of one of its pages; a flip of the
/// cell hands over every page of it, which the union holds as a run of its own pages; a set holds a run only where one
/// of its runs holds every page of it.
#[test]
fn a_run_is_one_reader_whose_flip_reaches_every_page_of_it() {
    let mut masks = EntryMasks::default();
    masks.register(3, run(4, 3));
    masks.register(3, EntryIndex::Page(5));
    masks.register(3, run(4, 3));
    assert_eq!(masks.listed(), 2, "the run once, and the lone page apart");
    assert_eq!(masks.mask_of(run(4, 3)), [(0, 1 << 3)]);
    masks.forget(EntryIndex::Page(5));
    assert_eq!(masks.listed(), 1, "the run stays");
    let mut out = EntryReaders::default();
    masks.flip(&[(0, 1 << 3)], &mut out);
    assert_eq!(out.iter().collect::<Vec<_>>(), [run(4, 3)]);
    assert!(
        (4..=7).all(|p| out.contains(EntryIndex::Page(p))) && !out.contains(EntryIndex::Page(8))
    );
    assert!(out.contains(run(5, 2)) && !out.contains(run(6, 2)) && !out.contains(run(2, 3)));
    assert_eq!(masks.listed(), 0, "a flip forgets it");
}
