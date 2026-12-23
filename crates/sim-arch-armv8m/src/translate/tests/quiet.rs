//! `Effects::quiet`, the one condition of the verdict's fast path, against its definition, and the verdicts beside that
//! path: in and outside an IT block, at an aligned and an unaligned pc, with and without the DSP extension.

use super::{Armv8m, Armv8mConfig, Cycles1, Effects, Flags, Instance, PriorityBits, Writes};
use super::{instances, resolved};
use crate::__private::{Verdict, verdict};
use crate::Unpredictable;
use crate::it::ItState;
use crate::translate::Mark;

/// A pc at 0 mod 4.
const PC: u32 = 0x0800_0000;
/// ITSTATE outside an IT block, at ITT EQ's first instruction, and at its last.
const OUTSIDE: u8 = 0x00;
const FIRST: u8 = 0x04;
const LAST: u8 = 0x08;

/// Whether each of the four fields that keep an instance from being quiet is none: `case`, `in_it_block`, `unaligned`,
/// and `mark`.
fn none(effects: &Effects) -> [bool; 4] {
    [
        effects.case.is_none(),
        effects.in_it_block.is_none(),
        effects.unaligned.is_none(),
        effects.mark.is_none(),
    ]
}

/// An instance, of every encoding and of the resolved ones, is quiet exactly where each of the four fields is none;
/// some are and some aren't.
#[test]
fn an_instance_is_quiet_where_no_case_and_no_mark_is_its() {
    let mut seen = [false; 2];
    let resolved = resolved().map(|(_, instance)| instance);
    for instance in instances(1).chain(resolved) {
        let effects = instance.effects();
        let quiet = none(&effects) == [true; 4];
        assert_eq!(effects.quiet(), quiet, "{effects:?}");
        seen[usize::from(quiet)] = true;
    }
    assert_eq!(seen, [true; 2]);
}

/// Effects of every other field are quiet, and any one of the four fields set makes them not.
#[test]
fn each_case_and_each_mark_alone_is_not_quiet() {
    let quiet = Effects {
        reads: Flags::ALL,
        writes: (Flags::ALL, Writes::Always),
        memory: true,
        writes_memory: true,
        writes_pc: true,
        sets_itstate: Some(FIRST),
        ..Effects::default()
    };
    let case = Some(Unpredictable::EmptyList);
    let in_it_block = Some(Unpredictable::NestedIt);
    let unaligned = Some(Unpredictable::UnalignedLdrdLiteral);
    let marks = [Mark::Dsp, Mark::Unconditional, Mark::EndsBlock, Mark::Ge];
    for of in [Effects::default(), quiet] {
        assert!(of.quiet(), "{of:?}");
        let marked = marks.map(|m| Effects {
            mark: Some(m),
            ..of
        });
        let placed = [
            Effects { case, ..of },
            Effects { in_it_block, ..of },
            Effects { unaligned, ..of },
        ];
        for loud in placed.into_iter().chain(marked) {
            assert!(!loud.quiet(), "{loud:?}");
        }
    }
}

/// The instance of `halfwords`.
fn instance(halfwords: [u16; 2]) -> Instance {
    let Ok(instance) = crate::translate::decode(halfwords[0], halfwords[1]) else {
        panic!("{halfwords:x?} decodes");
    };
    instance
}

/// A core with or without the DSP extension.
fn core(dsp: bool) -> Armv8m {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp,
    };
    Armv8m::new(config, |_| Cycles1::ONE).expect("a valid Armv8-M configuration")
}

/// Where a word stands: its pc, ITSTATE, and whether the core has the DSP extension.
#[derive(Clone, Copy, Debug)]
struct Place {
    pc: u32,
    itstate: u8,
    dsp: bool,
}

impl Place {
    fn in_it(self) -> bool {
        self.itstate != OUTSIDE
    }
}

