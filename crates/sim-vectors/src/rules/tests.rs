//! The rules against the decode tables and against the translator. The translator's own view of an instance's
//! UNPREDICTABLE cases is what its `case()` and `effects()` give, which no public item shows; a run shows it: the
//! same instruction run twice, once with every case resolved to UNDEFINSTR whatever the condition and once to a NOP,
//! differs exactly where the translator finds a case.

use core::num::NonZeroUsize;

use sim::desc::Isa as _;
use sim::memory::{Access, AddressSpaceBuilder, Width};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::Translator;
use sim_isa_armv8m::descriptions::TABLES;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits, Resolution, Unpredictable};

use super::*;
use crate::design::design;
use crate::format::Insn;
use crate::oracle::layout;
use crate::plan::value;
use crate::rng::Rng;

#[test]
fn fields_concatenate_their_bits_in_order() {
    let pattern = "11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii";
    let f = Fields::new(0xF102_0301, pattern);
    assert_eq!(
        (f.get('n'), f.get('d'), f.get('i'), f.get('S'), f.get('x')),
        (2, 3, 1, 0, 0)
    );
    let g = Fields::new(0xF50E_330B, pattern);
    assert_eq!(g.get('i'), 0b1011_0000_1011);
    assert_eq!(Fields::new(0x4408, "01000100 D mmmm ddd").get('m'), 1);
}

#[test]
fn a_pattern_gives_its_width_and_its_fixed_bits() {
    assert_eq!(fixed("0001110 iii nnn ddd"), (16, 0xFE00, 0x1C00));
    assert_eq!(
        fixed("11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii"),
        (32, 0xFBE0_8000, 0xF100_0000)
    );
}

#[test]
fn a_split_field_has_its_bits_alone_and_its_value_in_their_order() {
    let pattern = "11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii";
    let fields = fields(pattern);
    let widths: Vec<(char, usize)> = fields.iter().map(|&(c, bits)| (c, bits.len())).collect();
    assert_eq!(widths, [('i', 12), ('S', 1), ('n', 4), ('d', 4)]);
    for (letter, v) in [('i', 0x9A3), ('n', 0b1101), ('d', 0b0010)] {
        let (_, bits) = fields.iter().find(|f| f.0 == letter).unwrap();
        let f = Fields::new(bits.deposit(v), pattern);
        assert_eq!(f.get(letter), v, "{letter}");
        let others = fields.iter().filter(|o| o.0 != letter);
        assert!(others.into_iter().all(|o| f.get(o.0) == 0), "{letter}");
    }
}

/// The instruction and encoding names of the tables, in order.
fn encodings() -> Vec<(usize, usize, &'static str, &'static str)> {
    Armv8m::INSTRUCTIONS
        .iter()
        .enumerate()
        .flat_map(|(i, entry)| {
            entry
                .encodings()
                .iter()
                .enumerate()
                .map(move |(e, enc)| (i, e, entry.name(), enc.name()))
        })
        .collect()
}

#[test]
fn every_encoding_of_the_tables_has_one_rule_whose_pattern_refines_its_own() {
    for (i, e, instruction, encoding) in encodings() {
        let count = RULES
            .iter()
            .filter(|r| r.instruction == instruction && r.encoding == encoding)
            .count();
        assert_eq!(count, 1, "{instruction} {encoding}");
        let tables = Armv8m::INSTRUCTIONS[i].encodings()[e].pattern();
        let (bits, mask, value) = fixed(rule(instruction, encoding).unwrap().pattern);
        assert_eq!(bits, tables.bits(), "{instruction} {encoding}");
        assert_eq!(
            mask & tables.mask(),
            tables.mask(),
            "{instruction} {encoding}: fixes fewer bits"
        );
        assert_eq!(
            value & tables.mask(),
            tables.value(),
            "{instruction} {encoding}: other values"
        );
    }
    assert_eq!(RULES.len(), encodings().len());
}

