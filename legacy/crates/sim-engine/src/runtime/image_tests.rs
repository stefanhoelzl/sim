//! Image mappings in the page tables (execution.md "Register image"): an image page is no host memory, its kind bytes decide what the slow
//! path serves, the page flag follows the kinds, and pages several windows share chain their mappings.

use sim_types::image::{ALLOW_APART, ImageLayout, RegisterImage};

use super::*;

/// Every kind the descriptors allow, for every register.
const ALL: u8 = ALLOW_LOAD | ALLOW_STORE | ALLOW_VIEW | ALLOW_FORMULA | ALLOW_APART;
/// Four words: a plain register at word 0 (mask `0xFF`), a register with a `&self` read method at word 1 (its
/// view slot is slot 4 + 1 = 5), no register at word 2, a register with a `&mut self` read method at word 3.
static BLOCK: ImageLayout =
    ImageLayout::new(4, &[4, 5, 0, 6], &[0xFF, u32::MAX, u32::MAX], &[ALL; 3]);
static HOOKS: [u8; 3] = [
    ALLOW_LOAD | ALLOW_STORE,
    ALLOW_VIEW | ALLOW_APART,
    ALLOW_APART,
];
const LAYOUT: MappedLayout = MappedLayout::new(&BLOCK, std::borrow::Cow::Borrowed(&HOOKS));
/// The slots of the layout's registers: the stored word of register 0, the view slot of register 1.
const PLAIN: u16 = 0;
const VIEW: u16 = 5;

/// A window of the layout at `0x4001_3000` (inside a page at every page size).
const BASE: u32 = 0x4001_3000;

/// A memory with the layout's image mapped at [`BASE`], the image, and the mapping.
fn mapped() -> (GuestMemory, RegisterImage<1>, MappingId) {
    let mut m = GuestMemory::new();
    let image = RegisterImage::<1>::new();
    let id = m.add_image(BASE, image.pages(), LAYOUT);
    (m, image, id)
}

fn has_flag(m: &GuestMemory, addr: u32, store: bool) -> bool {
    m.entry(addr, store) & PAGE_IMAGE != 0
}

/// The slow path's image test of a load at `addr`, with the entry the handler reads.
fn load(m: &GuestMemory, addr: u32, size: Size) -> Option<(u32, ImageSlot)> {
    m.image_load(m.entry(addr, false), addr, (info_of(size, 0), 0))
}

/// The slow path's image test of a store at `addr`, with the entry the handler reads.
fn store(m: &GuestMemory, addr: u32, size: Size, value: u32) -> Option<ImageSlot> {
    m.image_store(m.entry(addr, true), (addr, size), value, false)
}

/// An image page has no `PAGE_MAPPED`, so every Rust reader of host memory sees none there, also once a word
/// has a kind, and a region's page before it keeps its `NEXT_*` flags.
#[test]
fn an_image_page_is_no_host_memory() {
    let (mut m, _image, id) = mapped();
    let unit = u32::try_from(UNIT_BYTES).unwrap();
    m.add_region(BASE - unit, unit, RegionKind::Ram).unwrap();
    m.set_word_kind(id, PLAIN, KIND_LOAD | KIND_STORE);
    let mut out = [0; 4];
    assert!(!m.read(BASE, &mut out));
    assert_eq!(m.fast_load(BASE, Size::Word), None);
    assert_eq!(m.host_address(BASE), None);
    assert!(!m.is_host_backed(BASE, 4, false));
    assert!(!m.machine_sees(BASE, 4, false));
    assert_eq!(m.entry(BASE, false) & PAGE_MAPPED, 0);
    let before = m.entry(BASE - 4, false);
    assert_ne!(before & NEXT_SLOW_LOAD, 0, "the region's last page");
    assert_eq!(m.host_regions().count(), 1, "the mapping is no region");
}

/// A memory whose plain register's and view slot's words are `0xAAAA_5555` and `0x2222` (the hooked register's
/// stored word `0x1111`), both slots with a load kind.
fn loads() -> (GuestMemory, RegisterImage<1>, MappingId) {
    let (mut m, mut image, id) = mapped();
    image.set(0, 0xAAAA_5555);
    image.set(1, 0x1111);
    image.set(usize::from(VIEW), 0x2222);
    assert_eq!(load(&m, BASE, Size::Word), None, "no kind: a call");
    m.set_word_kind(id, PLAIN, KIND_LOAD);
    m.set_word_kind(id, VIEW, KIND_LOAD);
    (m, image, id)
}

