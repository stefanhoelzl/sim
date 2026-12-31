//! Tests of the FP instructions' translation that need the crate's own items (specs/planned/floating-point/fp-state.md,
//! "Tests that decide done"): each instance against its effects and its cold paths, as each core instance's are in
//! encodings.rs; the check of every word of CP10 and CP11; the state function of the check; the bound of a block; and
//! that code for a core without an FPU holds nothing of the check.

use super::*;
use crate::fpu::{Fpu, execute_fp_check, is_fp};
use crate::state::Armv8mState;
use crate::translate::{Mark, Verdict};
use crate::{CostClass, Resolution, Resolutions};

/// The instance of the FP word `hw1:hw2` on the FPU, none of a word that the encoding tables don't allocate.
fn decoded([hw1, hw2]: [u16; 2]) -> Option<Instance> {
    Fpu::FPV5_SINGLE.unit().decode(hw1, hw2).ok()
}

/// The instance of the allocated FP word `hw1:hw2` on the FPU.
fn instance(word: [u16; 2]) -> Instance {
    decoded(word).expect("the FPU gives every allocated word of CP10 and CP11 an instance")
}

/// Every first halfword of CP10 and CP11.
fn first_halfwords() -> impl Iterator<Item = u16> {
    (0xE000..=u16::MAX).filter(|&hw1| is_fp(hw1, 0x0A00))
}

/// Every first halfword of CP10 and CP11, each with samples of the second.
fn words() -> impl Iterator<Item = [u16; 2]> {
    first_halfwords().flat_map(|hw1| {
        (0..24_u32).map(move |k| {
            let random = (u32::from(hw1) << 8 | k).wrapping_mul(0x9E37_79B9) >> 16;
            let hw2 = u16::try_from(random).expect("a halfword");
            [hw1, hw2 & !0x0E00 | 0x0A00]
        })
    })
}

/// Whether the word is VLLDM's or VLSTM's, op1 `00x1` of CP10 with T 0 [DDI0553 rB.z §C2.3.1.2.3 p.501].
fn lazy([hw1, hw2]: [u16; 2]) -> bool {
    hw1 & 0xFFA0 == 0xEC20 && hw2 & 0x0F00 == 0x0A00
}

/// The words that the board ran with CP10 off (specs/planned/floating-point/spikes/fp-vectors.md, "The differences"):
/// every first halfword of the coprocessor space with its low four bits 0, or any where they are part of the opcode,
/// with each of the second's bits 8 and 7:4.
fn on_the_board() -> impl Iterator<Item = [u16; 2]> {
    let first = (0xEC00..=0xEFFF_u16).chain(0xFC00..=0xFFFF);
    let opcode = |hw1: u16| hw1 & 0x0FB0 == 0x0EB0 || hw1 & 0x0FE0 == 0x0EE0;
    let first = first.filter(move |&hw1| hw1.trailing_zeros() >= 4 || opcode(hw1));
    first.flat_map(|hw1| {
        let second = (0..32_u16).map(|k| 0x2A00 | (k >> 4) << 8 | (k & 0xF) << 4);
        second.map(move |hw2| [hw1, hw2])
    })
}

/// VLLDM and VLSTM, UNDEFINED before their check of CP10 [DDI0553 rB.z §C2.4.367 p.1174-1175], have no instance, nor has
/// any other word that the encoding tables of Armv8.0-M don't allocate, whose decode checks no coprocessor. The board
/// raised UNDEFINSTR with CP10 off for 3 824 of its 6 976 words besides those two
/// (specs/planned/floating-point/spikes/fp-vectors.md, "The differences"), for all of `1111110x`.
#[test]
fn vlldm_and_vlstm_and_the_unallocated_words_have_no_instance() {
    for hw1 in [0xEC20, 0xEC3F, 0xEC60, 0xEC7E] {
        for hw2 in [0x0A00, 0xFAFF] {
            assert!(decoded([hw1, hw2]).is_none(), "{hw1:04x} {hw2:04x}");
        }
    }
    // A VDIV with op 1, a word beside VMAXNM's, an LDC2 of CP10, VLLDM's in CP11, VLDM's with P, U, and W 000, VMOV of a
    // lane of 8 bits, and VMRS's in CP11.
    for word in [
        [0xEE80, 0x0A40],
        [0xFEB0, 0x0A40],
        [0xFC10, 0x0A00],
        [0xEC20, 0x0B00],
        [0xEC10, 0x0A00],
        [0xEE40, 0x2B10],
        [0xEEF1, 0x2B10],
    ] {
        assert!(decoded(word).is_none(), "{word:04x?}");
    }
    assert_eq!(on_the_board().count(), 6976);
    let refused: Vec<[u16; 2]> = on_the_board()
        .filter(|&[hw1, hw2]| is_fp(hw1, hw2))
        .filter(|&w| decoded(w).is_none())
        .collect();
    assert_eq!(refused.iter().filter(|&&w| !lazy(w)).count(), 3824);
    let mut complex = on_the_board().filter(|[hw1, _]| hw1 & 0xFE00 == 0xFC00);
    assert!(complex.all(|w| refused.contains(&w)));
}