/// Where the instruction stands: outside an IT block, or with `k` instructions of the block left, itself included.
#[derive(Clone, Copy, Debug)]
enum At {
    Outside,
    Left(u32),
}

/// Every case raises UNDEFINSTR whatever the condition, but the run-time one the generator finds in the trace.
const fn raise(case: Unpredictable) -> Resolution {
    match case {
        Unpredictable::UnalignedPcLoad => Resolution::Execute,
        _ => Resolution::UndefinedFirst,
    }
}

/// Every case is a NOP, but the run-time one.
const fn skip(case: Unpredictable) -> Resolution {
    match case {
        Unpredictable::UnalignedPcLoad => Resolution::Execute,
        _ => Resolution::Nop,
    }
}

/// The first program's address, the window's start 4 KiB before it.
const PROGRAMS: u32 = layout::CODE + 0x1000;

/// The window's size: every program's address and 4 KiB on both sides of it.
const WINDOW: usize = 0x8000;

/// A translator with the one ISA value its blocks are compiled for. It keeps a block by its address and ITSTATE and
/// never looks at the memory again, so no two of its runs have an address in common.
struct Machine {
    isa: Armv8m,
    translator: Translator<Armv8m>,
}

impl Machine {
    /// The machine whose cases `resolutions` resolves.
    fn new(resolutions: fn(Unpredictable) -> Resolution) -> Self {
        let isa = Armv8m::new(
            Armv8mConfig {
                priority_bits: PriorityBits::Four,
                dsp: true,
            },
            |_| Cycles1::ONE,
        )
        .unwrap()
        .with_unpredictable(resolutions);
        Self {
            isa: sim_isa_armv8m::__private::with_block_cap(isa, NonZeroUsize::MIN).unwrap(),
            translator: Translator::new().unwrap(),
        }
    }

    /// The run of `insn` at `pc` and `at`, alone in a memory and from a state of its own: the end and the state.
    fn run(&mut self, insn: u32, width: u8, pc: u32, at: At) -> (RunEnd, Armv8mState) {
        let mut window = vec![0; WINDOW];
        let offset = (pc - layout::CODE) as usize;
        let bytes = Insn::from_word(insn, width == 32).bytes();
        window[offset..offset + bytes.len()].copy_from_slice(&bytes);
        let mut builder = AddressSpaceBuilder::new();
        builder
            .region(layout::CODE, Access::ReadOnly, window)
            .unwrap();
        let itstate = match at {
            At::Outside => 0,
            At::Left(k) => 1 << (4 - k),
        };
        let state = Armv8mState {
            t: 1,
            z: 1,
            itstate,
            pc,
            ..Armv8mState::default()
        };
        let mut core = Core {
            isa: self.isa.clone(),
            state,
            address_space: builder.build(),
            budget: CycleBudget::new(CycleAt::new(1)),
        };
        let end = self.translator.run(&mut core);
        (end, core.state)
    }
}

/// The two machines whose runs differ where the translator finds a case.
struct Machines {
    raise: Machine,
    skip: Machine,
}

impl Machines {
    /// Fails unless `insn` at `pc` and `at` raises UNDEFINSTR on both machines.
    fn raise_undefined(&mut self, insn: u32, width: u8, pc: u32, at: At) {
        for machine in [&mut self.raise, &mut self.skip] {
            let (end, state) = machine.run(insn, width, pc, at);
            let undefined = u32::from(sim_isa_armv8m::Exception::UndefInstr);
            assert_eq!(
                (end, state.exception),
                (RunEnd::Sync, undefined),
                "{insn:08x}"
            );
        }
    }

    /// Whether the translator finds an UNPREDICTABLE case for `insn` at `pc` and `at`.
    fn find_a_case(&mut self, insn: u32, width: u8, pc: u32, at: At) -> bool {
        self.raise.run(insn, width, pc, at) != self.skip.run(insn, width, pc, at)
    }
}

