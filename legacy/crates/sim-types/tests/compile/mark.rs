//! Compile-time rule: an operation of the recorder closes once. [`sim_types::track::leave`] consumes the operation's
//! `Mark`, which only `enter` makes and which is neither `Copy` nor `Clone`, so a second close, or one without its
//! operation, is a compile error. Expected compiler output lives in `tests/compile/mark/*.stderr`; regenerate after
//! an intended change with `TRYBUILD=overwrite`.

#[test]
fn an_operation_closes_once() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/mark/pass_*.rs");
    t.compile_fail("tests/compile/mark/fail_*.rs");
}