/// A word that the tables allocate and this FPU doesn't execute has an instance, which checks CP10: the
/// double-precision forms, VADD, and VCVT from single precision and to it, VMRS of MVFR0, a VLDM past S31, and VMOV of
/// D16.
#[test]
fn an_allocated_word_that_does_not_execute_has_an_instance() {
    for word in [
        [0xEE30, 0x0B00],
        [0xEEB7, 0x0AC0],
        [0xEEB7, 0x0BC0],
        [0xEEF7, 0x0A10],
        [0xEC90, 0xFA04],
        [0xEC43, 0x2B30],
    ] {
        let effects = instance(word).effects();
        assert_eq!(effects.mark, Some(Mark::RefusedFp), "{word:04x?}");
    }
}

/// The words of CP10 and CP11 are those `hw1` of which is `111x110x` or `111x1110` and `hw2[11:9]` 101
/// [DDI0553 rB.z §E2.1.243 p.2026], 0x600 first halfwords; `111x1111` isn't the coprocessor space.
#[test]
fn the_fp_words_are_the_coprocessor_words_of_cp10_and_cp11() {
    assert_eq!(first_halfwords().count(), 0x600);
    assert!(is_fp(0xFE00, 0x0A81) && is_fp(0xEC41, 0x2B10));
    for [hw1, hw2] in [
        [0xEF00, 0x0A00],
        [0xFF00, 0x0A00],
        [0xEC41, 0x2910],
        [0xEC41, 0x2C10],
    ] {
        assert!(!is_fp(hw1, hw2), "{hw1:04x} {hw2:04x}");
    }
}

/// Every word of CP10 and CP11 that has an instance makes the check, also one that doesn't execute; a core without an
/// FPU gives each word the core's own NOCP, or its UNDEFINED.
#[test]
fn every_fp_word_makes_the_check() {
    assert_ne!(words().filter_map(decoded).count(), 0);
    for [hw1, hw2] in words() {
        let checks = decoded([hw1, hw2]).is_none_or(|i| i.effects().fp_check);
        assert!(checks, "{hw1:04x} {hw2:04x}");
        let without = Fpu::NONE.unit().decode(hw1, hw2);
        let core = super::super::decode(hw1, hw2);
        assert_eq!(
            without.map(|i| i.effects()),
            core.map(|i| i.effects()),
            "{hw1:04x} {hw2:04x}"
        );
    }
}

/// The observed effects of `instance` written with the FPU at the start of a block into `out`, cleared first, and the
/// cold paths it writes.
fn written_with_the_fpu(instance: &Instance, out: &mut BlockOut) -> (Effects, usize) {
    out.clear();
    let mut cold = Colds::new();
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    let options = Options {
        fpu: Fpu::FPV5_SINGLE,
        ..options(undefined)
    };
    let mut x = Emitter::new(out, &mut cold, key, options);
    let site = Site {
        pc: CODE,
        next: CODE + 4,
        live: Flags::ALL,
        ..Site::default()
    };
    x.instruction(instance.word(), instance.emit(), &instance.effects(), &site);
    (x.observed(), x.cold.len())
}

/// The emitter of each FP instance does what its effects say, and writes as many cold paths as the block's bound counts
/// for it: one per word it accesses, and the check's.
#[test]
fn each_fp_instance_does_what_its_effects_say_and_writes_the_cold_paths_counted() {
    // One buffer for all: a new one per word gives its memory back each time, which takes most of the test's time.
    let mut out = BlockOut::new(layout());
    for (word, instance) in words().filter_map(|word| Some((word, decoded(word)?))) {
        let said = instance.effects();
        let (did, colds) = written_with_the_fpu(&instance, &mut out);
        assert_eq!(did.reads, said.reads, "{word:04x?}: the flags read");
        assert_eq!(
            did.writes.0,
            written(said),
            "{word:04x?}: the flags written"
        );
        assert_eq!(did.memory, said.memory, "{word:04x?}: a memory access");
        assert_eq!(
            did.writes_memory, said.writes_memory,
            "{word:04x?}: a write"
        );
        assert!(did.fp_check && !did.writes_pc, "{word:04x?}");
        let counted = super::super::cold_paths(&said, instance.cost());
        assert_eq!(colds, counted, "{word:04x?}: the cold paths");
    }
}

