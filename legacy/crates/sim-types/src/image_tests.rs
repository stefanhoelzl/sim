//! The register image: its slots, its unsized form, the conversion back, and the static layout.

use super::*;

#[test]
fn a_new_image_holds_zero_words_and_a_set_word_reads_back() {
    let mut image = RegisterImage::<2>::new();
    assert_eq!((image.get(0), image.get(2047)), (0, 0));
    image.set(1030, 7);
    assert_eq!(image.get(1030), 7);
    let mut word = image.word_mut(1030);
    assert_eq!(word.get(), 7);
    word.set(8);
    assert_eq!(image.get(1030), 8);
    assert_eq!(RegisterImage::<1>::default().get(5), 0);
}

/// A slot past the image is reduced into it (page `(s / 1024) % P`, word `s % 1024`), so no slot panics.
#[test]
fn a_slot_past_the_image_is_reduced_into_it() {
    let mut image = RegisterImage::<2>::new();
    image.set(2 * PAGE_WORDS + 3, 9);
    assert_eq!(image.get(3), 9, "page 2 of 2 pages is page 0");
    image.set(usize::MAX, 4);
    assert_eq!(
        image.get((usize::MAX / PAGE_WORDS % 2) * PAGE_WORDS + 1023),
        4
    );
}

#[test]
fn the_unsized_pages_are_the_same_allocation() {
    let image = RegisterImage::<2>::new();
    let pages = image.pages();
    assert_eq!(pages.len(), 2);
    assert!(image.is(&pages));
    assert!(!RegisterImage::<2>::new().is(&pages));
}

#[test]
fn the_debug_output_shows_the_page_count_only() {
    assert_eq!(
        format!("{:?}", RegisterImage::<3>::new()),
        "RegisterImage { pages: 3, .. }"
    );
    assert_eq!(
        format!("{:?}", RegisterImage::<1>::new().pages()[0]),
        "ImagePage { .. }"
    );
}

/// Register 0 at word 0, register 1 at word 2, nothing at word 1: view slots 3 and 4.
const LAYOUT: ImageLayout = ImageLayout::new(
    3,
    &[3, 0, 4],
    &[0xFF, 0x3],
    &[ALLOW_LOAD | ALLOW_STORE, ALLOW_LOAD],
);

#[test]
fn the_layout_names_the_register_of_each_word_its_mask_and_its_view_slot() {
    assert_eq!((LAYOUT.extent_words(), LAYOUT.registers()), (3, 2));
    assert_eq!(
        [0, 1, 2, 3].map(|w| LAYOUT.register(w)),
        [Some(0), None, Some(1), None]
    );
    assert_eq!([0, 1, 2].map(|i| LAYOUT.mask(i)), [0xFF, 0x3, 0]);
    assert_eq!(
        [0, 1, 2, 3].map(|w| LAYOUT.view_slot(w)),
        [Some(3), None, Some(4), None]
    );
}

/// A view slot names its register from the extent on, up to the last register's; a stored word's slot names none.
#[test]
fn a_view_slot_names_its_register() {
    assert_eq!(
        [0, 2, 3, 4, 5].map(|s| LAYOUT.view_register(s)),
        [None, None, Some(0), Some(1), None]
    );
}

/// The extent is the one source of the block's size: a table longer than the extent names no register at or past
/// it, and a shorter one none past its end (built at run time here, as a constant in a block).
#[test]
fn a_table_longer_than_its_extent_names_nothing_past_it() {
    let long = ImageLayout::new(2, &[2, 3, 3], &[0xFF, 0x3], &[ALLOW_LOAD; 2]);
    assert_eq!(
        [0, 1, 2].map(|w| long.register(w)),
        [Some(0), Some(1), None]
    );
    assert_eq!(long.view_slot(2), None);
    let short = ImageLayout::new(3, &[3], &[0xFF], &[ALLOW_LOAD]);
    assert_eq!([0, 1, 2].map(|w| short.register(w)), [Some(0), None, None]);
}

/// A table whose view slot lies past its registers names no register there, and a load of that word reads no slot.
#[test]
fn a_view_slot_past_the_registers_names_none() {
    static SHORT: ImageLayout = ImageLayout::new(1, &[2], &[], &[]);
    assert_eq!((SHORT.view_slot(0), SHORT.register(0)), (Some(2), None));
    let mapped = MappedLayout::new(&SHORT, std::borrow::Cow::Borrowed(&[]));
    assert_eq!(mapped.load_slot(0), None);
}

