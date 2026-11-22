//! The image entries: which word load gets a load entry, the kind byte an entry writes (the union of the entries on
//! its slot), the clear of one entry and of all, and the register behind a mapping's slot.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::Freq;
use sim_periph::model::{Description, ModelDef};
use sim_periph_generic::FixedClock;
use sim_types::image::{ALLOW_APART, ImageLayout};

use super::*;
use crate::{BusMatrix, Composite, Machine};
use two_regs::TwoRegs;

const BASE: u32 = 0x4000_0000;

/// The register list of a [`TwoRegs`]: `PLAIN` (0x0) and `VIEWED` (0x8).
macro_rules! two_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            PLAIN @ 0x0 reset 0x0 { V @ 0:32 rw; }
            VIEWED @ 0x8 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// `PLAIN` (0x0) a storage word, nothing at 0x4, `VIEWED` (0x8) a register with a read method.
#[sim_regs_macro::model(regs = two_regs)]
pub mod two_regs {
    /// The model's description.
    pub struct TwoRegs {}

    struct Model {}

    impl Model {
        #[read(VIEWED.V)]
        fn viewed(&self) -> u32 {
            7
        }
    }
}

/// The words of the extent of a [`TwoRegs`].
const WORDS: u32 = 3;

/// A core with a [`TwoRegs`] at [`BASE`], [`BASE`] + 0x1000, and [`BASE`] + 0x2000, on a matrix that attaches both
/// of the core's ports.
#[derive(Composite)]
struct Chip {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    a: TwoRegs,
    b: TwoRegs,
    c: TwoRegs,
}

/// The engine's mappings of the three models' windows and the model's layout as a window maps it.
fn mapped() -> ([MappingId; 3], MappedLayout) {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::CAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    hclk.clock().to(cpu.processor_clock());
    let [a, b, c] = [0, 1, 2].map(|i| {
        let model = TwoRegs::default();
        let base = BASE + i * 0x1000;
        matrix.output(base..base + 0x400).to(&model);
        model
    });
    let table = <TwoRegs as Description>::Model::REGISTERS.unwrap();
    let model = a.create();
    let (_, block) = (table.image)(&model).unwrap();
    let chip = Chip {
        hclk,
        cpu,
        matrix,
        a,
        b,
        c,
    };
    let m = Machine::build(&chip).unwrap();
    let mappings = [0, 1, 2].map(|i| m.image_at(BASE + i * 0x1000).unwrap().0);
    (
        mappings,
        MappedLayout::new(block, (table.image_hooks)(&model)),
    )
}

/// Guest memory that records each kind byte written.
#[derive(Default)]
struct Kinds(Vec<(MappingId, u16, u8)>);

impl GuestMem for Kinds {
    fn read(&self, _: u32, _: &mut [u8]) -> bool {
        false
    }

    fn write(&mut self, _: u32, _: &[u8]) -> bool {
        false
    }

    fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        self.0.push((mapping, slot, kind));
    }
}

/// The entries of the three sites, given out of order: the first two of slots 1 and 2, the third a deferred
/// writer's (slot 3); the mappings of the first two.
fn entries(off: ImageOff) -> (ImageEntries, [MappingId; 3]) {
    let (mappings, layout) = mapped();
    let site = |i: usize| MappedSite {
        base: BASE + 0x1000 * u32::try_from(i).unwrap(),
        mapping: mappings[i],
        layout: layout.clone(),
        owner: i + 1,
        deferred: i == 2,
    };
    (
        ImageEntries::new([site(2), site(1), site(0)], off),
        mappings,
    )
}

/// A front that rewrites the address (a swap of words 0 and 1 of the window) moves the word the walk reaches away
/// from the CPU's address: the address less the walk's offset in the window is no site's base, so neither the
/// reached word nor the word at the address gets an entry.
#[test]
fn a_rewritten_route_names_no_entry() {
    let (images, _) = entries(ImageOff::default());
    let cases = [
        ((1, BASE, 4), "word 0 rewritten to word 1"),
        ((1, BASE + 4, 0), "word 1 rewritten to word 0"),
    ];
    for ((slot, addr, offset), what) in cases {
        assert_eq!(images.view(slot, addr, offset), None, "{what}");
        assert_eq!(images.store(slot, addr, offset), None, "{what}");
    }
}

