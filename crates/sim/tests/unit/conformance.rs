//! The conformance suite's reference against each case's expected outcome, worked out by hand from the IR's
//! definitions: a defect the reference shares with an executor fails here.

use sim::conformance::{Reference, cases, check_expected};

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