#[test]
fn an_allowance_is_the_descriptors_part_and_the_hooks_part() {
    let hooks = [ALLOW_STORE | ALLOW_VIEW, ALLOW_LOAD];
    assert_eq!(LAYOUT.allowance(0, &hooks), ALLOW_STORE);
    assert_eq!(LAYOUT.allowance(1, &hooks), ALLOW_LOAD);
    assert_eq!(LAYOUT.allowance(2, &hooks), 0, "no register");
    assert_eq!(LAYOUT.allowance(1, &hooks[..1]), 0, "no hooks' part");
}

#[test]
fn a_sized_layout_hands_out_its_layout() {
    static SIZED: SizedLayout<1> = SizedLayout::new(LAYOUT);
    assert_eq!(*SIZED.layout(), LAYOUT);
    // The constructors, also outside a constant.
    let layout = ImageLayout::new(
        3,
        &[3, 0, 4],
        &[0xFF, 0x3],
        &[ALLOW_LOAD | ALLOW_STORE, ALLOW_LOAD],
    );
    assert_eq!(*SizedLayout::<1>::new(layout).layout(), LAYOUT);
}

#[test]
fn a_zero_page_holds_zero_words() {
    let zero: ImagePage = bytemuck::Zeroable::zeroed();
    assert_eq!((zero.word(0), zero.word(7)), (0, 0));
}

/// An image is built in place on the heap, not on the stack first: 16 pages (64 KiB) built on a thread with a
/// 48 KiB stack (a stack-built image overflows it).
#[test]
fn an_image_is_built_without_its_pages_on_the_stack() {
    let built = std::thread::Builder::new()
        .stack_size(48 << 10)
        .spawn(|| RegisterImage::<16>::new().get(16 * PAGE_WORDS - 1))
        .expect("a thread")
        .join();
    assert_eq!(built.ok(), Some(0));
}

#[test]
fn a_page_word_reads_the_image_word_reduced_into_the_page() {
    let mut image = RegisterImage::<2>::new();
    image.set(PAGE_WORDS + 5, 3);
    let pages = image.pages();
    assert_eq!((pages[1].word(5), pages[1].word(PAGE_WORDS + 5)), (3, 3));
}

#[test]
fn a_page_word_set_writes_the_image_word_reduced_into_the_page() {
    let image = RegisterImage::<2>::new();
    let pages = image.pages();
    pages[1].set_word(PAGE_WORDS + 5, 6);
    assert_eq!(image.get(PAGE_WORDS + 5), 6);
}

/// A mapped layout: the allowance of both parts, and the slot a load sees (the view slot of a register with a
/// read method, the stored slot of the others).
#[test]
fn a_mapped_layout_names_the_slot_a_load_sees() {
    static BLOCK: ImageLayout =
        ImageLayout::new(3, &[3, 0, 4], &[0xFF, 0x3], &[ALLOW_LOAD | ALLOW_APART; 2]);
    static HOOKS: [u8; 2] = [ALLOW_LOAD | ALLOW_STORE, ALLOW_VIEW | ALLOW_APART];
    let mapped = MappedLayout::new(&BLOCK, std::borrow::Cow::Borrowed(&HOOKS));
    assert_eq!(*mapped.block(), BLOCK);
    assert_eq!(
        [0, 1].map(|i| mapped.allowance(i)),
        [ALLOW_LOAD, ALLOW_APART]
    );
    assert_eq!(mapped.load_slot(0), Some(0), "a plain register: its word");
    assert_eq!(mapped.load_slot(1), None, "no register");
    assert_eq!(mapped.load_slot(2), Some(4), "a read method: its view slot");
}

/// A formula record at its boundaries: one picosecond before the first edge the count is `kbase`, at it one more; the
/// step before the first wrap walks from `v0`, the step onto it starts the cycles at `base2`.
#[test]
fn a_formula_counts_from_its_first_edge_and_wraps_at_s0() {
    // Up from 5, top 9 (len 10): s0 = 5 steps to the wrap; edges at 1 000, 1 250, ...; 2 counts before.
    let up = record([1_000, 250, 2, 5, 10, 5, 0, 0]);
    assert_eq!(formula_value(&up, 999), 7, "t = first - 1: k = kbase");
    assert_eq!(formula_value(&up, 1_000), 8, "t = first: k = kbase + 1");
    assert_eq!(formula_value(&up, 1_000 + 250), 9, "k = s0 - 1: the top");
    assert_eq!(formula_value(&up, 1_000 + 2 * 250), 0, "k = s0: the wrap");
    assert_eq!(formula_value(&up, 1_000 + 12 * 250), 0, "k = s0 + len");
}

