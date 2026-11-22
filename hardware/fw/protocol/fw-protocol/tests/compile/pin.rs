//! Compile-time rule (`Pin::new`): a named pin of 0 to 47 builds, and 48 fails the build. Expected compiler output lives
//! in `tests/compile/pin/*.stderr`; regenerate after an intended change with `TRYBUILD=overwrite`.

#[test]
fn pin() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/pin/pass_*.rs");
    t.compile_fail("tests/compile/pin/fail_*.rs");
}
