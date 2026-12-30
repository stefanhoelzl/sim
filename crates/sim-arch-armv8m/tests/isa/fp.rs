//! The FP vectors of format 2 beyond a file's own test (specs/planned/floating-point/soft-float.md, "Tests that decide
//! done"): each vector in the stepping version of its block, and the NOCP vectors on a core without an FPU.

use super::{
    CostClass, Cycles1, Expected, Fpu, Memory, Outcome, Runner, Used, Vector, core_costing,
    divergences_on, eighth, json, load, ran_on, strays, verdict,
};
use sim::FpForm;
use sim_arch_armv8m::FpState;
use sim_engine::__private::with_fp_form;

/// The costs of a stepping run: with an exception of 5 cycles, the most expensive exit of an FP instruction's block, a
/// budget of one cycle is below the block's most, so that the run takes its stepping version.
fn stepping(class: CostClass) -> Cycles1 {
    let cycles = if class == CostClass::Exception { 5 } else { 1 };
    Cycles1::new(cycles).expect("a nonzero cost")
}

/// The first difference of each of `vectors` in its block's stepping version.
fn stepped(vectors: &[Vector]) -> Vec<String> {
    let mut runner = Runner::<Used>::new();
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

/// Runs `vectors`, whose words raise NOCP, on a core without an FPU.
fn assert_raised_without_an_fpu(vectors: &[Vector]) {
    let mut runner = Runner::<Used>::new();
    for v in vectors {
        let mut core = core_costing(v, Memory::default().before(None, v), stepping);
        core.arch_mut().state_mut().fp = FpState::new(Fpu::NONE);
        let run = ran_on(&mut runner, core);
        assert_eq!(verdict(v, &v.outcome, &run), Ok(()), "{}", v.name);
    }
}

/// Every eighth vector of `file` from its vector `first`, 0 to 7, in its block's stepping version.
fn step_eighth(file: &str, first: usize) {
    let vectors = eighth(load(file, None), first);
    assert!(!vectors.is_empty(), "{file} {first}: no vector");
    assert_eq!(stepped(&vectors), Vec::<String>::new(), "{file}");
}

/// The files in eighths, so that each test keeps the unit tests' limits.
mod stepping_version {
    use super::step_eighth;

    sim_test_support::test_each!(step_eighth; const FILES: &[&str] = [
        fp_arith = "fp_arith.json",
        fp_cmp = "fp_cmp.json",
        fp_context = "fp_context.json",
        fp_cvt = "fp_cvt.json",
        fp_cvt_dir = "fp_cvt_dir.json",
        fp_cvt_fixed = "fp_cvt_fixed.json",
        fp_cvt_half = "fp_cvt_half.json",
        fp_ldst = "fp_ldst.json",
        fp_mac = "fp_mac.json",
        fp_move = "fp_move.json",
        fp_nocp = "fp_nocp.json",
        fp_nocp2 = "fp_nocp2.json",
        fp_rint = "fp_rint.json",
        fp_sqrt = "fp_sqrt.json",
        fp_v8 = "fp_v8.json",
    ]; [first = 0, second = 1, third = 2, fourth = 3, fifth = 4, sixth = 5, seventh = 6, eighth = 7]);

    /// Every JSON file, all of them FP files, runs in the stepping version too.
    #[test]
    fn every_json_file_steps() {
        let run: Vec<&str> = super::super::RUN
            .iter()
            .map(|&(file, _)| file)
            .filter(|file| super::json(file))
            .collect();
        assert_eq!(FILES, run);
    }
}

/// Every eighth vector of `file` from its vector `first`, 0 to 7, in the form `form` of the FP operations: the host's
/// own form is that of the files' own tests.
fn eighth_in(form: FpForm, file: &str, first: usize) {
    let vectors = eighth(load(file, None), first);
    let mut runner = Runner::<Used>::new();
    runner.translator = with_fp_form(runner.translator, form);
    let vectors: Vec<&Vector> = vectors.iter().collect();
    let failures = divergences_on(&vectors, runner);
    assert_eq!(failures, Vec::<String>::new(), "{file} {form:?}");
}

/// The files of the instructions that compute, in eighths, in the form of `$form`.
macro_rules! in_form {
    ($name:ident, $form:expr) => {
        mod $name {
            fn check(file: &str, first: usize) {
                super::eighth_in($form, file, first);
            }

            sim_test_support::test_each!(check; [
                fp_arith = "fp_arith.json",
                fp_cmp = "fp_cmp.json",
                fp_cvt = "fp_cvt.json",
                fp_cvt_dir = "fp_cvt_dir.json",
                fp_cvt_fixed = "fp_cvt_fixed.json",
                fp_cvt_half = "fp_cvt_half.json",
                fp_mac = "fp_mac.json",
                fp_rint = "fp_rint.json",
                fp_sqrt = "fp_sqrt.json",
                fp_v8 = "fp_v8.json",
            ]; [first = 0, second = 1, third = 2, fourth = 3, fifth = 4, sixth = 5, seventh = 6, eighth = 7]);
        }
    };
}

// Without FMA, and by the soft float alone (specs/planned/floating-point/native-paths.md, "Tests that decide done").
in_form!(without_fma, sim::FpForm::NoFma);
in_form!(by_the_soft_float, sim::FpForm::Soft);

/// Every eighth vector that raises NOCP, from the one at `first`, on a core without an FPU.
fn without_an_fpu(first: usize) {
    for file in ["fp_nocp.json", "fp_nocp2.json"] {
        assert_raised_without_an_fpu(&eighth(load(file, None), first));
    }
}

mod raises_nocp_without_an_fpu {
    use super::without_an_fpu;

    sim_test_support::test_each!(without_an_fpu; [first = 0, second = 1, third = 2, fourth = 3, fifth = 4, sixth = 5, seventh = 6, eighth = 7]);
}

/// A run whose S registers or FPSCR differ from the outcome's diverges.
#[test]
fn an_s_register_other_than_the_outcomes_diverges() {
    let mut vectors = load("fp_move.json", None);
    let v = &mut vectors[0];
    let run = ran_on(
        &mut Runner::<Used>::new(),
        core_costing(v, Memory::default().before(None, v), stepping),
    );
    let Outcome::Final(end) = &mut v.outcome else {
        panic!("a completion")
    };
    let fp = end.fp.as_mut().expect("an FP vector has FP registers");
    fp.s[31] ^= 1;
    let diverged = verdict(v, &v.outcome, &run).expect_err("another S31 diverges");
    assert!(diverged.starts_with("FP registers: "), "{diverged}");
}
