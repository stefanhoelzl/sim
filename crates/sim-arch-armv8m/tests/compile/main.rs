//! Compile tests of sim-arch-armv8m (specs/architecture/testing.md "Concepts"): one binary, the test target `compile`,
//! which `cargo test` runs only by name. Expected compiler output lives in `tests/compile/fail/*.stderr`;
//! regenerate after an intended change with `TRYBUILD=overwrite`.

/// `x86!` writes an instruction that changes the host flags only where its receiver is the scope of a flag setter
/// (`set_flags`): elsewhere `add`, `cmp`, `test`, and the rest don't compile.
#[test]
fn compile_rules() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile/fail/*.rs");
}
