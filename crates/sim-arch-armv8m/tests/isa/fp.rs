//! The FP classes in more ways than each class's own tests in [`super::RUN`] run them, against the board's outcomes: in
//! the stepping version of the block; in each form of the FP operations; and with FPSCR.IXC set, with which the
//! operations take their native paths (specs/planned/floating-point/native-paths.md). Then every input's word on a core
//! without an FPU, the self-test's cases of the board's oracle, and a run whose FP registers aren't the outcome's.

use super::{
    CostClass, Cycles1, Expected, Memory, Outcome, Ran, Runner, Vector, Windows, assert_none,
    core_costing, core_on, divergences_on, eighth, format, halfwords, load, names, parse, ran_on,
    read, strays, verdict,
};
use std::collections::BTreeSet;

use sim::FpForm;
use sim_engine::__private::with_fp_form;

/// The costs of a stepping run: with an exception of 5 cycles, the most expensive exit of an FP instruction's block, a
/// budget of one cycle is below the block's most, so that the run takes its stepping version.
fn stepping(class: CostClass) -> Cycles1 {
    let cycles = if class == CostClass::Exception { 5 } else { 1 };
    Cycles1::new(cycles).expect("a nonzero cost")
}

/// The first difference of each of `vectors` in its block's stepping version.
fn stepped(vectors: &[Vector]) -> Vec<String> {
    let mut runner = Runner::<Windows>::new();
    let mut memory = Memory::default();
    let mut space = None;
    let mut expected = Expected::default();
    let mut failures = Vec::new();
    for v in vectors {
        let before = memory.before(space.take(), v);
        let run = ran_on(&mut runner, core_costing(v, before, stepping));
        let checked = verdict(v, &v.outcome, &run).and_then(|()| strays(expected.of(v), &run));
        failures.extend(checked.err().map(|e| format!("{}: {e}", v.name)));
        space = memory.left(run.memory);
    }
    failures
}

/// Every eighth vector of the FP class `slug` from its vector `first`, 0 to 7.
fn eighth_of(slug: &str, first: usize) -> Vec<Vector> {
    let vectors = eighth(load(slug, None), first);
    assert!(!vectors.is_empty(), "{slug} {first}: no vector");
    vectors
}

/// An eighth of the class in its blocks' stepping versions.
fn steps(slug: &str, first: usize) {
    let failures = stepped(&eighth_of(slug, first));
    assert_none(&failures, slug);
}

/// The first difference of each of `vectors` in the form `form` of the FP operations.
fn divergences_in(form: FpForm, vectors: &[Vector]) -> Vec<String> {
    let mut runner = Runner::<Windows>::new();
    runner.translator = with_fp_form(runner.translator, form);
    let vectors: Vec<&Vector> = vectors.iter().collect();
    divergences_on(&vectors, runner)
}

/// An eighth of the class without FMA and by the soft float alone: the host's own form is that of the class's own tests.
fn in_each_form(slug: &str, first: usize) {
    let vectors = eighth_of(slug, first);
    for form in [FpForm::NoFma, FpForm::Soft] {
        assert_none(&divergences_in(form, &vectors), &format!("{slug} {form:?}"));
    }
}

/// FPSCR.IXC, the cumulative flag of an inexact result [DDI0553 rB.z §D1.2.103 p.1646].
const IXC: u32 = 1 << 4;