/// `VLDMIA r1, {s0-s31}`, its 32 accesses and its check.
const VLDM_32: [u16; 2] = [0xEC91, 0x0A20];

/// A block holds 672 cold paths, 48 times 14, so 20 VLDM of 32 registers of 33 each, 660; and 48 of VLDM of 13
/// registers, 14 each.
#[test]
fn a_block_ends_before_the_accesses_it_has_no_room_for() {
    let vldm_13 = [0xEC91, 0x0A0D];
    for (word, held) in [(VLDM_32, 20), (vldm_13, 48)] {
        let code = chip(
            word.repeat(48)
                .iter()
                .flat_map(|h| h.to_le_bytes())
                .collect(),
            Vec::new(),
        );
        let key = BlockKey {
            pc: CODE,
            word: 1 << 8,
        };
        let mut items = super::super::Items::new();
        let next = arch()
            .with_fpu(Fpu::FPV5_SINGLE)
            .form(&mut Recorder::new(&code), key, &mut items)
            .expect("the block forms");
        assert_eq!(
            (items.len(), next),
            (held, CODE + 4 * u32::try_from(held).expect("a count"))
        );
    }
}

/// Behind 20 VLDM of 32 registers a block has room for 12 cold paths: for no LDR, of which each counts 14; for the 28 NOPs
/// that the cap of 48 instructions lets in, which count none; and for 12 VABS, which count the check's.
#[test]
fn a_block_counts_the_cold_paths_of_each_kind() {
    let [ldr, nop, vabs] = [vec![0x6808], vec![0xBF00], vec![0xEEB0, 0x0AC0]];
    for (word, held) in [(ldr, 0), (nop, 28), (vabs, 12)] {
        let code = [VLDM_32.repeat(20), word.repeat(48)].concat();
        let bytes = code.iter().flat_map(|h| h.to_le_bytes()).collect();
        let key = BlockKey {
            pc: CODE,
            word: 1 << 8,
        };
        let mut items = super::super::Items::new();
        arch()
            .with_fpu(Fpu::FPV5_SINGLE)
            .form(
                &mut Recorder::new(&chip(bytes, Vec::new())),
                key,
                &mut items,
            )
            .expect("the block forms");
        assert_eq!(items.len(), 20 + held, "{word:04x?}");
    }
}

/// The resolutions of a word write the check before them: a raise CP10's alone, with which the next FP instruction makes
/// its own, and a NOP the whole check, which holds for the next.
#[test]
fn a_resolved_fp_word_writes_the_check_first() {
    // VLDMIA r1!, {} of no register.
    let empty = instance([0xECB1, 0x0A00]);
    for (resolution, checks) in [
        (Resolution::UndefinedAfterCondition, 2),
        (Resolution::UndefinedFirst, 2),
        (Resolution::Nop, 1),
    ] {
        let (mut out, mut cold) = (BlockOut::new(layout()), Colds::new());
        let mut x = emitter_in(&mut out, &mut cold);
        x.resolved(resolution, &empty.effects(), &Site::default());
        assert_eq!(x.cold.len(), 1, "{resolution:?}");
        x.fp_check();
        assert_eq!(x.cold.len(), checks, "{resolution:?}");
    }
}

/// VCVT of fixed point of 16 bits with a negative count of fraction bits is a case of its own; one of a count of 0, and
/// one of 32 bits, whose count is never negative, are none [DDI0553 rB.z §C2.4.324 p.1076].
#[test]
fn a_negative_count_of_fraction_bits_is_a_case() {
    for hw1 in [0xEEBA, 0xEEBB, 0xEEBE, 0xEEBF] {
        for (hw2, negative) in [
            (0x0A68, true),
            (0x0A6F, true),
            (0x0A48, false),
            (0x0AEF, false),
        ] {
            let expected = negative.then_some(Unpredictable::NegativeFractionBits);
            let case = instance([hw1, hw2]).effects().case;
            assert_eq!(case, expected, "{hw1:04x} {hw2:04x}");
        }
    }
}

