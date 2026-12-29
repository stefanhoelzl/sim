//! The FP vectors of format 2 beyond a file's own test (specs/planned/floating-point/fp-state.md, "Tests that decide
//! done"): the moves of the files whose arithmetic waits for its feature, by encoding; each vector in the stepping
//! version of its block; and the NOCP vectors on a core without an FPU.

use super::{
    CostClass, Cycles1, Expected, Fpu, Memory, Outcome, Runner, Used, Vector, core_costing, load,
    ran_on, strays, verdict,
};
use sim_arch_armv8m::FpState;

/// The encodings of this feature in `fp_context.json`, a new context at each, with their counts of vectors.
const CONTEXT: [(&str, usize); 5] = [
    ("ctx/VLDR_VSTR_S_T2", 29),
    ("ctx/VMSR_T1", 32),
    ("ctx/VMOV_reg_T2", 36),
    ("ctx/VMRS_T1", 33),
    ("ctx/VMOV_core_T1", 43),
];

/// The vectors of `file` of `encodings`, each with its count of them.
fn vectors(file: &str, encodings: &[(&str, usize)]) -> Vec<Vector> {
    let mut vectors = load(file, None);
    for &(encoding, count) in encodings {
        let found = vectors.iter().filter(|v| v.encoding == encoding).count();
        assert_eq!(found, count, "{encoding}");
    }
    vectors.retain(|v| encodings.iter().any(|&(e, _)| v.encoding == e));
    vectors
}

/// The vectors of this feature's instructions in the files that stay skipped.
fn moves_of_skipped_files() -> Vec<Vector> {
    let mut all = vectors("fp_v8.json", &[("VSEL_T1", 102)]);
    all.extend(vectors("fp_context.json", &CONTEXT));
    all
}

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

/// The files' runs that `run_files!` doesn't write, an eighth of the vectors in each test, so that each keeps the unit
/// tests' limits.
macro_rules! eighths {
    ($($name:ident = $first:literal),+) => {
        $(
            mod $name {
                use super::super::{Variant, divergences, eighth, load};
                use super::{assert_raised_without_an_fpu, moves_of_skipped_files, stepped};

                /// VSEL, and VLDR, VSTR, VMOV, VMRS, and VMSR in a new FP context, whose FPSCR is FPDSCR.
                #[test]
                fn the_moves_of_the_skipped_files_give_their_outcomes() {
                    let vectors = eighth(moves_of_skipped_files(), $first);
                    let failures = divergences(vectors.iter(), Variant::Map);
                    assert_eq!(failures, Vec::<String>::new());
                }

                #[test]
                fn the_moves_of_the_skipped_files_give_their_outcomes_stepping() {
                    let vectors = eighth(moves_of_skipped_files(), $first);
                    assert_eq!(stepped(&vectors), Vec::<String>::new());
                }

                #[test]
                fn the_moves_give_their_outcomes_stepping() {
                    let vectors = eighth(load("fp_move.json", None), $first);
                    assert_eq!(stepped(&vectors), Vec::<String>::new());
                }

                #[test]
                fn the_loads_and_stores_give_their_outcomes_stepping() {
                    let vectors = eighth(load("fp_ldst.json", None), $first);
                    assert_eq!(stepped(&vectors), Vec::<String>::new());
                }

                #[test]
                fn an_fp_word_with_cp10_off_raises_nocp_stepping() {
                    for file in ["fp_nocp.json", "fp_nocp2.json"] {
                        let vectors = eighth(load(file, None), $first);
                        assert_eq!(stepped(&vectors), Vec::<String>::new(), "{file}");
                    }
                }

                #[test]
                fn an_fp_word_without_an_fpu_raises_nocp() {
                    for file in ["fp_nocp.json", "fp_nocp2.json"] {
                        assert_raised_without_an_fpu(&eighth(load(file, None), $first));
                    }
                }
            }
        )+
    };
}

eighths!(
    first = 0,
    second = 1,
    third = 2,
    fourth = 3,
    fifth = 4,
    sixth = 5,
    seventh = 6,
    eighth = 7
);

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
