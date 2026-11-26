//! The descriptions' decode tables against a linear match over all their patterns, the most specific pattern
//! winning, with no ties: every 16-bit halfword, and every first halfword of the 32-bit space with a sample of second
//! halfwords. And the sixteen instructions with their 42 encodings.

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

/// The linear match of `insn` of `bits` bits: the instruction and encoding of the most specific matching pattern,
/// and whether another matching pattern fixes as many bits.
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
            Some((f, _)) if f == fixed => tie = true,
            _ => {
                best = Some((fixed, (instruction, encoding)));
                tie = false;
            }
        }
    }
    (best.map(|(_, found)| found), tie)
}

#[test]
fn the_sixteen_instructions_have_their_42_encodings() {
    let names: Vec<_> = Armv8m::INSTRUCTIONS.iter().map(|i| i.name()).collect();
    assert_eq!(
        names,
        [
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
        ]
    );
    let all = encodings();
    assert_eq!(all.len(), 42);
    assert_eq!(all.iter().filter(|(_, _, p)| p.bits() == 16).count(), 22);
    assert_eq!(TABLES.instructions().len(), 16);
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
/// halfword, so that the test stays within nextest's limit.
#[test]
fn the_32_bit_tables_are_the_linear_match_on_a_sample() {
    let all = encodings();
    for hw1 in WIDE_FIRST..=u16::MAX {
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
    (&[0xF851, 0x1F04], Unpredictable), // LDR (immediate) T4, writeback to the loaded register
    (&[0xF841, 0x2A04], Undefined),     // STR (immediate) T4, P and W 0
    (&[0xF841, 0x1F04], Unpredictable), // STR (immediate) T4, writeback of the stored register
    (&[0xC900], Unpredictable),         // LDM T1 of no register
    (&[0xE89F, 0x0006], Unpredictable), // LDM T2 from the pc
    (&[0xBC00], Unpredictable),         // POP of no register
    (&[0xE90F, 0x0006], Unpredictable), // STMDB T1 to the pc
    (&[0xB400], Unpredictable),         // PUSH of no register
    (&[0xF8DF, 0x2004], Undefined),     // LDR (immediate) T3 from the pc: a SEE of LDR (literal)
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
    (&[0xF85F, 0x2C04], Undefined),     // LDR (immediate) T4 from the pc: a SEE of LDR (literal)
    (&[0xF8CF, 0x2004], Undefined),     // STR (immediate) T3 to the pc
    (&[0xF8C1, 0xF004], Unpredictable), // STR (immediate) T3 of the pc
    (&[0xF84F, 0x2C04], Undefined),     // STR (immediate) T4 to the pc
    (&[0xF841, 0xFC04], Unpredictable), // STR (immediate) T4 of the pc
    (&[0x4778], Unpredictable),         // BX of the pc
    (&[0xE891, 0x0002], Unpredictable), // LDM T2 of one register
    (&[0xE901, 0x0002], Unpredictable), // STMDB T1 of one register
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