#[test]
fn with_load_kinds_off_no_word_load_has_an_entry() {
    let (off, _) = entries(ImageOff::default().with(ImageKind::Load));
    assert_eq!(off.view(1, BASE, 0), None, "load kinds off");
    let (view_off, _) = entries(ImageOff::default().with(ImageKind::View));
    assert_eq!(view_off.view(1, BASE, 0), Some(0), "another kind off");
}

#[test]
fn an_entry_writes_its_slots_byte_with_the_other_directions_bits_and_counts_only_changes() {
    let (mut images, [mapping, ..]) = entries(ImageOff::default());
    let mut mem = Kinds::default();
    assert!(images.set_load(0, &mut mem));
    assert!(!images.set_load(0, &mut mem), "set already");
    assert!(
        images.put(1, KIND_STORE, &mut mem),
        "the store entry of the word"
    );
    assert!(images.clear(1, &mut mem));
    assert_eq!(images.kinds(0), KIND_LOAD, "the load kind stays");
    assert_eq!(
        mem.0,
        [
            (mapping, 0, KIND_LOAD),
            (mapping, 0, KIND_LOAD | KIND_STORE),
            (mapping, 0, KIND_LOAD)
        ]
    );
}

#[test]
fn a_view_slot_is_apart_from_its_stored_words_slot() {
    let (mut images, [mapping, ..]) = entries(ImageOff::default());
    let mut mem = Kinds::default();
    let (load, store) = (2 * 2, 2 * 2 + 1);
    assert!(images.put(store, KIND_STORE, &mut mem));
    assert!(images.put(load, KIND_LOAD, &mut mem));
    let view = u16::try_from(WORDS).unwrap() + 1;
    assert_eq!(
        mem.0,
        [(mapping, 2, KIND_STORE), (mapping, view, KIND_LOAD)]
    );
}

#[test]
fn an_id_past_the_table_changes_nothing_and_a_clear_of_all_clears_each_set_entry_once() {
    let (mut images, [a, b, _]) = entries(ImageOff::default());
    let mut mem = Kinds::default();
    assert!(!images.clear(4 * WORDS, &mut mem));
    assert!(!images.set_load(u32::MAX, &mut mem));
    assert_eq!(mem.0, []);
    assert!(images.set_load(0, &mut mem));
    assert!(images.set_load(2 * WORDS, &mut mem));
    mem.0.clear();
    assert_eq!(images.clear_all(&mut mem), 2);
    assert_eq!(mem.0, [(a, 0, 0), (b, 0, 0)]);
    assert_eq!(images.clear_all(&mut mem), 0);
    assert_eq!(ImageEntries::default().clear_all(&mut mem), 0);
}

#[test]
fn a_table_without_sites_has_no_entry_at_any_id() {
    let mut mem = Kinds::default();
    for id in [0, 1, u32::MAX] {
        assert!(!ImageEntries::default().set_load(id, &mut mem), "id {id}");
    }
    assert_eq!(mem.0, []);
}

/// A layout's table longer than its extent: the extent's first view slot names the register viewed there (register
/// 0), not the register the table's entry past the extent names (register 1).
#[test]
fn a_view_slot_names_its_register_whatever_the_table_holds_past_the_extent() {
    static LONG: ImageLayout = ImageLayout::new(2, &[2, 3, 3], &[u32::MAX; 2], &[u8::MAX; 2]);
    static HOOKS: [u8; 2] = [ALLOW_APART; 2];
    let ([a, ..], _) = mapped();
    let site = MappedSite {
        base: BASE,
        mapping: a,
        layout: MappedLayout::new(&LONG, std::borrow::Cow::Borrowed(&HOOKS)),
        owner: 1,
        deferred: false,
    };
    let images = ImageEntries::new([site], ImageOff::default());
    assert_eq!(
        images.register_of(a, 2),
        Some((1, 0)),
        "register 0's view slot"
    );
    assert_eq!(
        images.register_of(a, 3),
        Some((1, 1)),
        "register 1's view slot"
    );
}

