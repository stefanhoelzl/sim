//! The files of an FP class (tests/vectors/README.md): an input, a result, and an outcome with FP registers read and
//! written back, their hashes, the route of an FP load or store near SP, and the default FP state.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::ToString;

use super::*;
use crate::fp::fp_markers;
use crate::{FP_DEFAULT, FP_MARKERS, Mode, layout};

/// Three inputs: VADD.F32 s2, s0, s1 with its operands and `RMode`; the same with a new context and CP10 on for
/// privileged code alone; and VPUSH {s16-s31}, whose words lie under SP.
const INPUTS: &str = "\
I|VADD|armv8m.main+dsp+fp
enc=T2,i=000,insn=ee30 1a20,r15=20008000,xpsr=1000000,mem=s,s0=3f800000,s1=7fc00001,fpscr=f0c00010
enc=T2,i=001,insn=ee30 1a20,r15=20008000,xpsr=1000000,primask=1,mem=s,mon=20019a58:4,fpdscr=2000000,cp10=1,fpca=0
enc=T2,i=002,insn=ed2d 8a10,r15=20008000,xpsr=1000000,mem=s
";

fn inputs() -> InputFile {
    InputFile::parse(INPUTS).expect("the inputs parse")
}

/// Their results: a completion that changes S2 and FPSCR; an exception behind a new context, and its masked run; and a
/// completion with writes and a changed FP register, then a lockup.
fn results(i: &InputFile) -> String {
    let hashes = i.inputs.iter().map(|i| i.hash().expect("the input hashes"));
    let hashes: Vec<String> = hashes.map(|h| format!("{h:016x}")).collect();
    format!(
        "R|VADD|stm32u575\n\
         T2 000|{}|s2=7fc00001 fpscr=f0c00011|-\n\
         T2 001|{}|!undef_instr s31=5 fpscr=2000000 fpca=1|!lockup\n\
         T2 002|{}|r0=1 w=20018001:aa s0=0|-\n",
        hashes[0], hashes[1], hashes[2]
    )
}

/// An FP class's files are read and written back byte for byte, and an input's keys set its FP state.
#[test]
fn an_fp_class_s_files_are_read_and_written_back() {
    let i = inputs();
    assert_eq!(i.to_text().expect("the file renders"), INPUTS);
    let fp = |n: usize| i.inputs[n].state.fp.expect("an FP state");
    assert_eq!((fp(0).s[0], fp(0).s[1]), (0x3F80_0000, 0x7FC0_0001));
    assert_eq!(fp(0).s[2..], FP_MARKERS[2..]);
    assert_eq!((fp(0).fpscr, fp(0).cp10, fp(0).fpca), (0xF0C0_0010, 3, 1));
    let second = (fp(1).fpdscr, fp(1).cp10, fp(1).fpca);
    assert_eq!(second, (0x0200_0000, 1, 0));
    assert_eq!(fp(2), FP_DEFAULT);
    let text = results(&i);
    let r = ResultFile::parse(&text, &i).expect("the results parse");
    assert_eq!(r.to_text(&i).expect("the file renders"), text);
    let expected = "\
E|VADD|stm32u575
T2 000|0 0|s2=7fc00001 fpscr=f0c00011
T2 001|0 0|!undef_instr s31=5 fpscr=2000000 fpca=1
T2 002|0 0|
";
    let e = ExpectedFile::parse(expected, &i).expect("the expected file parses");
    assert_eq!(e.to_text(&i).expect("the file renders"), expected);
}

/// An outcome holds the FP registers after the run: those it names changed, the others the input's; of an exception too,
/// but of a lockup none.
#[test]
fn an_outcome_names_the_fp_registers_that_changed() {
    let i = inputs();
    let r = ResultFile::parse(&results(&i), &i).expect("the results parse");
    let Outcome::Final(end) = &r.results[0].plain else {
        panic!("{:?}", r.results[0].plain)
    };
    let mut after = FpEnd::from(i.inputs[0].state.fp.expect("an FP state"));
    (after.s[2], after.fpscr) = (0x7FC0_0001, 0xF0C0_0011);
    assert_eq!(end.fp, Some(after));
    let mut after = FpEnd::from(i.inputs[1].state.fp.expect("an FP state"));
    (after.s[31], after.fpscr, after.fpca) = (5, 0x0200_0000, 1);
    let raised = Outcome::FpException(Exception::UndefInstr, Box::new(after));
    assert_eq!(r.results[1].plain, raised);
    assert_eq!(raised.exception(), Some(&Exception::UndefInstr));
    let lockup = Outcome::Exception(Exception::Lockup);
    assert_eq!(r.results[1].masked, Some(lockup.clone()));
    assert_eq!(lockup.exception(), Some(&Exception::Lockup));
    assert_eq!(r.results[0].plain.exception(), None);
}