/// The state of a core with the FPU, CPACR `cpacr`, FPCCR `fpccr`, CONTROL `control`, IPSR `ipsr`, an FPSCR of ones,
/// and FPDSCR 0x00400000, after the check's function.
fn checked(cpacr: u32, fpccr: u32, (control, ipsr): (u32, u32)) -> Armv8mState {
    let mut state = Armv8mState::ZERO;
    state.fp = crate::fpu::FpState::new(Fpu::FPV5_SINGLE);
    state.fp.set_cpacr(cpacr);
    state.fp.set_fpccr(fpccr);
    state.fp.set_fpscr(u32::MAX);
    state.fp.set_fpdscr(0x0040_0000);
    (state.control, state.ipsr) = (control, ipsr);
    execute_fp_check(&mut state, 0);
    state
}

/// `ExecuteFPCheck` [DDI0553 rB.z §E2.1.127 p.1977-1978] behind the privilege of CP10 [§E2.1.242 p.2025]: the check
/// holds where CP10 is 11, or 01 with privileged code; only then, with ASPEN 1 and FPCA 0, a new context.
#[test]
fn the_check_holds_where_cp10_lets_the_privilege() {
    let (on, privileged, aspen) = (0xF << 20, 0x5 << 20, 1 << 31);
    for (cpacr, modes, ready) in [
        (0, (0, 0), false),
        (2 << 20, (0, 0), false),
        (privileged, (0, 0), true),
        (privileged, (1, 0), false),
        (privileged, (1, 3), true),
        (on, (1, 0), true),
    ] {
        let state = checked(cpacr, aspen, modes);
        assert_eq!(state.fp.ready(), ready, "{cpacr:#x} {modes:?}");
        let context = if ready {
            (0x0040_0000, modes.0 | 4)
        } else {
            (u32::MAX, modes.0)
        };
        assert_eq!(
            (state.fp.fpscr(), state.control),
            context,
            "{cpacr:#x} {modes:?}"
        );
    }
    let without = checked(on, 0, (0, 0));
    assert_eq!(
        (without.fp.ready(), without.control, without.fp.fpscr()),
        (true, 0, u32::MAX)
    );
    let active = checked(on, aspen, (4, 0));
    assert_eq!(
        (active.fp.ready(), active.control, active.fp.fpscr()),
        (true, 4, u32::MAX)
    );
}

/// Two FP instructions in a block make one check, and one behind a change of CONTROL its own: VMOV s0, s1 twice, then
/// MSR CONTROL, r0 between them. One behind a conditional one makes its own too, IT EQ; VMOVEQ; VMOV, unless one before
/// the IT made it.
#[test]
fn a_block_checks_once_until_a_writer_of_what_the_check_mirrors() {
    let vmov = [0xEEB0, 0x0A60];
    for (code, checks) in [
        ([&vmov[..], &vmov, &[0xE7FE]].concat(), 1),
        ([&vmov[..], &[0xF380, 0x8814], &vmov, &[0xE7FE]].concat(), 2),
        ([&[0xBF08][..], &vmov, &vmov, &[0xE7FE]].concat(), 2),
        ([&vmov[..], &[0xBF08], &vmov, &vmov, &[0xE7FE]].concat(), 1),
    ] {
        let bytes = code.iter().flat_map(|h: &u16| h.to_le_bytes()).collect();
        let mut out = BlockOut::new(layout());
        let key = BlockKey {
            pc: CODE,
            word: 1 << 8,
        };
        arch()
            .with_fpu(Fpu::FPV5_SINGLE)
            .translate(&mut Recorder::new(&chip(bytes, Vec::new())), key, &mut out)
            .expect("the block translates");
        let written: Vec<u8> = out.finish().expect("the code assembles").collect();
        let ready = super::super::fp::READY;
        let test = x64(|a| dynasm!(a ; .arch x64 ; cmp DWORD [r14 + ready], 0));
        let found = written.windows(test.len()).filter(|w| *w == test).count();
        // Each check tests the word in the block, and again behind its call.
        assert_eq!(found, 2 * checks, "{code:04x?}");
    }
}

