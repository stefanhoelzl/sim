# Measurements: native builds and the gate

Status: measurements of feature 2 (task 1: before; task 5: after), of feature 3 (task 8: the gate per tier), and of
feature 4 (task 7: the instruction lines each agent loads), and the milestone gate on the finished tree, for
[native builds](native-builds.md) and [the gate in tiers](gate-tiers.md). Logs of task 1 are in
`~/.cache/sim-dev/measure/` (`logs/<row>/`: `cargo.log`, `pre.txt`, `result.txt`, `cg.txt`; `scripts/run.sh`,
`scripts/pair.sh`).

## Setup
- Two detached worktrees of `95a1fcc85`, `measure-a` and `measure-b`, next to the workspaces, removed at the end.
- Workload: `cargo build --workspace --all-targets --locked` in `legacy/`, dev profile, a fresh target directory per
  run, `CARGO_BUILD_JOBS=14` (`polite_cpus` on 16 cores), `RUSTC_WRAPPER=` empty, `CARGO_INCREMENTAL` unset on both
  sides (dev default, incremental on).
- Container: `./x env sh -c "cd legacy && RUSTC_WRAPPER= exec cargo build …"` from the worktree, so it builds into
  that worktree's `target/` through `/target`, with x's caps: `--memory` 24678408192 bytes, `--cpu-shares` 1024,
  nice and ionice. Image `localhost/sim-env:1f8af16ec9fb7ddc`.
- Native: plain cargo of the toolbox (Rust from `~/.cargo/bin`), `CARGO_TARGET_DIR=<worktree>/target-native`, mold 3.0.0
  from its own unpack on `PATH`, under `systemd-run --user --scope -p MemoryMax=24678408192 -p CPUWeight=100 nice -n
  19 ionice -c3`. `CARGO_HOME` the default `~/.cargo`; the container's is `/cache/cargo`.
- Anon peak: the highest `anon` in the cgroup's `memory.stat`, sampled every second: the container's
  `libpod-<id>.scope` (from `podman inspect` `.State.CgroupPath`, under `user.slice`), the native
  `measure-<row>.scope` (under `app.slice`). No `max` or `oom` event in any run.
- Wall: the whole command; for the container it includes the start and removal of the container.
- Load: other workspaces built and ran tests during every row (a 1-minute load of 15 to 63 on 16 cores).

## Results
| Row | Wall | Anon peak | Target | Load at start (1, 5, 15 min) |
|---|---|---|---|---|
| 1 container, one build | 232 s | 6.4 GiB | 20 GB | 15, 12, 14 |
| 1 container, one build, again | 475 s | 6.5 GiB | 20 GB | 40, 50, 46 |
| 2 container, two at once | 364 s / 364 s | 6.4 / 6.8 GiB | 20 GB each | 35, 37, 26 |
| 3 native, one build | 251 s | 6.0 GiB | 20 GB | 34, 28, 20 |
| 3 native, one build, again | 508 s | 6.8 GiB | 20 GB | 29, 52, 44 |
| 4 native, two at once | 350 s / 352 s | 5.9 / 6.6 GiB | 20 GB each | 48, 56, 39 |

Every build ended with exit code 0. The target is 20 GB, not the spike's 14 GB, most likely because the spike set
`CARGO_INCREMENTAL=0` (not checked).

## What the comparison shows
- Container and native are the same within the noise: 232 s against 251 s for one build, 364 s against 351 s for
  two at once. No row shows a cost of the container itself that load doesn't explain.
- The anon peak is 6 to 7 GiB per build at 14 jobs, in both, far below the 23 GiB cap; the spike's 5 to 8 GB at 8
  jobs holds.
- The load decides the wall time: the repeated single builds, started under a 15-minute load of about 45, took twice
  as long as the first ones (475 s and 508 s). Two builds at once under that load took about 1.5 times one build.
- The two kinds sit in different parent slices (`user.slice` for podman, `app.slice` for the scope), which share the
  CPU at equal weight (100) against the other workspaces' work.

## What stayed open
- A quiet machine: no row ran without other workspaces' builds, so the absolute times are upper bounds and a
  difference below about 20 % isn't visible. Task 5 compares against these rows under the same caveat, or reruns both
  sides back to back.