#[test]
fn a_mappings_slot_names_the_register_stored_there_or_viewed_there_and_its_model() {
    let (images, [a, _, c]) = entries(ImageOff::default());
    let view = u16::try_from(WORDS).unwrap();
    assert_eq!(
        images.register_of(a, 0),
        Some((1, 0)),
        "PLAIN's stored word"
    );
    assert_eq!(
        images.register_of(a, 2),
        Some((1, 1)),
        "VIEWED's stored word"
    );
    assert_eq!(
        images.register_of(c, view + 1),
        Some((3, 1)),
        "VIEWED's view slot, a deferred writer's too"
    );
    assert_eq!(images.register_of(a, 1), None, "no register");
    assert_eq!(images.register_of(a, view + 2), None, "past the view slots");
    assert_eq!(
        ImageEntries::default().register_of(a, 0),
        None,
        "no mapping"
    );
}

/// A grant change clears the kind of an image entry that read the grant's cell, as any flip of a cell an image
/// entry read: the entry's kind byte clears, and the set and the clear count one kind flip each. Another entry
/// keeps its kind.
#[test]
fn a_grant_change_clears_the_kind_of_an_entry_that_read_its_cell() {
    use crate::cache::{Cache, Flips};
    use crate::cells::{MachineCell, MachineCells};
    use sim_periph::EntryIndex;
    let (images, [a, ..]) = entries(ImageOff::default());
    let mut cache = Cache::new();
    cache.images = images;
    cache.counts = crate::recorder::Counts::counting();
    let mut mem = Kinds::default();
    cache.set_load_kind(0, &mut mem);
    cache.set_load_kind(2 * WORDS, &mut mem);
    let mut cells = MachineCells::default();
    let grant = MachineCell::Grant(4).cell_ref().cell.index();
    cells.register_entry(grant, EntryIndex::Image(0));
    cells.set(
        MachineCell::Grant(4),
        &mut Flips {
            cache: &mut cache,
            mem: &mut mem,
        },
    );
    assert_eq!(mem.0.last(), Some(&(a, 0, 0)));
    assert_eq!(
        (cache.images.kinds(0), cache.images.kinds(2 * WORDS)),
        (0, KIND_LOAD)
    );
    assert_eq!(cache.counts.get(sim_profile::Counter::KindFlips), 3);
    cache.clear_kinds(&mut mem);
    assert_eq!(
        cache.counts.get(sim_profile::Counter::KindFlips),
        4,
        "the other one"
    );
}

/// A set of a kind already set and a clear of one already clear change no byte and count no kind flip.
#[test]
fn a_kind_set_twice_or_cleared_when_clear_counts_no_flip() {
    use crate::cache::{Cache, Flips};
    use sim_periph::{EntryIndex, EntryReaders, EntrySink};
    let (images, _) = entries(ImageOff::default());
    let mut cache = Cache::new();
    cache.images = images;
    cache.counts = crate::recorder::Counts::counting();
    let mut mem = Kinds::default();
    cache.set_load_kind(0, &mut mem);
    cache.set_load_kind(0, &mut mem);
    cache.set_store_kind(1, &mut mem);
    cache.set_store_kind(1, &mut mem);
    let mut clear = EntryReaders::default();
    clear.insert(EntryIndex::Image(2 * WORDS));
    Flips {
        cache: &mut cache,
        mem: &mut mem,
    }
    .flip(&clear);
    assert_eq!(
        cache.counts.get(sim_profile::Counter::KindFlips),
        2,
        "the load kind and the store kind, once each"
    );
    assert_eq!(mem.0.len(), 2);
}

