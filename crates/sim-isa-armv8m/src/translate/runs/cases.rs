//! The UNPREDICTABLE cases of the instructions the benchmarks need: each encoding the core model resolves decodes to
//! an instance that names its case, and each one it can't execute decodes to none.

use sim::RunEnd;
use sim::desc::Decode;

use crate::{Armv8mSlot as S, Exception, Resolution, Unpredictable};

use super::super::decode;
use super::{B_SELF, CODE, core, first_block, isa_with};

/// The instance of `halfwords`, which must decode to one.
fn instance(halfwords: [u16; 2]) -> super::super::Instance {
    decode(halfwords[0], halfwords[1]).unwrap()
}

/// CBZ and CBNZ in an IT block [DDI0553 rB.z §C2.4.31 p.588]: `CBZ r4` and `CBNZ r0`, each to the instruction after
/// the next.
#[test]
fn cbz_and_cbnz_have_a_case_anywhere_in_an_it_block() {
    for halfwords in [[0xB104, 0], [0xB900, 0]] {
        let effects = instance(halfwords).effects();
        assert_eq!(
            effects.in_it_block,
            Some(Unpredictable::CompareBranchInItBlock),
            "{halfwords:04x?}"
        );
        assert_eq!(effects.case, None, "{halfwords:04x?}");
    }
}

/// The Cortex-M33's resolution of CBZ in an IT block, UNDEFINSTR whatever the condition [100230 r1p0-08 §C.7
/// p.123]; every other case after the condition test.
const fn cbz_first(case: Unpredictable) -> Resolution {
    match case {
        Unpredictable::CompareBranchInItBlock => Resolution::UndefinedFirst,
        _ => Resolution::UndefinedAfterCondition,
    }
}

/// `IT EQ` [DDI0553 rB.z §C2.4.66 p.644] with Z clear, then `CBZ r4`: UNDEFINSTR at the CBZ though its condition
/// fails, ITSTATE as before it; IT 30, the raise 40. Another case, `BLX pc` [DDI0553 rB.z §C2.4.27 p.581] in its
/// place, is a NOP of the raise's cycles there that ends the block, ITSTATE advanced past it.
#[test]
fn cbz_in_an_it_block_raises_whatever_its_condition_where_the_core_says() {
    let mut core = core(&[0xBF08, 0xB104, B_SELF, B_SELF], &[(S::Z, 0)]);
    core.isa = isa_with(true, cbz_first);
    assert_eq!(first_block(&mut core), RunEnd::Sync);
    assert_eq!(core.state[S::Exception], u32::from(Exception::UndefInstr));
    assert_eq!((core.state.pc(), core.state[S::ItState]), (CODE + 2, 0x08));
    assert_eq!(core.budget.now().get(), 70);
    let mut core = self::core(&[0xBF08, 0x47F8, B_SELF, B_SELF], &[(S::Z, 0)]);
    core.isa = isa_with(true, cbz_first);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    assert_eq!(core.state[S::Exception], u32::from(Exception::None));
    assert_eq!((core.state.pc(), core.state[S::ItState]), (CODE + 4, 0));
    assert_eq!(core.budget.now().get(), 70);
}

