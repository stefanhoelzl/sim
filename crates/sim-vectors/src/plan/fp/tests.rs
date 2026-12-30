//! The plan of the FPU's encodings: its operand lists and modes, what its rows and triples show, the FP state of a row,
//! the hints, and the words the FPU doesn't execute.

use std::collections::BTreeSet;

use super::super::fp_hints::{FP_HINTS, halfword_conversion};
use super::super::hints;
use super::*;
use crate::cases::{Class, undefined_fp};
use crate::format::{Input, InputFile};
use crate::inputs::inputs;
use crate::tables::{encoding, entry};
use sim_arch_armv8m::__private::Verdict;

/// The inputs of the class `slug`.
fn of(slug: &str) -> InputFile {
    inputs(Class::find(slug).expect("the slug names a class"))
}

fn fp(i: &Input) -> Fp {
    i.state.fp.expect("an FP state")
}

/// The modes in effect in the case `i`: FPSCR's, or FPDSCR's where it makes a new context.
fn in_effect(i: &Input) -> u32 {
    let fp = fp(i);
    let of = if fp.fpca == 1 { fp.fpscr } else { fp.fpdscr };
    of & FPDSCR_BITS
}

/// The plan of `instruction`'s `encoding`.
fn plan(instruction: &str, name: &str) -> Plan {
    let mut all = Set::Fpu.instructions();
    let i = all.find(|&i| entry(i).name() == instruction);
    let i = i.expect("the FPU has the instruction");
    let mut encodings = entry(i).encodings().iter();
    let e = encodings.position(|e| e.name() == name);
    Plan::new((i, e.expect("it has the encoding")))
}

/// Every list has 16 values, each another and with its fault, and the NaNs of a calculation's operands are each
/// operand's own.
#[test]
fn every_operand_list_has_16_values() {
    for lists in [NUMBERS, TO_INTEGERS, INTEGERS, FIXED_POINT, HALVES] {
        for list in lists {
            let values: BTreeSet<u32> = list.iter().map(|l| l.value).collect();
            assert_eq!(values.len(), 16);
            assert!(list.iter().all(|l| !l.fault.is_empty()));
        }
    }
    let nan = |v: &u32| v & 0x7FFF_FFFF > 0x7F80_0000;
    let nans = NUMBERS.into_iter().flatten().map(|l| l.value).filter(nan);
    assert_eq!(nans.collect::<BTreeSet<_>>().len(), 6);
}

/// Every two of the five mode bits take all four pairs of values over the levels, the first four of which are `RMode`'s
/// with FZ and DN 0; and VMRS's levels hold bits of FPSCR alone, each bit with its own column of values.
#[test]
fn the_modes_show_every_two_bits_and_fpscr_s_levels_every_one() {
    let bits = [22, 23, 24, 25, 26];
    for (k, a) in bits.into_iter().enumerate() {
        for b in &bits[k + 1..] {
            let pairs = (0..MODES).map(|l| (mode(l) >> a & 1, mode(l) >> b & 1));
            assert_eq!(pairs.collect::<BTreeSet<_>>().len(), 4, "{a} {b}");
        }
    }
    let roundings: Vec<u32> = (0..ROUNDINGS).map(|l| mode(l) >> 22 & 0b1111).collect();
    assert_eq!(roundings, [0, 1, 2, 3]);
    assert!((0..FPSCRS).all(|l| whole(l) & !FPSCR_BITS == 0));
    let column = |b: u32| (0..FPSCRS).map(|l| whole(l) >> b & 1).collect::<Vec<_>>();
    let columns = (0..32).filter(|b| FPSCR_BITS >> b & 1 == 1).map(column);
    assert_eq!(columns.collect::<BTreeSet<_>>().len(), 15);
}

