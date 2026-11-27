//! The descriptions' decode tables against a linear match over all their patterns, the most specific pattern
//! winning, with no ties between instructions: every 16-bit halfword, and every first halfword of the 32-bit space
//! with a sample of second halfwords. And the described instructions with their encodings.

use sim::desc::__private::Pattern;
use sim::desc::Decode::{Undefined, Unpredictable};
use sim::desc::{Decode, Isa};
use sim::memory::Width;
use sim_isa_armv8m::Armv8m;
use sim_isa_armv8m::descriptions::TABLES;

/// The first halfwords of the 32-bit encodings [DDI0553 rB.z §C2.1 p.478].
const WIDE_FIRST: u16 = 0xE800;

/// Every encoding: its instruction's name, its own name, and its pattern.
fn encodings() -> Vec<(&'static str, &'static str, Pattern)> {
    Armv8m::INSTRUCTIONS
        .iter()
        .flat_map(|i| {
            i.encodings()
                .iter()
                .map(|e| (i.name(), e.name(), e.pattern()))
        })
        .collect()
}

/// The linear match of `insn` of `bits` bits: the instruction and encoding of the most specific matching pattern, the
/// first in the order of the entries, and whether another instruction's matching pattern fixes as many bits. Two
/// encodings of one instruction may tie where one decodes the other's words as it does: ADD (SP plus register) T2's
/// Rm 13 is a SEE of T1, the same instance [DDI0553 rB.z §C2.4.4 p.534].
fn linear(
    all: &[(&'static str, &'static str, Pattern)],
    insn: u32,
    bits: u8,
) -> (Option<(&'static str, &'static str)>, bool) {
    let mut best: Option<(u32, (&str, &str))> = None;
    let mut tie = false;
    for &(instruction, encoding, pattern) in all {
        if pattern.bits() != bits || !pattern.matches(insn) {
            continue;
        }
        let fixed = pattern.mask().count_ones();
        match best {
            Some((f, _)) if f > fixed => {}
            Some((f, (first, _))) if f == fixed && first != instruction => tie = true,
            Some((f, (_, first))) if f == fixed => {
                // The one tie within an instruction: T2 of Rm 13, `0b010001001:1101:101`, and T1.
                let pair = [first, encoding];
                assert!(
                    instruction == "ADD (SP plus register)"
                        && (pair == ["T1", "T2"] || pair == ["T2", "T1"])
                        && insn == 0x44ED,
                    "{instruction} {pair:?} tie at {insn:#x}"
                );
            }
            _ => {
                best = Some((fixed, (instruction, encoding)));
                tie = false;
            }
        }
    }
    (best.map(|(_, found)| found), tie)
}

/// Feature 1's sixteen instructions, among the 218 described (the 105 the benchmarks need, benchmark-instructions.md,
/// "Scope", and the rest, rest-instructions.md), and their 309 encodings.
#[test]
fn the_described_instructions_have_their_encodings() {
    let names: Vec<_> = Armv8m::INSTRUCTIONS.iter().map(|i| i.name()).collect();
    for name in [
        "ADD (immediate)",
        "ADD (SP plus immediate)",
        "ADD (register)",
        "CMN (immediate)",
        "CMP (immediate)",
        "MOV (immediate)",
        "MOV (register)",
        "MUL",
        "LDR (immediate)",
        "STR (immediate)",
        "LDM, LDMIA, LDMFD",
        "STMDB, STMFD",
        "B",
        "BL",
        "BX, BXNS",
        "IT",
    ] {
        assert!(names.contains(&name), "{name}");
    }
    let all = encodings();
    assert_eq!(all.len(), 309);
    assert_eq!(all.iter().filter(|(_, _, p)| p.bits() == 16).count(), 75);
    assert_eq!(TABLES.instructions().len(), 218);
}

#[test]
fn the_16_bit_table_is_the_linear_match_on_every_halfword() {
    let all = encodings();
    for hw in 0..=u16::MAX {
        let (expected, tie) = linear(&all, u32::from(hw), 16);
        assert!(!tie, "{hw:#06x}");
        let found = TABLES.lookup16(hw).map(|(i, e)| (i.name(), e.name()));
        assert_eq!(found, expected, "{hw:#06x}");
    }
}

/// Every first halfword of the 32-bit space with every 61st second halfword, and all of them for every 769th first
/// halfword, so that the test stays within nextest's limit: the linear match of each first halfword runs over the
/// 32-bit patterns that halfword matches.
#[test]
fn the_32_bit_tables_are_the_linear_match_on_a_sample() {
    let all = encodings();
    for hw1 in WIDE_FIRST..=u16::MAX {
        let high = u32::from(hw1) << 16;
        let all: Vec<_> = all
            .iter()
            .copied()
            .filter(|(_, _, p)| {
                p.bits() == 32 && high & p.mask() & 0xFFFF_0000 == p.value() & 0xFFFF_0000
            })
            .collect();
        let step = if hw1.is_multiple_of(769) { 1 } else { 61 };
        for hw2 in (0..=u16::MAX).step_by(step) {
            let insn = u32::from(hw1) << 16 | u32::from(hw2);
            let (expected, tie) = linear(&all, insn, 32);
            assert!(!tie, "{insn:#010x}");
            let found = TABLES.lookup32(hw1, hw2).map(|(i, e)| (i.name(), e.name()));
            assert_eq!(found, expected, "{insn:#010x}");
        }
    }
}