/// Those of an eighth of the class that complete, starting with IXC set, give the board's outcome with IXC added, in
/// each form: few inputs have IXC, without which no operation that rounds takes its native path.
///
/// The board's outcome holds, since no operation reads IXC for its result: "This sticky flag records whether a
/// Floating-point inexact exception has been detected since last cleared" [DDI0553 rB.z §D1.2.103 p.1646], and an
/// operation only writes 1 to it, in `FPProcessException` [§E2.1.164 p.1991]. VMRS and VMSR read and write FPSCR whole,
/// so they stay out, and so does a vector that starts without a context, whose new one takes FPSCR from FPDSCR.
fn gives_the_outcome_with_ixc(slug: &str, first: usize) {
    let mut vectors = load(slug, None);
    vectors.retain_mut(|v| {
        let completes = matches!(v.outcome, Outcome::Final(_));
        let (Some(fp), Some(end)) = (&mut v.initial.fp, &mut v.fp) else {
            return false;
        };
        fp.fpscr |= IXC;
        end.fpscr |= IXC;
        completes && fp.fpca == 1
    });
    // Behind the filter, since a row's context is a function of its number.
    let vectors = eighth(vectors, first);
    assert!(!vectors.is_empty(), "{slug} {first}: no vector");
    for form in [FpForm::Fma, FpForm::NoFma, FpForm::Soft] {
        let source = format!("{slug} with IXC, {form:?}");
        assert_none(&divergences_in(form, &vectors), &source);
    }
}

/// The inputs of an eighth of the class that start without a context, which [`gives_the_outcome_with_ixc`] leaves out,
/// give in a context with their modes and IXC in the host's form and without FMA what they give by the soft float.
fn agrees_with_the_soft_float(slug: &str, first: usize) {
    let mut vectors = load(slug, None);
    vectors.retain_mut(|v| {
        let Some(fp) = v.initial.fp.as_mut().filter(|fp| fp.fpca == 0) else {
            return false;
        };
        (fp.fpscr, fp.fpca) = (fp.fpdscr | IXC, 1);
        true
    });
    let vectors = eighth(vectors, first);
    assert!(!vectors.is_empty(), "{slug} {first}: no vector");
    let soft = given_in(FpForm::Soft, &vectors);
    for form in [FpForm::Fma, FpForm::NoFma] {
        for ((v, given), soft) in vectors.iter().zip(given_in(form, &vectors)).zip(&soft) {
            assert_eq!(&given, soft, "{} {form:?}", v.name);
        }
    }
}

