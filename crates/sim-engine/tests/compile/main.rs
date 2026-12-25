//! Compile tests of the translator (specs/architecture/testing.md "Concepts"): one binary, the test target `compile`,
//! which `cargo test` runs only by name. Expected compiler output lives in `tests/compile/fail/*.stderr`; regenerate
//! after an intended change with `TRYBUILD=overwrite`.

/// A translator of one chip type doesn't run a core on the bus of another (specs/architecture/memory.md, "A chip as a
/// type"): its code calls the access of its own chip type alone. A core is made only by `Core::new`, and a tracked bus
/// changes only through `TrackedBus::bus_mut` (specs/architecture/memory.md, "Code tracking").
#[test]
fn compile_rules() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/pass/*.rs");
    t.compile_fail("tests/compile/fail/*.rs");
}