/// A word load is served from the image while its slot's kind byte says `KIND_LOAD`: a plain register from
/// its stored word, a register with a read method from its view slot.
#[test]
fn a_load_kind_serves_the_slot_the_bus_sees() {
    let (m, _image, id) = loads();
    let served = |slot, kind| ImageSlot {
        mapping: id,
        slot,
        kind,
    };
    assert_eq!(
        load(&m, BASE, Size::Word),
        Some((0xAAAA_5555, served(PLAIN, ImageKind::Load)))
    );
    assert_eq!(
        load(&m, BASE + 4, Size::Word),
        Some((0x2222, served(VIEW, ImageKind::View))),
        "the view slot, not the stored word"
    );
}

/// A load kind serves no word without a register or without a kind, no byte, halfword, or unaligned access,
/// and no store.
#[test]
fn a_load_kind_serves_nothing_else() {
    let (m, _image, _) = loads();
    assert_eq!(load(&m, BASE + 8, Size::Word), None, "no register");
    assert_eq!(load(&m, BASE + 12, Size::Word), None, "no kind");
    assert_eq!(load(&m, BASE + 16, Size::Word), None, "past the extent");
    assert_eq!(load(&m, BASE, Size::Byte), None);
    assert_eq!(load(&m, BASE, Size::Half), None);
    assert_eq!(load(&m, BASE + 2, Size::Word), None, "unaligned");
    assert_eq!(store(&m, BASE, Size::Word, 1), None, "a load kind only");
    let decided = crate::lower::info::IMAGE_DECIDED | info_of(Size::Word, 0);
    let decided = m.image_load(m.entry(BASE, false), BASE, (decided, 0));
    assert_eq!(decided, None, "generated code tested the kind byte");
}

/// The store mask on the call path: a store kind writes the register's writable bits and keeps the read-only and
/// reserved ones (`0x1234_5678` under `0xFF` over `0xAAAA_5555` gives `0xAAAA_5578`); no kind, a sub-word, or an
/// unaligned store is a call.
#[test]
fn a_store_kind_writes_under_the_store_mask() {
    let (mut m, mut image, id) = mapped();
    image.set(0, 0xAAAA_5555);
    assert_eq!(store(&m, BASE, Size::Word, 0x1234_5678), None);
    m.set_word_kind(id, PLAIN, KIND_STORE);
    assert_eq!(store(&m, BASE, Size::Half, 0x1234_5678), None);
    assert_eq!(store(&m, BASE + 1, Size::Word, 0x1234_5678), None);
    assert_eq!(store(&m, BASE + 8, Size::Word, 0x1234_5678), None);
    assert_eq!(store(&m, BASE + 4, Size::Word, 1), None, "no kind there");
    let served = store(&m, BASE, Size::Word, 0x1234_5678);
    assert_eq!(
        served,
        Some(ImageSlot {
            mapping: id,
            slot: PLAIN,
            kind: ImageKind::Store
        })
    );
    assert_eq!(image.get(0), 0xAAAA_5578);
    let decided = m.image_store(m.entry(BASE, true), (BASE, Size::Word), 0, true);
    assert_eq!(
        (decided, image.get(0)),
        (None, 0xAAAA_5578),
        "decided: no store"
    );
    assert_eq!(load(&m, BASE, Size::Word), None, "a store kind only");
}

/// `PAGE_IMAGE` is set in a direction's table at the first slot with a kind of that direction on the page and
/// cleared at the last; rewriting a kind keeps the count, and a view slot counts on its register's page.
#[test]
fn the_page_flag_follows_the_counts_per_direction() {
    let (mut m, _image, id) = mapped();
    assert!(!has_flag(&m, BASE, false) && !has_flag(&m, BASE, true));
    m.set_word_kind(id, VIEW, KIND_LOAD);
    assert!(has_flag(&m, BASE, false) && !has_flag(&m, BASE, true));
    m.set_word_kind(id, PLAIN, KIND_LOAD | KIND_STORE);
    m.set_word_kind(id, PLAIN, KIND_LOAD | KIND_STORE);
    assert!(has_flag(&m, BASE, false) && has_flag(&m, BASE, true));
    m.set_word_kind(id, VIEW, 0);
    assert!(has_flag(&m, BASE, false), "the plain word still counts");
    m.set_word_kind(id, PLAIN, KIND_STORE);
    assert!(!has_flag(&m, BASE, false) && has_flag(&m, BASE, true));
    m.set_word_kind(id, PLAIN, 0);
    assert!(!has_flag(&m, BASE, false) && !has_flag(&m, BASE, true));
    assert_eq!(m.entry(BASE, false) >> PAGE_BITS, 1, "the mapping stays");
}