- Whether to set `CARGO_INCREMENTAL=0` for `./x cargo`: if the incremental data explains the difference, that saves
  about 6 GB per worktree. Not measured here.

## Task 5: after
Measured on 2026-11-23 at `175542384` (first pair) and `3d060a183` (second pair, run because the first pair's timings reports went with its worktree), each in a detached worktree `measure-c`, removed at the end. Workload as in task 1,
with `--timings`, through `./x cargo` in `legacy/` (its scope, `CARGO_BUILD_JOBS=14`, nice and ionice), with a fresh
`CARGO_TARGET_DIR` per run. "Without the `.pc`": `~/.cache/sim-dev/native/unicorn` renamed aside for that run, so
`./x cargo` sets no `PKG_CONFIG_PATH` and the build script runs cmake. Anon peak as in task 1, from the scope's
`memory.stat`; no `high`, `max`, or `oom` event. Logs: the session scratchpad only.

| Row | Unicorn build script (run) | Wall | Anon peak | Target | Load at start (1, 5, 15 min) | Passed |
|---|---|---|---|---|---|---|
| 5 `./x cargo`, with the `.pc` | 0.1 s | 672 s | 6.3 GiB | 20 GB | 25, 27, 35 | yes |
| 5 `./x cargo`, without the `.pc` | 32.7 s | 269 s | 6.3 GiB | 21 GB | 36, 51, 45 | yes |
| 5 `./x cargo`, with the `.pc`, again | 0.05 s | 344 s | 6.4 GiB | 20 GB | 22, 33, 40 | yes |
| 5 `./x cargo`, without the `.pc`, again | 43.4 s | 767 s | 6.3 GiB | 21 GB | 45, 46, 43 | yes |

All four builds linked oracle-unicorn's test binary; with the `.pc`, the build script linked
`~/.cache/sim-dev/native/unicorn/lib`, without it its own cmake build in `OUT_DIR`. The build script's run drops
from 32.7 s and 43.4 s to 0.1 s; under this load the crate's cmake build took three to four times the spike's 10 to 12 s. The
wall times show the load, not the change: the first pair's run with the `.pc` took 2.5 times the one without it,
the second pair's half as long. As in task 1, a difference in wall time below about 20 % isn't visible here.

Critical path, from the second pair's `--timings` reports: only oracle-unicorn's units wait for unicorn-engine's
build-script run. Without the `.pc` they start at 74 s and end by 80 s, with it they start at about 21 s: 53 s
apart, of which 43.4 s is the build-script run itself (against 0.05 s) and the rest the run's later start under
the heavier load (at 28 s against 19 s). The build's last unit, the test build of sim-periph-stm32, ends at 765 s
and 343 s on a chain (proc-macro2, syn, serde, sim-types, sim-ir, sim-periph, sim-iface, sim-periph-stm32) that
never passes through unicorn-engine. The `.pc` moves the end of the workspace build by 0 s; it saves the cmake
build's CPU time only, on cores the other units share under the load.

Verdict: kept for builds that center on oracle-unicorn (the L1 vector replay), which wait for the build-script run
and finish about 43 s sooner: the build-script run's time (43.4 s against 0.05 s), not the 53 s between the units'
start times (74 s against 21 s), which include the run's later start under load. No gain for a full workspace
build, where the run isn't on the critical path (human, R53).

## Feature 3, task 8: the gate per tier
Measured on 2026-11-24 at `76d117558`, in the workspace's own checkout, clean before and after each run, one run
after the other. The `target/` of earlier work (2.2 GB) was moved aside first, so run 1 starts from an empty
`target/` as a new workspace does. Peak memory: the gate scope's `memory.peak` (page cache included) and the highest
`anon` of its `memory.stat`, sampled every 2 s; no `high`, `max`, or `oom` event. Free disk: on the filesystem of
`target/`. The summaries are `~/.cache/sim-dev/measure/gate-<tier>.txt`, the logs `gate-logs-<tier>/` next to them,
and the raw rows with the script in `task8/` and `scripts/gate-run.sh`.

| Run | Wall | Load at start (1, 5, 15 min) | Peak memory (scope, anon) | Target before, after | Free disk before, after |
|---|---|---|---|---|---|
| 1 task, `--base HEAD~1`, empty `target/` | 63 s | 1.3, 2.0, 3.3 | 4.3 GiB, 1.4 GiB | 0, 3.0 GB | 278.4, 276.7 GB |
| 2 feature, `--base 95ff32244` | 168 s | 3.8, 2.8, 3.5 | 3.5 GiB, 1.6 GiB | 3.0, 6.1 GB | 276.7, 272.3 GB |
| 3 milestone | 93 s | 4.7, 3.6, 3.7 | 0.4 GiB, 0.1 GiB | 6.1, 6.1 GB | 272.3, 272.3 GB |
| 4 task again, warm | 2 s | 1.8, 2.9, 3.4 | not sampled (shorter than one sample) | 6.1, 6.1 GB | 272.3, 272.3 GB |

The machine was quiet (load 1 to 6 on 16 cores). The rebuilt tree has one workspace, `hardware/fw/`, so every
number is that workspace's: the root workspace doesn't exist until CoreMark. Peak disk use: 6.15 GB of `target/`,
6.2 GB of free disk from start to end. No run built the firmware corpus (no workspace has a firmware case) and no
run used the network.

### Per check
| Check | Task (1, 4) | Feature (2) | Milestone (3) |
|---|---|---|---|
| 1 build | pass, 39 s cold, 0 s warm | pass, 0 s | pass, 0 s |
| 2 tool-tests | skipped: no tool input changed | pass, 83 s, 3 directories | pass, 82 s |
| 2 oracle-tests | pass, 1 file | pass, 1 file | pass, 1 file |
| 2 tests | skipped: no touched crate with tests | pass, 56 s | pass, 3 s |
| 3 firmware | skipped: feature and milestone tiers | skipped: no firmware case | skipped: no firmware case |
| 4 coverage | skipped: no touched crate with tests | pass, 23 s | pass, 1 s |
| 5 speed | skipped: no perf runner's crates changed | skipped: no workspace changed | skipped: no `Targets:` line in the milestone's files |
| 5 cache-misses | skipped: feature and milestone tiers | skipped: no workspace changed | skipped: no workspace changed |
| 5 wall-clock | skipped: milestone tier | skipped: milestone tier | pass, 0 s, empty table |
| 6 generated | skipped: no generator's input or output changed | same | same |
| 7 lints | fail, 22 s cold, 1 s warm, 12 findings | fail, 12 findings | fail, 12 findings |
| 8 layers | pass (`hardware/fw`: no layers) | pass | pass |
| 9 links | fail, 14 findings | fail, 14 findings | fail, 14 findings |
| 9 readme | fail, 1 finding | fail, 1 finding | fail, 1 finding |
| 9 diagrams | pass | pass | pass |
| 9 doctests | skipped: no touched crate with tests | pass, 1 s | pass, 1 s |
| 10 licenses | skipped: no manifest or lock changed | pass, 2 s | pass |
| 11 unused-deps | skipped: no manifest or lock changed | pass | pass |
| 12 vale | skipped: no switched-on docs file changed | same | fail, 3 alerts |

"Allow-list changes": none at the task tier (the range `HEAD~1..HEAD` touches no workspace data); at the feature and
milestone tiers the three `coverage_exempt` entries of `hardware/fw` (`fw`, `fw-host-cli`, `fw-target-test`), added
by task 3's workspace data, as intended.

### Failures
- 7 lints: `specs/planned/rebuild/advance.md:181: entry without a bold id (**`<id>`**)`; 12 entries in `advance.md`,
  `dependencies.md`, `model-api.md`, and `now.md`. The rebuild's planned designs write `` **`id`:** `` (the colon
  inside the bold), the check wants `` **`id`** ``. Judgment: a real defect of the checked docs (a form slip), unless
  the colon form is meant, then a gate bug in `ENTRY_ID` (tools/gate/invariants.py:80).
