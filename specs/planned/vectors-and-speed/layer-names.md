# Feature 1: the test layers' names

Status: agreed by the human (2026-11-30); the design read's six findings folded in. Milestone:
[vectors-and-speed](README.md).

## Goal
The six test layers L0 to L5 become five named layers (the human, 2026-11-30):

| Before | After | What it tests |
|---|---|---|
| L0 unit | unit tests | one module's code, against the test's own assertions |
| L1 instructions | ISA tests | one instruction from a given state: the stored ISA vectors of two oracles |
| L2 core, exceptions | model tests; the vendor suite to firmware tests | a model alone: the core and machine against the architecture's pseudocode, a peripheral against its requirement spec |
| L3 peripherals | model tests | (as above) |
| L4 firmware | firmware tests | firmware on a machine against an outside verdict: corpus images by their pass criteria, the core vendor's validation suite by its report, firmware output against QEMU's golden outputs |
| L5 system | system tests | every test firmware in every engine configuration, split runs, snapshots, the speed check |

The core vendor's validation suite and the QEMU golden outputs move from the old L2 to firmware tests: both are
firmware run on a machine with an outside verdict (the human, 2026-11-30); the suite keeps its "later" mark in the
gate column. "L1 vector" becomes "ISA vector", "L3 test" and "L3 harness" become "model test" and "model harness",
"the six test layers" becomes "the five test layers".

testing.md's sections become `### Unit tests`, `### ISA tests: an instruction set and a core`, `### Model tests: a
core and a peripheral` (the old L2 and L3 sections' rules, each kept, the peripheral rules where the reconciler's
pointer leads today), `### Firmware tests: firmware on a machine`, and `### System tests: the engine configurations and the system`.

## Where
Every live file that names a layer (`git grep -E "\bL[0-5]\b"`, and "six test layers" or "six layers"), outside
the history: `legacy/`; the finished milestones' directories cortex-m-core, handler-tier, process-tooling, and lean;
the decision logs (each milestone's decisions.md and the peripheral decision logs
specs/hardware/stm32-periph/{gpdma,gpio,tim,usart}/decisions.md, which quote old text verbatim). That is:
- specs/architecture/testing.md (the table, its sections, "six layers" at :6 and :41, the Limits' "L2 golden
  outputs") and specs/architecture/README.md:10;
- .claude/agents/reconciler.md:13 (the quoted heading), .claude/agents/extractor.md:24, and the triage-divergence
  skill;
- the peripheral specs, test plans, READMEs, and conflict lists under specs/hardware/stm32-periph/;
  specs/hardware/cortex-m33/ref/debug.md:60, instruction-set.md:241, registers-and-modes.md:136; the capture queue;
- the backlog; FAILED_APPROACHES.md; env/README.md; env/versions.toml:48; corpus/README.md:167, corpus/build.py:170;
  tests/vectors/README.md; the memory-access milestone and its spikes; this milestone's README;
- `x` (its help text and comments, but `L1_COMMIT` and `L1_PATHS`, which feature 3 deletes with the legacy tool),
  tools/gate/speed.py:2, crates/sim-isa-armv8m/Cargo.toml's comments, and the code comments in crates/.

## The test target
`crates/sim-isa-armv8m/tests/l1/` (`cargo test --test l1`) becomes `tests/isa/` (the human, 2026-11-30); its
module doc names the new section. No gate class, filter, coverage rule, or tool names it (the design read).

## Tests that decide "done"
- The git grep over the live files finds only these named uses, which aren't test layers: cachegrind's L1 cache
  (specs/planned/benchmarks.md:13), the table columns L0, L4, L12 of specs/planned/memory-access/spikes/
  e2-slowpath.md:45, 96-97, `L1_COMMIT`, `L1_PATHS` in `x`, extractor B's question ID `OPEN-L1` (gpdma/conflicts.md:44,
  gpdma/spec.md:288), this note, the rename's record, and the
  milestone's Decisions section, a decision record. "Renode L5" (extractor.md:24) becomes "Renode's STM32L5
  models".
- No file quotes an old section title of testing.md.
- `./x gate` passes: the link check and vale over the edited docs, and the tests under the renamed target.

## Risks
- Wording only: no test, check, or behavior changes; every rule of the old L2 and L3 sections stays, the vendor
  suite and the golden outputs under firmware tests.