/// VADD's cases that CP10 lets run show every two operands' values, and each operand's value with each level of the modes in
/// effect; and each kind of CP10's access with either privilege, and with and without a context.
#[test]
fn vadd_shows_every_pair_of_values_and_modes() {
    let file = of("vadd");
    let (mut values, mut modes) = (BTreeSet::new(), BTreeSet::new());
    let plan = plan("VADD", "T2");
    let lets = |i: &&Input| fp(i).cp10 == 3 || fp(i).cp10 == 1 && i.state.control & 1 == 0;
    for i in file.inputs.iter().filter(lets) {
        let f = plan.fields_of(i.insn.word());
        let [d, n, m] = ["Vd", "Vn", "Vm"].map(|name| f.get(name) as usize);
        let (n, m) = (fp(i).s[n], fp(i).s[m]);
        values.insert((n, m));
        modes.insert((n, in_effect(i)));
        assert!(d < 32);
    }
    let [_, vn, vm] = NUMBERS;
    for a in vn {
        assert!(vm.iter().all(|b| values.contains(&(a.value, b.value))));
        assert!((0..MODES).all(|l| modes.contains(&(a.value, mode(l)))));
    }
    let with = |other: fn(&Input) -> u32| -> BTreeSet<(u32, u32)> {
        let each = file.inputs.iter();
        each.map(|i| (fp(i).cp10, other(i))).collect()
    };
    assert_eq!(with(|i| i.state.control & 1).len(), 6);
    assert_eq!(with(|i| fp(i).fpca).len(), 6);
}

/// Every triple the plan claims has its row: VADD's of each `RMode` with two operands' edges, 100, and VFMA's of each
/// with every two of three, 300, of the three operands' 5 edges, 125, and its corners, 3.
#[test]
fn every_triple_of_a_rounding_has_its_row() {
    for (instruction, triples) in [("VADD", 100), ("VFMA", 300 + 125 + 3)] {
        let plan = plan(instruction, "T2");
        assert_eq!(plan.wanted().len(), triples, "{instruction}");
        let rows = plan.design().rows;
        assert_eq!(plan.triples(&rows).left, [], "{instruction}");
    }
    // One that rounds towards a fixed direction, and one that rounds nothing.
    assert_eq!(plan("VMAXNM", "T2").wanted().len(), 0);
    assert_eq!(plan("VSTM", "T2").wanted().len(), 0);
}

/// A case with an active context has its modes in FPSCR and others in FPDSCR, one without them the other way round; its
/// cumulative bits are 0 but in a few rows, and its S registers but the operands the default's.
#[test]
fn a_case_without_a_context_has_its_modes_in_fpdscr() {
    let file = of("vsqrt");
    for i in &file.inputs {
        let fp = fp(i);
        let all = (fp.fpscr ^ fp.fpdscr) & FPDSCR_BITS;
        assert_eq!(all, FPDSCR_BITS, "{}", i.id());
        let other = fp.s.iter().zip(FP_DEFAULT.s).filter(|(a, b)| **a != *b);
        assert!(other.count() <= 1, "{}", i.id());
    }
    let sticky = file.inputs.iter().filter(|i| fp(i).fpscr & 0x9F != 0);
    let sticky = sticky.count();
    assert!(sticky > 0 && 4 * sticky < file.inputs.len(), "{sticky}");
}

/// A row whose CP10 refuses it shows no pair of its other columns.
#[test]
fn a_refused_row_shows_its_access_alone() {
    let plan = plan("VADD", "T2");
    let column = |c| plan.columns.iter().position(|&x| x == c).expect("a column");
    let (access, privilege) = (column(Column::Cp10), column(Column::Unprivileged));
    let mut levels = vec![0; plan.columns.len()];
    let f = plan.fields_of(0xEE30_0A20);
    for (l, unprivileged, effect) in [
        (0, 1, None),
        (1, 0, None),
        (1, 1, Some(access)),
        (2, 0, Some(access)),
    ] {
        (levels[access], levels[privilege]) = (l, unprivileged);
        assert_eq!(
            plan.without_effect(&levels, f),
            effect,
            "{l} {unprivileged}"
        );
    }
}

/// Each hint is an encoding's of the FPU, once, in the tables' order, and each of its fixed words is that encoding's.
#[test]
fn each_hint_and_each_fixed_word_is_its_encoding_s() {
    let mut hints = FP_HINTS.iter().peekable();
    for i in Set::Fpu.instructions() {
        for (e, encoding) in entry(i).encodings().iter().enumerate() {
            let hint = hints::of(entry(i).name(), encoding.name());
            if hints.next_if(|h| std::ptr::eq(*h, hint)).is_none() {
                continue;
            }
            for fixed in hint.fixed {
                let insn = crate::format::Insn::from_word(fixed.word, true);
                assert_eq!(Set::Fpu.found(insn), Some((i, e)), "{}", fixed.name);
            }
        }
    }
    assert!(
        hints.next().is_none(),
        "a hint of no encoding, or out of order"
    );
}

