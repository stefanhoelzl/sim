//! Compile tests of sim (specs/architecture/testing.md "Concepts"): one binary, the test target `compile`, which
//! `cargo test` runs only by name. Expected compiler output lives in `tests/compile/fail/*.stderr`; regenerate after
//! an intended change with `TRYBUILD=overwrite`.

/// A point plus a point and an instant plus a cycle count don't compile. A description (`desc_*`): a missing
/// struct field, a 31-bit pattern, and parameters that differ from the fields don't compile. The encoder's forms that
/// change the host flags (`enc_*`) don't compile outside a scope that may change them.
#[test]
fn compile_rules() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile/fail/*.rs");
}