- 9 links: `specs/architecture/coding-guidelines.md:153: link peripheral-model.md#invariants-not-enforced-by-types:
  no such file`; 14 links in `coding-guidelines.md`, `testing.md`, and `specs/writing-style.md` point to legacy
  files (`peripheral-model.md`, `ports.md`, `timelines.md`, `glossary.md`, and others) that the rebuilt `specs/`
  doesn't have. Judgment: a real defect of the checked docs, the guidelines carried over from legacy, which
  `AGENTS.md` says get replaced as the rebuild defines them.
- 9 readme: `specs/architecture: no README.md`. Judgment: a real defect of the checked docs, same cause.
- 12 vale (milestone only): `specs/architecture/coding-guidelines.md:168:44:Vale.Spelling:Did you really mean
  'unmemoizable'?`, plus `unlisting` and a passive (`are held`) at line 203. Judgment: a real defect of the checked
  doc (two terms missing from the allowlist, one passive), seen only at the milestone tier because no range changed
  the file.

Not failures, but worth a look:
- The skip reason "no workspace changed" of speed and cache-misses at the feature and milestone tiers is wrong:
  `hardware/fw` changed in the range; it has no perf runner (tools/gate/checks/speed.py:69, 78). A gate text bug.
- oracle-tests passes on "1 file", but neither feature plan has an `Oracle tests:` line outside a code span, so it
  checked no path. Wrong expectation of the design or the plans: the plans don't state their oracle tests in the
  form the check reads.
