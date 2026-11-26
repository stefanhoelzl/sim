//! Compile tests of sim (specs/architecture/testing.md "Concepts"): one binary, classified by the nextest filter
//! `compile`. Expected compiler output lives in `tests/compile/fail/*.stderr`; regenerate after an intended change
//! with `TRYBUILD=overwrite`.

/// A point plus a point and an instant plus a cycle count don't compile; a unit takes only its own ISA's slots; a
/// value of the IR can't leave its instruction, and a label can't leave its unit. A description (`desc_*`): a Bool
/// for a Word, a wrong slot type, a missing struct field, a 31-bit pattern, parameters that differ from the fields,
/// an unsupported construct, a field typo, an unknown name, and a write of a `Reg` don't compile.
#[test]
fn compile_rules() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile/fail/*.rs");
}
