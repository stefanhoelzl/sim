# Feature 6: delete what the milestone replaced

Status: built (R66; both reads' findings folded in by the lead). Milestone: [cortex-m-core](README.md).
After [feature 5](competitor-benchmark.md). No public API; no mechanism.

## Goal
The legacy parts this milestone replaced are gone from the tree, by the cleanup table's rule (milestone-process-tooling.md:
"each later feature deletes the legacy parts it replaced"): only what is replaced, nothing a later milestone still
needs. Done when the paths below are gone, the references to them are as listed, and `./x gate` passes.

## What goes
| Path | Replaced by |
|---|---|
| `legacy/crates/sim-ir/` (the IR and its evaluator) | `sim::ir` and the interpreter, the oracle of the JIT (feature 1) |
| `legacy/crates/sim-engine/` (the interpreter and the Cranelift backend) | `sim-engine-interpreter` (feature 1); Cranelift is out by R29 |
| `legacy/crates/sim-isa/` | `sim::Isa` (feature 1) |
| `legacy/crates/sim-loader/` | `sim::elf` (feature 3) |
| `legacy/bench/firmware/coremark-port/`, `embench-port/`, `targets/{qemu-an505,renode-l552,unicorn}/`, `legacy/bench/renode/`, `legacy/bench/build.py` | `bench/firmware/`, `tools/bench/` (features 4 and 5) |
| `specs/backlog/coremark.md`, its line in `specs/backlog/README.md`, and the link to it in this milestone's README | its four items are done (features 1, 3, 4, 5) |

## What stays, and why
- `legacy/crates/sim-isa-thumb/`: its FP pseudocode and TestFloat oracle wait for the FPU (reuse.md: they move); the
  FPU feature deletes the crate (backlog soc-boot.md `A-thumb-fp-move`).
- `legacy/bench/firmware/scenarios/`, `common/`, `targets/{u585,stm32}/`, `legacy/bench/results/`, and
  `legacy/tools/bench/`: the S2 to S4 and P1 to P4 scenarios belong to TIM, GPDMA, RCC/PWR, and the first peripheral
  milestone (R61), accepted specs cite them (gpdma/spec.md, tim/spec.md, rcc/spec.md), and `legacy/docs/benchmarks.md`
  cites the results.
- `sim-time`, `sim-types`, `sim-board`, `sim-board-armcm33`: not replaced (the `Ratio` grid, clocks, SysTick).

`legacy/Cargo.toml` loses the deleted members; `legacy/` hasn't built since the rebuild began and isn't built by the
gate (R5); `legacy/README.md` says what went, where it is now, and that the legacy workspace doesn't build.

## References
- Code comments and this milestone's notes that name a deleted path: they name the commit before this feature's,
  `13e771fc7` (the feature 5 tip it lands on), as `<commit>:<path>` (the tag doesn't hold the bench rows at those
  paths: they moved after it); a comment that only pointed the way to copy something is removed.
- `FAILED_APPROACHES.md` and `sources/manifest.toml`: no change (none names a deleted path).
- The rebuild's evidence (`specs/planned/rebuild/`) and the previous milestone's record
  (`specs/planned/process-tooling/`): plain mentions stay as history.
- `specs/backlog/soc-boot.md`'s `Depends on: coremark` names this milestone's backlog file: it becomes
  `Depends on: cortex-m-core`.

## Tests that decide "done"
`./x gate`; `git grep -n -E "<each deleted path>" -- ':!legacy/'` hits only `specs/planned/rebuild/`, `specs/planned/process-tooling/`,
this note, and the commit citations above, and the run's output is in the report; `git archive legacy-final legacy >/dev/null` succeeds (the
tag `./x tools` builds `l1` from is intact).

## Risks
- The tag `legacy-final` existed only in the local clone; the human deleted it after this feature (R67), and
  `./x tools` builds `l1` from its commit, `d646a121f`, which the branch's history holds.