/// A down count steps through 0 onto its top; a full 32-bit top wraps onto 0; a stopped clock (`first` at the
/// end of time) holds its count.
#[test]
fn a_formula_counts_down_through_zero_and_holds_on_a_stopped_clock() {
    // Down from 2, top 4: s0 = 3 steps onto the top.
    let down = record([100, 10, 0, 3, 5, 2, 4, u64::MAX]);
    let values: Vec<u32> = (0..8).map(|k| formula_value(&down, 90 + 10 * k)).collect();
    assert_eq!(values, [2, 1, 0, 4, 3, 2, 1, 0]);
    let full = record([0, 1, 0, 1, 1 << 32, u64::from(u32::MAX), 0, 0]);
    assert_eq!(formula_value(&full, 0), 0, "u32::MAX + 1 steps onto 0");
    assert_eq!(formula_value(&full, 5), 5);
    let stopped = record([u64::MAX, 1, 3, 10, 10, 2, 0, 0]);
    assert_eq!(formula_value(&stopped, u64::MAX - 1), 5, "kbase steps only");
}

/// The record of the count's words `[first, period, kbase, s0, len, v0, base2, neg]`, which have a nonzero period
/// and length, as the whole register (`lsb` 0, `mask` all ones, no other bits).
fn record([first, period, kbase, s0, len, v0, base2, neg]: [u64; 8]) -> FormulaRecord {
    let words = [
        first,
        period,
        kbase,
        s0,
        len,
        v0,
        base2,
        neg,
        0,
        0xFFFF_FFFF,
        0,
    ];
    FormulaRecord::new(words).unwrap()
}

/// A record refuses a zero period and a zero cycle length, and hands back the words it was built from.
#[test]
fn a_formula_record_has_a_nonzero_period_and_length() {
    let whole = |[first, period, kbase, s0, len]: [u64; 5]| {
        FormulaRecord::new([first, period, kbase, s0, len, 0, 0, 0, 0, 0xFFFF_FFFF, 0])
    };
    assert_eq!(whole([0, 0, 0, 1, 1]), None, "period 0");
    assert_eq!(whole([0, 1, 0, 1, 0]), None, "len 0");
    let words: [u64; FORMULA_WORDS] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    assert_eq!(FormulaRecord::new(words).map(|r| r.words()), Some(words));
}

/// A record in a field gives the count shifted to the field's lowest bit and cut to its bits, beside the
/// register's other bits; the word's bits inside the field don't show. A whole-register record is the count.
#[test]
fn a_formula_in_a_field_places_its_count_beside_the_other_bits() {
    // Up from 0, every picosecond from 0 ps, top 0xFFFF_FFFF: the count at t is t + 1.
    let counter = record([0, 1, 0, 1 << 32, 1 << 32, 0, 0, 0]);
    assert_eq!(
        formula_value(&counter, 0x1_2344),
        0x1_2345,
        "the whole register"
    );
    // The field 0x000F_FFF0 (bits 4 to 19) beside the word 0xA5A5_A5A5.
    let field = counter.in_field((0x000F_FFF0, 4), 0xA5A5_A5A5);
    assert_eq!(field.words()[8..], [4, 0x000F_FFF0, 0xA5A0_0005]);
    assert_eq!(
        formula_value(&field, 0x1_2344),
        0xA5A2_3455,
        "0x1_2345 << 4, cut to 16 bits"
    );
    assert_eq!(
        formula_value(&field, 0xFFFE),
        0xA5AF_FFF5,
        "0xFFFF: the field's top"
    );
    assert_eq!(
        formula_value(&field, 0xFFFF),
        0xA5A0_0005,
        "0x1_0000: its bit 16 is cut"
    );
}

