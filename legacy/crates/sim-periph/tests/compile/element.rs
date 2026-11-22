//! Compile-time checks of `#[derive(Element)]` (memory-access.md "The element derive", "Limits") in a real crate
//! (trybuild): a generic element lists its capabilities (and the list is required by bounds), an element without a
//! capability and a generic element without a list are refused; the trait probe is `module/pass_probe.rs`'s.
//! Expected compiler output lives in `tests/compile/element/*.stderr`; regenerate after an intended change with
//! `TRYBUILD=overwrite`.

#[test]
fn element() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/element/pass_*.rs");
    t.compile_fail("tests/compile/element/fail_*.rs");
}