/// The verdict on `halfwords` at each place is the case `expected` gives there, or an instruction.
fn check(halfwords: [u16; 2], expected: impl Fn(Place) -> Option<Unpredictable>) {
    check_verdicts(halfwords, |place| {
        expected(place).map_or(Verdict::Instruction, Verdict::Unpredictable)
    });
}

/// The verdict on `halfwords` at each place is the one `expected` gives there.
fn check_verdicts(halfwords: [u16; 2], expected: impl Fn(Place) -> Verdict) {
    for dsp in [true, false] {
        let arch = core(dsp);
        for pc in [PC, PC + 2] {
            for itstate in [OUTSIDE, FIRST, LAST] {
                let place = Place { pc, itstate, dsp };
                let found = verdict(&arch, halfwords, pc, itstate);
                assert_eq!(found, expected(place), "{halfwords:x?} at {place:x?}");
            }
        }
    }
}

/// A quiet instance, ADDS r0, r1, r2 (T1, §C2.4.7), executes at each place; one that writes the pc, BX r0 (T1,
/// §C2.4.29), but in an IT block before its last instruction.
#[test]
fn a_quiet_instance_executes_but_where_its_pc_write_is_misplaced() {
    for word in [[0x1888, 0], [0x4700, 0]] {
        assert!(instance(word).effects().quiet(), "{word:x?}");
    }
    check([0x1888, 0], |_| None);
    check([0x4700, 0], |place| {
        (place.itstate == FIRST).then_some(Unpredictable::PcWriteInItBlock)
    });
}

/// STR r1, [r1, #4]! (T4, §C2.4.224), with a case of its own, is it at each place.
#[test]
fn an_instance_with_a_case_is_it_at_each_place() {
    let str = [0xF841, 0x1F04];
    assert_eq!(none(&instance(str).effects()), [false, true, true, true]);
    check(str, |_| Some(Unpredictable::BaseIsTransfer));
}

/// CPSID i (T1, §C2.4.43), with a case in an IT block, is it there and nowhere else.
#[test]
fn an_instance_with_a_case_in_an_it_block_is_it_there() {
    let cpsid = [0xB672, 0];
    assert_eq!(none(&instance(cpsid).effects()), [true, false, true, true]);
    check(cpsid, |place| {
        place.in_it().then_some(Unpredictable::CpsInItBlock)
    });
}

/// LDRD r0, r1, [pc, #0] (literal, T1, §C2.4.86), with a case at an unaligned address, is it there and nowhere else.
#[test]
fn an_instance_with_a_case_at_an_unaligned_pc_is_it_there() {
    let ldrd = [0xE9DF, 0x0100];
    assert_eq!(none(&instance(ldrd).effects()), [true, true, false, true]);
    check(ldrd, |place| {
        (place.pc != PC).then_some(Unpredictable::UnalignedLdrdLiteral)
    });
}

/// SADD8 r0, r1, r2 (T1, §C2.4.172), of the DSP extension, is UNDEFINED without it; MSR `APSR_g`, r0 (T1, §C2.4.126) its
/// case there; BKPT (T1, §C2.4.25) and UDF (T1, §C2.4.259) execute at each place.
#[test]
fn a_marked_instance_is_as_its_mark_says_at_each_place() {
    let (sadd8, msr) = ([0xFA81, 0xF002], [0xF380, 0x8400]);
    let (bkpt, udf) = ([0xBE00, 0], [0xDE00, 0]);
    for word in [sadd8, msr, bkpt, udf] {
        let found = none(&instance(word).effects());
        assert_eq!(found, [true, true, true, false], "{word:x?}");
    }
    check_verdicts(sadd8, |place| {
        if place.dsp {
            Verdict::Instruction
        } else {
            Verdict::Undefined
        }
    });
    check(msr, |place| {
        (!place.dsp).then_some(Unpredictable::GeWithoutDsp)
    });
    check(bkpt, |_| None);
    check(udf, |_| None);
}