/// The fixed rows are the class's last inputs, each with its state: VLDM's empty list without a context, and one that its
/// IT block skips; VCVT's 60 negative counts of fraction bits.
#[test]
fn a_fixed_word_has_its_row() {
    let file = of("vldm");
    let find = |id: &str| file.find(id).expect("the row is an input");
    let empty = find("T2 empty-context");
    assert_eq!((empty.insn.word(), fp(empty).fpca), (0xEC90_0A00, 0));
    let skipped = find("T2 empty-context-it-skip");
    assert!(!crate::cases::condition_passed(skipped.state.xpsr));
    assert_eq!(fp(find("T2 empty-off")).cp10, 0);
    let file = of("vcvt-between-floating-point-and-fixed-point");
    let counts = file.inputs.iter().filter(|i| i.row.contains("16-"));
    let words: BTreeSet<u32> = counts.map(|i| i.insn.word()).collect();
    assert_eq!(words.len(), 60);
    let of_row = |id: &str| file.find(id).expect("the row is an input").insn.word();
    assert_eq!(of_row("T1 from-u16-31"), 0xEEBB_0A6F);
}

/// The instructions of the FPU come after the core's, none of whose cases has an FP state, and each of theirs has one.
#[test]
fn the_fpu_s_instructions_come_after_the_core_s() {
    let (core, fpu) = (Set::Core.instructions(), Set::Fpu.instructions());
    assert_eq!((core.start, core.end), (0, fpu.start));
    assert_eq!(
        (Set::of(core.end - 1), Set::of(fpu.start)),
        (Set::Core, Set::Fpu)
    );
    assert_eq!(Class::all().len(), core.len() + 1);
    assert_eq!(Class::of(Set::Fpu).len(), fpu.len() + 1);
    assert_eq!(encoding((fpu.start, 1)).name(), "T2");
    let integer = of("nocp");
    assert!(integer.inputs.iter().all(|i| i.state.fp.is_none()));
    assert!(of("vldr").inputs.iter().all(|i| i.state.fp.is_some()));
}

/// The words of `undefined-fp`, of an encoding or its double-precision form if `described`, are UNDEFINED on the FPU, each
/// once, `some` among them.
fn undefined_words(described: bool, some: [u32; 2]) {
    let words = undefined_fp(described);
    let each: BTreeSet<u32> = words.iter().map(|w| w.word()).collect();
    assert!(words.len() > 200 && each.len() == words.len());
    assert!(some.iter().all(|w| each.contains(w)));
    let undefined = |&w| Set::Fpu.verdict_at(w, Position::Outside) == Verdict::Undefined;
    assert!(words.iter().all(undefined));
}

/// VADD.F64 and VMOV of D16 among them.
#[test]
fn the_undefined_words_of_an_encoding_are_undefined() {
    undefined_words(true, [0xEE30_0B00, 0xEC43_2B30]);
}

/// VLLDM and a word of `1111110x` among them.
#[test]
fn the_other_undefined_fp_words_are_undefined() {
    undefined_words(false, [0xEC30_0A00, 0xFC10_0A00]);
}