/// A slot no mapped word reaches (the stored slot of a word without a register, a view slot past the registers)
/// changes no kind, no count, and no flag; nor does a slot no access of the kind's direction reads: the view slot
/// of the plain register (word loads read its stored word) and the stored word of the register with a read method
/// for a load (word loads read its view slot). The view slot takes no store kind (word stores write the stored
/// word), and the stored word of the register with a read method takes one.
#[test]
fn a_slot_without_a_word_changes_nothing() {
    let (mut m, _image, id) = mapped();
    for slot in [2, 4 + 3, 900, 4] {
        m.set_word_kind(id, slot, KIND_LOAD | KIND_STORE);
        assert_eq!(m.mappings[id.index()].kind(slot), 0, "slot {slot}");
    }
    m.set_word_kind(id, 1, KIND_LOAD);
    assert_eq!(m.mappings[id.index()].kind(1), 0, "a load reads slot 5");
    assert!(!has_flag(&m, BASE, false) && !has_flag(&m, BASE, true));
    m.set_word_kind(id, VIEW, KIND_LOAD | KIND_STORE);
    assert_eq!(m.mappings[id.index()].kind(VIEW), KIND_LOAD);
    assert!(!has_flag(&m, BASE, true), "no store kind");
    m.set_word_kind(id, 1, KIND_STORE);
    assert_eq!(m.mappings[id.index()].kind(1), KIND_STORE);
    assert!(has_flag(&m, BASE, true), "a store writes slot 1");
}

/// The view slot of a register the layout places at no word of its extent (register 1 of two, after one word)
/// changes nothing; the view slot of the register at word 0 takes its kind.
#[test]
fn the_view_slot_of_a_register_at_no_word_changes_nothing() {
    static SHORT: ImageLayout = ImageLayout::new(1, &[1], &[u32::MAX; 2], &[ALL; 2]);
    static VIEWS: [u8; 2] = [ALLOW_VIEW | ALLOW_APART; 2];
    let mut m = GuestMemory::new();
    let image = RegisterImage::<1>::new();
    let id = m.add_image(
        BASE,
        image.pages(),
        MappedLayout::new(&SHORT, std::borrow::Cow::Borrowed(&VIEWS)),
    );
    m.set_word_kind(id, 2, KIND_LOAD);
    m.set_image_word(id, 2, 7);
    assert_eq!(
        (m.mappings[id.index()].kind(2), image.get(2)),
        (0, 0),
        "register 1's view slot"
    );
    m.set_word_kind(id, 1, KIND_LOAD);
    m.set_image_word(id, 1, 7);
    assert_eq!(
        (m.mappings[id.index()].kind(1), image.get(1)),
        (KIND_LOAD, 7),
        "register 0's"
    );
}

/// The last `u16` slot is mapped: in a 64-page image with an extent of 65 535 words, a register with a read method
/// at word 65 534 has its view slot at 65 535, which a word load there reads and which takes a load kind.
#[test]
fn the_last_u16_slot_is_a_view_slot_a_load_reads() {
    static WIDE: [u16; 65_535] = {
        let mut views = [0; 65_535];
        views[65_534] = 65_535;
        views
    };
    static LAST: ImageLayout = ImageLayout::new(65_535, &WIDE, &[u32::MAX], &[ALL]);
    static VIEWS: [u8; 1] = [ALLOW_VIEW | ALLOW_APART];
    let mut m = GuestMemory::new();
    let image = RegisterImage::<64>::new();
    let id = m.add_image(
        BASE,
        image.pages(),
        MappedLayout::new(&LAST, std::borrow::Cow::Borrowed(&VIEWS)),
    );
    let addr = BASE + 4 * 65_534;
    assert_eq!(m.image_at(addr), Some((id, u16::MAX)));
    m.set_word_kind(id, u16::MAX, KIND_LOAD);
    assert_eq!(m.mappings[id.index()].kind(u16::MAX), KIND_LOAD);
}

/// A view slot counts on the page of its register's word: with the window 8 bytes before a page's end, the
/// register with a read method (word 1, at `0x4001_2FFC`) lies on the first page, where its view slot 5 counts,
/// not on the page that slot's offset (`0x4001_300C`) would name.
#[test]
fn a_view_slot_counts_on_its_registers_page() {
    let mut m = GuestMemory::new();
    let image = RegisterImage::<1>::new();
    let id = m.add_image(0x4001_2FF8, image.pages(), LAYOUT);
    m.set_word_kind(id, VIEW, KIND_LOAD);
    assert!(has_flag(&m, 0x4001_2000, false));
    assert!(!has_flag(&m, 0x4001_3000, false));
}

