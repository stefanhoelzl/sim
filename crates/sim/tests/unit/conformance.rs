//! The conformance suite's reference against each case's expected outcome, worked out by hand from the IR's
//! definitions: a defect the reference shares with an executor fails here. And the units the test ISA translates, so
//! that the cases about unit shapes test the shapes they name.

use sim::Isa;
use sim::conformance::{
    Case, Reference, Step, TestInstruction, TestIsa, TestKey, cases, check_expected,
};
use sim::ir::Instruction;
use sim::time::{CycleAt, Cycles1};

#[test]
fn the_reference_gives_every_case_its_expected_outcome() {
    let failures: Vec<String> = cases()
        .iter()
        .filter_map(|(case, expected)| check_expected(case, expected, Reference).err())
        .map(|m| m.0)
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn every_case_expects_a_run() {
    for (case, expected) in cases() {
        assert!(!expected.runs.is_empty(), "{}", case.name);
    }
}

/// The case of the suite named `name`.
fn named(name: &str) -> Case {
    cases()
        .into_iter()
        .find(|(case, _)| case.name == name)
        .unwrap()
        .0
}

/// The addresses of the instructions of the unit `case` translates at `pc` in `mode`, in unit order.
fn unit_at(case: &Case, pc: u32, mode: u32) -> Vec<u32> {
    let core = case.core().unwrap();
    case.isa
        .translate(&core.address_space, TestKey { pc, mode })
        .unwrap()
        .instructions()
        .iter()
        .map(Instruction::addr)
        .collect()
}

#[test]
fn a_unit_goes_on_after_a_fall_through_and_after_a_jump() {
    assert_eq!(unit_at(&named("a jump loop"), 0, 0), [0, 4]);
    assert_eq!(
        unit_at(&named("Next before a non-adjacent instruction"), 0, 0),
        [0, 12]
    );
}

#[test]
fn a_unit_ends_after_a_goto_and_after_a_mode_set() {
    assert_eq!(unit_at(&named("reads of the pc"), 0, 0), [0, 4, 8]);
    assert_eq!(unit_at(&named("one pc under two keys"), 0, 0), [0]);
    let mode_set = named("a mode set that falls through");
    assert_eq!(unit_at(&mode_set, 0, 0), [0]);
    assert_eq!(unit_at(&mode_set, 4, 1), [4]);
}

#[test]
fn the_steps_after_the_first_transfer_do_not_shape_the_unit() {
    let case = Case {
        name: "a jump after a goto".into(),
        isa: TestIsa {
            table: vec![TestInstruction {
                cost: Cycles1::ONE,
                steps: vec![Step::Const(8), Step::Goto(0), Step::Jump(4)],
            }],
        },
        code: vec![0, 0],
        data: vec![0; 4],
        registers: Vec::new(),
        deadline: CycleAt::new(10),
    };
    assert_eq!(unit_at(&case, 0, 0), [0]);
}