/// An integer input's hash is that of its line without an FP key, whatever the FP default. An FP input's holds each FP
/// key, its default too: a changed default changes it.
#[test]
fn an_fp_default_is_in_an_fp_input_s_hash_alone() {
    let text =
        "I|ADD (immediate)|armv8m.main+dsp\nenc=T1,i=000,insn=1c00,r15=20008000,xpsr=1000000\n";
    let integer = InputFile::parse(text).expect("the inputs parse").inputs[0].clone();
    let line = super::line::full_line(&integer).expect("the line renders");
    assert!(line.ends_with(",mem=w0,mon="), "{line}");
    let fp = inputs().inputs[2].clone();
    let line = super::line::full_line(&fp).expect("the line renders");
    assert!(line.contains(",mon=,s0="), "{line}");
    assert!(line.ends_with(",fpscr=0,fpdscr=0,cp10=3,fpca=1"), "{line}");
    let hash = |i: &Input| i.hash().expect("the input hashes");
    for change in [
        |fp: &mut Fp| fp.s[31] ^= 1,
        |fp: &mut Fp| fp.fpscr = 1,
        |fp: &mut Fp| fp.fpdscr = 1 << 22,
        |fp: &mut Fp| fp.cp10 = 1,
        |fp: &mut Fp| fp.fpca = 0,
    ] {
        let mut other = fp.clone();
        change(other.state.fp.as_mut().expect("an FP state"));
        assert_ne!(hash(&other), hash(&fp));
    }
}

/// A line with a value that its FP register doesn't hold, a register that isn't one, or a key out of order isn't an
/// input, nor is an integer class's line with an FP key; an outcome that names an FP register twice, or one of another
/// name, or registers after a lockup, isn't one; a file mixes no cases with an FP state and without.
#[test]
fn a_malformed_fp_line_is_an_error() {
    let head = "enc=T2,i=000,insn=ee30 1a20,r15=20008000,xpsr=1000000";
    for bad in [
        "fpscr=100",
        "fpdscr=1",
        "cp10=2",
        "fpca=2",
        "s32=0",
        "s1=0,s0=0",
        "fpca=0,cp10=0",
        "s01=0",
        "s0=x",
    ] {
        let text = format!("I|VADD|armv8m.main+dsp+fp\n{head},{bad}\n");
        assert!(InputFile::parse(&text).is_err(), "{bad}");
    }
    // Of two wrong values the first in the line's order is named.
    let text = format!("I|VADD|armv8m.main+dsp+fp\n{head},fpscr=100,fpca=2\n");
    let error = InputFile::parse(&text).expect_err("two wrong values");
    assert!(error.to_string().contains("fpscr 100"), "{error}");
    assert!(InputFile::parse(&format!("I|VADD|armv8m.main+dsp\n{head},s0=0\n")).is_err());
    assert!(InputFile::parse(&format!("I|VADD|armv8m.main+fp\n{head}\n")).is_err());
    let i = inputs();
    for bad in [
        "s0=1 s0=2",
        "!undef_instr s0=1 s0=2",
        "!undef_instr s32=0",
        "!undef_instr r0=1",
        "!undef_instr s0",
        "!undef_instr s0=x",
        "!lockup s0=1",
        "!nothing",
    ] {
        let text = format!("E|VADD|stm32u575\nT2 000|0 0|{bad}\nT2 001|0 0|\nT2 002|0 0|\n");
        assert!(ExpectedFile::parse(&text, &i).is_err(), "{bad}");
    }
    let mut mixed = i;
    mixed.inputs[0].state.fp = None;
    let err = mixed.to_text().expect_err("a mixed file");
    assert_eq!(err.to_string(), "2 of 3 inputs with an FP state");
}

