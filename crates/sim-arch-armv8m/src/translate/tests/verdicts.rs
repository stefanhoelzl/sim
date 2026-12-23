//! The seam of the translator's verdict on a word (`__private::verdict`): UNDEFINED, an UNPREDICTABLE case at its pc
//! and IT position, or an instruction.

use super::{Armv8m, Armv8mConfig, Cycles1, PriorityBits, arch};
use crate::__private::{Verdict, verdict};
use crate::Unpredictable;

/// A pc at 0 mod 4.
const PC: u32 = 0x0800_0000;
/// ITSTATE outside an IT block, at ITT EQ's first instruction, and at its last.
const OUTSIDE: u8 = 0x00;
const FIRST: u8 = 0x04;
const LAST: u8 = 0x08;

/// A core without the DSP extension.
fn without_dsp() -> Armv8m {
    Armv8m::new(
        Armv8mConfig {
            priority_bits: PriorityBits::Four,
            dsp: false,
        },
        |_| Cycles1::ONE,
    )
    .expect("a valid configuration without DSP")
}

/// BLX r0 (T1, §C2.4.27) with NS 1: UNDEFINED without the Security Extension.
#[test]
fn an_undefined_encoding_is_undefined() {
    assert_eq!(
        verdict(&arch(), [0x4784, 0], PC, OUTSIDE),
        Verdict::Undefined
    );
}

/// BLX pc (T1, §C2.4.27 p.581): an UNPREDICTABLE encoding, no instance, which the board raises as UNDEFINSTR
/// [100230 r1p0-08 §C.7 p.123] [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/blx-blxns.txt,
/// T1 unpredictable-Rm-pc].
#[test]
fn an_unpredictable_encoding_is_its_case() {
    assert_eq!(
        verdict(&arch(), [0x47F8, 0], PC, OUTSIDE),
        Verdict::Unpredictable(Unpredictable::Encoding)
    );
}

/// BX r0 (T1, §C2.4.29) writes the pc: misplaced in an IT block but as its last instruction.
#[test]
fn a_branch_in_an_it_block_but_last_is_its_case() {
    let arch = arch();
    assert_eq!(
        verdict(&arch, [0x4700, 0], PC, FIRST),
        Verdict::Unpredictable(Unpredictable::PcWriteInItBlock)
    );
    assert_eq!(verdict(&arch, [0x4700, 0], PC, LAST), Verdict::Instruction);
    assert_eq!(
        verdict(&arch, [0x4700, 0], PC, OUTSIDE),
        Verdict::Instruction
    );
}

/// CPSIE i (T1, §C2.4.43) and IT EQ (T1, §C2.4.66): UNPREDICTABLE anywhere in an IT block, also as its last.
#[test]
fn an_instance_unpredictable_in_an_it_block_is_its_case_inside_only() {
    let arch = arch();
    for (hw, case) in [
        (0xB662, Unpredictable::CpsInItBlock),
        (0xBF08, Unpredictable::NestedIt),
    ] {
        for itstate in [FIRST, LAST] {
            assert_eq!(
                verdict(&arch, [hw, 0], PC, itstate),
                Verdict::Unpredictable(case),
                "{hw:04x} at {itstate:#04x}"
            );
        }
        assert_eq!(
            verdict(&arch, [hw, 0], PC, OUTSIDE),
            Verdict::Instruction,
            "{hw:04x}"
        );
    }
}

/// LDRD r0, r1, [pc, #0] (literal, T1, §C2.4.86): UNPREDICTABLE at a pc that isn't a multiple of 4.
#[test]
fn an_encoding_unpredictable_at_an_unaligned_pc_is_its_case_there_only() {
    let arch = arch();
    let ldrd = [0xE9DF, 0x0100];
    assert_eq!(
        verdict(&arch, ldrd, PC + 2, OUTSIDE),
        Verdict::Unpredictable(Unpredictable::UnalignedLdrdLiteral)
    );
    assert_eq!(verdict(&arch, ldrd, PC, OUTSIDE), Verdict::Instruction);
}

/// SMLALBB r0, r0, r1, r2 (T1, §C2.4.190), an instruction of the DSP extension with a case of its own (`RdHi` is
/// `RdLo`): UNDEFINED without the extension, which comes first.
#[test]
fn a_dsp_instruction_is_undefined_without_the_extension() {
    let smlalbb = [0xFBC1, 0x0082];
    assert_eq!(
        verdict(&arch(), smlalbb, PC, OUTSIDE),
        Verdict::Unpredictable(Unpredictable::SameRdLoRdHi)
    );
    assert_eq!(
        verdict(&without_dsp(), smlalbb, PC, OUTSIDE),
        Verdict::Undefined
    );
}

