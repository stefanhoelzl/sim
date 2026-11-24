# Milestone: coremark
Goal: the rebuilt core runs CoreMark. Taken by the milestone cortex-m-core (specs/planned/cortex-m-core/), which
names the feature of each item; its last feature deletes this file.

## Topic: taken by cortex-m-core
- `A-test-binaries-profiles`: fewer test binaries per crate, the larger lever on build time and disk, and the profile set of the root `Cargo.toml`: design items of the root workspace (milestone-process-tooling.md feature 2)
- `A-idle-run-granules`: a run with nothing due goes to its end or its next due entry at once; legacy's `Machine::run_for` on a machine with nothing due still stopped at the end of every 1 ms stop granule, so a run's host time grew with its simulated time (an empty `Harness` with a crystal: 0.2 s per 2^52 ps), and a `Harness` `advance` to `Instant::MAX` never ended: the run loop's tests assert that a run to `Instant::MAX` on an idle machine ends (reactive-state phase 3, HFIX2 defect 2 and T6a1)
- `A-coremark-embench-port`: take back `coremark-port` and `embench-port` from legacy/bench/ for the rebuilt workspace, with the `./x bench` rewrite (A-vectors-bench-rewrite); what no milestone takes back is deleted with legacy/ (R61, R62)
- `A-vectors-bench-rewrite`: the competitor benchmark, `./x bench`, natively (its vector half is tooling.md A-vector-generator)