/// Memory without image mappings (a guest memory of the tests) takes a kind byte and keeps nothing of it.
#[test]
fn memory_without_image_mappings_ignores_a_kind() {
    struct Plain;
    impl GuestMem for Plain {
        fn read(&self, _: u32, _: &mut [u8]) -> bool {
            false
        }

        fn write(&mut self, _: u32, _: &[u8]) -> bool {
            false
        }
    }
    let (mut images, _) = entries(ImageOff::default());
    assert!(images.set_load(0, &mut Plain), "the entry's bits changed");
    assert!(
        images.set_view(viewed(0), (1, None), &mut Plain),
        "and a view's"
    );
    let (mut counters, _) = counters(ImageOff::default());
    assert!(
        counters.set_formula(0, &record(0), &mut Plain),
        "and a formula's"
    );
}

/// A full recorder counts an image-served access for the register behind its slot; a slot of no register, or a
/// recorder without frames, counts nothing; and an image serve counts in no counter of either recorder (profiling.md,
/// the counting rule of the slow counters). The machine test `a_full_recorder_books_every_counter_read_at_its_own_pc`
/// shows the root.
#[test]
fn a_full_recorder_counts_an_image_served_access_for_its_register() {
    use crate::profiling::{CountingHooks, OpenFrames, ProfileHooks, RecordingHooks};
    use sim_engine::EngineProbe;
    use sim_profile::{Component, Frames, StackKey};
    let (images, [a, ..]) = entries(ImageOff::default());
    let counts = crate::recorder::Counts::counting();
    let served = |slot| EngineProbe::ImageServed {
        mapping: a,
        slot,
        kind: ImageKind::Load,
    };
    let mut rec: OpenFrames = Some(Box::new(Frames::new()));
    RecordingHooks::engine(&mut rec, &counts, &images, served(0));
    RecordingHooks::engine(&mut rec, &counts, &images, served(1));
    RecordingHooks::engine(&mut None, &counts, &images, served(0));
    let frames = rec.unwrap();
    let key = StackKey {
        slot: 1,
        extra: StackKey::register_extra(0, false),
        ..crate::profiling::key(frames.root(), Component::Mmio)
    };
    let calls: u64 = (frames.aggregate().entries().iter())
        .filter(|(k, _)| *k == key)
        .map(|(_, v)| v.calls)
        .sum();
    assert_eq!(calls, 1);
    assert_eq!(frames.aggregate().entries().len(), 1, "the register only");
    CountingHooks::engine(&mut None, &counts, &images, served(0));
    assert_eq!(counts.run_counts(), sim_profile::RunCounts::default());
}

/// Guest memory that records each kind byte and each image word written, in order.
#[derive(Default)]
struct Writes(Vec<(MappingId, u16, Write)>);

/// What [`Writes`] recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Write {
    Kind(u8),
    Word(u32),
    Formula(u64),
}

impl GuestMem for Writes {
    fn read(&self, _: u32, _: &mut [u8]) -> bool {
        false
    }

    fn write(&mut self, _: u32, _: &[u8]) -> bool {
        false
    }

    fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        self.0.push((mapping, slot, Write::Kind(kind)));
    }

    fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        self.0.push((mapping, slot, Write::Word(value)));
    }

    fn set_formula(&mut self, mapping: MappingId, slot: u16, record: &FormulaRecord) {
        self.0
            .push((mapping, slot, Write::Formula(record.words()[0])));
    }
}

/// The load entry of `VIEWED` (word 2) of the site whose first entry is `first`.
const fn viewed(first: u32) -> u32 {
    first + 2 * 2
}

