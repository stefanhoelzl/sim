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
