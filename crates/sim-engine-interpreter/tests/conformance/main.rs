//! Unit tests of the interpreter (specs/architecture/testing.md "Concepts"): one binary, counted for coverage. The
//! conformance suite on the interpreter, the suite's own failure reports, and the steady state's allocations.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a broken executor that passes the suite fails its test"
)]

use sim::conformance::{
    Case, DATA_BASE, Step as S, TestInstruction, TestIsa, TestSlot, cases, check, check_case,
    check_expected, every_cycle,
};
use sim::ir::{BinOp, Extend};
use sim::memory::{Align, Width};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, Executor, RunEnd};
use sim_engine_interpreter::Interpreter;

#[test]
fn every_case_of_the_suite_conforms() {
    let failures: Vec<String> = cases()
        .iter()
        .filter_map(|(case, expected)| check_case(case, expected, Interpreter::new).err())
        .map(|m| m.to_string())
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

/// An executor that changes what the interpreter leaves.
struct Broken(
    Interpreter<TestIsa>,
    fn(&mut Core<TestIsa>, RunEnd) -> RunEnd,
);

impl Executor<TestIsa> for Broken {
    fn run(&mut self, core: &mut Core<TestIsa>) -> RunEnd {
        let end = self.0.run(core);
        (self.1)(core, end)
    }
}

fn mismatch(change: fn(&mut Core<TestIsa>, RunEnd) -> RunEnd) -> String {
    let (case, _) = &cases()[0];
    check(case, Broken(Interpreter::new(), change), &[case.deadline])
        .unwrap_err()
        .to_string()
}

#[test]
fn the_suite_reports_a_different_run_end() {
    let m = mismatch(|_, _| RunEnd::Sync);
    assert!(
        m.starts_with("Add on constants (1 slices): run 0: reference Some((Fault"),
        "{m}"
    );
}

#[test]
fn the_suite_reports_a_different_state_word() {
    let m = mismatch(|core, end| {
        core.state[TestSlot::R3] = 1;
        end
    });
    assert_eq!(
        m,
        "Add on constants (1 slices): state word (0: the pc) 5: reference Some(0), executor Some(1)"
    );
}

#[test]
fn the_suite_reports_a_different_byte() {
    let m = mismatch(|core, end| {
        core.address_space
            .write(DATA_BASE + 1, Width::W8, 0, Align::Any)
            .unwrap();
        end
    });
    assert!(
        m.starts_with(
            "Add on constants (1 slices): byte of the region at 0xffff0000 1: reference Some("
        ),
        "{m}"
    );
}

#[test]
fn the_suite_reports_a_case_that_does_not_fit_the_address_space() {
    let mut case = cases()[0].0.clone();
    case.data = vec![0; 0x1_0001];
    let m = check(&case, Interpreter::new(), &[case.deadline])
        .unwrap_err()
        .to_string();
    assert_eq!(
        m,
        "Add on constants: the region at 0xffff0000 ends past the address space"
    );
}

/// A loop over two units, with loads, stores, and charges: once every unit is translated, a run allocates nothing.
#[test]
fn the_steady_state_allocates_nothing() {
    let one = Cycles1::ONE;
    let table = vec![
        TestInstruction {
            cost: one,
            steps: vec![
                S::Get(TestSlot::R0),
                S::Const(1),
                S::Binary(BinOp::Add, 0, 1),
                S::Set(TestSlot::R0, 2),
                S::Const(DATA_BASE),
                S::Store(3, 2, Width::W32, Align::Natural),
                S::Load(3, Width::W16, Extend::Sign, Align::Natural),
                S::Charge(1),
                S::Const(8),
                S::Goto(5),
            ],
        },
        TestInstruction {
            cost: one,
            steps: vec![],
        },
        TestInstruction {
            cost: one,
            steps: vec![S::Const(1), S::BranchTo(0, 0)],
        },
    ];
    let case = Case {
        name: "steady state".into(),
        isa: TestIsa { table },
        code: vec![0, 1, 2],
        data: vec![0; 4],
        registers: Vec::new(),
        deadline: CycleAt::new(100),
    };
    let mut core = case.core().unwrap();
    let mut interpreter = Interpreter::new();
    assert_eq!(interpreter.run(&mut core), RunEnd::BudgetSpent);
    core.budget.set_deadline(CycleAt::new(100_000));
    let mut end = None;
    let info = allocation_counter::measure(|| end = Some(interpreter.run(&mut core)));
    assert_eq!(end, Some(RunEnd::BudgetSpent));
    assert!(core.state[TestSlot::R0] > 10_000);
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_default_interpreter_has_no_translations() {
    let (case, _) = &cases()[0];
    assert_eq!(
        check(case, Interpreter::default(), &[case.deadline]),
        Ok(())
    );
}

#[test]
fn the_expected_outcome_reports_a_case_that_does_not_fit_the_address_space() {
    let (case, expected) = &cases()[0];
    let mut case = case.clone();
    case.data = vec![0; 0x1_0001];
    let m = check_expected(&case, expected, Interpreter::new())
        .unwrap_err()
        .to_string();
    assert_eq!(
        m,
        "Add on constants: the region at 0xffff0000 ends past the address space"
    );
}

#[test]
fn the_suite_reports_a_divergence_from_the_expected_outcome() {
    let (case, expected) = &cases()[0];
    let mut wrong = expected.clone();
    wrong.pc += 4;
    let m = check_expected(case, &wrong, Interpreter::new())
        .unwrap_err()
        .to_string();
    assert_eq!(
        m,
        "Add on constants, expected: pc 0: reference Some(14), executor Some(10)"
    );
}

#[test]
fn check_case_reports_a_broken_executor() {
    let (case, expected) = &cases()[0];
    let m = check_case(case, expected, || {
        Broken(Interpreter::new(), |core, end| {
            core.state[TestSlot::R3] = 1;
            end
        })
    })
    .unwrap_err()
    .to_string();
    assert_eq!(
        m,
        "Add on constants (1 slices): state word (0: the pc) 5: reference Some(0), executor Some(1)"
    );
}

#[test]
fn every_cycle_splits_the_run_at_each_cycle() {
    let mut case = cases()[0].0.clone();
    case.deadline = CycleAt::new(3);
    assert_eq!(every_cycle(&case), [1, 2, 3].map(CycleAt::new));
}

/// "Add on constants" ends with a fault in one run; split at every cycle, its first runs spend their budget.
#[test]
fn check_case_reports_an_executor_that_diverges_only_in_a_split_run() {
    let (case, expected) = &cases()[0];
    let new_executor = || {
        Broken(Interpreter::new(), |core, end| {
            if end == RunEnd::BudgetSpent {
                core.state[TestSlot::R3] = 1;
            }
            end
        })
    };
    assert_eq!(check(case, new_executor(), &[case.deadline]), Ok(()));
    let m = check_case(case, expected, new_executor)
        .unwrap_err()
        .to_string();
    assert_eq!(
        m,
        "Add on constants (1000 slices): state word (0: the pc) 5: reference Some(0), executor Some(1)"
    );
}

#[test]
fn the_expected_outcome_reports_a_run_it_lacks() {
    let (case, expected) = cases()
        .into_iter()
        .find(|(case, _)| case.name == "sync with budget left")
        .unwrap();
    let mut short = expected.clone();
    short.runs.pop();
    let m = check_expected(&case, &short, Interpreter::new())
        .unwrap_err()
        .to_string();
    assert!(
        m.starts_with(
            "sync with budget left, expected: run 12: reference None, executor Some((BudgetSpent"
        ),
        "{m}"
    );
}

/// The first result word of "Add on constants", at the start of the zeroed half of the data.
const OUT: u32 = DATA_BASE + 0x400;

#[test]
fn the_expected_outcome_reports_a_wrong_result_word() {
    let (case, expected) = &cases()[0];
    let broken = Broken(Interpreter::new(), |core, end| {
        core.address_space
            .write(OUT, Width::W32, 4, Align::Natural)
            .unwrap();
        end
    });
    let m = check_expected(case, expected, broken)
        .unwrap_err()
        .to_string();
    assert_eq!(
        m,
        "Add on constants, expected: memory word 0: reference Some((ffff0400, Some(3))), executor Some((ffff0400, Some(4)))"
    );
}
