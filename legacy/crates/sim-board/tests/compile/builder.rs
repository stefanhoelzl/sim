//! `CortexM33`'s builder is a typestate builder: `build()` exists only once the interrupt lines, the priority bits,
//! and the boot address are set (model.md "Building a description"), so a builder without one of them doesn't
//! compile. Expected compiler output lives in `tests/compile/builder/*.stderr`; regenerate after an intended change
//! with `TRYBUILD=overwrite`.

#[test]
fn builder() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/builder/pass_*.rs");
    t.compile_fail("tests/compile/builder/fail_*.rs");
}