/// The encodings whose UNPREDICTABLE case the Cortex-M33 resolves decode to an instance that names it:
/// writeback of the transfer register of a byte or halfword load or store [DDI0553 rB.z §C2.4.81 p.675,
/// §C2.4.226 p.916, §C2.4.90 p.690, §C2.4.233 p.930, §C2.4.94 p.698, §C2.4.98 p.705]; a 32-bit STM or LDMDB of one
/// register, or with writeback of a listed base [DDI0553 rB.z §C2.4.222 p.905, §C2.4.77 p.664]; a 16-bit STM of no
/// register, or of a listed base that isn't the lowest; a long multiply whose `RdHi` is its `RdLo` [DDI0553 rB.z
/// §C2.4.269 p.983] [100230 r1p0-08 §C.11 p.127]; LDRD and STRD with writeback of a transfer register [DDI0553 rB.z
/// §C2.4.85 p.683, §C2.4.229 p.922] [100230 r1p0-08 §C.11 p.126-127].
#[test]
fn an_encoding_the_core_model_resolves_decodes_with_its_case() {
    for (halfwords, case) in [
        ([0xF811, 0x1F04], Some(Unpredictable::BaseIsTransfer)), // LDRB.W r1, [r1, #4]!
        ([0xF801, 0x1F04], Some(Unpredictable::BaseIsTransfer)), // STRB.W r1, [r1, #4]!
        ([0xF831, 0x1F04], Some(Unpredictable::BaseIsTransfer)), // LDRH.W r1, [r1, #4]!
        ([0xF821, 0x1F04], Some(Unpredictable::BaseIsTransfer)), // STRH.W r1, [r1, #4]!
        ([0xF911, 0x1F04], Some(Unpredictable::BaseIsTransfer)), // LDRSB.W r1, [r1, #4]!
        ([0xF931, 0x1F04], Some(Unpredictable::BaseIsTransfer)), // LDRSH.W r1, [r1, #4]!
        ([0xE881, 0x0004], Some(Unpredictable::OneRegister)),    // STM.W r1, {r2}
        ([0xE8A1, 0x0006], Some(Unpredictable::BaseInList)),     // STM.W r1!, {r1, r2}
        ([0xE911, 0x0004], Some(Unpredictable::OneRegister)),    // LDMDB r1, {r2}
        ([0xE931, 0x0006], Some(Unpredictable::BaseInList)),     // LDMDB r1!, {r1, r2}
        ([0xC100, 0], Some(Unpredictable::EmptyList)),           // STM r1!, {}
        ([0xC103, 0], Some(Unpredictable::BaseInList)),          // STM r1!, {r0, r1}
        ([0xC106, 0], None),                                     // STM r1!, {r1, r2}
        ([0xFBA2, 0x0003], Some(Unpredictable::SameRdLoRdHi)),   // UMULL r0, r0, r2, r3
        ([0xE9F2, 0x2302], Some(Unpredictable::BaseIsTransfer)), // LDRD r2, r3, [r2, #8]!
        ([0xE9E2, 0x2302], Some(Unpredictable::BaseIsTransfer)), // STRD r2, r3, [r2, #8]!
    ] {
        assert_eq!(instance(halfwords).effects().case, case, "{halfwords:04x?}");
    }
}

/// The UNPREDICTABLE encodings the Cortex-M33 can't execute decode to no instance, an `Encoding` case: LDRD of two
/// equal registers [DDI0553 rB.z §C2.4.85 p.683], STRD based on the pc [DDI0553 rB.z §C2.4.229 p.922], BFI with msb
/// below lsb [DDI0553 rB.z §C2.4.22 p.573], a table branch indexed by SP [DDI0553 rB.z §C2.4.249 p.957], and BLX of
/// the pc [DDI0553 rB.z §C2.4.27 p.581] [100230 r1p0-08 §C.7 p.123].
#[test]
fn an_unpredictable_encoding_without_an_instance_decodes_as_such() {
    for halfwords in [
        [0xE9D2, 0x0000], // LDRD r0, r0, [r2]
        [0xE9CF, 0x0100], // STRD r0, r1, [pc]
        [0xF361, 0x1003], // BFI r0, r1, #4, msb 3
        [0xE8D1, 0xF00D], // TBB [r1, sp]
        [0x47F8, 0],      // BLX pc
    ] {
        let decoded = decode(halfwords[0], halfwords[1]).err();
        assert_eq!(decoded, Some(Decode::Unpredictable), "{halfwords:04x?}");
    }
}

/// A block of an encoding without an instance: one no description holds (`0xEF00 0x0000`, op1 11xxxx of the
/// coprocessor space, no space without MVE [DDI0553 rB.z §C2.3.1 p.489]) raises UNDEFINSTR after its condition
/// test, as an UNDEFINED one; an UNPREDICTABLE one (`BLX pc` [DDI0553 rB.z §C2.4.27 p.581]) as the core's table
/// resolves
/// `Encoding`, a raise where it says to execute it, which nothing can; a NOP of the exception's cycles where it says
/// NOP, then B 20 and its refill 100.
#[test]
fn an_encoding_without_an_instance_raises_or_is_a_nop_as_resolved() {
    let raised = u32::from(Exception::UndefInstr);
    let undefined: crate::Resolutions = crate::unpredictable::undefined;
    for (code, resolutions, end, exception, cycles) in [
        (
            &[0xEF00, 0x0000, B_SELF][..],
            undefined,
            RunEnd::Sync,
            raised,
            40,
        ),
        (
            &[0x47F8, B_SELF],
            |_| Resolution::Execute,
            RunEnd::Sync,
            raised,
            40,
        ),
        (
            &[0x47F8, B_SELF],
            |_| Resolution::Nop,
            RunEnd::BudgetSpent,
            0,
            160,
        ),
    ] {
        let mut core = core(code, &[]);
        core.isa = isa_with(true, resolutions);
        assert_eq!(first_block(&mut core), end, "{code:04x?}");
        assert_eq!(core.state[S::Exception], exception, "{code:04x?}");
        assert_eq!(core.budget.now().get(), cycles, "{code:04x?}");
    }
}

