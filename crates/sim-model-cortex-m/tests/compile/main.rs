//! Compile tests of the core model (specs/architecture/testing.md "Concepts"): one binary, the test target `compile`,
//! which `cargo test` runs only by name. Expected compiler output lives in `tests/compile/fail/*.stderr`; regenerate
//! after an intended change with `TRYBUILD=overwrite`.

/// The chip's interrupts and lines (specs/architecture/interrupts.md, "Interrupt lines"): a line's number is below the
/// chip's count, a chip with a line names its lines, and a core has at most 480 interrupts. The case that passes makes
/// trybuild build every case: the count's error comes at monomorphization, which `cargo check` doesn't reach.
#[test]
fn compile_rules() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/pass/*.rs");
    t.compile_fail("tests/compile/fail/*.rs");
}
