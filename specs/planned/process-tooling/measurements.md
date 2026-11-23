# Measurements: Rust builds before native builds

Status: task 1 of [native builds](native-builds.md), measured on 2026-11-23 at `95a1fcc85`. Logs and the scripts are in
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
