//! Compile-time rule (README "Invariants not enforced by types", `fw-serial-ascii`): only `SerialNumber`'s own
//! constructor writes its digits, so no code outside `fw-core` makes a `SerialNumber` of other bytes. Expected compiler
//! output lives in `tests/compile/serial/*.stderr`; regenerate after an intended change with `TRYBUILD=overwrite`.

#[test]
fn serial() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/serial/pass_*.rs");
    t.compile_fail("tests/compile/serial/fail_*.rs");
}
