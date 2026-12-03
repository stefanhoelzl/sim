//! `Effects::quiet`, the one condition of the verdict's fast path, against its definition, and the verdicts beside that
//! path: in and outside an IT block, at an aligned and an unaligned pc, with and without the DSP extension.

use super::{Armv8m, Armv8mConfig, Cycles1, Effects, Flags, Instance, PriorityBits, Writes};
use super::{instances, resolved};
use crate::__private::{Verdict, verdict};
use crate::Unpredictable;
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
    Armv8m::new(config, |_| Cycles1::ONE).unwrap()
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
        let isa = core(dsp);
        for pc in [PC, PC + 2] {
            for itstate in [OUTSIDE, FIRST, LAST] {
                let place = Place { pc, itstate, dsp };
                let found = verdict(&isa, halfwords, pc, itstate);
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