/// MSR `APSR_nzcvq`, r0 (T1, F380 8800), writing no GE, is an instruction at each place, with and without the DSP
/// extension: only `mask` bit 0 writes GE [DDI0553 rB.z §C2.4.126 p.760, p.762].
#[test]
fn msr_of_the_apsr_without_ge_is_an_instruction_at_each_place() {
    check([0xF380, 0x8800], |_| None);
}

/// The encodings of the DSP extension: each one DDI0553 rB.z §C2.4 marks "Armv8-M DSP Extension only", whose decode
/// begins `if !HaveDSPExt() then UNDEFINED;`, by its section's title [DDI0553 rB.z §C2.4.138 p.785 to §C2.4.293
/// p.1010].
const DSP: [&str; 69] = [
    "PKHBT, PKHTB T1",
    "QADD T1",
    "QADD16 T1",
    "QADD8 T1",
    "QASX T1",
    "QDADD T1",
    "QDSUB T1",
    "QSAX T1",
    "QSUB T1",
    "QSUB16 T1",
    "QSUB8 T1",
    "SADD16 T1",
    "SADD8 T1",
    "SASX T1",
    "SEL T1",
    "SHADD16 T1",
    "SHADD8 T1",
    "SHASX T1",
    "SHSAX T1",
    "SHSUB16 T1",
    "SHSUB8 T1",
    "SMLABB, SMLABT, SMLATB, SMLATT T1",
    "SMLAD, SMLADX T1",
    "SMLALBB, SMLALBT, SMLALTB, SMLALTT T1",
    "SMLALD, SMLALDX T1",
    "SMLAWB, SMLAWT T1",
    "SMLSD, SMLSDX T1",
    "SMLSLD, SMLSLDX T1",
    "SMMLA, SMMLAR T1",
    "SMMLS, SMMLSR T1",
    "SMMUL, SMMULR T1",
    "SMUAD, SMUADX T1",
    "SMULBB, SMULBT, SMULTB, SMULTT T1",
    "SMULWB, SMULWT T1",
    "SMUSD, SMUSDX T1",
    "SSAT16 T1",
    "SSAX T1",
    "SSUB16 T1",
    "SSUB8 T1",
    "SXTAB T1",
    "SXTAB16 T1",
    "SXTAH T1",
    "SXTB16 T1",
    "UADD16 T1",
    "UADD8 T1",
    "UASX T1",
    "UHADD16 T1",
    "UHADD8 T1",
    "UHASX T1",
    "UHSAX T1",
    "UHSUB16 T1",
    "UHSUB8 T1",
    "UMAAL T1",
    "UQADD16 T1",
    "UQADD8 T1",
    "UQASX T1",
    "UQSAX T1",
    "UQSUB16 T1",
    "UQSUB8 T1",
    "USAD8 T1",
    "USADA8 T1",
    "USAT16 T1",
    "USAX T1",
    "USUB16 T1",
    "USUB8 T1",
    "UXTAB T1",
    "UXTAB16 T1",
    "UXTAH T1",
    "UXTB16 T1",
];

/// Each encoding of the DSP list is one of the descriptions'.
#[test]
fn each_encoding_of_the_dsp_extension_is_described() {
    let described: Vec<String> = super::encodings(256).map(|(name, _)| name).collect();
    let missing: Vec<&str> = DSP
        .into_iter()
        .filter(|name| !described.iter().any(|d| d == name))
        .collect();
    assert_eq!(missing, Vec::<&str>::new());
}

/// Without the DSP extension, each instance of `encoding`, at an aligned pc outside an IT block, is UNDEFINED if and
/// only if the encoding is of the extension.
pub(super) fn check_dsp(encoding: &str) {
    let (arch, of_dsp) = (core(false), DSP.contains(&encoding));
    for (name, instance) in super::instances_of(encoding) {
        let found = arch.instance_verdict(&instance.effects(), PC, ItState::new(OUTSIDE));
        assert_eq!(found == Verdict::Undefined, of_dsp, "{name}: {found:?}");
    }
}