/// A word read of a register whose layout allows a load kind, a view, or a formula names its load entry by the
/// slot and the window's base (the access's address less its offset), as the places teach the kinds
/// (`first_waits`); a word without a register, an unaligned offset, an offset past the extent, another slot's or a
/// deferred writer's site, a slot without a site, and views off for a viewed register name none.
#[test]
fn a_routed_read_of_a_viewed_register_names_its_load_entry_by_slot_and_window() {
    let (images, _) = entries(ImageOff::default());
    let cases = [
        ((1, BASE + 8, 8), Some(viewed(0)), "the first site"),
        ((2, BASE + 0x1008, 8), Some(viewed(2 * WORDS)), "the second"),
        ((1, BASE, 0), Some(0), "a storage register: its load kind"),
        ((2, BASE + 0x1000, 0), Some(2 * WORDS), "the second's"),
        (
            (2, BASE, 0),
            None,
            "the site at the address is another slot's",
        ),
        ((1, BASE + 4, 4), None, "no register"),
        ((1, BASE + 9, 9), None, "unaligned"),
        ((2, BASE + 8, 8), None, "the window of another slot"),
        ((3, BASE + 0x2008, 8), None, "a deferred writer"),
        ((9, BASE + 8, 8), None, "a slot without a site"),
        ((1, BASE + 12, 12), None, "past the extent"),
    ];
    for ((slot, addr, offset), id, what) in cases {
        assert_eq!(images.view(slot, addr, offset), id, "{what}");
    }
    let (off, _) = entries(ImageOff::default().with(ImageKind::View));
    assert_eq!(off.view(1, BASE + 8, 8), None, "views off");
}

/// Two sites of one slot (a secure and a non-secure window of one model) have entries of their own: the window's
/// base picks the site.
#[test]
fn the_aliases_of_one_slot_have_views_of_their_own() {
    let ([a, b, _], layout) = mapped();
    let site = |base, mapping| MappedSite {
        base,
        mapping,
        layout: layout.clone(),
        owner: 1,
        deferred: false,
    };
    let images = ImageEntries::new([site(BASE + 0x1000, b), site(BASE, a)], ImageOff::default());
    assert_eq!(images.view(1, BASE + 8, 8), Some(viewed(0)));
    assert_eq!(images.view(1, BASE + 0x1008, 8), Some(viewed(2 * WORDS)));
    assert_eq!(images.view(0, BASE + 8, 8), None, "the core's slot");
}

/// The wait of an entry: a try is due at once, a failed try waits 1, 3, 7, ... 127 routed reads, a view resets it,
/// and a direct memo stops the tries until a forget-all.
#[test]
fn the_wait_doubles_to_127_resets_at_a_view_and_never_ends_until_a_forget_all() {
    let (mut images, _) = entries(ImageOff::default());
    let id = viewed(0);
    let waited = |images: &mut ImageEntries| (0..1_000).take_while(|_| !images.due(id)).count();
    assert_eq!(waited(&mut images), 0);
    let mut waits = Vec::new();
    for _ in 0..9 {
        images.tried(id, Tried::Failed);
        waits.push(waited(&mut images));
    }
    assert_eq!(waits, [1, 3, 7, 15, 31, 63, 127, 127, 127]);
    images.tried(id, Tried::Made);
    assert_eq!(waited(&mut images), 0, "a view resets the wait");
    images.tried(id, Tried::Failed);
    assert_eq!(waited(&mut images), 1, "and its doubling");
    images.tried(id, Tried::Never);
    assert!((0..1_000).all(|_| !images.due(id)), "never");
    let mut mem = Writes::default();
    images.clear_all(&mut mem);
    assert!(images.due(id), "a forget-all starts the tries again");
}

/// A view writes its value into its view slot, then sets its slot's load kind; a timed view joins the timed list
/// with its expiry, and the earliest expiry is the list's.
#[test]
fn a_view_writes_its_value_then_its_kind_and_a_timed_one_joins_the_timed_list() {
    let (mut images, [a, b, _]) = entries(ImageOff::default());
    let mut mem = Writes::default();
    let view = u16::try_from(WORDS).unwrap() + 1;
    let at = |ns: u64| Instant::from_ps(ns * 1_000);
    assert!(images.set_view(viewed(0), (7, None), &mut mem));
    assert_eq!(images.earliest(), None, "a view without an expiry");
    assert!(images.set_view(viewed(2 * WORDS), (9, Some(at(50))), &mut mem));
    assert!(
        !images.set_view(viewed(2 * WORDS), (9, Some(at(40))), &mut mem),
        "its kind is set"
    );
    assert_eq!(images.earliest(), Some(at(40)));
    assert_eq!(
        mem.0,
        [
            (a, view, Write::Word(7)),
            (a, view, Write::Kind(KIND_LOAD)),
            (b, view, Write::Word(9)),
            (b, view, Write::Kind(KIND_LOAD)),
            (b, view, Write::Word(9)),
        ]
    );
    assert!(
        !images.set_view(4 * WORDS, (1, None), &mut mem),
        "an id past the table"
    );
}

