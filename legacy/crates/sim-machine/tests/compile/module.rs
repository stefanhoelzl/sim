//! Compile-time rules of the interconnect builder's order (memory-access.md "Interconnects"): an output takes its
//! middleware (`with`) before its target (`to`), and its clock (`clocked_by`) and the inputs that reach it (`from`)
//! after; a `with` takes the middleware of a memory system with the neutral attributes only. Expected compiler
//! output lives in `tests/compile/module/*.stderr`; regenerate after an intended change with `TRYBUILD=overwrite`.

#[test]
fn module() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/module/pass_*.rs");
    t.compile_fail("tests/compile/module/fail_*.rs");
}
