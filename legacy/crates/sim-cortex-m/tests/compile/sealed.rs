//! The guest's mask registers are sealed: only the core's writer, which writes the core's copy with them, reaches
//! them. Expected compiler output lives in `tests/compile/sealed/*.stderr`; regenerate after an intended change with
//! `TRYBUILD=overwrite`.

#[test]
fn sealed() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile/sealed/fail_*.rs");
}