/// An expiry clears the timed views whose expiry is at or before it, visiting only the timed list, and keeps the
/// earliest of the others; a view made again replaces its record; a view without an expiry and a load kind stay.
#[test]
fn an_expiry_clears_the_timed_views_due_and_visits_only_the_timed_list() {
    let (mut images, _) = entries(ImageOff::default());
    let mut mem = Writes::default();
    let at = |ns: u64| Instant::from_ps(ns * 1_000);
    images.set_view(viewed(0), (1, None), &mut mem);
    images.set_view(viewed(2 * WORDS), (2, Some(at(10))), &mut mem);
    images.set_view(viewed(2 * WORDS), (2, Some(at(30))), &mut mem);
    images.set_load(0, &mut mem);
    assert_eq!(
        images.expire(at(29), &mut mem),
        0,
        "the record was replaced"
    );
    assert_eq!(images.visited(), 1);
    assert_eq!(images.earliest(), Some(at(30)));
    assert_eq!(images.expire(at(30), &mut mem), 1, "at its expiry");
    assert_eq!(images.visited(), 2);
    assert_eq!(images.earliest(), None);
    assert_eq!(
        (
            images.kinds(viewed(0)),
            images.kinds(0),
            images.kinds(viewed(2 * WORDS))
        ),
        (KIND_LOAD, KIND_LOAD, 0)
    );
}

/// The record of a timed view that flipped before its expiry clears nothing at it, and a forget-all empties the
/// timed list.
#[test]
fn a_flipped_views_record_clears_nothing_and_a_forget_all_empties_the_timed_list() {
    let (mut images, _) = entries(ImageOff::default());
    let mut mem = Writes::default();
    let at = |ns: u64| Instant::from_ps(ns * 1_000);
    images.set_view(viewed(2 * WORDS), (2, Some(at(50))), &mut mem);
    assert!(images.clear(viewed(2 * WORDS), &mut mem), "a flip");
    assert_eq!(
        images.expire(at(60), &mut mem),
        0,
        "its record clears nothing"
    );
    images.set_view(viewed(2 * WORDS), (2, Some(at(70))), &mut mem);
    images.clear_all(&mut mem);
    assert_eq!(
        images.earliest(),
        None,
        "a forget-all empties the timed list"
    );
}

/// A view and the expiry of a timed one count one kind flip each through the cache.
#[test]
fn a_view_and_its_expiry_count_one_kind_flip_each() {
    use crate::cache::Cache;
    let (images, _) = entries(ImageOff::default());
    let mut cache = Cache::new();
    cache.images = images;
    cache.counts = crate::recorder::Counts::counting();
    let mut mem = Writes::default();
    let at = Instant::from_ps(1_000);
    cache.set_view(viewed(0), (3, Some(at)), &mut mem);
    cache.set_view(viewed(0), (3, Some(at)), &mut mem);
    assert_eq!(cache.counts.get(sim_profile::Counter::KindFlips), 1);
    cache.expire_views(at, &mut mem);
    cache.expire_views(at, &mut mem);
    assert_eq!(cache.counts.get(sim_profile::Counter::KindFlips), 2);
}

/// Two registers of a block of two words: a counter at word 0 (its `&self` read method returns an anchored counter,
/// view slot 2 + 0) and a register with a `&self` read method at word 1.
static COUNTER_BLOCK: ImageLayout = ImageLayout::new(2, &[2, 3], &[u32::MAX; 2], &[u8::MAX; 2]);
static COUNTER_HOOKS: [u8; 2] = [ALLOW_FORMULA | ALLOW_APART, ALLOW_VIEW | ALLOW_APART];

