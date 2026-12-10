//! The description language (`sim::desc`): the register numbers, and decoding through compile-time tables, on a
//! probe ISA of this file.

use sim::desc::__private::{
    Encoding, EncodingField, Group, HALFWORDS, Lowered, MAX_ENCODINGS, Pattern, Plan, Record,
    Tables, table16,
};
use sim::desc::{
    Decode, Decoded, Field, Instruction, InstructionEntry, Isa, Reg, RegNotPc, encoding,
    instruction,
};
use sim::memory::Width;

// ---- The register numbers ----

#[test]
fn a_register_number_is_four_bits() {
    assert_eq!(Reg::new(13).number(), 13);
    assert_eq!(Reg::new(0x1F).number(), 15);
}

#[test]
fn a_register_other_than_the_pc_excludes_15() {
    assert_eq!(RegNotPc::new(14).map(RegNotPc::number), Some(14));
    assert_eq!(RegNotPc::new(15), None);
    assert_eq!(RegNotPc::new(0x1F), None);
    assert_eq!(RegNotPc::new(0x10).map(RegNotPc::number), Some(0));
    let r = RegNotPc::new(3).expect("r3 isn't the pc");
    assert_eq!(Reg::from(r).number(), 3);
}

// ---- The probe ISA ----

#[derive(Clone, Copy, Debug)]
struct Probe;

/// What a field of the probe ISA holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Register,
    Immediate,
}

impl Isa for Probe {
    type FieldKind = Kind;
    /// The register a word writes, 0 of a word that states none.
    type Facts = u32;

    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] =
        &[&<Move as Instruction>::ENTRY, &<Wide as Instruction>::ENTRY];

    fn length(first_halfword: u16) -> Width {
        if first_halfword >= 0xF000 {
            Width::W32
        } else {
            Width::W16
        }
    }
}

/// A register of 4 bits.
#[derive(Clone, Copy, Debug)]
struct R(u32);

impl Field<Probe, 4> for R {
    const KIND: Kind = Kind::Register;

    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

/// An immediate of `N` bits.
#[derive(Clone, Copy, Debug)]
struct Imm<const N: u32>(u32);

impl<const N: u32> Field<Probe, N> for Imm<N> {
    const KIND: Kind = Kind::Immediate;

    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

/// Copies a register; register 15 as the destination is UNPREDICTABLE. Its destination joins two parts, `D:Rd`, as
/// MOV (register) T1's. Its translation writes its registers' numbers.
#[derive(Clone, Copy, Debug)]
struct Move {
    d: RegNotPc,
    m: Reg,
}

#[instruction(isa = Probe)]
impl Move {
    fn emit(&self, x: &mut Vec<u32>) {
        x.extend([self.d.number(), self.m.number()]);
    }

    fn effects(&self) -> u32 {
        0
    }

    fn cost(&self) -> u32 {
        1
    }

    fn facts(&self) -> u32 {
        self.d.number()
    }

    #[encoding(0b01000110, Rd: R[1], Rm: R[4], Rd[3])]
    fn t1(Rd: R, Rm: R) -> Decoded<Self> {
        Ok(Self {
            d: RegNotPc::new(Rd.0).ok_or(Decode::Unpredictable)?,
            m: Reg::new(Rm.0),
        })
    }
}

/// A 32-bit instruction of an immediate; a zero immediate is UNDEFINED.
#[derive(Clone, Copy, Debug)]
struct Wide {
    imm: u32,
}

#[instruction(isa = Probe)]
impl Wide {
    fn emit(&self, x: &mut Vec<u32>) {
        x.push(self.imm);
    }

    fn effects(&self) -> u32 {
        0
    }

    fn cost(&self) -> u32 {
        2
    }