/// MSR `APSR_g`, r0 (T1, §C2.4.126) writes GE, which a core without the DSP extension doesn't have.
#[test]
fn msr_writing_ge_is_its_case_without_dsp() {
    let msr = [0xF380, 0x8400];
    assert_eq!(
        verdict(&without_dsp(), msr, PC, OUTSIDE),
        Verdict::Unpredictable(Unpredictable::GeWithoutDsp)
    );
    assert_eq!(verdict(&arch(), msr, PC, OUTSIDE), Verdict::Instruction);
}

/// MOV.W sp, r0, LSL #1 (T3, EA4F 0D40): a shift, so `d` 13 is UNPREDICTABLE, an encoding without an instance
/// [DDI0553 rB.z §C2.4.120 p.744].
#[test]
fn a_shifted_mov_into_sp_is_an_unpredictable_encoding() {
    assert_eq!(
        verdict(&arch(), [0xEA4F, 0x0D40], PC, OUTSIDE),
        Verdict::Unpredictable(Unpredictable::Encoding)
    );
}

/// LDR (immediate) [DDI0553 rB.z §C2.4.78 p.668] is UNPREDICTABLE only with writeback into its transfer register
/// (`wback && n == t`): `LDR r1, [r1, #4]` (T1, 6849), its base the transfer register but no writeback, and
/// `LDR.W r1, [r2, #4]!` (T4, F852 1F04), writeback into another base, are instructions; `LDR.W r1, [r1, #4]!` (T4,
/// F851 1F04) is the case.
#[test]
fn only_a_writeback_into_the_transfer_register_is_its_case() {
    let arch = arch();
    for (word, expected) in [
        ([0x6849, 0], Verdict::Instruction),
        ([0xF852, 0x1F04], Verdict::Instruction),
        (
            [0xF851, 0x1F04],
            Verdict::Unpredictable(Unpredictable::BaseIsTransfer),
        ),
    ] {
        assert_eq!(verdict(&arch, word, PC, OUTSIDE), expected, "{word:04x?}");
    }
}

/// ADDS r0, r1, r2 (T1, §C2.4.7).
#[test]
fn a_plain_add_is_an_instruction() {
    assert_eq!(
        verdict(&arch(), [0x1888, 0], PC, OUTSIDE),
        Verdict::Instruction
    );
}

/// PLDW with Rn 15 is PLD (literal) with its bit 21, a (0), set: UNPREDICTABLE, in the immediate (T2) and register (T1)
/// encodings and the literal one [DDI0553 rB.z §C2.4.139 p.787, §C2.4.140 p.788, §C2.4.141 p.790, §C1.4.1 p.467 RJMVZ];
/// PLD (W 0) with Rn 15 stays an instruction, and so does PLDW with another base. The UNPREDICTABLE ones are the case
/// [`Unpredictable::Preload`], which the board completes, a NOP as DDI0553 permits [DDI0553 rB.z §C1.2.3 p.454 RWHJJ]
/// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/pld-pldw-immediate.txt and
/// pld-pldw-register.txt, T2 and T1 unpredictable-Rn-pc; pld-literal.txt, T1 should-be-z].
#[test]
fn pldw_of_the_pc_is_an_unpredictable_encoding() {
    let arch = arch();
    for (word, unpredictable) in [
        // PLDW [pc, #-0x55], PLDW [pc, r5, LSL #2], PLDW [pc, #0x123] (the literal's U 1).
        ([0xF83F, 0xFC55], true),
        ([0xF83F, 0xF025], true),
        ([0xF8BF, 0xF123], true),
        // PLD: the same words with W 0.
        ([0xF81F, 0xFC55], false),
        ([0xF81F, 0xF025], false),
        ([0xF89F, 0xF123], false),
        // PLDW with R3.
        ([0xF833, 0xFC55], false),
        ([0xF833, 0xF025], false),
    ] {
        let expected = if unpredictable {
            Verdict::Unpredictable(Unpredictable::Preload)
        } else {
            Verdict::Instruction
        };
        assert_eq!(verdict(&arch, word, PC, OUTSIDE), expected, "{word:04x?}");
    }
}
