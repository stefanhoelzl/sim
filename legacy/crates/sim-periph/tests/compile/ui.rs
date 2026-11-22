//! Compile-time checks of what code outside sim-periph can't do: make a `Halted` token or reach the registers inside
//! `DebugRegisters` (core-machine.md); implement `Cells`, `Sampleable`, `Pollable`, `FrontElement`, or `Peer` by
//! hand; make an `Anchored` value or a `CellVisitor`; use a latch form as a timeline; write a stamp through
//! `DerefMut`; clone a `State` or make a default one; order or hash a part id; give a selector a key that isn't
//! `Send`; name a register storage with a slot type, or reach one with a block of another word count. Expected
//! compiler output lives in `tests/compile/ui/*.stderr`; regenerate after an intended change with
//! `TRYBUILD=overwrite`.

#[test]
fn ui() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile/ui/fail_*.rs");
}