    #[encoding(0b1111000011110000, 0b0000, imm12: Imm<12>[12])]
    fn t1(imm12: Imm<12>) -> Decoded<Self> {
        if imm12.0 == 0 {
            return Err(Decode::Undefined);
        }
        Ok(Self { imm: imm12.0 })
    }
}

/// An encoding gives its fields in pattern order, each its name, its parts, and its type's kind; a field of parts
/// joins them in that order.
#[test]
fn an_encoding_gives_its_fields_and_joins_their_parts() {
    let fields = |entry: &InstructionEntry<Probe>| -> Vec<_> {
        let fields = entry.encodings()[0].fields().iter();
        fields.map(|f| (f.name(), f.parts(), f.kind())).collect()
    };
    let joined: &[(u32, u32)] = &[(7, 1), (0, 3)];
    assert_eq!(
        fields(&<Move as Instruction>::ENTRY),
        [
            ("Rd", joined, Kind::Register),
            ("Rm", &[(3, 4)][..], Kind::Register)
        ]
    );
    assert_eq!(
        fields(&<Wide as Instruction>::ENTRY),
        [("imm12", &[(0, 12)][..], Kind::Immediate)]
    );
    // 0x46D5: Rd 1:101, 13; Rm 1010.
    let lower = <Move as Lowered<fn(u32, &mut Vec<u32>), u32, u32>>::LOWERINGS[0];
    let Ok(instance) = lower(0x46D5) else {
        panic!("0x46D5 decodes");
    };
    let mut out = Vec::new();
    (instance.emit())(instance.word(), &mut out);
    assert_eq!(out, [13, 10]);
}

/// An encoding gives a word's facts: those its instruction states, else the ISA's empty facts, and the decode
/// function's verdict on a word that has no instance.
#[test]
fn an_encoding_gives_a_words_facts_or_the_empty_ones() {
    let moves = &<Move as Instruction>::ENTRY.encodings()[0];
    assert_eq!(moves.facts(0x46A5), Ok(13));
    assert_eq!(moves.facts(0x46AF), Err(Decode::Unpredictable));
    let wide = &<Wide as Instruction>::ENTRY.encodings()[0];
    assert_eq!(wide.facts(0xF0F0_0123), Ok(0));
    assert_eq!(wide.facts(0xF0F0_0000), Err(Decode::Undefined));
}

/// The lowerings decode each encoding to its instance, whose translation is the instruction's.
#[test]
fn a_lowering_decodes_to_the_instance_and_its_translation() {
    let lower = <Move as Lowered<fn(u32, &mut Vec<u32>), u32, u32>>::LOWERINGS[0];
    let Ok(instance) = lower(0x46A5) else {
        panic!("0x46A5 decodes");
    };
    let mut out = Vec::new();
    (instance.emit())(instance.word(), &mut out);
    assert_eq!(
        (out, instance.effects(), instance.cost()),
        (vec![13, 4], 0, 1)
    );
    assert!(lower(0x46AF).is_err());
    let lower = <Wide as Lowered<fn(u32, &mut Vec<u32>), u32, u32>>::LOWERINGS[0];
    let Ok(instance) = lower(0xF0F0_0123) else {
        panic!("0xF0F0_0123 decodes");
    };
    let mut out = Vec::new();
    (instance.emit())(instance.word(), &mut out);
    assert_eq!(
        (out, instance.effects(), instance.cost()),
        (vec![0x123], 0, 2)
    );
}

// ---- Decoding ----

#[test]
fn a_pattern_matches_its_fixed_bits() {
    let p = Pattern::new(0xFF00, 0x4600, 16);
    assert!(p.matches(0x4600) && p.matches(0x46FF));
    assert!(!p.matches(0x4700));
    assert_eq!((p.mask(), p.value(), p.bits()), (0xFF00, 0x4600, 16));
}

static PROBE16: [u16; HALFWORDS] = table16(Probe::INSTRUCTIONS);
#[expect(
    clippy::large_const_arrays,
    reason = "the plan is const-evaluated only: it sizes the statics of the tables"
)]
const PROBE_PLAN: Plan = Plan::new(Probe::INSTRUCTIONS);
static PROBE_FIRST: [u16; PROBE_PLAN.span()] = PROBE_PLAN.first();
static PROBE_GROUPS: [Group; PROBE_PLAN.group_count()] = PROBE_PLAN.groups();
static PROBE_POOL: [u16; PROBE_PLAN.pool_len()] = PROBE_PLAN.pool(Probe::INSTRUCTIONS);
static PROBE: Tables<Probe> = Tables::new(
    Probe::INSTRUCTIONS,
    &PROBE16,
    sim::desc::__private::Wide::new(&PROBE_PLAN, &PROBE_FIRST, &PROBE_GROUPS, &PROBE_POOL),
);

#[test]
fn the_tables_find_each_encoding() {
    let found = PROBE.lookup16(0x46A5).map(|(i, e)| (i.name(), e.name()));
    assert_eq!(found, Some(("Move", "T1")));
    assert!(PROBE.lookup16(0x4500).is_none());
    let found = PROBE
        .lookup32(0xF0F0, 0x0123)
        .map(|(i, e)| (i.name(), e.name()));
    assert_eq!(found, Some(("Wide", "T1")));
    assert!(PROBE.lookup32(0xF0F0, 0x1123).is_none());
    assert!(PROBE.lookup32(0xF0F1, 0x0123).is_none());
    assert!(PROBE.lookup32(0x1234, 0x0123).is_none());
    assert_eq!(PROBE.instructions().len(), 2);
    assert_eq!(PROBE_PLAN.group_count(), 2);
    assert_eq!(PROBE_POOL.len(), 1 + 16);
}