/// Whether the word of `f` is UNDEFINED by its encoding: a store with the pc as its base, or the P, U, W form of a
/// single load or store with P 0 and W 0. One that is UNPREDICTABLE too is UNPREDICTABLE [DDI0553 rB.z §C1.3.4 p.463
/// RNZWQ], and raising UNDEFINSTR, as the translator does, is one of what it may do [§C1.4.3 p.468].
fn undefined(rule: &Rule, f: Fields) -> bool {
    let stores = rule
        .rulings
        .iter()
        .any(|o| o.reason.contains("Rn == '1111'"));
    let single = rule.pattern.ends_with("1 P U W iiiiiiii");
    stores && pc(f, "n") || single && is(f, 'P', 0) && is(f, 'W', 0)
}

/// Whether the rule finds one.
fn rule_finds_a_case(rule: &Rule, f: Fields, pc: u32, at: At) -> bool {
    let inside = matches!(at, At::Left(_));
    let not_last = matches!(at, At::Left(k) if k > 1);
    (rule.unpredictable)(f)
        || (rule.roles.pc_aligned)(f) && !pc.is_multiple_of(4)
        || inside && (rule.in_it)(f)
        || not_last && (rule.writes_pc)(f)
}

/// The tries of a design row's word before the row gives none.
const TRIES: usize = 200;

/// A word of `rule`'s pattern with its fields at the levels of `row` (a copy of Rm, `k`, as its `m`), the irregular
/// parts drawn; the rules don't judge it.
fn word(rng: &mut Rng, rule: &Rule, row: &[usize]) -> u32 {
    let (_, _, mut word) = fixed(rule.pattern);
    let mut shift = None;
    let mut m = 0;
    for (&(c, kind, bits), &level) in rule.fields().iter().zip(row) {
        let (v, amount) = match (kind, bits.len(), level) {
            (Kind::Reg, 4, 0) | (Kind::Reg, 3, _) => (rng.below(8), None),
            (Kind::Reg, 4, 1) => (8 + rng.below(5), None),
            (Kind::Reg, 4, group) => (11 + u32::try_from(group).unwrap(), None),
            _ => value(rng, kind, bits.len(), level),
        };
        let v = if c == 'k' && rule.pattern.contains('m') {
            m
        } else {
            v
        };
        m = if c == 'm' { v } else { m };
        if let (Kind::Shift(letter), Some(amount)) = (kind, amount) {
            shift = Some((letter, amount));
        }
        if kind != Kind::Amount {
            word |= bits.deposit(v);
        }
    }
    for &(letter, _, bits) in &rule.fields() {
        if let Some((_, amount)) = shift.filter(|&(a, _)| a == letter) {
            word |= bits.deposit(amount);
        }
    }
    word
}

/// The words of each rule the tables find for its encoding, whatever the rules say of them: one for each row of the
/// design of its fields' levels, redrawn within the row's levels until the tables find this encoding; a row none of
/// whose [`TRIES`] words is this encoding's gives none. A 4-bit register has the 5 groups R0 to R7, R8 to R12, SP, LR,
/// and the pc here, not its 16 values: the rules and the tables tell registers apart only by these groups and by
/// equality, which the random registers inside a group reach, and 16 values would give about 8 times the words, more
/// than the machine's window holds and its runs' time allows.
fn words() -> Vec<(&'static Rule, u32, u8)> {
    let mut rng = Rng::new(11);
    encodings()
        .into_iter()
        .flat_map(|(i, e, instruction, encoding)| {
            let rule = rule(instruction, encoding).unwrap();
            let (width, ..) = fixed(rule.pattern);
            let is_this = |w: u32| {
                let found = match Insn::from_word(w, width == 32) {
                    Insn::Narrow(hw) => TABLES.find16(hw),
                    Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
                };
                found == Some((i, e))
            };
            let counts: Vec<usize> = rule
                .fields()
                .iter()
                .map(|(c, kind, bits)| {
                    match (kind, bits.len()) {
                        _ if *c == 'k' && rule.pattern.contains('m') => 1,
                        // The groups R0 to R7, R8 to R12, SP, LR, and the pc.
                        (Kind::Reg, 4) => 5,
                        (Kind::Reg, 3) => 1,
                        _ => kind.classes(bits.len()),
                    }
                })
                .collect();
            let found: Vec<u32> = design(&counts)
                .into_iter()
                .filter_map(|row| {
                    (0..TRIES)
                        .map(|_| word(&mut rng, rule, &row))
                        .find(|&w| is_this(w))
                })
                .collect();
            assert_ne!(
                found.len(),
                0,
                "{instruction} {encoding}: no word of the design's rows is this encoding's"
            );
            found.into_iter().map(move |w| (rule, w, width))
        })
        .collect()
}

