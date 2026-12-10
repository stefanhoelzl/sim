# The scoped gate's saving, measured on memory-access

Status: a measurement for [feature 2](README.md#feature-2-the-scoped-gate), before its design note, on `ci` at
`8439bd08a`. It states the affected set of each memory-access feature and what a gate scoped to it costs beside
the full gate. The human decides from it whether the scoped gate is built.

## Method
- The changes: the 69 commits on `main` with a `Refs: memory-access feature N` line, grouped by feature (22 IDs,
  1 to 18 with 5a, 5b, 6a, 6b, 8a; no 9). A feature's change is the union of its commits' paths against each
  commit's parent, the change its branch carried at its gate.
- The affected set: the [scoped gate's definition](README.md#concepts) on the manifests of the feature's newest
  commit (`git archive`, read by `tools/gate/workspace.py`). The definition: the owner crate of each path, the declared
  inputs (`tests/vectors/` for `sim-isa-armv8m` and `sim-vectors`, `bench/firmware/` for the bench class's crates),
  the workspace-wide files, then the reverse dependents across both workspaces. Commits `74b302fd0` to `d123c011a`
  hold a `crates/sim/Cargo.toml` with a duplicate key that `tomllib` rejects; their features use the graph of
  `9225c7f98`, which has the same crates. Tool tests: a path among the files they import or read (step 4). Speed: the
  definition's paths or `sim-model-bench` affected.
- The full gate: `./x gate` run four times warm on `8439bd08a`, the median per check. Another session's
  measurement loaded the machine throughout (load average 13 to 35 on 16 threads). The warm full gate took 368 to
  617 s, against the 117 s that `README.md` quotes for a quiet machine. Under that load the watchdog aborted 1 to 9
  tests in each coverage run. `--no-fail-fast` ran every test anyway, so the times hold; the verdicts don't.
- The scoped cost, measured: gate.py's own checks (`workspace_checks`) on a `Workspace` restricted to the affected
  members, twice each, interleaved with the same run on all members: R6 = `sim`, `sim-engine`, `sim-isa-armv8m`,
  `sim-model-bench`, `sim-model-cortex-m`, `sim-vectors`; R4 = R6 without `sim` and `sim-model-bench`.
- The scoped cost per feature, estimated: the full gate's medians of the checks that would run. The root
  workspace's Rust checks count whole for any root set, since R6 and R4 measured the same as all members.

## The root workspace's Rust checks on a subset
| Set | Tests | Coverage builds | Run 1 | Run 2 |
|---|---|---|---|---|
| all 9 members | 7539 | 9 crates | 241 s | 477 s |
| R6 | 7453 (98.9 %) | 6 crates | 373 s | 353 s |
| R4 | 7148 (94.8 %) | 5 crates | 404 s | 329 s |

The load's noise exceeds the difference. By summed test durations the three crates outside R6 (`sim-macros`,
`sim-test-support`, `sim-vectors-format`) hold 0.6 % of the unit tests' time. `sim-isa-armv8m`, `sim-vectors`, and
`sim-engine` hold 96 %. The dev-dependency edges make R6 the smallest set of any change to a root crate. A change to
`sim`, `sim-engine`, `sim-isa-armv8m`, `sim-model-bench`, `sim-model-cortex-m`, or `sim-vectors` affects R6;
`sim-macros` or `sim-vectors-format` affects 7 crates; `sim-test-support` affects all 9 and every `hardware/fw` crate.

The coverage check rebuilds all its crates on every run, unchanged tree included: two full gates back to back
compiled the same 9 crates (4 min 19 s and 5 min 27 s under the load). It is the gate's largest check (median 297 s)
and scoping cuts it only by the 3 leaf crates.

## The full gate per check
Medians of the four warm runs, total 463 s: root workspace's Rust checks 373 s (coverage 297, compile tests 61.5,
doctests 11.5, fmt 2, clippy, deny, and machete 1); bench class 1 s; speed 17 s; `hardware/fw` 38 s (coverage
20.5, compile 6.5, doctests 4, deny 3.5, the rest 3.5); tool tests 31.5 s; links and Vale 2.5 s.

## Per feature
Root and fw are the affected crates of the root workspace (of 9) and of `hardware/fw` (of 9). Scoped is estimated,
from the medians; full is 463 s.

| Feature | Changed paths | Root | fw | Tool tests | Speed | Scoped |
|---|---|---|---|---|---|---|
| 5, 10, 11, 12, 15, 16, 18 | 1 to 3 files under `specs/planned/` | 0 | 0 | n | n | 2 s |
| 13, 14 | 6 files under `specs/planned/`, `specs/hardware/` | 0 | 0 | n | n | 2 s |
| 1 | `corpus/` 3, `tools/corpus/` 1, `sources/manifest.toml`, specs 35 | 0 | 0 | y | n | 34 s |
| 7 | `tools/bench/` 2, `bench/reference/`, specs 13 | 0 | 0 | y | y | 51 s |
| 4 | 5 crates 37, `bench/numbers.toml`, specs 4 | 6 | 0 | n | y | 394 s |
| 17 | `crates/sim-isa-armv8m` 2, specs 3 | 6 | 0 | n | y | 394 s |
| 2 | `bench/firmware/` 24, `tools/bench/` 5, `tools/gate/` 3, `crates/sim-model-cortex-m` 2 | 4 | 0 | y | y | 425 s |
| 5a | `bench/firmware/` 17, `tools/bench/` 3, specs 5 | 4 | 0 | y | y | 425 s |
| 5b | 4 crates 39, `tools/bench/` 3, `tools/gate/` 1, specs 4 | 6 | 0 | y | y | 425 s |
| 6 | `bench/firmware/` 8, specs 13 | 4 | 0 | y | y | 425 s |
| 6a | `bench/firmware/` 12, `tools/bench/` 14, `x`, `env/`, specs 19 | 4 | 0 | y | y | 425 s |
| 3 | 5 crates 50, `hardware/fw` 5, `clippy.toml` | 8 | 9 | n | y | 432 s |
| 8a | 3 crates 13 (`sim-test-support` 1), specs 6 | 9 | 8 | n | y | 432 s |
| 6b | 2 crates 28, `Cargo.toml`, `Cargo.lock`, `tools/bench/` 7 | 9 | 8 | y | y | 463 s |
| 8 | 7 crates 37 (`sim-test-support` 4), `Cargo.lock` | 9 | 8 | y | y | 463 s |

Features 2, 5a, 6, and 6a predate `sim-model-bench`; on today's graph `bench/firmware/` affects R6. The 6 smallest
sets are design notes only; the largest are 6b, 8, 3, and 8a (17 or 18 crates), then 4, 5b, and 17 (6 crates).

## Saving
| Group | Features | Median saving | Total saving |
|---|---|---|---|
| all | 22 | 241 s of 463 (52 %) | 5378 s of 10186 (53 %) |
| a path outside `specs/` | 13 | 38 s (8 %) | 1231 s of 6019 (20 %) |
| a crate affected | 11 | 38 s (8 %) | 390 s of 5093 (8 %) |

A feature that affects a crate saves `hardware/fw` (38 s), the tool tests (31.5 s), or both; never the root
workspace's checks, which are 81 % of the full gate. The rest of the saving comes from the 9 features with design
notes only, whose gate holds links and Vale. Scaled to the quiet machine's 117 s, 8 % is about 10 s.

## Misses of the definition
Inputs that crate tests read outside the crate graph and that the definition doesn't name:
- `hardware/fw/tests/cover.rs`: `#[path]` in `fw-core` (`probe/fw-core/src/bridge/tests.rs:5`) and `fw-protocol`
  (`protocol/fw-protocol/src/cases.rs:5`); it lies in the workspace but in no crate.
- `hardware/fw/README.md`: the crate doc of `fw-host` (`host/fw-host/src/lib.rs:1`) and `fw-core`
  (`probe/fw-core/src/lib.rs:1`), whose doctests run in `doctests hardware/fw`.
- The bench class's ELFs: `tools/bench/build.py` builds them, with `tools/tool/arm_gcc.py`, the CoreMark and Embench
  commits of `sources/manifest.toml`, and `bench/firmware/`. Only the last is declared.
- `tools/linker/cc-mold`, the linker of every native build (`.cargo/config.toml`).
- The tool tests read every workspace manifest (`tools/gate/test_mutants.py:80-119`), `bench/firmware/*/expected.txt`
  and `bench/reference/reference.json` (`tools/bench/common.py:9-12`), and `sources/manifest.toml`; a trigger of
  `tools/`, `x`, and `corpus/build.py` alone misses them.

No memory-access feature changed one of these inputs without also affecting the same checks through another path.
Feature 1 changed `sources/manifest.toml` in a corpus entry, not a bench source. One over-selection: the definition's
"or a directory above it" makes the root `Cargo.lock` and `deny.toml` affect `hardware/fw`, which has its own; the
table counts them for their own workspace only.