/// An outcome with FP registers of a case without an FP state, or without them of a case with one, isn't written.
#[test]
fn an_outcome_s_fp_registers_are_its_case_s() {
    let i = inputs();
    let unchanged = ExpectedFile::parse(
        "E|VADD|stm32u575\nT2 000|0 0|\nT2 001|0 0|\nT2 002|0 0|\n",
        &i,
    )
    .expect("the expected file parses");
    let fp = FpEnd::from(FP_DEFAULT);
    let mut without = i.clone();
    without.inputs.iter_mut().for_each(|i| i.state.fp = None);
    let raised = |e| Outcome::FpException(e, Box::new(fp));
    let other = || Exception::Other(String::from("x"));
    let write = |inputs: &InputFile, outcome: Outcome| {
        let mut e = unchanged.clone();
        e.lines[1].outcome = outcome.clone();
        e.lines[0].outcome = Outcome::Exception(Exception::Lockup);
        e.lines[2].outcome = Outcome::Exception(Exception::Lockup);
        e.to_text(inputs).map(|_| ())
    };
    let completed = unchanged.lines[1].outcome.clone();
    let mut bare = completed.clone();
    if let Outcome::Final(end) = &mut bare {
        end.fp = None;
    }
    for (inputs, outcome, writes) in [
        (&i, completed.clone(), true),
        (&i, raised(Exception::NoCp), true),
        (&i, bare.clone(), false),
        (&i, Outcome::Exception(Exception::NoCp), false),
        (&i, raised(other()), false),
        (&without, bare, true),
        (&without, Outcome::Exception(other()), true),
        (&without, completed, false),
        (&without, raised(Exception::NoCp), false),
    ] {
        let expected = if writes { Ok(()) } else { Err(FormatError::Fp) };
        assert_eq!(write(inputs, outcome.clone()), expected, "{outcome:?}");
    }
}

/// An FP load or store whose base is SP or in the stack window goes to the debugger, whose careful path reads the bytes
/// of a frame with an FP context; one of another base, a literal, and an FP instruction without an access don't, nor
/// does a coprocessor's word of an integer class.
#[test]
fn an_fp_access_near_sp_goes_to_the_debugger() {
    let i = inputs();
    assert_eq!(
        (route(&i.inputs[0]), route(&i.inputs[2])),
        (Mode::Monitor, Mode::Halting)
    );
    let with = |insn: &str, r0: u32| {
        let mut input = i.inputs[0].clone();
        input.insn = insn.parse().expect("an instruction");
        input.state.regs[0] = r0;
        input
    };
    let stack = layout::STACK + 0x100;
    for (insn, r0, near) in [
        ("ed90 0a00", layout::DATA, false),
        ("ed90 0a00", stack, true),
        ("ec90 0a02", stack, true),
        ("ed9f 0a00", stack, false),
        ("ee10 0a10", stack, false),
    ] {
        assert_eq!(near_sp(&with(insn, r0)), near, "{insn} {r0:x}");
    }
    let mut integer = with("ed90 0a00", stack);
    integer.state.fp = None;
    assert!(!near_sp(&integer));
    assert_eq!((frame_bytes(false), frame_bytes(true)), (0x24, 0x6C));
}

/// The bytes of the S registers' default values go on by the rule of the core registers' markers, so that no two bytes of
/// all are equal, and none is one a store finds in memory.
#[test]
fn no_two_bytes_of_all_the_markers_are_equal() {
    let edge = |b: u8| matches!(b, 0 | 1 | 0x7F | 0x80 | 0xFF) || b & 0xF == 6;
    let steps = (0..=255u8).map(|n| 5u8.wrapping_add(n.wrapping_mul(53)));
    let ruled: Vec<u8> = steps.filter(|b| !edge(*b)).take(4 * 47).collect();
    // Built at run time too, as the constant at compile time.
    assert_eq!(fp_markers(), FP_MARKERS);
    let all = MARKERS.iter().chain(&FP_MARKERS);
    let bytes: Vec<u8> = all.flat_map(|m| m.to_le_bytes()).collect();
    assert_eq!(bytes, ruled);
    assert_eq!(bytes.iter().collect::<BTreeSet<_>>().len(), 4 * 47);
}