/// The entries of one site of the counter layout (slot 1, mapping `a`), with the kinds of `off` off.
fn counters(off: ImageOff) -> (ImageEntries, MappingId) {
    let ([a, ..], _) = mapped();
    let site = MappedSite {
        base: BASE,
        mapping: a,
        layout: MappedLayout::new(&COUNTER_BLOCK, std::borrow::Cow::Borrowed(&COUNTER_HOOKS)),
        owner: 1,
        deferred: false,
    };
    (ImageEntries::new([site], off), a)
}

/// A counter register's load entry tries a formula (unless formulas are off), a viewed register's a view (unless
/// views are off); the entry says which it makes.
#[test]
fn a_counter_registers_entry_tries_a_formula_and_says_so() {
    let (mut images, _) = counters(ImageOff::default());
    assert!(images.formula(0) && !images.formula(2), "word 0, word 1");
    assert!(!images.formula(4), "an id past the table");
    assert!(images.due(0) && images.due(2), "both try");
    let (mut off, _) = counters(ImageOff::default().with(ImageKind::Formula));
    assert!(!off.due(0) && off.due(2), "formulas off");
    let (mut off, _) = counters(ImageOff::default().with(ImageKind::View));
    assert!(off.due(0) && !off.due(2), "views off");
}

/// A record whose first edge is at `first` ps, one step per picosecond; the whole register.
fn record(first: u64) -> FormulaRecord {
    FormulaRecord::new([first, 1, 0, 1, 1, 0, 0, 0, 0, 0xFFFF_FFFF, 0]).unwrap()
}

/// A formula writes its record into the counter's view slot's record, then sets the slot's `KIND_FORMULA`; made
/// again it writes the record and changes no byte; an id past the table writes nothing.
#[test]
fn a_formula_writes_its_record_then_its_kind() {
    let (mut images, a) = counters(ImageOff::default());
    let mut mem = Writes::default();
    assert!(images.set_formula(0, &record(5), &mut mem));
    assert!(
        !images.set_formula(0, &record(6), &mut mem),
        "the kind is set"
    );
    assert!(!images.set_formula(4, &record(7), &mut mem));
    assert_eq!(
        mem.0,
        [
            (a, 2, Write::Formula(5)),
            (a, 2, Write::Kind(KIND_FORMULA)),
            (a, 2, Write::Formula(6)),
        ]
    );
    assert!(images.clear(0, &mut mem), "a flip clears it");
}

/// A formula counts one kind flip when it sets its byte, none when it is made again over a set byte.
#[test]
fn a_formula_counts_one_kind_flip() {
    use crate::cache::Cache;
    let (images, _) = counters(ImageOff::default());
    let mut cache = Cache::new();
    cache.images = images;
    cache.counts = crate::recorder::Counts::counting();
    let mut mem = Writes::default();
    cache.set_formula(0, &record(1), &mut mem);
    cache.set_formula(0, &record(2), &mut mem);
    assert_eq!(cache.counts.get(sim_profile::Counter::KindFlips), 1);
}

/// A word store of a register the layout lets store has the word's store entry, the id after its load entry; a
/// register with a read method, a word without a register, an unaligned or deferred writer's word, a site at the
/// address that another slot owns, and store kinds off have none.
#[test]
fn a_word_store_of_a_register_the_layout_lets_store_has_the_words_store_entry() {
    let (images, _) = entries(ImageOff::default());
    assert_eq!(images.store(1, BASE, 0), Some(1));
    assert_eq!(images.store(2, BASE + 0x1000, 0), Some(2 * WORDS + 1));
    let cases = [
        ((1, BASE + 8, 8), "a read method"),
        ((1, BASE + 4, 4), "no register"),
        ((1, BASE + 2, 2), "unaligned"),
        ((3, BASE + 0x2000, 0), "deferred"),
        (
            (1, BASE + 0x1000, 0),
            "the site at the address is another slot's",
        ),
    ];
    for ((slot, addr, offset), what) in cases {
        assert_eq!(images.store(slot, addr, offset), None, "{what}");
    }
    let (off, _) = entries(ImageOff::default().with(ImageKind::Store));
    assert_eq!(off.store(1, BASE, 0), None, "store kinds off");
    assert_eq!(off.view(1, BASE, 0), Some(0), "the load entry stays");
}

