//! The descriptions' decode tables against a linear match over all their patterns, the most specific pattern
//! winning, with no ties between instructions: every 16-bit halfword, and every first halfword of the 32-bit space
//! with a sample of second halfwords. And the described instructions with their encodings.

use sim::desc::__private::Pattern;
use sim::desc::Decode::{Undefined, Unpredictable};
use sim::desc::{Decode, Isa};
use sim::memory::Width;
use sim_isa_armv8m::__private::{Verdict, verdict};
use sim_isa_armv8m::descriptions::TABLES;
use sim_isa_armv8m::{Armv8m, Unpredictable as Case};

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

/// The 16-bit table is the linear match on every halfword whose top four bits are `top`.
fn check_16_bit_part(top: u16) {
    let all = encodings();
    for hw in top << 12..=(top << 12 | 0x0FFF) {
        let (expected, tie) = linear(&all, u32::from(hw), 16);
        assert!(!tie, "{hw:#06x}");
        let found = TABLES.lookup16(hw).map(|(i, e)| (i.name(), e.name()));
        assert_eq!(found, expected, "{hw:#06x}");
    }
}

/// The 16-bit table is the linear match on every halfword, a test per value of the top four bits, as `top_b`.
mod the_16_bit_table_is_the_linear_match_on_every_halfword {
    use super::check_16_bit_part;

    sim_test_support::test_each!(check_16_bit_part; [
        top_0 = 0x0, top_1 = 0x1, top_2 = 0x2, top_3 = 0x3, top_4 = 0x4, top_5 = 0x5, top_6 = 0x6, top_7 = 0x7,
        top_8 = 0x8, top_9 = 0x9, top_a = 0xA, top_b = 0xB, top_c = 0xC, top_d = 0xD, top_e = 0xE, top_f = 0xF,
    ]);
}

/// The 32-bit tables are the linear match on the first halfwords whose top byte is `top` and whose bit 7 is `half`, each
/// with every 61st second halfword, and all of them for every 769th first halfword: the linear match of each first
/// halfword runs over the 32-bit patterns that halfword matches.
fn check_32_bit_part(top: u16, half: u16) {
    let all = encodings();
    let start = top << 8 | half << 7;
    for hw1 in start..=(start | 0x7F) {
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

/// The 32-bit tables are the linear match on a sample of the 32-bit space, whose first halfwords run from 0xE800
/// [DDI0553 rB.z §C2.1 p.478], a test per top byte of the first halfword and half of the bytes below it, as
/// `first_f3::high`.
mod the_32_bit_tables_are_the_linear_match_on_a_sample {
    use super::check_32_bit_part;

    sim_test_support::test_each!(check_32_bit_part; [
        first_e8 = 0xE8, first_e9 = 0xE9, first_ea = 0xEA, first_eb = 0xEB, first_ec = 0xEC, first_ed = 0xED,
        first_ee = 0xEE, first_ef = 0xEF, first_f0 = 0xF0, first_f1 = 0xF1, first_f2 = 0xF2, first_f3 = 0xF3,
        first_f4 = 0xF4, first_f5 = 0xF5, first_f6 = 0xF6, first_f7 = 0xF7, first_f8 = 0xF8, first_f9 = 0xF9,
        first_fa = 0xFA, first_fb = 0xFB, first_fc = 0xFC, first_fd = 0xFD, first_fe = 0xFE, first_ff = 0xFF,
    ]; [low = 0, high = 1]);
}

/// The encodings the stored vectors leave out, each with its decode-time UNDEFINED or UNPREDICTABLE, as DDI0553
/// rB.z's decode lines of the instruction say [DDI0553 rB.z §C2.4].
const CASES: &[(&[u16], Decode)] = &[
    (&[0x4704], Undefined),             // BXNS without the Security Extension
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
];

/// UNPREDICTABLE words that decode into an instance of their case, which the Cortex-M33 executes as the board does
/// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/bx-bxns.txt, it.txt, the rows named], each a
/// behavior DDI0553 rB.z permits.
const INSTANCES: &[([u16; 2], Case)] = &[
    // BX r13, T1 unpredictable-Rm-sp: pc = SP [DDI0553 rB.z §C2.4.29 p.584, §C1.4.4 p.470 RMRNT].
    ([0x4768, 0], Case::BranchSpPc),
    // BX of the pc, T1 unpredictable-Rm-pc: pc = its address plus 4 [DDI0553 rB.z §C1.4.3 p.468 RWMVJ].
    ([0x4778, 0], Case::BranchSpPc),
    // IT with firstcond 1111, T1 unpredictable-firstcond-f: ITSTATE set [DDI0553 rB.z §C2.4.66 p.644].
    ([0xBFF8, 0], Case::ReservedItCondition),
    // IT AL of two instructions, T1 unpredictable-mask-3: ITSTATE set [DDI0553 rB.z §C2.4.66 p.644].
    ([0xBFE3, 0], Case::ReservedItCondition),
];

#[test]
fn the_unpredictable_words_of_an_instance_have_their_case() {
    let isa = crate::isa();
    for &(halfwords, case) in INSTANCES {
        let verdict = verdict(&isa, halfwords, 0x2000_0000, 0);
        assert_eq!(verdict, Verdict::Unpredictable(case), "{halfwords:x?}");
    }
}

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