/// A tap's machine bits deny the image on the slow path: `SLOW_ACCESS` both directions, `SLOW_STORE` stores.
#[test]
fn machine_bits_deny_the_image() {
    let (mut m, _image, id) = mapped();
    m.set_word_kind(id, PLAIN, KIND_LOAD | KIND_STORE);
    m.set_machine_bits(BASE, PageBits::SlowStore);
    assert!(load(&m, BASE, Size::Word).is_some());
    assert_eq!(store(&m, BASE, Size::Word, 0), None);
    m.set_machine_bits(BASE, PageBits::SlowAccess);
    assert_eq!(load(&m, BASE, Size::Word), None);
    assert_eq!(store(&m, BASE, Size::Word, 0), None);
    m.set_machine_bits(BASE, PageBits::Fast);
    assert!(store(&m, BASE, Size::Word, 0).is_some());
    assert!(has_flag(&m, BASE, false), "the bits keep the flag");
}

/// What a constant-address word access at `addr` bakes.
fn target(m: &GuestMemory, addr: u32, store: bool) -> Option<ImageTarget> {
    m.image_target(addr, Size::Word, store)
}

/// What a constant-address access bakes: the slot the bus sees for a word whose allowance permits a kind of
/// the direction (a view for the hooked register's loads, a store for the plain one), with its kind byte and store
/// mask.
#[test]
fn a_target_bakes_the_slot_of_an_allowed_word() {
    let (m, image, id) = mapped();
    let mapping = &m.mappings[id.index()];
    let (word, kind) = (mapping.word_address(VIEW), mapping.kind_address(VIEW));
    let words = Arc::as_ptr(&image.pages()).cast::<u32>() as usize;
    assert_eq!(word, words + 4 * usize::from(VIEW));
    assert_eq!(
        target(&m, BASE + 4, false),
        Some(ImageTarget {
            host: word,
            kind,
            mask: u32::MAX,
            formula: None
        })
    );
    let stored = target(&m, BASE, true).unwrap();
    assert_eq!((stored.host, stored.mask), (words, 0xFF));
}

/// No target for a word whose allowance permits no kind of the direction, a word without a register, a
/// sub-word or unaligned access, a page without a mapping, or a page with a machine bit of the direction.
#[test]
fn a_target_is_only_for_an_allowed_word_access() {
    let (mut m, _image, _) = mapped();
    assert_eq!(target(&m, BASE + 4, true), None, "a read method: no store");
    assert_eq!(
        target(&m, BASE + 12, false),
        None,
        "a mutating read: no kind"
    );
    assert_eq!(target(&m, BASE + 8, false), None, "no register");
    assert_eq!(m.image_target(BASE, Size::Byte, false), None);
    assert_eq!(m.image_target(BASE + 2, Size::Word, false), None);
    assert_eq!(target(&m, 0x5000_0000, false), None, "no mapping");
    m.set_machine_bits(BASE, PageBits::SlowStore);
    assert!(target(&m, BASE, false).is_some() && target(&m, BASE, true).is_none());
    m.set_machine_bits(BASE, PageBits::SlowAccess);
    assert_eq!(target(&m, BASE, false), None);
}

/// The guest address of TIM2; TIM3 and TIM4 follow 1 KiB apart.
const TIM: u32 = 0x4000_0000;

/// Three windows on one page (TIM2, TIM3, and TIM4), the plain register of each holding 10, 11, and 12 with a
/// load kind.
fn timers() -> (GuestMemory, [RegisterImage<1>; 3], Vec<MappingId>) {
    let mut m = GuestMemory::new();
    let images = [0, 1, 2].map(|_| RegisterImage::<1>::new());
    let mut ids = Vec::new();
    for (k, image) in (0..).zip(&images) {
        ids.push(m.add_image(TIM + 0x400 * k, image.pages(), LAYOUT));
        image.pages()[0].set_word(0, 10 + k);
    }
    for &id in &ids {
        m.set_word_kind(id, PLAIN, KIND_LOAD);
    }
    (m, images, ids)
}

/// `DP1b-shared-pages`: three windows on one page chain their mappings: each serves its own words, and a
/// constant-address access bakes the chained mapping's slot.
#[test]
fn a_shared_page_chains_its_mappings() {
    let (m, images, ids) = timers();
    for ((k, &id), image) in (0..).zip(&ids).zip(&images) {
        let addr = TIM + 0x400 * k;
        let (value, served) = load(&m, addr, Size::Word).expect("a load kind");
        assert_eq!((value, served.mapping), (10 + k, id), "{addr:#x}");
        assert_eq!(m.image_at(addr), Some((id, PLAIN)));
        let host = Arc::as_ptr(&image.pages()).cast::<u32>() as usize;
        assert_eq!(target(&m, addr, false).unwrap().host, host);
    }
}

