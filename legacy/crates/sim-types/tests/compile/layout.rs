//! Compile-time rule (human 2026-11-03, Layout-panic): `state_layout!` builds a layout over static slots as a
//! constant of its state type, and an invalid layout, or one the state type does not hold, is a compile error.
//! Expected compiler output lives in `tests/compile/layout/*.stderr`; regenerate after an intended change with
//! `TRYBUILD=overwrite`.

#[test]
fn layout_panic_invalid_layout_does_not_compile() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/layout/pass_*.rs");
    t.compile_fail("tests/compile/layout/fail_*.rs");
}