/// The rules and the translator find the same cases at `at`, at both alignments of the pc.
fn the_rules_find_the_translators_cases(at: At) {
    // The words that differ, by encoding and the rule's verdict, with an example.
    let mut differ: std::collections::BTreeMap<String, (usize, String)> =
        std::collections::BTreeMap::new();
    let mut machines = Machines {
        raise: Machine::new(raise),
        skip: Machine::new(skip),
    };
    // Each word has a word of addresses of its own, which its run at either alignment starts in.
    for (aligned, (rule, insn, width)) in (PROGRAMS..).step_by(4).zip(words()) {
        let f = Fields::new(insn, rule.pattern);
        if (rule.foreign)(f) {
            continue;
        }
        for pc in [aligned, aligned + 2] {
            let ours = rule_finds_a_case(rule, f, pc, at);
            if ours && undefined(rule, f) {
                machines.raise_undefined(insn, width, pc, at);
                continue;
            }
            if ours != machines.find_a_case(insn, width, pc, at) {
                let key = format!("{} {}: rule {ours}", rule.instruction, rule.encoding);
                let entry = differ
                    .entry(key)
                    .or_insert((0, format!("{insn:08x} at {pc:#x}")));
                entry.0 += 1;
            }
        }
    }
    assert_eq!(differ.len(), 0, "{at:?}: {differ:#?}");
}

#[test]
fn the_rules_find_the_translators_cases_outside_an_it_block() {
    the_rules_find_the_translators_cases(At::Outside);
}

#[test]
fn the_rules_find_the_translators_cases_last_in_an_it_block() {
    the_rules_find_the_translators_cases(At::Left(1));
}

#[test]
fn the_rules_find_the_translators_cases_two_before_the_end_of_an_it_block() {
    the_rules_find_the_translators_cases(At::Left(2));
}

#[test]
fn the_rules_find_the_translators_cases_first_in_a_block_of_four() {
    the_rules_find_the_translators_cases(At::Left(4));
}

/// TST, TEQ, CMP, and CMN write no pc, whatever their `Rd`-like field: the old `writes_pc` defect
/// (`A-vectors-it-positions`).
#[test]
fn compares_and_tests_write_no_pc() {
    let mut rng = Rng::new(2);
    for rule in RULES.iter().filter(|r| {
        ["TST", "TEQ", "CMP", "CMN"]
            .iter()
            .any(|n| r.instruction.starts_with(n))
    }) {
        for _ in 0..64 {
            let row: Vec<usize> = rule
                .fields()
                .iter()
                .map(|(_, kind, bits)| {
                    rng.below(u32::try_from(kind.classes(bits.len())).unwrap()) as usize
                })
                .collect();
            assert!(
                !(rule.writes_pc)(Fields::new(word(&mut rng, rule, &row), rule.pattern)),
                "{}",
                rule.instruction
            );
        }
    }
    assert!(RULES.iter().any(|r| r.instruction == "TST (register)"));
}

#[test]
fn never_and_always() {
    let f = Fields::new(0, "");
    assert!(!never(f) && always(f));
    assert!(rule("no such", "T1").is_none());
}