/// A mask of all ones is the whole register: the value is the count, its `lsb` and `other` words unread, and its
/// words are the whole register's `[0, all ones, 0]`; a field of all the bits is the whole register too.
#[test]
fn a_formula_whose_mask_is_all_ones_is_the_count() {
    let words = [
        0,
        1,
        0,
        1 << 32,
        1 << 32,
        0,
        0,
        0,
        4,
        0xFFFF_FFFF,
        0xA000_0000,
    ];
    let whole = FormulaRecord::new(words).unwrap();
    assert_eq!(
        formula_value(&whole, 0x1_2344),
        0x1_2345,
        "no shift, no other bits"
    );
    assert_eq!(whole.words()[8..], [0, 0xFFFF_FFFF, 0]);
    let counter = record([0, 1, 0, 1 << 32, 1 << 32, 0, 0, 0]);
    assert_eq!(counter.in_field((u32::MAX, 0), 0xA5A5_A5A5), counter);
}

/// A record has a place only in a field narrower than the register: not as its terms, not in a field of all the
/// bits, not of words whose mask's low 32 bits are all ones.
#[test]
fn a_record_has_a_place_only_in_a_narrower_field() {
    let counter = record([0, 1, 0, 1 << 32, 1 << 32, 0, 0, 0]);
    assert!(!counter.has_place(), "its terms");
    assert!(
        !counter.in_field((u32::MAX, 0), 0).has_place(),
        "all the bits"
    );
    assert!(counter.in_field((0xFFFF, 0), 0).has_place(), "16 bits");
    let words = [0, 1, 0, 1, 1, 0, 0, 0, 4, 0x1_FFFF_FFFF, 0xA000_0000];
    assert!(
        !FormulaRecord::new(words).unwrap().has_place(),
        "low 32 bits all ones"
    );
}

/// At the end of time the count of a record from 0 ps, one step per picosecond, is `u64::MAX + 1`, which wraps
/// onto count 0 (below `s0` = 1: the value `v0` = 0); nothing overflows.
#[test]
fn a_formula_at_the_end_of_time_wraps_its_count() {
    let every_ps = record([0, 1, 0, 1, 1, 0, 0, 0]);
    assert_eq!(formula_value(&every_ps, u64::MAX), 0);
}

/// The run times give a cycle's start: whole picoseconds per cycle plus the fractional remainder rounded up past
/// the excess, from the base.
#[test]
fn the_run_times_give_the_start_of_a_cycle() {
    // 48 MHz: 20 833 + 1/3 ps per cycle, 0 excess.
    let w = times([1, 0, 20_833, 1, 3, 0, 1_000, 0]);
    let starts: Vec<u64> = (0..4).map(|n| run_time(&w, n)).collect();
    assert_eq!(starts, [1_000, 21_834, 42_667, 63_500]);
    let excess = times([1, 0, 20_833, 1, 3, 1, 0, 0]);
    assert_eq!(run_time(&excess, 1), 20_833, "within the excess: no carry");
    assert_eq!(run_time(&excess, 2), 41_667);
}

/// The run times of `words`, which have `ok` 1 and a nonzero `num`.
fn times(words: [u64; RUN_TIMES]) -> RunTimes {
    RunTimes::new(words).unwrap()
}

/// Run times refuse a zero `num` and an `ok` of 0, and hand back their words with `ok` 1 and `n0` second.
#[test]
fn run_times_have_a_nonzero_denominator() {
    assert_eq!(RunTimes::new([1, 9, 1, 0, 0, 0, 0, 0]), None, "num 0");
    assert_eq!(RunTimes::new([0, 9, 1, 0, 1, 0, 0, 0]), None, "ok 0");
    let w = times([7, 9, 2, 3, 4, 5, 6, 8]);
    assert_eq!(w.words(), [1, 9, 2, 3, 4, 5, 6, 0]);
    assert_eq!(w.n0(), 9);
}

/// A record of its terms puts the nonzero period second and the cycle length fifth, in the word order of
/// `FormulaRecord::new`, and is the whole register: `lsb` 0, `mask` all ones, no other bits.
#[test]
fn a_formula_record_of_its_terms_has_the_word_order() {
    let nz = |n| NonZeroU64::new(n).unwrap();
    let r = FormulaRecord::of_terms(nz(2), nz(5), [1, 3, 4, 6, 7, 8]);
    assert_eq!(r.words(), [1, 2, 3, 4, 5, 6, 7, 8, 0, 0xFFFF_FFFF, 0]);
}

/// Run times of their cycles hold `n0` second and the nonzero `num` fifth, with `ok` 1.
#[test]
fn run_times_of_their_cycles_have_the_word_order() {
    let w = RunTimes::of_cycles(9, NonZeroU64::new(4).unwrap(), [2, 3, 5, 6]);
    assert_eq!(w.words(), [1, 9, 2, 3, 4, 5, 6, 0]);
}
