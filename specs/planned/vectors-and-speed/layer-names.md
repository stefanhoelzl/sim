# Feature 1: the test layers' names

Status: agreed by the human (2026-11-30), with the test target renamed; the design read next. Milestone: [vectors-and-speed](README.md).

## Goal
The six test layers L0 to L5 become five named layers (the human, 2026-11-30):

| Before | After | What it tests |
|---|---|---|
| L0 unit | unit tests | one module's code, against the test's own assertions |
| L1 instructions | ISA tests | one instruction from a given state, the stored ISA vectors of two oracles |
| L2 core, exceptions | model tests | a model alone: the core against the architecture's pseudocode, a peripheral against its requirement spec |
| L3 peripherals | model tests | (as above) |
| L4 firmware | firmware tests | corpus images on a board, against each image's pass criteria |
| L5 system | system tests | every test firmware in every engine configuration, split runs, snapshots, the speed check |

"L1 vector" becomes "ISA vector", "L3 test" and "L3 harness" become "model test" and "model harness", and so on.
Done when no live file names a layer by L0 to L5, and `./x gate` passes.

## Where
The 61 live files that name a layer today (`git grep -E "\bL[0-5]\b"`, outside `legacy/`, the finished milestones'
directories, `specs/facts/`, `specs/process/facts.md`, and the decision logs, which keep the old names as history):
- specs/architecture/testing.md: the table and its sections, merged where L2 and L3 become one layer: "Model tests"
  with two oracles, the architecture's pseudocode for a core and the requirement spec for a peripheral;
- the triage-divergence skill (its "layers L0 to L5");
- the peripheral specs, test plans, decisions, and conflict lists under specs/hardware/stm32-periph/ ("L3 tests",
  "the L3 harness"); the capture queue; the backlog; FAILED_APPROACHES.md; env/README.md; tests/vectors/README.md;
  the memory-access milestone and its spikes; this milestone's README;
- `x` (the help text and comments), crates/sim-isa-armv8m/Cargo.toml's comments, and the code comments in crates/.

## The test target
The ISA tests' test target `crates/sim-isa-armv8m/tests/l1/` (`cargo test --test l1`) becomes `tests/isa/` (the
human, 2026-11-30); the legacy tool keeps its own name `l1` until feature 3 deletes it.

## Tests that decide "done"
- `git grep -E "\bL[0-5]\b"` over the live files above finds nothing.
- `./x gate` passes: the link check and vale over the edited docs, and the tests under the renamed target.

## Risks
- Wording only: no test, check, or behavior changes. The merge of L2 and L3 into one section of testing.md keeps
  every rule each of them states.
