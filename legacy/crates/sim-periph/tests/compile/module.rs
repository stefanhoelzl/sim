//! Compile-time rules on `#[model]` elements (path elements written as `#[model]`s until the element traits move):
//! - `through` (memory-access.md "Limits"): the front of a segment has no Timing and no Reconcile element (the
//!   machine has no bus delays and no per-master stacks yet). The check is a post-monomorphization error, so it
//!   needs `cargo build`: trybuild builds (not only checks) when the cases include a pass case.
//! - the trait probe of `#[derive(Element)]` (memory-access.md "The element derive") on a `#[model]` module's
//!   `Model` and on pure path elements.
//!
//! Expected compiler output lives in `tests/compile/module/*.stderr`; regenerate after an intended change with
//! `TRYBUILD=overwrite`.

#[test]
fn module() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/module/pass_*.rs");
    t.compile_fail("tests/compile/module/fail_*.rs");
}