#[test]
fn bkpts_rule_sets_the_escalated_breakpoint() {
    let rulings = rule("BKPT", "T1").unwrap().rulings;
    let ruling = rulings[0];
    assert_eq!(*ruling.exception, crate::format::Exception::Bkpt);
    assert!(
        ruling.reason.contains("§B13.4.1 RDVCR"),
        "{}",
        ruling.reason
    );
    let built = r("BKPT", "T1", "10111110 iiiiiiii").rulings(rulings);
    assert_eq!(built.rulings.len(), 1);
    assert_eq!(built.rulings[0].reason, ruling.reason);
}

#[test]
fn width_of_the_tables_lengths() {
    // A 32-bit pattern starts with a first halfword the ISA reads as 32 bits long, a 16-bit one with one it doesn't.
    for r in &RULES {
        let (bits, _, value) = fixed(r.pattern);
        let first = match Insn::from_word(value, bits == 32) {
            Insn::Narrow(hw) | Insn::Wide(hw, _) => hw,
        };
        let wide = Armv8m::length(first) == Width::W32;
        assert_eq!(wide, bits == 32, "{} {}", r.instruction, r.encoding);
    }
}

/// Words on both sides of the limits of the UNPREDICTABLE lines of DDI0553 rB.z §C2.4.
#[test]
fn the_rules_limits_are_ddi0553s() {
    let words: [(&str, &str, u32, bool); 17] = [
        // ADD SP, SP, Rm: LSL #3, LSL #4 [§C2.4.4 p.535].
        ("ADD (SP plus register)", "T3", 0xEB0D_0DC0, false),
        ("ADD (SP plus register)", "T3", 0xEB0D_1D00, true),
        // Not both of R0 to R7: (R8, R0), (R0, R8), (R0, R0) [§C2.4.41 p.602].
        ("CMP (register)", "T2", 0x4580, false),
        ("CMP (register)", "T2", 0x4540, false),
        ("CMP (register)", "T2", 0x4500, true),
        // msbit 31, 32, and 18, of lsbit 8 [§C2.4.258 p.969; §C2.4.176 p.839].
        ("UBFX", "T1", 0xF3C0_001F, false),
        ("UBFX", "T1", 0xF3C0_005F, true),
        ("UBFX", "T1", 0xF3C0_208A, false),
        ("SBFX", "T1", 0xF340_001F, false),
        ("SBFX", "T1", 0xF340_005F, true),
        // Writeback into Rt, into Rt2, into neither, and no writeback [§C2.4.85 p.683; §C2.4.229 p.922].
        ("LDRD (immediate)", "T1", 0xE9F1_1200, true),
        ("LDRD (immediate)", "T1", 0xE9F2_1200, true),
        ("LDRD (immediate)", "T1", 0xE9F3_1200, false),
        ("LDRD (immediate)", "T1", 0xE9D1_1200, false),
        ("STRD (immediate)", "T1", 0xE9E1_1200, true),
        ("STRD (immediate)", "T1", 0xE9E2_1200, true),
        ("STRD (immediate)", "T1", 0xE9E3_1200, false),
    ];
    for (instruction, encoding, word, unpredictable) in words {
        let rule = rule(instruction, encoding).unwrap();
        let found = (rule.unpredictable)(Fields::new(word, rule.pattern));
        assert_eq!(found, unpredictable, "{instruction} {word:x}");
    }
}

#[test]
fn a_memory_access_has_its_base_and_its_index_register() {
    let accesses = RULES.iter().filter(|r| {
        ["LD", "ST", "PLD", "PLI", "TBB"]
            .iter()
            .any(|name| r.instruction.starts_with(name))
    });
    let mut indexed = 0;
    for r in accesses {
        let name = format!("{} {}", r.instruction, r.encoding);
        let register = |c| fields(r.pattern).iter().any(|f| f.0 == c).then_some(c);
        if register('n').is_some() {
            assert_eq!(r.roles.base, Some('n'), "{name}");
            assert_eq!(r.roles.index, register('m'), "{name}");
            indexed += usize::from(r.roles.index.is_some());
        }
    }
    assert!(indexed > 10, "{indexed}");
}
