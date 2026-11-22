//! Compile-time rules of `#[model]` and its derives in a real crate (trybuild, model.md "What doesn't compile").
//! Expected compiler output lives in `tests/compile/module/*.stderr`; regenerate after an intended change with
//! `TRYBUILD=overwrite`.

#[test]
fn module() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/module/pass_*.rs");
    t.compile_fail("tests/compile/module/fail_*.rs");
}