/// The unprivileged loads and stores (P, U 1 and W 0, SEE LDRT [DDI0553 rB.z §C2.4.78 p.667]) are their own
/// instructions, not their offset forms: `LDRT r0, [r1, #4]` [DDI0553 rB.z §C2.4.102 p.712], `STRBT r0, [r1, #4]`
/// [DDI0553 rB.z §C2.4.228 p.921], `LDRSHT r0, [r1, #4]` [DDI0553 rB.z §C2.4.101 p.711], named so by the tables
/// and by today's decoder; the offset form `LDR.W r0, [r1, #-4]` beside them is LDR (immediate).
#[test]
fn an_unprivileged_load_or_store_is_its_own_instruction() {
    let tables = |hw1, hw2| {
        assert!(decode(hw1, hw2).is_ok(), "{hw1:04x} {hw2:04x}");
        crate::descriptions::TABLES
            .lookup32(hw1, hw2)
            .map(|(entry, _)| entry.name())
    };
    let names = [0xF851, 0xF801, 0xF931].map(|hw1| tables(hw1, 0x0E04));
    assert_eq!(names, [Some("LDRT"), Some("STRBT"), Some("LDRSHT")]);
    assert_eq!(tables(0xF851, 0x0C04), Some("LDR (immediate)"));
    let names =
        [0xF851, 0xF801, 0xF931].map(|hw1| crate::described_by_todays_decoder(hw1, Some(0x0E04)));
    assert_eq!(names, [Some("LDRT"), Some("STRBT"), Some("LDRSHT")]);
}

/// `LDRD r0, r1, [pc, #0]` [DDI0553 rB.z §C2.4.86 p.685]: at an address that is a multiple of 4 it loads the two
/// words at `Align(PC, 4)`, the instruction's address plus 4 (`B .` twice, then `0x5678_1234`). After a NOP, at one
/// that isn't, it is the case [`Unpredictable::UnalignedLdrdLiteral`] [DDI0553 rB.z §C2.4.86 p.686], as the table
/// resolves it: executed (the Cortex-M33's), the words at `Align(PC, 4)` again (`0x0100` and `B .`, then
/// `0x5678_1234`), NOP 31, LDRD 7, B 20 and its refill 100; or UNDEFINSTR (this test's table) at the LDRD after the
/// NOP 31 and the raise 40.
#[test]
fn ldrd_literal_at_an_unaligned_address_is_its_case() {
    let ldrd = [0xE9DF, 0x0100];
    let program = [ldrd[0], ldrd[1], B_SELF, B_SELF, 0x1234, 0x5678];
    let mut core = core(&program, &[]);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    let loaded = (core.state[S::R0], core.state[S::R1]);
    assert_eq!(loaded, (0xE7FE_E7FE, 0x5678_1234));
    let unaligned = [0xBF00, ldrd[0], ldrd[1], B_SELF, 0x1234, 0x5678];
    let mut core = self::core(&unaligned, &[]);
    core.isa = isa_with(true, |_| Resolution::Execute);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    let loaded = (core.state[S::R0], core.state[S::R1]);
    assert_eq!(loaded, (0xE7FE_0100, 0x5678_1234));
    assert_eq!(core.budget.now().get(), 158);
    let mut core = self::core(&unaligned, &[]);
    assert_eq!(first_block(&mut core), RunEnd::Sync);
    assert_eq!(core.state[S::Exception], u32::from(Exception::UndefInstr));
    assert_eq!((core.state.pc(), core.budget.now().get()), (CODE + 2, 71));
    let case = instance(ldrd).effects().unaligned;
    assert_eq!(case, Some(Unpredictable::UnalignedLdrdLiteral));
}