/// The encodings the stored vectors leave out, each with its decode-time UNDEFINED or UNPREDICTABLE, as DDI0553
/// rB.z's decode lines of the instruction say [DDI0553 rB.z §C2.4].
const CASES: &[(&[u16], Decode)] = &[
    (&[0x4704], Undefined),             // BXNS without the Security Extension
    (&[0x4768], Unpredictable),         // BX r13
    (&[0xBFF8], Unpredictable),         // IT with firstcond 1111
    (&[0xF101, 0x0D01], Unpredictable), // ADD (immediate) T3 to r13
    (&[0xF201, 0x0D01], Unpredictable), // ADD (immediate) T4 to r13
    (&[0x44FF], Unpredictable),         // ADD (register) T2 of the pc to the pc
    (&[0xEB01, 0x0D02], Unpredictable), // ADD (register) T3 to r13
    (&[0xF04F, 0x0D01], Unpredictable), // MOV (immediate) T2 to r13
    (&[0xF240, 0x0D01], Unpredictable), // MOV (immediate) T3 to r13
    (&[0xEA4F, 0x0F01], Unpredictable), // MOV (register) T3 to the pc
    (&[0xEA4F, 0x1D01], Unpredictable), // MOV (register) T3 LSL #4 to r13
    (&[0xFB01, 0xFD02], Unpredictable), // MUL T2 to r13
    (&[0xF851, 0x2A04], Undefined),     // LDR (immediate) T4, P and W 0
    (&[0xF841, 0x2A04], Undefined),     // STR (immediate) T4, P and W 0
    (&[0xE89F, 0x0006], Unpredictable), // LDM T2 from the pc
    (&[0xE90F, 0x0006], Unpredictable), // STMDB T1 to the pc
    (&[0xF101, 0x1200], Unpredictable), // ADD (immediate) T3 of an UNPREDICTABLE constant
    (&[0xF101, 0x0F01], Unpredictable), // ADD (immediate) T3 to the pc without S
    (&[0xF201, 0x0F01], Unpredictable), // ADD (immediate) T4 to the pc
    (&[0xF10D, 0x1200], Unpredictable), // ADD (SP plus immediate) T3 of an UNPREDICTABLE constant
    (&[0xF10D, 0x0F01], Unpredictable), // ADD (SP plus immediate) T3 to the pc without S
    (&[0xF20D, 0x0F01], Unpredictable), // ADD (SP plus immediate) T4 to the pc
    (&[0xF111, 0x1F00], Unpredictable), // CMN (immediate) of an UNPREDICTABLE constant
    (&[0xF11F, 0x0F01], Unpredictable), // CMN (immediate) of the pc
    (&[0xF1B1, 0x1F00], Unpredictable), // CMP (immediate) T2 of an UNPREDICTABLE constant
    (&[0xF1BF, 0x0F01], Unpredictable), // CMP (immediate) T2 of the pc
    (&[0xEB01, 0x0F02], Unpredictable), // ADD (register) T3 to the pc without S
    (&[0xF04F, 0x1200], Unpredictable), // MOV (immediate) T2 of an UNPREDICTABLE constant
    (&[0xF04F, 0x0F01], Unpredictable), // MOV (immediate) T2 to the pc
    (&[0xF240, 0x0F01], Unpredictable), // MOV (immediate) T3 to the pc
    (&[0xEA4F, 0x1F01], Unpredictable), // MOV (register) T3 LSL #4 to the pc
    (&[0xEA4F, 0x0D0D], Unpredictable), // MOV (register) T3 of r13 to r13
    (&[0xEA4F, 0x010F], Unpredictable), // MOV (register) T3 of the pc
    (&[0xFB01, 0xFF02], Unpredictable), // MUL T2 to the pc
    (&[0xFB0F, 0xF102], Unpredictable), // MUL T2 of the pc
    (&[0xFB01, 0xF10F], Unpredictable), // MUL T2 by the pc
    (&[0xF8CF, 0x2004], Undefined),     // STR (immediate) T3 to the pc
    (&[0xF8C1, 0xF004], Unpredictable), // STR (immediate) T3 of the pc
    (&[0xF84F, 0x2C04], Undefined),     // STR (immediate) T4 to the pc
    (&[0xF841, 0xFC04], Unpredictable), // STR (immediate) T4 of the pc
    (&[0x4778], Unpredictable),         // BX of the pc
    (&[0xBFE3], Unpredictable),         // IT AL of two instructions
];

#[test]
fn the_decode_lines_give_undefined_and_unpredictable() {
    for &(halfwords, expected) in CASES {
        let decoded = match Armv8m::length(halfwords[0]) {
            Width::W16 => TABLES.decode16(halfwords[0]),
            _ => TABLES.decode32(halfwords[0], halfwords[1]),
        };
        assert_eq!(decoded.map(|r| r.length()), Err(expected), "{halfwords:x?}");
    }
}
