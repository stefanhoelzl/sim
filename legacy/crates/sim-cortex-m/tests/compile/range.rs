//! `IrqLines`, `PriorityBits`, and `VectorTable` are valid by construction: `of::<N>()` checks its literal at
//! compile time, so a value outside the M33's range doesn't compile. Expected compiler output lives in
//! `tests/compile/range/*.stderr`; regenerate after an intended change with `TRYBUILD=overwrite`.

#[test]
fn range() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/range/pass_*.rs");
    t.compile_fail("tests/compile/range/fail_*.rs");
}
