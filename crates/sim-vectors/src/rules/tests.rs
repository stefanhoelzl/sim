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
use crate::cases::{REDRAWS, random_row, rows, word};
use crate::format::Insn;
use crate::oracle::layout;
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

/// The run of `insn` at `pc` and `at`, its cases resolved by `resolutions`: the end and the state.
fn run(
    insn: u32,
    width: u8,
    pc: u32,
    at: At,
    resolutions: fn(Unpredictable) -> Resolution,
) -> (RunEnd, Armv8mState) {
    let mut window = vec![0; 0x2000];
    let offset = (pc - layout::CODE) as usize;
    let bytes = Insn::from_word(insn, width == 32).bytes();
    window[offset..offset + bytes.len()].copy_from_slice(&bytes);
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(layout::CODE, Access::ReadOnly, window)
        .unwrap();
    let isa = Armv8m::new(
        Armv8mConfig {
            priority_bits: PriorityBits::Four,
            dsp: true,
        },
        |_| Cycles1::ONE,
    )
    .unwrap()
    .with_unpredictable(resolutions);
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
        isa: sim_isa_armv8m::__private::with_block_cap(isa, NonZeroUsize::MIN).unwrap(),
        state,
        address_space: builder.build(),
        budget: CycleBudget::new(CycleAt::new(1)),
    };
    let end = Translator::new().unwrap().run(&mut core);
    (end, core.state)
}

/// Whether the translator finds an UNPREDICTABLE case for `insn` at `pc` and `at`.
fn translator_finds_a_case(insn: u32, width: u8, pc: u32, at: At) -> bool {
    run(insn, width, pc, at, raise) != run(insn, width, pc, at, skip)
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

/// The words of each rule the tables find for its encoding: one for each row of field classes the generator draws
/// ([`rows`]), redrawn within the row's classes until the tables find this encoding; a row none of whose
/// [`REDRAWS`] words is this encoding's gives none (the generator's gives no case either).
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
            let found: Vec<u32> = rows(&mut rng, rule)
                .into_iter()
                .filter_map(|row| {
                    (0..REDRAWS)
                        .map(|_| word(&mut rng, rule, &row))
                        .find(|&w| is_this(w))
                })
                .collect();
            assert_ne!(
                found.len(),
                0,
                "{instruction} {encoding}: no word of the rule's rows is this encoding's"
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
    for (rule, insn, width) in words() {
        let f = Fields::new(insn, rule.pattern);
        if (rule.foreign)(f) {
            continue;
        }
        for pc in [layout::CODE + 0x1000, layout::CODE + 0x1002] {
            let ours = rule_finds_a_case(rule, f, pc, at);
            if ours != translator_finds_a_case(insn, width, pc, at) {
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
            let row = random_row(&mut rng, rule);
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
fn bkpts_rule_alone_sets_an_outcome_the_escalated_breakpoint() {
    let set: Vec<String> = RULES
        .iter()
        .filter(|r| r.outcome.is_some())
        .map(|r| format!("{} {}", r.instruction, r.encoding))
        .collect();
    assert_eq!(set, ["BKPT T1"]);
    let ruling = rule("BKPT", "T1").and_then(|r| r.outcome).unwrap();
    assert_eq!(*ruling.exception, crate::format::Exception::Bkpt);
    assert!(
        ruling.reason.contains("§B13.4.1 RDVCR"),
        "{}",
        ruling.reason
    );
    let built = r("BKPT", "T1", "10111110 iiiiiiii").outcome(ruling);
    assert_eq!(built.outcome.map(|o| o.reason), Some(ruling.reason));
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
