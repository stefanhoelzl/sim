//! Compile-time rules of the build: a `#[model]` description is a field of a composite, not a
//! machine of its own (`Machine::build` takes a `Component`); `Component` is sealed, so a plain impl doesn't
//! compile; the flattening is no public item. Expected compiler output lives in `tests/compile/build/*.stderr`;
//! regenerate after an intended change with `TRYBUILD=overwrite`.

#[test]
fn build() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/build/pass_*.rs");
    t.compile_fail("tests/compile/build/fail_*.rs");
}
