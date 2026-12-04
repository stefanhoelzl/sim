//! Compile tests of the translator (specs/architecture/testing.md "Concepts"): one binary, classified by the nextest
//! filter `compile`. Expected compiler output lives in `tests/compile/fail/*.stderr`; regenerate after an intended
//! change with `TRYBUILD=overwrite`.

/// A translator of one chip type doesn't run a core of another (specs/planned/memory-access/chip-type.md, "How it
/// works"): its code calls the access of its own chip type alone.
#[test]
fn compile_rules() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile/fail/*.rs");
}