/// The words of VLDM and VSTM, of VLDR and VSTR, a D register's two, and the classes of the moves [100166 r0p1-04
/// §7.2.3 p.7-67].
#[test]
fn each_fp_instance_has_its_cost_class() {
    for (word, class) in [
        (VLDM_32, CostClass::FpLoadMultiple(32)),
        ([0xED91, 0x0A00], CostClass::FpLoadMultiple(1)),
        ([0xED91, 0x0B00], CostClass::FpLoadMultiple(2)),
        ([0xED81, 0x0B00], CostClass::FpStoreMultiple(2)),
        ([0xED2D, 0x0B04], CostClass::FpStoreMultiple(4)),
        ([0xEEB7, 0x0A00], CostClass::FpMove),
        ([0xEEF1, 0x4A10], CostClass::FpMove),
        ([0xEEE1, 0x4A10], CostClass::FpMove),
        ([0xEE30, 0x3B10], CostClass::FpMove),
        ([0xEE10, 0x3A10], CostClass::FpTransfer),
        ([0xEC53, 0x2A10], CostClass::FpTransfer),
        ([0xEC53, 0x2B10], CostClass::FpTransfer),
        ([0xEEB0, 0x0B41], CostClass::Exception),
        // VADD, VCMP with zero, VCVTA, VRINTX, and VMAXNM; VMLA and VFNMS; VDIV and VSQRT.
        ([0xEE30, 0x0A81], CostClass::FpArithmetic),
        ([0xEEB5, 0x0A40], CostClass::FpArithmetic),
        ([0xFEBC, 0x0AE0], CostClass::FpArithmetic),
        ([0xEEB7, 0x0A60], CostClass::FpArithmetic),
        ([0xFE80, 0x0A81], CostClass::FpArithmetic),
        ([0xEE00, 0x0A81], CostClass::FpMultiplyAccumulate),
        ([0xEE90, 0x0A81], CostClass::FpMultiplyAccumulate),
        ([0xEE80, 0x0A81], CostClass::FpDivide),
        ([0xEEB1, 0x0AE0], CostClass::FpDivide),
    ] {
        assert_eq!(instance(word).cost(), class, "{word:04x?}");
    }
}

/// The cycles of each class, and the resolution of each UNPREDICTABLE case.
pub(super) type By = (fn(CostClass) -> u64, Resolutions);

/// Writes the block of `code` at key word `word`, or its stepping version, with the FPU, the class costs of `cost`, and
/// every UNPREDICTABLE case resolved as `resolution`, up to its finish, which fails for an exit that costs more than
/// the block's max; the allocations it made.
pub(super) fn compiled(
    code: &[u16],
    (word, stepping): (u32, bool),
    (cost, resolutions): By,
    out: &mut BlockOut,
) -> usize {
    let cycles = |class| Cycles1::new(cost(class)).expect("a nonzero cost");
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let arch = Armv8m::new(config, cycles)
        .expect("the test's costs fit a charge")
        .with_unpredictable(resolutions)
        .with_fpu(Fpu::FPV5_SINGLE);
    let code = chip(code.iter().flat_map(|h| h.to_le_bytes()).collect(), vec![]);
    let (mut fetch, key) = (Recorder::new(&code), BlockKey { pc: CODE, word });
    sim_test_support::allocations(|| {
        out.clear();
        let translated = if stepping {
            arch.translate_stepping(&mut fetch, key, out)
        } else {
            arch.translate(&mut fetch, key, out)
        };
        assert!(translated.is_ok() && out.finish().is_ok(), "{key:?}");
    })
}

/// NOCP, which costs its class in place of the instruction's, is one of a block's exits: no sample, outside and in an
/// IT block, resolved as any core resolves it, has an exit that costs more than its block's max.
#[test]
fn no_exit_of_an_fp_instruction_costs_more_than_its_block_s_max() {
    let costly: fn(CostClass) -> u64 = |class| {
        if class == CostClass::Exception {
            1000
        } else {
            1
        }
    };
    let resolutions: [Resolutions; 3] = [undefined, |_| Resolution::Nop, |_| Resolution::Execute];
    let mut out = BlockOut::new(layout());
    // A NOP, the word, and B . behind it.
    for (k, [hw1, hw2]) in words().step_by(37).enumerate() {
        for word in [1 << 8, 1 << 8 | 0x04] {
            let by = (costly, resolutions[k % 3]);
            let code = [0xBF00, hw1, hw2, 0xE7FE];
            compiled(&code, (word, k % 2 == 0), by, &mut out);
        }
    }
}