#[test]
fn a_record_holds_its_instruction_and_its_length() {
    let record = PROBE.decode16(0x46A5).expect("0x46A5 decodes");
    assert_eq!((record.entry().name(), record.length()), ("Move", 2));
    let record = PROBE
        .decode32(0xF0F0, 0x0123)
        .expect("0xF0F0 0x0123 decodes");
    assert_eq!((record.entry().name(), record.length()), ("Wide", 4));
    let copy: Record<Probe> = record;
    assert_eq!(copy.length(), 4);
}

#[test]
fn a_decode_function_gives_undefined_and_unpredictable() {
    assert_eq!(
        PROBE.decode16(0x46AF).map(|r| r.length()),
        Err(Decode::Unpredictable)
    );
    assert_eq!(
        PROBE.decode32(0xF0F0, 0x0000).map(|r| r.length()),
        Err(Decode::Undefined)
    );
    assert_eq!(
        PROBE.decode16(0x0000).map(|r| r.length()),
        Err(Decode::Undefined)
    );
    assert_eq!(
        PROBE.decode32(0xF0F1, 0x0000).map(|r| r.length()),
        Err(Decode::Undefined)
    );
    let t1 = &<Move as Instruction>::ENTRY.encodings()[0];
    assert_eq!(t1.decode(0x46A5).map(|r| r.length()), Ok(2));
}

// ---- The tables and the constructors at run time (coverage doesn't count const evaluation) ----

/// Runs `f` on a thread with the stack a plan of the 32-bit tables needs at run time.
fn with_a_large_stack(f: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(scope, f)
            .expect("the thread with a large stack spawns");
        if let Err(panic) = worker.join() {
            std::panic::resume_unwind(panic);
        }
    });
}

#[test]
fn the_tables_built_at_run_time_are_the_statics() {
    with_a_large_stack(|| {
        assert_eq!(table16(Probe::INSTRUCTIONS), PROBE16);
        let plan = Plan::new(Probe::INSTRUCTIONS);
        assert_eq!(plan.low(), 0xF0F0);
        assert_eq!(plan.first::<{ PROBE_PLAN.span() }>(), PROBE_FIRST);
        assert_eq!(plan.groups::<{ PROBE_PLAN.group_count() }>(), PROBE_GROUPS);
        let pool: [u16; PROBE_PLAN.pool_len()] = plan.pool(Probe::INSTRUCTIONS);
        assert_eq!(pool, PROBE_POOL);
        let only16: &[&InstructionEntry<Probe>] = &[&<Move as Instruction>::ENTRY];
        let plan = Plan::new(only16);
        assert_eq!(
            (plan.span(), plan.group_count(), plan.pool_len()),
            (0, 0, 0)
        );
    });
}

#[test]
#[should_panic(expected = "first: N isn't the span")]
fn a_first_table_of_another_size_panics() {
    let _ = PROBE_PLAN.first::<3>();
}

#[test]
#[should_panic(expected = "groups: N isn't the number of groups")]
fn a_group_table_of_another_size_panics() {
    let _ = PROBE_PLAN.groups::<3>();
}

#[test]
#[should_panic(expected = "pool: N isn't the pool's size")]
fn a_pool_of_another_size_panics() {
    let _: [u16; 3] = PROBE_PLAN.pool(Probe::INSTRUCTIONS);
}

/// A decode function that never decodes.
fn never(insn: u32) -> Decoded<Record<Probe>> {
    let _ = insn;
    Err(Decode::Undefined)
}

/// The facts of a word that never decodes.
fn no_facts(insn: u32) -> Decoded<u32> {
    let _ = insn;
    Err(Decode::Undefined)
}

const ANY32: Encoding<Probe> = Encoding::new("T1", Pattern::new(0, 0, 32), &[], never, no_facts);
const ANY16: Encoding<Probe> = Encoding::new("T1", Pattern::new(0, 0, 16), &[], never, no_facts);
static THIRTY_THREE: [Encoding<Probe>; 33] = [ANY16; 33];
static THIRTY_TWO: [Encoding<Probe>; 32] = [ANY16; 32];
static WIDE_EVERYWHERE: [Encoding<Probe>; 1] = [ANY32];

