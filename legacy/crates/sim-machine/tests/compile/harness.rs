//! Compile-time rules of the harness (testing.md "Inspecting the model"): a plain `h.access(Request::read(addr))`
//! needs no type annotation; `Harness::inspect` hands the closure the
//! private `Model` (generated in a private module, imported privately), so it compiles only where that type is
//! visible, inside the model's module and its children; and outside a handler an owner reaches a model only as
//! `&Model` (`Harness::inspect`, `Machine::model`), so a write through it doesn't compile; and `.with(range,
//! middleware)` takes the middleware of a memory system with the neutral attributes only, so a middleware of another
//! one isn't placed (`DV4-neutral-attrs`).
//! Expected compiler output lives in `tests/compile/harness/*.stderr`; regenerate after an intended change with
//! `TRYBUILD=overwrite`.

#[test]
fn harness() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/harness/pass_*.rs");
    t.compile_fail("tests/compile/harness/fail_*.rs");
}