- wall-clock passes with an empty table at the milestone tier: no runner exists, so it built no base worktree.
  A pass that checks nothing; a skip with its reason would say so.

### Disk floor
The gate's peak need on this tree is 6.2 GB of free disk (a `target/` of 6.15 GB after the feature tier, which
builds host tests, coverage instrumentation, and the target binaries of `hardware/fw`). The milestone and the warm
task run add nothing. Proposed: a floor of 10 GB for the tree as it is (the measured 6.2 GB and room for the
firmware corpus's first case and the tool tests' caches). The 40 GB of GQ2 is about 6 times today's need; it fits
the root workspace that CoreMark brings, whose dev build alone was 20 GB in legacy (task 1 above), with coverage
and the props profile on top. So the floor comes back with a measurement when the root workspace's first gate runs.

## Instruction lines per agent (feature 4)
What each session or agent loads at its start, counted in lines at the feature's base `3b0d86548` and after task 2
(`80265b918`): before, `CLAUDE.md` (1) imports `AGENTS.md` (32), which imports the process README (311), the coding
guidelines (241), testing (172), tooling (13), and writing style (102); after, `AGENTS.md` (66) alone, no imports, no
`CLAUDE.md`. Each agent adds its own file. The user's global `~/.claude/CLAUDE.md` is outside both counts, and the
skills load on demand. "Read first" is what the agent file names for the agent to read; it is read, not loaded, and
only the guideline and process files count (not the plan, the design, or `FAILED_APPROACHES.md`, 668 lines, which
the feature lead, implementer, reviewer, and spike agent name).

| Agent | Loaded before | Loaded after | Read first after |
|---|---:|---:|---|
| main session (lead) | 872 | 66 | 312 (the process README, at session start and after a compaction) |
| feature lead | - (no file) | 118 | 474 (process README 312, coding guidelines 162) |
| merger | - | 103 | 312 (process README, "The gate") |
| spike agent | - | 97 | 37 (principles) |
| test writer | - | 105 | 188 (testing 175, tooling 13) |
| implementer | 944 | 139 | 350 (coding 162, testing 175, tooling 13) |
| reviewer | 1 010 | 193 | code 350, tools 13, docs 100, plus the process README 312 where the review needs it |
| extractor | 935 | 134 | 100 (writing style, "Requirements in EARS") |
| reconciler | 950 | 156 | 275 (writing style 100, testing 175) |
| mechanical helper | - | 93 | 100 (writing style) |

Every session loads 806 fewer lines at its start (872 to 66); an implementer 805 fewer (944 to 139), and 455 fewer
counting what it reads first (944 to 489).

## The gate on the finished tree
| Run | Commit | Result | Wall |
|---|---|---|---|
| milestone gate, the finished tree | `913a3ef6f` | pass | 122 s |
| feature gate, feature 4 | `adef7711a` | pass | 484 s, under a load of 20 |
| feature gate, feature 5 | `4a93b4776` | pass | 157 s, under load |