/// The room a `BlockOut` reserves is a block's of the largest FP loads and stores too, in both versions: VLDM and VSTM
/// of r8, whose base is in the state, of 32 registers, and of 13, 48 of which fill the block.
#[test]
fn a_block_of_fp_loads_and_stores_allocates_nothing() {
    let mut out = BlockOut::new(layout());
    for word in [
        [0xEC98, 0x0A20],
        [0xEC88, 0x0A20],
        [0xEC98, 0x0A0D],
        [0xEC88, 0x0A0D],
    ] {
        for stepping in [false, true] {
            let by: By = (|_| 1, undefined);
            let counted = compiled(&word.repeat(48), (1 << 8, stepping), by, &mut out);
            assert_eq!(counted, 0, "{word:04x?} stepping {stepping}");
        }
    }
}

/// The instructions without a condition are UNPREDICTABLE in an IT block, a case of their own, which a core model
/// resolves: VSEL; VMAXNM and VMINNM; VCVTA, VCVTN, VCVTP, and VCVTM; VRINTA, VRINTN, VRINTP, and VRINTM
/// [100230 r1p0-08 §C.7 p.123-124]. VADD, VCVT, and VRINTZ, which have one, aren't.
#[test]
fn an_fp_instruction_without_a_condition_has_a_case_in_an_it_block() {
    let case = |word| instance(word).effects().in_it_block;
    for word in [
        [0xFE00, 0x0A81],
        [0xFE80, 0x0A81],
        [0xFE80, 0x0AC1],
        [0xFEBC, 0x0AE0],
        [0xFEBD, 0x0AE0],
        [0xFEBE, 0x0A60],
        [0xFEBF, 0x0AE0],
        [0xFEB8, 0x0A60],
        [0xFEB9, 0x0A60],
        [0xFEBA, 0x0A60],
        [0xFEBB, 0x0A60],
    ] {
        let expected = Some(Unpredictable::UnconditionalFpInItBlock);
        assert_eq!(case(word), expected, "{word:04x?}");
    }
    for word in [[0xEE30, 0x0A81], [0xEEBD, 0x0AE0], [0xEEB6, 0x0AE0]] {
        assert_eq!(case(word), None, "{word:04x?}");
    }
}

/// The verdict on an FP word: UNDEFINED of one that the tables don't allocate, VLLDM, of a double-precision form, and of
/// VMOV of D16; the case of an UNPREDICTABLE one, a VLDM past S31 and an empty one; else an instruction, VADD.
#[test]
fn the_verdict_on_an_fp_word_is_the_fpu_s() {
    let arch = arch().with_fpu(Fpu::FPV5_SINGLE);
    for (word, verdict) in [
        ([0xEC30, 0x0A00], Verdict::Undefined),
        ([0xEE30, 0x0B00], Verdict::Undefined),
        ([0xEC43, 0x2B30], Verdict::Undefined),
        (
            [0xEC90, 0xFA04],
            Verdict::Unpredictable(Unpredictable::Encoding),
        ),
        (
            [0xEC90, 0x0A00],
            Verdict::Unpredictable(Unpredictable::EmptyList),
        ),
        ([0xEE30, 0x0A81], Verdict::Instruction),
    ] {
        let given = arch.verdict(word, CODE, ItState::new(0));
        assert_eq!(given, verdict, "{word:04x?}");
    }
}

/// The facts of VLDR s0, [r1, #4], one word, not exclusive; of VLDMIA r1, {s0, s1}, two; and of VSEL s0, s1, s2, which
/// reads S1 and S2 alone.
#[test]
fn an_fp_word_s_facts_name_its_words_and_registers() {
    use crate::facts::{Facts, Size, Transfer};
    let facts = |[hw1, hw2]: [u16; 2]| -> Facts {
        let (_, encoding) = crate::descriptions::fp::TABLES
            .lookup32(hw1, hw2)
            .expect("an encoding");
        let word = u32::from(hw1) << 16 | u32::from(hw2);
        encoding.facts(word).expect("facts")
    };
    for (word, size) in [
        ([0xED91, 0x0A01], Size::Bytes(4)),
        ([0xEC91, 0x0A02], Size::Words(2)),
    ] {
        let access = facts(word).access.expect("an access");
        assert_eq!(access.transfer, Transfer::Load(size), "{word:04x?}");
        assert!(!access.exclusive, "{word:04x?}");
    }
    assert_eq!(facts([0xFE00, 0x0A81]).singles, 0b110);
}