/// What a run gives: the core registers and the xPSR, or its exception; and the FP registers.
type Given = (Result<([u32; 16], u32), &'static str>, format::FpEnd);

/// What `vectors`, whose words access no memory, give in the form `form` of the FP operations.
fn given_in(form: FpForm, vectors: &[Vector]) -> Vec<Given> {
    let mut runner = Runner::<Windows>::new();
    runner.translator = with_fp_form(runner.translator, form);
    let (mut memory, mut space) = (Memory::default(), None);
    let runs = vectors.iter().map(|v| {
        let run = ran_on(&mut runner, core_on(v, memory.before(space.take(), v)));
        space = memory.left(run.memory);
        let ran = match run.ran {
            Ran::Final { regs, xpsr, .. } => Ok((regs, xpsr)),
            Ran::Exception(name) => Err(name),
            Ran::Sleeping => Err("sleeping"),
        };
        (ran, run.fp)
    });
    runs.collect()
}

/// Each word of an eighth of the class, in the state of its case but for the masks, raises that on a core without an FPU,
/// and does nothing where its IT block skips it.
fn raises_without_an_fpu(slug: &str, first: usize) {
    let mut runner = Runner::<Windows>::new();
    let (mut memory, mut space) = (Memory::default(), None);
    for mut v in eighth_of(slug, first) {
        (v.initial.special.primask, v.initial.special.faultmask) = (0, 0);
        // No word reads memory here, so each finds the same.
        (v.initial.fp, v.fp, v.pattern) = (None, None, format::DEFAULT_MEMORY);
        let run = ran_on(&mut runner, core_on(&v, memory.before(space.take(), &v)));
        if format::condition_passed(v.initial.xpsr) {
            let outcome = Outcome::Exception(without_an_fpu(&v.insn).to_owned());
            assert_eq!(verdict(&v, &outcome, &run), Ok(()), "{}", v.name);
        } else {
            let end = match &run.ran {
                Ran::Final { regs, .. } => Some(*regs),
                Ran::Exception(_) | Ran::Sleeping => None,
            };
            let mut next = v.initial.regs;
            next[15] += 4;
            assert_eq!(end, Some(next), "{}", v.name);
        }
        space = memory.left(run.memory);
    }
}

/// The classes `slugs`, `count` of them, each once, have an FP header.
fn are_fp_classes(slugs: &[&str], count: usize) {
    let each: BTreeSet<&str> = slugs.iter().copied().collect();
    assert_eq!(each.len(), count);
    for slug in slugs {
        assert!(is_fp(slug), "{slug}");
    }
}

/// The classes in each group.
const COMPUTING: usize = 35;
const MOVING: usize = 11;
const OTHERS: usize = 3;

/// A test per class and eighth, so that each keeps the unit tests' limits: `each_class!(check: groups)` a module `check`
/// with one for each group: of the instructions that compute, which have native paths; of those that only move bits; and
/// of the others, VMRS, VMSR, and the words that don't execute.
macro_rules! each_class {
    ($check:ident: $($group:ident)+) => {
        mod $check {
            $(each_class!(@$group $check);)+
        }
    };
    (@computing $check:ident) => {
        mod computing {
            use crate::fp::$check;

            sim_test_support::test_each!($check; const SLUGS: &[&str] = [
                vadd = "vadd",
                vcmp = "vcmp",
                vcmpe = "vcmpe",
                vcvt_between_floating_point_and_fixed_point = "vcvt-between-floating-point-and-fixed-point",
                vcvt_floating_point_to_integer = "vcvt-floating-point-to-integer",
                vcvt_integer_to_floating_point = "vcvt-integer-to-floating-point",
                vcvta = "vcvta",
                vcvtb = "vcvtb",
                vcvtm = "vcvtm",
                vcvtn = "vcvtn",
                vcvtp = "vcvtp",
                vcvtr = "vcvtr",
                vcvtt = "vcvtt",
                vdiv = "vdiv",
                vfma = "vfma",
                vfms = "vfms",
                vfnma = "vfnma",
                vfnms = "vfnms",
                vmaxnm = "vmaxnm",
                vminnm = "vminnm",
                vmla = "vmla",
                vmls = "vmls",
                vmul = "vmul",
                vnmla = "vnmla",
                vnmls = "vnmls",
                vnmul = "vnmul",
                vrinta = "vrinta",
                vrintm = "vrintm",
                vrintn = "vrintn",
                vrintp = "vrintp",
                vrintr = "vrintr",
                vrintx = "vrintx",
                vrintz = "vrintz",
                vsqrt = "vsqrt",
                vsub = "vsub",
            ]; [first = 0, second = 1, third = 2, fourth = 3, fifth = 4, sixth = 5, seventh = 6, eighth = 7]);

            /// Each class named has the header of an FP class, once.
            #[test]
            fn each_is_an_fp_class() {
                crate::fp::are_fp_classes(SLUGS, crate::fp::COMPUTING);
            }
        }
    };
    (@moving $check:ident) => {
        mod moving {
            use crate::fp::$check;

            sim_test_support::test_each!($check; const SLUGS: &[&str] = [
                vabs = "vabs",
                vldm = "vldm",
                vldr = "vldr",
                vmov_between_general_purpose_register_and_single_precision_register = "vmov-between-general-purpose-register-and-single-precision-register",
                vmov_between_two_general_purpose_registers_and_two_single_precision_registers = "vmov-between-two-general-purpose-registers-and-two-single-precision-registers",
                vmov_immediate = "vmov-immediate",
                vmov_register = "vmov-register",
                vneg = "vneg",
                vsel = "vsel",
                vstm = "vstm",
                vstr = "vstr",
            ]; [first = 0, second = 1, third = 2, fourth = 3, fifth = 4, sixth = 5, seventh = 6, eighth = 7]);

            /// Each class named has the header of an FP class, once.
            #[test]
            fn each_is_an_fp_class() {
                crate::fp::are_fp_classes(SLUGS, crate::fp::MOVING);
            }
        }
    };
    (@others $check:ident) => {
        mod others {
            use crate::fp::$check;

            sim_test_support::test_each!($check; const SLUGS: &[&str] = [
                undefined_fp = "undefined-fp",
                vmrs = "vmrs",
                vmsr = "vmsr",
            ]; [first = 0, second = 1, third = 2, fourth = 3, fifth = 4, sixth = 5, seventh = 6, eighth = 7]);

            /// Each class named has the header of an FP class, once.
            #[test]
            fn each_is_an_fp_class() {
                crate::fp::are_fp_classes(SLUGS, crate::fp::OTHERS);
            }
        }
    };
}

each_class!(steps: computing moving others);
each_class!(in_each_form: computing);
each_class!(gives_the_outcome_with_ixc: computing moving);
each_class!(agrees_with_the_soft_float: computing);
each_class!(raises_without_an_fpu: computing moving others);

/// Whether the inputs of the class `slug` have an FP class's header.
fn is_fp(slug: &str) -> bool {
    let inputs = read("inputs", &format!("{slug}.txt"));
    let header = inputs.lines().next();
    header.is_some_and(|h| h.ends_with(format::ISA_FP))
}

/// The groups of [`each_class!`] are every FP class's.
#[test]
fn every_fp_class_is_in_a_group() {
    let files = names("inputs").into_iter();
    let count = files.filter(|f| is_fp(f.trim_end_matches(".txt"))).count();
    assert_eq!(count, COMPUTING + MOVING + OTHERS);
}

/// The self-test's FP cases with their outcomes.
fn selftest() -> Vec<Vector> {
    let inputs = include_str!("../../../../hardware/fw/host/vectors-oracle/selftest/fp-inputs.txt");
    let expected =
        include_str!("../../../../hardware/fw/host/vectors-oracle/selftest/fp-expected.txt");
    parse("selftest", inputs, expected, |_| true).expect("the self-test parses")
}

/// Sim gives the outcome of each FP case of the self-test.
#[test]
fn sim_gives_the_selftest_s_outcomes() {
    let vectors = selftest();
    let each: Vec<&Vector> = vectors.iter().collect();
    assert_eq!(
        divergences_on(&each, Runner::<Windows>::new()),
        Vec::<String>::new()
    );
    assert_eq!(stepped(&vectors), Vec::<String>::new());
}

/// A run whose S registers, FPSCR, or FPCA aren't the outcome's diverges, by the first one that differs: of VADD, which
/// completes, and of a VMOV that raises NOCP.
#[test]
fn an_fp_register_other_than_the_outcomes_diverges() {
    for id in ["selftest/V 000", "selftest/N 000"] {
        let mut v = selftest().into_iter().find(|v| v.name == id);
        let v = v.as_mut().expect("the case is the self-test's");
        let run = ran_on(
            &mut Runner::<Windows>::new(),
            core_on(v, Memory::default().before(None, v)),
        );
        assert_eq!(verdict(v, &v.outcome, &run), Ok(()), "{id}");
        let was = v.fp.expect("an FP case has FP registers");
        for (name, change) in [
            ("s2", (|fp| fp.s[2] ^= 1) as fn(&mut format::FpEnd)),
            ("s31", |fp| fp.s[31] ^= 1 << 31),
            ("fpscr", |fp| fp.fpscr ^= 1),
            ("fpca", |fp| fp.fpca ^= 1),
        ] {
            let mut other = was;
            change(&mut other);
            v.fp = Some(other);
            let diverged = verdict(v, &v.outcome, &run).expect_err("another FP register diverges");
            assert!(diverged.starts_with(&format!("{name}: ")), "{diverged}");
        }
    }
}

/// What a core without an FPU does with the FP word `insn`: UNDEFINSTR where P, U, D, and W are 0, as the board raises it
/// for every coprocessor (tests/vectors/results/nocp.txt), else NOCP.
fn without_an_fpu(insn: &str) -> &'static str {
    if halfwords(insn)[0] & 0xEFE0 == 0xEC00 {
        "undef_instr"
    } else {
        "no_cp"
    }
}