/// `DP1b-shared-pages`: on a shared page a word no mapping has a register for is a call, and the page's flag
/// stays while any mapping on the chain counts.
#[test]
fn a_shared_page_keeps_its_flag_while_any_mapping_counts() {
    let (mut m, _images, ids) = timers();
    assert_eq!(load(&m, TIM + 0x408, Size::Word), None, "no register");
    assert_eq!(m.image_at(TIM + 0xC00), None, "past every window");
    m.set_word_kind(ids[0], PLAIN, 0);
    m.set_word_kind(ids[2], PLAIN, 0);
    assert!(has_flag(&m, TIM, false), "the middle mapping counts");
    m.set_word_kind(ids[1], PLAIN, 0);
    assert!(!has_flag(&m, TIM, false));
}

/// Aliases: one image at two window sites, a mapping each, with kinds of its own.
#[test]
fn an_alias_mapping_keeps_its_own_kinds() {
    let (mut m, mut image, id) = mapped();
    let alias = m.add_image(BASE + 0x1_0000, image.pages(), LAYOUT);
    image.set(0, 7);
    m.set_word_kind(alias, PLAIN, KIND_LOAD);
    assert_eq!(load(&m, BASE, Size::Word), None, "the window: a call");
    assert_eq!(
        load(&m, BASE + 0x1_0000, Size::Word).map(|(v, s)| (v, s.mapping)),
        Some((7, alias))
    );
    assert_ne!(id, alias);
}

/// A page with host memory takes no mapping (its entry keeps its base), and a layout larger than its image maps
/// only the words whose slots lie inside the image.
#[test]
fn a_mapping_stays_off_host_memory_and_inside_its_image() {
    static WIDE: [u16; 1100] = {
        let mut words = [0; 1100];
        words[0] = 1100;
        words[1099] = 1101;
        words
    };
    static BIG: ImageLayout = ImageLayout::new(1100, &WIDE, &[u32::MAX; 2], &[ALL; 2]);
    static PLAIN_HOOKS: [u8; 2] = [ALLOW_LOAD; 2];
    let mut m = GuestMemory::new();
    m.add_region(0x2000_0000, 0x1000, RegionKind::Ram).unwrap();
    let host = m.entry(0x2000_0000, false);
    let id = m.add_image(0x2000_0000, RegisterImage::<1>::new().pages(), LAYOUT);
    assert_eq!(m.entry(0x2000_0000, false), host);
    assert_eq!(m.image_at(0x2000_0000), None);
    m.set_word_kind(id, PLAIN, KIND_LOAD);
    assert_eq!(m.entry(0x2000_0000, false), host, "no flag on host memory");
    let wide = MappedLayout::new(&BIG, std::borrow::Cow::Borrowed(&PLAIN_HOOKS));
    let small = m.add_image(BASE, RegisterImage::<1>::new().pages(), wide);
    assert_eq!(m.image_at(BASE), Some((small, 0)));
    assert_eq!(
        m.image_at(BASE + 4 * 1099),
        None,
        "slot 1099 is past one page"
    );
}

/// The mapping index of an entry: none on a page with host memory or without a mapping.
#[test]
fn an_entry_names_its_first_mapping() {
    assert_eq!(first_mapping(0), None);
    assert_eq!(first_mapping(3 << PAGE_BITS | PAGE_MAPPED), None);
    assert_eq!(
        first_mapping(3 << PAGE_BITS | PAGE_IMAGE),
        Some(MappingId(2))
    );
    assert_eq!(MappingId(2).index(), 2);
}

/// Two registers: a counter register at word 0 (a `&self` read method returning an anchored counter, view slot 2
/// + 0 = 2) and a plain register at word 1.
static COUNTER_BLOCK: ImageLayout = ImageLayout::new(2, &[2, 3], &[u32::MAX; 2], &[ALL; 2]);
static COUNTER_HOOKS: [u8; 2] = [ALLOW_FORMULA | ALLOW_APART, ALLOW_LOAD];
const COUNTER: MappedLayout =
    MappedLayout::new(&COUNTER_BLOCK, std::borrow::Cow::Borrowed(&COUNTER_HOOKS));
const COUNTER_SLOT: u16 = 2;
/// A count from 7 that steps every 10 ps from 100 ps, wrapping after 999 (`[first, period, kbase, s0, len, v0,
/// base2, neg, lsb, mask, other]`, the whole register): at `t` from 100 ps on its count is `k = (t - 100) / 10 +
/// 1`, its value `7 + k` below `k = 993`; before 100 ps it reads 7.
fn record() -> FormulaRecord {
    FormulaRecord::new([100, 10, 0, 993, 1_000, 7, 0, 0, 0, 0xFFFF_FFFF, 0]).unwrap()
}
/// One cycle per picosecond from 0 ps; the run's budget ends at cycle 5 000.
fn times() -> RunTimes {
    RunTimes::new([1, 5_000, 1, 0, 1, 0, 0, 0]).unwrap()
}