/// An entry of `encodings`.
fn entry(encodings: &'static [Encoding<Probe>]) -> InstructionEntry<Probe> {
    InstructionEntry::new("probe", encodings)
}

/// An encoding that fixes bit `i` of the first halfword above 0xE000.
const fn bit(i: u32) -> Encoding<Probe> {
    let bit = 0xE000 | 1 << i;
    Encoding::new(
        "T1",
        Pattern::new(bit << 16, bit << 16, 32),
        &[],
        never,
        no_facts,
    )
}

static ELEVEN: [Encoding<Probe>; 11] = [
    bit(0),
    bit(1),
    bit(2),
    bit(3),
    bit(4),
    bit(5),
    bit(6),
    bit(7),
    bit(8),
    bit(9),
    bit(10),
];

#[test]
#[should_panic(expected = "more instructions, or encodings of one, than a table entry packs")]
fn an_instruction_of_more_than_32_encodings_panics() {
    let _ = table16(&[&entry(&THIRTY_THREE)]);
}

#[test]
#[should_panic(expected = "more encodings than MAX_ENCODINGS")]
fn more_encodings_than_the_tables_hold_panic() {
    let one = entry(&THIRTY_TWO);
    let many = vec![&one; MAX_ENCODINGS / 32 + 1];
    with_a_large_stack(|| drop(Plan::new(&many)));
}

#[test]
#[should_panic(expected = "the 32-bit patterns match more first halfwords than SPAN")]
fn a_32_bit_pattern_of_any_first_halfword_panics() {
    let one = entry(&WIDE_EVERYWHERE);
    with_a_large_stack(|| drop(Plan::new(&[&one])));
}

#[test]
#[should_panic(expected = "more groups of first halfwords than MAX_GROUPS")]
fn more_groups_than_the_tables_hold_panic() {
    // Encoding i fixes bit i of the first halfword: 2^11 sets of encodings among the first halfwords.
    let one = entry(&ELEVEN);
    with_a_large_stack(|| drop(Plan::new(&[&one])));
}

#[test]
fn the_more_specific_pattern_wins_whatever_the_order() {
    static OVERLAPPING: [Encoding<Probe>; 2] = [
        Encoding::new("T1", Pattern::new(0xF000, 0x4000, 16), &[], never, no_facts),
        Encoding::new("T2", Pattern::new(0xFF00, 0x4600, 16), &[], never, no_facts),
    ];
    static REVERSED: [Encoding<Probe>; 2] = [
        Encoding::new("T2", Pattern::new(0xFF00, 0x4600, 16), &[], never, no_facts),
        Encoding::new("T1", Pattern::new(0xF000, 0x4000, 16), &[], never, no_facts),
    ];
    for encodings in [&OVERLAPPING, &REVERSED] {
        let table = table16(&[&entry(encodings)]);
        let name = |hw: usize| encodings[usize::from(table[hw] & 31)].name();
        assert_eq!((name(0x4612), name(0x4712)), ("T2", "T1"));
    }
}

#[test]
fn the_types_clone_and_construct_at_run_time() {
    let record = PROBE.decode16(0x46A5).expect("0x46A5 decodes");
    assert_eq!(Clone::clone(&record).length(), 2);
    let pattern = Pattern::new(0xFF00, 0x4600, 16);
    let field = EncodingField::<Probe>::new("Rd", &[(0, 4)], Kind::Register);
    assert_eq!(
        (field.name(), field.parts(), field.kind()),
        ("Rd", &[(0, 4)][..], Kind::Register)
    );
    let encoding = Encoding::new("T9", pattern, &[], never, no_facts);
    assert_eq!(
        (encoding.name(), encoding.pattern(), encoding.fields().len()),
        ("T9", pattern, 0)
    );
    assert_eq!(
        (encoding.decode(0x4600).err(), encoding.facts(0x4600)),
        (Some(Decode::Undefined), Err(Decode::Undefined))
    );
    let built = InstructionEntry::<Probe>::new("Built", &[]);
    assert_eq!((built.name(), built.encodings().len()), ("Built", 0));
    let tables = Tables::new(
        Probe::INSTRUCTIONS,
        &PROBE16,
        sim::desc::__private::Wide::new(&PROBE_PLAN, &PROBE_FIRST, &PROBE_GROUPS, &PROBE_POOL),
    );
    assert!(tables.lookup16(0x46A5).is_some());
}

// ---- A SEE: a field value that is another encoding ----

