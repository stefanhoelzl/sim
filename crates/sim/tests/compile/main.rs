//! Compile tests of sim (specs/architecture/testing.md "Concepts"): one binary, classified by the nextest filter
//! `compile`. Expected compiler output lives in `tests/compile/fail/*.stderr`; regenerate after an intended change
//! with `TRYBUILD=overwrite`.

/// A point plus a point and an instant plus a cycle count don't compile. A description (`desc_*`): a missing
/// struct field, a 31-bit pattern, and parameters that differ from the fields don't compile.
#[test]
fn compile_rules() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile/fail/*.rs");
}