/// A memory with the counter layout's image mapped at [`BASE`] and the run times [`times`]; no slot has a formula
/// yet.
fn counting() -> (GuestMemory, MappingId) {
    let mut m = GuestMemory::new();
    let id = m.add_image(BASE, RegisterImage::<1>::new().pages(), COUNTER);
    m.set_run_times(Some(times()));
    (m, id)
}

/// The `info` word of a slow-path data load of `size` whose instruction and those after it in its block cost
/// `rest` cycles.
fn info_of(size: Size, rest: u64) -> u64 {
    crate::lower::info::access(size, sim_types::AccessKind::Data, false, rest)
}

/// A word load at `addr` the slow path serves, the run's budget `budget` left at its block and its instruction's
/// `rest`: the access lies `budget + rest` cycles before the run's budget ends.
fn counted(m: &GuestMemory, addr: u32, (budget, rest): (i64, u64)) -> Option<(u32, ImageSlot)> {
    m.image_load(
        m.entry(addr, false),
        addr,
        (info_of(Size::Word, rest), budget),
    )
}

/// A formula on the call path: a slot whose kind byte says `KIND_FORMULA` loads its record's value at the access's
/// instant from the run times, the cycle `n0 - (budget + rest)`: 0 ps and 99 ps read 7, the first edge at
/// 100 ps and 109 ps read 8, and 5 000 ps (count 491) reads 498; the same kind test serves a load kind.
#[test]
fn a_formula_kind_serves_the_count_at_the_access_cycle() {
    let (mut m, id) = counting();
    assert_eq!(counted(&m, BASE, (0, 0)), None, "no kind: a call");
    m.set_formula(id, COUNTER_SLOT, &record());
    assert!(
        has_flag(&m, BASE, false),
        "a formula is a load kind of the page"
    );
    let served = ImageSlot {
        mapping: id,
        slot: COUNTER_SLOT,
        kind: ImageKind::Formula,
    };
    let cases = [(4_998, 2), (4_900, 1), (4_890, 10), (4_891, 0), (-3, 3)];
    for ((budget, rest), value) in cases.into_iter().zip([7, 7, 8, 8, 498]) {
        assert_eq!(
            counted(&m, BASE, (budget, rest)),
            Some((value, served)),
            "{budget} {rest}"
        );
    }
    m.set_word_kind(id, 1, KIND_LOAD);
    let plain = counted(&m, BASE + 4, (0, 0));
    assert_eq!(plain.map(|p| p.1.kind), Some(ImageKind::Load));
    m.set_word_kind(id, COUNTER_SLOT, 0);
    assert!(has_flag(&m, BASE, false), "the plain word still counts");
}

/// A record with a place gives its slot `KIND_PLACED` beside `KIND_FORMULA`, and the call path puts the count in
/// its field (`0xFF0`, from bit 4) beside the other bits (`0xA000_000F`): 7 reads `0xA000_007F`, 498 (`0x1F2`)
/// reads `0xA000_0F2F`. A whole register's record gives `KIND_FORMULA` alone. A kind write keeps `KIND_PLACED`
/// while `KIND_FORMULA` stays, clears both together, and never sets either.
#[test]
fn a_placed_record_marks_its_slot_and_the_mark_follows_the_formula_kind() {
    let (mut m, id) = counting();
    let kind = |m: &GuestMemory| m.mappings[id.index()].kind(COUNTER_SLOT);
    m.set_formula(id, COUNTER_SLOT, &record());
    assert_eq!(kind(&m), KIND_FORMULA, "the whole register");
    m.set_formula(
        id,
        COUNTER_SLOT,
        &record().in_field((0xFF0, 4), 0xA000_000F),
    );
    assert_eq!(kind(&m), KIND_FORMULA | KIND_PLACED);
    let read = |m: &GuestMemory, at| counted(m, BASE, at).map(|s| s.0);
    assert_eq!(read(&m, (4_998, 2)), Some(0xA000_007F));
    assert_eq!(read(&m, (-3, 3)), Some(0xA000_0F2F));
    m.set_word_kind(id, COUNTER_SLOT, KIND_FORMULA);
    assert_eq!(
        kind(&m),
        KIND_FORMULA | KIND_PLACED,
        "kept with the formula"
    );
    m.set_word_kind(id, COUNTER_SLOT, KIND_PLACED);
    assert_eq!(kind(&m), 0, "cleared with the formula");
    m.set_word_kind(id, COUNTER_SLOT, KIND_FORMULA | KIND_PLACED);
    assert_eq!(kind(&m), 0, "set by neither");
}