#[test]
fn a_pattern_with_a_see_matches_no_word_of_it() {
    let p = Pattern::new(0xFF00, 0x4600, 16).see(0x000F, 0x000F);
    assert!(p.matches(0x46A5) && !p.matches(0x46AF));
    assert!(p.sees(0x46AF) && !p.sees(0x46A5));
    assert_eq!((p.mask(), p.value(), p.bits()), (0xFF00, 0x4600, 16));
    assert!(!Pattern::new(0xFF00, 0x4600, 16).sees(0x46AF));
    // Of a 32-bit pattern, a SEE names bits of the first halfword, whatever the second holds.
    let wide = Pattern::new(0xFFF0_0000, 0xF0F0_0000, 32).see(0x000F, 0x000F);
    assert!(wide.sees(0xF0FF_0000) && wide.sees(0xF0FF_1234));
    assert!(!wide.sees(0xF0F0_000F));
}

/// A word a pattern's SEE names goes to the next pattern that matches it, though the SEE's has more fixed bits; the
/// pattern keeps its other words.
#[test]
fn a_see_hands_its_words_to_the_next_pattern() {
    static SEEING: [Encoding<Probe>; 2] = [
        Encoding::new("T1", Pattern::new(0xF000, 0x4000, 16), &[], never, no_facts),
        Encoding::new(
            "T2",
            Pattern::new(0xFF00, 0x4600, 16).see(0x000F, 0x000F),
            &[],
            never,
            no_facts,
        ),
    ];
    let table = table16(&[&entry(&SEEING)]);
    let name = |hw: usize| SEEING[usize::from(table[hw] & 31)].name();
    assert_eq!((name(0x46A5), name(0x46AF)), ("T2", "T1"));
}

/// The 32-bit tables of an instruction whose `T2` has a SEE of the first halfword's low nibble 1111, more specific than
/// its `T1`.
const SEE_WIDE_ENTRY: InstructionEntry<Probe> = InstructionEntry::new(
    "Seeing",
    &[
        Encoding::new(
            "T1",
            Pattern::new(0xFFF0_0000, 0xF0F0_0000, 32),
            &[],
            never,
            no_facts,
        ),
        Encoding::new(
            "T2",
            Pattern::new(0xFFF0_F000, 0xF0F0_1000, 32).see(0x000F, 0x000F),
            &[],
            never,
            no_facts,
        ),
    ],
);
#[expect(
    clippy::large_const_arrays,
    reason = "the plan is const-evaluated only: it sizes the statics of the tables"
)]
const SEE_PLAN: Plan = Plan::new(&[&SEE_WIDE_ENTRY]);
static SEE_FIRST: [u16; SEE_PLAN.span()] = SEE_PLAN.first();
static SEE_GROUPS: [Group; SEE_PLAN.group_count()] = SEE_PLAN.groups();
static SEE_POOL: [u16; SEE_PLAN.pool_len()] = SEE_PLAN.pool(&[&SEE_WIDE_ENTRY]);
static SEE_WIDE: [&InstructionEntry<Probe>; 1] = [&SEE_WIDE_ENTRY];

/// A SEE of the first halfword hands its words to the next 32-bit pattern; the pattern keeps its other words.
#[test]
fn a_see_of_the_first_halfword_hands_its_words_to_the_next_32_bit_pattern() {
    static NONE16: [u16; HALFWORDS] = [0; HALFWORDS];
    let tables = Tables::new(
        &SEE_WIDE,
        &NONE16,
        sim::desc::__private::Wide::new(&SEE_PLAN, &SEE_FIRST, &SEE_GROUPS, &SEE_POOL),
    );
    let name = |hw1, hw2| tables.lookup32(hw1, hw2).map(|(_, e)| e.name());
    assert_eq!(name(0xF0F3, 0x1000), Some("T2"));
    assert_eq!(name(0xF0FF, 0x1000), Some("T1"));
    assert_eq!(name(0xF0F3, 0x2000), Some("T1"));
}

/// The plan of a SEE built at run time (coverage doesn't count `const` evaluation) is the constant one.
#[test]
fn a_plan_with_a_see_built_at_run_time_is_the_constant_one() {
    with_a_large_stack(|| {
        let plan = Plan::new(&[&SEE_WIDE_ENTRY]);
        assert_eq!(plan.first::<{ SEE_PLAN.span() }>(), SEE_FIRST);
        assert_eq!(plan.groups::<{ SEE_PLAN.group_count() }>(), SEE_GROUPS);
    });
}