/// The store entry of a word store at `addr` through the window of `slot` at `offset` if a retry of its store kind
/// is due, as a place's store asks it (`path::machine::image_of`, then [`ImageEntries::due`]).
fn store_due(images: &mut ImageEntries, slot: u32, addr: u32, offset: u32) -> Option<u32> {
    let id = images.store(slot, addr, offset)?;
    images.due(id).then_some(id)
}

/// A routed store of a register the layout lets store retries its store kind with the doubling wait (1, 3, 7, ...
/// 127 routed stores, `store_ok` only where it is due), and a set store kind resets it; a register with a read
/// method, and store kinds off, never retry.
#[test]
fn a_routed_store_retries_its_store_kind_after_a_doubling_wait() {
    let (mut images, [mapping, ..]) = entries(ImageOff::default());
    let mut tries = Vec::new();
    for store in 0..300 {
        if let Some(id) = store_due(&mut images, 1, BASE, 0) {
            assert_eq!(id, 1);
            tries.push(store);
            images.tried(id, Tried::Failed);
        }
    }
    assert_eq!(tries[..8], [0, 2, 6, 14, 30, 62, 126, 254]);
    assert_eq!(
        store_due(&mut images, 1, BASE + 8, 8),
        None,
        "a read method"
    );
    let mut mem = Kinds::default();
    assert!(images.set_store(1, &mut mem));
    images.tried(1, Tried::Made);
    assert_eq!(
        store_due(&mut images, 1, BASE, 0),
        Some(1),
        "a set kind resets the wait"
    );
    assert_eq!(mem.0, [(mapping, 0, KIND_STORE)]);
    let (mut off, _) = entries(ImageOff::default().with(ImageKind::Store));
    assert_eq!(store_due(&mut off, 1, BASE, 0), None, "store kinds off");
}

/// A routed store through the route answer of a slot without a mapped site has no store entry to retry.
#[test]
fn a_routed_store_of_a_slot_without_a_site_retries_nothing() {
    let (mut images, _) = entries(ImageOff::default());
    assert_eq!(store_due(&mut images, 7, BASE, 0), None);
}

/// A parked view's entry that a flip cleared gets its byte once the view is current again: a view slot, apart from
/// its stored word's, gets its own bits alone; an id past the table writes nothing.
#[test]
fn a_parked_view_s_cleared_entry_gets_its_byte_when_current_again() {
    let (mut images, [mapping, ..]) = entries(ImageOff::default());
    let mut mem = Kinds::default();
    let load = 2 * 2;
    let view = u16::try_from(WORDS).unwrap() + 1;
    assert!(images.put(load, KIND_LOAD, &mut mem));
    images.switch(sim_engine::TableKey::from(1), &mut mem);
    assert_eq!(images.kinds(load), 0, "a fresh view");
    assert!(images.clear(load, &mut mem), "the parked view's bit");
    let written = mem.0.len();
    images.switch(sim_engine::TableKey::UNSELECTED, &mut mem);
    assert_eq!(mem.0[written..], [(mapping, view, 0)], "the pending byte");
    images.write(u32::MAX, &mut mem);
    assert_eq!(mem.0.len(), written + 1, "an id past the table");
}

/// A switch of the image entries to the current key changes nothing, as the engine's does: the view's kinds stay,
/// and no view is parked.
#[test]
fn a_switch_to_the_current_key_keeps_the_kinds() {
    let (mut images, _) = entries(ImageOff::default());
    let mut mem = Kinds::default();
    let load = 2 * 2;
    assert!(images.put(load, KIND_LOAD, &mut mem));
    images.switch(sim_engine::TableKey::UNSELECTED, &mut mem);
    assert_eq!(images.kinds(load), KIND_LOAD, "the kind stays");
    assert_eq!(images.parked_views(), 0, "nothing parked");
}