/// A run without run times (a step, a run without a run clock) computes no formula, nor does a slot whose record
/// was never written (its words of 0 form none); a record set for a slot without one (the stored words of the
/// counter and of the plain register) changes no record and no kind.
#[test]
fn a_formula_needs_run_times_and_a_record() {
    let (mut m, id) = counting();
    assert_eq!(
        m.formula_served(id, COUNTER_SLOT, 0),
        None,
        "no record written"
    );
    m.set_formula(id, COUNTER_SLOT, &record());
    m.set_run_times(None);
    assert_eq!(counted(&m, BASE, (7, 0)), None, "a step");
    m.set_run_times(Some(times()));
    assert!(counted(&m, BASE, (7, 0)).is_some(), "a run with them");
    // Value 0 at every instant: it would replace 498 if it landed in the counter's record.
    let zero = FormulaRecord::new([0, 1, 0, 0, 1, 0, 0, 0, 0, 0xFFFF_FFFF, 0]).unwrap();
    m.set_formula(id, 1, &zero);
    m.set_formula(id, 0, &zero);
    let mapping = &m.mappings[id.index()];
    assert_eq!((mapping.kind(0), mapping.kind(1)), (0, 0));
    assert_eq!(counted(&m, BASE, (0, 0)).map(|s| s.0), Some(498));
    assert_eq!(m.formula_served(id, 1, 0), None, "a slot without a record");
}

/// `set_word_kind` never gives a slot `KIND_FORMULA`, so no slot computes a formula from a record never written
/// (a zero period, which generated code divides by): the counter's load stays a call and the page gets no flag.
/// Once `set_formula` set it with its record, `set_word_kind` keeps it and clears it, but does not set it again.
#[test]
fn only_a_record_gives_a_slot_its_formula_kind() {
    let (mut m, id) = counting();
    m.set_word_kind(id, COUNTER_SLOT, KIND_FORMULA);
    assert_eq!(counted(&m, BASE, (0, 0)), None, "no kind without a record");
    assert!(!has_flag(&m, BASE, false));
    m.set_formula(id, COUNTER_SLOT, &record());
    m.set_word_kind(id, COUNTER_SLOT, KIND_FORMULA);
    assert_eq!(counted(&m, BASE, (0, 0)).map(|s| s.0), Some(498), "kept");
    m.set_word_kind(id, COUNTER_SLOT, 0);
    m.set_word_kind(id, COUNTER_SLOT, KIND_FORMULA);
    assert_eq!(counted(&m, BASE, (0, 0)), None, "cleared, not set again");
    assert!(!has_flag(&m, BASE, false));
}

/// The per-run words alone: `set_run_start` sets `ok` and `n0` and keeps the cycle times `set_run_times` wrote, so a
/// formula reads at the new run's cycle (6 000 ps: count 591, value 598); `None` computes none, and a later start
/// computes again (4 000 ps: count 391, value 398).
#[test]
fn a_run_start_keeps_the_cycle_times() {
    let (mut m, id) = counting();
    m.set_formula(id, COUNTER_SLOT, &record());
    m.set_run_start(Some(7_000));
    assert_eq!(
        counted(&m, BASE, (1_000, 0)).map(|s| s.0),
        Some(598),
        "the run's cycle 6 000 at one cycle per picosecond"
    );
    m.set_run_start(None);
    assert_eq!(counted(&m, BASE, (1_000, 0)), None, "a step");
    let words: Vec<u64> = m.times.iter().map(|w| w.load(Ordering::Relaxed)).collect();
    assert_eq!(words, [0, 0, 1, 0, 1, 0, 0, 0], "the cycle times stay");
    m.set_run_start(Some(5_000));
    assert_eq!(counted(&m, BASE, (1_000, 0)).map(|s| s.0), Some(398));
}

/// A run start without held run times (none written, or `set_run_times(None)` last) writes no word: `ok` stays 0
/// over the zeroed cycle times, so no formula is computed, until run times are written again; a run start of
/// `None` after them keeps them held.
#[test]
fn a_run_start_without_run_times_computes_no_formula() {
    let (mut m, id) = counting();
    m.set_formula(id, COUNTER_SLOT, &record());
    m.set_run_times(None);
    m.set_run_start(Some(7_000));
    let words: Vec<u64> = m.times.iter().map(|w| w.load(Ordering::Relaxed)).collect();
    assert_eq!(words, [0; RUN_TIMES], "no word written");
    assert_eq!(counted(&m, BASE, (1_000, 0)), None, "the call path");
    let mut fresh = GuestMemory::new();
    fresh.set_run_start(Some(7_000));
    let words: Vec<u64> = fresh
        .times
        .iter()
        .map(|w| w.load(Ordering::Relaxed))
        .collect();
    assert_eq!(words, [0; RUN_TIMES], "none ever written");
    m.set_run_times(Some(times()));
    m.set_run_start(Some(7_000));
    assert_eq!(counted(&m, BASE, (1_000, 0)).map(|s| s.0), Some(598));
    // A run start of `None` clears `ok` only: the cycle times stay held, so the next start computes again.
    m.set_run_start(None);
    m.set_run_start(Some(7_000));
    assert_eq!(
        counted(&m, BASE, (1_000, 0)).map(|s| s.0),
        Some(598),
        "held after a step"
    );
}