/// The double-precision form of each data-processing instruction, bit 8 of its second halfword set, is among the words
/// of the encodings, with each value of the opcode fields: the first halfword but `D` and, of the forms of two registers,
/// bit 7, and bit 6.
#[test]
fn each_double_precision_form_is_among_the_words() {
    let word = |w| crate::format::Insn::from_word(w, true);
    let form = |w: u32| {
        // Bits 23 and 21:20 of 1x11 and bit 6: two registers, bits 19:16 an opcode; else `Vn` or an immediate is there.
        let two = w >> 20 & 0b1011 == 0b1011 && w >> 6 & 1 == 1;
        w & if two { 0xFFBF_00C0 } else { 0xFFB0_0040 }
    };
    let single = |w: &u32| Set::Fpu.found(word(w & !(1 << 8))).is_some();
    let words = undefined_fp(true)
        .into_iter()
        .map(crate::format::Insn::word);
    let doubles = words.filter(|w| w >> 25 & 0b111 == 0b111 && w & 0x110 == 0x100);
    let shown: BTreeSet<u32> = doubles.filter(single).map(form).collect();
    let each = (0xEE00..0xEF00_u32).chain(0xFE00..0xFF00);
    let each = each.flat_map(|hw1| [0, 0x40, 0x80, 0xC0].map(|low| hw1 << 16 | 0x0B00 | low));
    let missing: BTreeSet<u32> = each.filter(single).map(form).collect();
    let missing: Vec<&u32> = missing.difference(&shown).collect();
    assert!(missing.is_empty(), "{missing:08x?}");
}

/// Each word of `undefined-fp` runs once with CP10 off and once with it on.
#[test]
fn the_undefined_fp_words_run_with_cp10_off_and_on() {
    let file = of("undefined-fp");
    let runs = file.inputs.iter().map(|i| (i.insn.word(), fp(i).cp10));
    let runs: BTreeSet<(u32, u32)> = runs.collect();
    assert_eq!(runs.len(), file.inputs.len());
    let other = |&(w, cp10): &(u32, u32)| (w, 3 - cp10);
    assert!(runs.iter().all(|run| runs.contains(&other(run))));
}

/// A hint of the FPU takes its lists, its test values, and its fixed rows, built at run time as `FP_HINTS` at compile
/// time.
#[test]
fn a_hint_takes_its_fp_parts() {
    static ROWS: [Fixed; 1] = [Fixed::new("row", 0xEC90_0A00)];
    let row = Fixed::new("row", 0xEC90_0A00).new_context().off();
    let row = row.flushing().in_it(true).singles(&[(1, 7)]);
    assert_eq!((row.name, row.word, row.modes), ("row", 0xEC90_0A00, FZ));
    assert_eq!((row.cp10, row.fpca, row.executes), (0, 0, Some(true)));
    assert_eq!(row.singles, [(1, 7)]);
    let empty = Fixed::new("empty-context", 0xEC90_0B00).new_context();
    let hint = &FP_HINTS[0];
    assert_eq!(
        (hint.fixed[0].name, hint.fixed[0].fpca),
        (empty.name, empty.fpca)
    );
    let hint = hints::h("X", "T9")
        .singles(INTEGERS)
        .more("imm8", &[2])
        .fixed(&ROWS);
    assert_eq!((hint.fixed.len(), hint.more_of("imm8").count()), (1, 1));
    let first = |singles: Singles| singles.map(|list| list[0].value);
    assert_eq!(first(hint.singles), first(INTEGERS));
}

/// The lists and the words built at run time are those of the constants.
#[test]
fn the_numbers_have_the_nans_of_their_operand() {
    let numbers = numbers(0x7FC1_2345, 0xFF81_2345);
    let of = |l: &Listed| (l.value, l.fault);
    assert!(numbers.iter().map(of).eq(NUMBERS[0].iter().map(of)));
    assert_eq!(of(&v(7, "seven")), (7, "seven"));
    // VCVT.F32.S16 S0, S0 of 16 bits less 17: `imm4:i` 17.
    assert_eq!(halfword_conversion(0xEEBA, 17), 0xEEBA_0A68);
}

/// The names of the levels of the FP state's columns.
#[test]
fn each_fp_column_names_its_levels() {
    let name = |plan: &Plan, column, l| {
        let c = plan.columns.iter().position(|&c| c == column);
        plan.level_name(c.expect("the plan has the column"), l)
    };
    let vadd = plan("VADD", "T2");
    assert_eq!(name(&vadd, Column::Single("Vn"), 0), "Vn:3f800000");
    assert_eq!(name(&vadd, Column::FpMode, 10), "modea");
    assert_eq!(name(&vadd, Column::Fpca, 1), "context1");
    assert_eq!(name(&vadd, Column::Cp10, 2), "cp2");
    assert_eq!(name(&plan("VMRS", "T1"), Column::Fpscr, 9), "fpscr9");
}
