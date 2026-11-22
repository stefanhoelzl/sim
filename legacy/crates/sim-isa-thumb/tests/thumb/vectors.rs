//! L1 vectors (tests/vectors/README.md) through decoder -> IR -> evaluator: every stored vector of
//! `thumb/*.json`, and the QEMU outcome of every disagreement record (QEMU 11 is the reference; the records
//! document Unicorn bugs). The format, the loader and the comparison are `sim-l1-format`, shared with the JIT
//! test of `sim-harness`.

use crate::cpu::{Cpu, Outcome, step};
use sim_l1_format::replay::{self, Actual, Case};
use sim_l1_format::state::FpState;

/// Runs one case; returns a description of the first mismatch.
fn check(case: &Case) -> Result<(), String> {
    let mut cpu = Cpu::new(case.initial.regs, case.initial.xpsr);
    for (addr, data) in case.memory() {
        cpu.write_bytes(addr, &data);
    }
    cpu.excl = case.initial.exclusive.is_some();
    if let Some(fp) = &case.initial.fp {
        (cpu.s, cpu.fpscr) = (fp.s, fp.fpscr);
    }
    let context = case.context();
    (cpu.cpacr, cpu.fpdscr, cpu.fpca) = (context.cpacr, context.fpdscr, context.control_fpca);
    // MSP is the active stack; the core sets the configuration bit at the first non-zero limit write.
    (cpu.splim, cpu.stack_limits) = (context.msplim, context.msplim != 0);
    match step(&mut cpu) {
        Outcome::Completed => case.check(&Actual::Completed {
            regs: cpu.regs,
            xpsr: cpu.xpsr(),
            fp: &FpState {
                s: cpu.s,
                fpscr: cpu.fpscr,
            },
            byte: &|a| cpu.byte(a),
        }),
        Outcome::Exception(trap) => case.check(&Actual::Exception(trap.kind())),
        Outcome::Wait => case.check(&Actual::Exception("wait")),
    }
}

fn report(cases: &[Case]) {
    let failures: Vec<String> = replay::parallel_map(cases, |c| {
        check(c).err().map(|e| format!("{}: {e}", c.name))
    })
    .into_iter()
    .flatten()
    .collect();
    for f in failures.iter().take(20) {
        eprintln!("{f}");
    }
    assert!(
        failures.is_empty(),
        "{} of {} vectors failed",
        failures.len(),
        cases.len()
    );
}

#[test]
fn all_l1_vectors_pass() {
    let cases = replay::load(&replay::vectors_root()).expect("vectors load");
    assert!(
        cases.vectors.len() >= 4800,
        "only {} vectors found",
        cases.vectors.len()
    );
    report(&cases.vectors);
}

#[test]
fn disagreements_follow_qemu() {
    let cases = replay::load(&replay::vectors_root()).expect("vectors load");
    assert!(cases.disagreements.len() >= 25);
    report(&cases.disagreements);
}