/// A counter's constant-address target: a load of the counter register bakes its record's and the run times' host
/// addresses with its kind byte; a load of the plain register bakes none, and a store of the counter register
/// bakes no target.
#[test]
fn a_counter_load_target_bakes_its_record_and_the_run_times() {
    let (m, id) = counting();
    let mapping = &m.mappings[id.index()];
    let record = mapping.record(COUNTER_SLOT).unwrap().as_ptr() as usize;
    let load = target(&m, BASE, false).unwrap();
    assert_eq!(
        (load.kind, load.formula),
        (
            mapping.kind_address(COUNTER_SLOT),
            Some(FormulaTarget {
                record,
                times: m.times.as_ptr() as usize,
            })
        )
    );
    assert_eq!(target(&m, BASE + 4, false).unwrap().formula, None);
    assert_eq!(target(&m, BASE, true), None, "a store");
    assert!(mapping.record(0).is_none(), "a stored word has none");
    assert!(
        mapping.record(3).is_none(),
        "the plain register's view slot"
    );
    assert!(mapping.record(9).is_none(), "past the registers");
}

/// The kinds are the view's and swap with it: a load kind set under one key serves no load under a fresh view (every
/// kind clear, no `PAGE_IMAGE`), a kind set there is its own, and the first view's kind serves again once its view is
/// current, at the same byte address a block of its key baked; the second view's comes back with it as well.
#[test]
fn kinds_are_the_view_s_and_swap_with_it() {
    let (mut m, mut image, id) = mapped();
    image.set(usize::from(VIEW), 0x55);
    m.set_word_kind(id, VIEW, KIND_LOAD);
    let first = target(&m, BASE + 4, false).unwrap().kind;
    assert_eq!(load(&m, BASE + 4, Size::Word).map(|s| s.0), Some(0x55));
    m.switch(TableKey::from(1));
    assert!(!has_flag(&m, BASE, false), "a fresh view has no image word");
    assert_eq!(
        load(&m, BASE + 4, Size::Word),
        None,
        "no kind in the fresh view"
    );
    assert_ne!(
        target(&m, BASE + 4, false).unwrap().kind,
        first,
        "another byte"
    );
    m.set_word_kind(id, PLAIN, KIND_STORE);
    assert!(has_flag(&m, BASE, true), "key 1's store kind");
    m.switch(TableKey::UNSELECTED);
    assert!(has_flag(&m, BASE, false) && !has_flag(&m, BASE, true));
    assert_eq!(load(&m, BASE + 4, Size::Word).map(|s| s.0), Some(0x55));
    assert_eq!(
        target(&m, BASE + 4, false).unwrap().kind,
        first,
        "the same byte"
    );
    m.switch(TableKey::from(1));
    assert_eq!(
        (m.mappings[id.index()].kind(PLAIN), has_flag(&m, BASE, true)),
        (KIND_STORE, true),
        "key 1's kinds come back with its view"
    );
}

/// An evicted current view starts over with every kind clear, and a parked view keeps its kinds; a mapping added
/// while a view is parked has clear kinds in it.
#[test]
fn an_evicted_view_s_kinds_are_clear() {
    let (mut m, _image, id) = mapped();
    m.set_word_kind(id, PLAIN, KIND_LOAD);
    m.switch(TableKey::from(1));
    let later = m.add_image(BASE + 0x1000, RegisterImage::<1>::new().pages(), LAYOUT);
    m.set_word_kind(id, PLAIN, KIND_LOAD);
    m.set_word_kind(later, PLAIN, KIND_LOAD);
    m.evict(TableKey::from(1));
    assert_eq!(
        [id, later].map(|i| m.mappings[i.index()].kind(PLAIN)),
        [0, 0],
        "the evicted current view's kinds"
    );
    assert!(!has_flag(&m, BASE, false) && !has_flag(&m, BASE + 0x1000, false));
    m.switch(TableKey::UNSELECTED);
    assert_eq!(
        [id, later].map(|i| m.mappings[i.index()].kind(PLAIN)),
        [KIND_LOAD, 0],
        "the parked view kept its kind, and the later mapping is clear in it"
    );
    assert!(has_flag(&m, BASE, false));
}
