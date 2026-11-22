# Local infrastructure

## Machine
- No CI. Everything runs locally on this machine (16 cores, 30 GB RAM).
- No permanent infrastructure: no services, no timers, no daemons. Full runs happen only
  during active orchestrator sessions.

## Sandbox
- The orchestrator and all sub-agents run on the host, each in its own worktree (human 2026-10-29). Builds, tests
  and gates run in the pinned podman container (`./x env`):
  - Mounts: only the repo, the caches and the toolchains. No home directory, no SSH, no
    credentials, no other projects.
  - Network: limited to crates.io, GitHub, toolchain and SDK hosts, and ST/Arm docs.
  - Permissions inside the container are broad.
- Phase 0 and Phase A are interactive and run in the normal environment.

## Toolchains and oracles (pinned in the image)
- Rust (`rust-toolchain.toml`) with the `thumbv8m.main-none-eabihf` target.
- Arm GNU toolchain.
- Zephyr SDK, west and twister.
- CMSIS-Toolbox.
- QEMU 11.
- Unicorn (pinned through `Cargo.lock`).
- Playwright and Chromium.
- valgrind (for cachegrind).
- Renode, later, for migration.
- A version bump is a work item of its own, with a full run before and after.

## Image identity: `./x env <cmd>`
- The image tag is a hash of:
  - the Containerfile;
  - `versions.toml` (pinned versions, download SHA-256s, base image by digest);
  - the build scripts.
- All commands go through `./x env <cmd>`. It computes the tag from the current checkout,
  builds the image only if it is missing, and otherwise reuses it. As a result, old branches
  get their own image.
- Downloads go to a persistent cache volume.
- Old images are pruned; the recent ones and main's are kept. At milestones, the image is
  archived with `podman save`.

## Firmware corpus
- Suites are pinned upstream in the sources manifest: Zephyr tag, Embassy commit, CMSIS-6
  release, CubeU5 version.
- They are built in the container and cached as ELF files plus a manifest. The cache key is
  suite version + build config + image fingerprint.
- Agents only read the corpus. A rebuild happens only through a version-bump work item.
- Our own test firmware lives in the repo and is cached by content hash.
- Adjustments for boards and runners live as overlays in our repo: semihosting console board
  variant, twister `custom` hook, Embassy runner. Upstream sources stay unmodified.

## Builds and parallelism
- A shared sccache lives in the persistent cache volume and serves all worktrees and
  branches. Each worktree has its own `target/`.
- Fixed target path: `./x` mounts the worktree's `target/` at `/target` in the container (created first if missing)
  and sets `CARGO_TARGET_DIR=/target` for every build (decided 2026-10-26, human). Build state naming the target
  directory (unicorn-engine's CMake cache, cranelift-assembler-x64's generated-files.rs, OUT_DIR paths compiled into
  binaries) is then the same in every worktree: it can be seeded, and the perf runners are byte-identical across
  worktrees (before, the worktree path was compiled into them and shifted Ir by path length). Inside the container
  `<worktree>/target` is the same directory, so paths shown to the host (gate LOGS, `target/profile`) keep the
  worktree form; tools that build use `CARGO_TARGET_DIR` (gate.py `TARGET`: perf head and base-target, `./x
  profile`). A build run on the host without `./x` writes its own paths into `target/`; `./x warm` leaves such units
  out (rule 3 below).
- An old worktree whose `target/` was built at an old path (before the fixed `/target` mount, or with a host
  build) keeps stale path state. Fix: `rm -rf target`; the next heavy command seeds a fresh one.
- Warm target seed (dependencies only): `./x warm` clones the dependency build artifacts of this checkout's
  `target/` (every profile directory, not `gate-logs`, `tmp`, `tests`, `perf`) into `~/.cache/sim-dev/warm-deps`
  (copy-on-write clones, `cp -a --reflink=always`, mtimes kept; btrfs here). Any `./x env|gate|...` in a worktree
  without `target/` first clones the seed into a private `target/` (cargo state is never shared between
  worktrees; no daemon). Without a seed or reflink support the worktree starts empty.
  - Soundness: cargo decides freshness of a unit by its fingerprint plus file mtimes, so a seeded unit must never
    depend on a file the worktree owns. Seeded is a unit (`.fingerprint/<pkg>-<hash>`, `build/<same>`, `deps/*-<hash>*`)
    only if (1) its package has a `source` in `Cargo.lock` (registry/git; workspace and path crates always rebuild),
    (2) every `local` fingerprint entry is Precalculated, RerunIfEnvChanged, or a CheckDepInfo/RerunIfChanged whose
    paths are relative (inside the shared, never edited registry/git source, or inside `target/`, cloned with their
    mtimes or missing and then rebuilt; the encoded dep-info is decoded, an unknown format stops `./x warm`), and
    (3) for a build-script run, nothing in `out/` and no `output` line names the source checkout: a rerun in another
    worktree would act on such state. State naming `/target` (the CMake cache of unicorn-engine, absolute paths in
    cranelift-assembler-x64's generated-files.rs) is valid in every worktree and seeded. Units left out rebuild, and
    cargo rebuilds what was built on them (a dependency newer than its dependent). Tests: `tools/gate/test_warm.py`
    (real cargo on a toy workspace with git dependencies, per-worktree and fixed target path).
  - Concurrency: each profile directory is read under cargo's own build lock (`.cargo-lock`), so `./x warm` waits for
    a running build there instead of copying a torn state. A new seed is built beside the old one and swapped by two
    renames under `warm-deps.lock` (flock, exclusive); `seed_target` clones under the shared lock, so it never sees a
    partial or deleted seed, and concurrent `./x warm` runs replace each other in turn.
  - Profiles: before snapshotting, `./x warm` runs `cargo test --workspace --no-run --profile P` in the container for
    every custom profile P of the root `Cargo.toml` (`[profile.P]` other than dev, test, bench, release; today `gate`
    and `props`), so a new profile is picked up without editing `x`. That is the build `cargo nextest run
    --cargo-profile P` starts with, so the dependencies carry the gate's features and hashes; the workspace crates it
    builds are never seeded. dev and llvm-cov are seeded from the checkout's earlier gate runs. Without this a fresh
    worktree builds the `props` dependencies cold in its first props stage (props-sample, measured 2026-10-27 from
    the stage's build log: 141 units compiled, 216 s; after `./x warm` only the 23 workspace crates, 184 s including
    a wait for another agent's props lock; both measured on the A-gate-cuts step 3 tree before it merged). A failing
    profile build stops `./x warm` with the seed unchanged. Building the `gate` profile's whole workspace is a
    deliberate over-build (perf builds one runner), kept to keep the profile list data-driven.
  - Variants and refresh (human 2026-10-29, A-gate-stage-select step 2): besides the custom profiles `./x warm` builds
    `warm_variants()` (x): the dev build (gate init), the test build (`./x pre`), clippy, the llvm-cov instrumented
    build, the platform clippy of the five other host triples and the `gate`-profile perf builds (the last two are the
    gate's own argv, `gate.platform_clippy_argv` and `gate.runner_build_argv`, not copies), so a fresh worktree finds the dependencies of every first build seeded, not only "dev and llvm-cov from
    earlier gate runs". The seed records the sha256 of Cargo.lock, rust-toolchain.toml and every file below `env/`
    (`.warm-inputs`, also in a seeded `target/`). A heavy command in a worktree without `target/`, and the start of
    a merge-class gate, compare it with the current inputs and refresh a stale seed first, under the exclusive
    `warm-deps.refresh.lock` and a repeated check, so concurrent worktrees wait for one refresh. A failed automatic
    refresh is a warning and the command goes on with the old seed; `./x warm` always rebuilds and reports failure.
  - Refresh with `./x warm` on main when `Cargo.lock` or the profiles changed. `./x clean` removes the seed.
  - Measured 2026-10-26 with `/target` (the fast gate's clippy build in a fresh worktree, sccache warm, 3
    interleaved runs each, CPU = container cgroup `usage_usec`, machine loaded): empty `target/` 22-45 s wall,
    150-159 s CPU; seeded 15-19 s wall, 58-61 s CPU; cloning the seed (627 of 887 units, 2.4 GB apparent) is part of
    the 1.7-2.9 s setup. What remains are the workspace crates, which a seed never covers. Before `/target` the seed
    had to leave out the build-script runs above (99-113 s CPU seeded vs 117-123 s empty).
  - unicorn-engine 2.1.3 (`crates/oracle-unicorn`) is built from C by its build script with CMake: about 50 s CPU
    (14 s wall) per Cargo profile that needs it (dev and llvm-cov in the gate). Its build script would also link a
    system library (pkg-config `unicorn` >= 2 first, feature `dynamic_linkage` for a shared one), so libunicorn could
    be built once into the image. Not done: the probe accepts any version >= 2 and ignores the arch features, so the
    image would need its own pin and a guard that it matches Cargo.lock; and one image build replaces the cmake
    crate's per-profile build (Debug at opt-level 0), so the L1 oracle would run different machine code. Seeding
    under `/target` caches the crate's own build, keyed by its version and features in the unit hash, and needs no
    image change.
- Heavy agents: up to `config.max_parallel_subagents` (4); heavy commands take one of N slots ("Queues and
  slots").

## Dashboard (not built yet)
- Static HTML, regenerated by every full run and at the end of each batch. Opened on demand.
- Shows:
  - progress per layer and per peripheral;
  - suite pass rates;
  - perf trend and dev-loop trend;
  - escalations, the human list, spec conflicts, spot-checks;
  - attempts and rejections per skill version.

## Persistence and cleanup
- Only data persists: container images and the cache volume (sccache, downloads, corpus,
  PDFs).
- `./x clean` removes all of it.

## Tooling language
- `./x` (host bootstrap) and the dev tooling (gates, full run, coverage, dashboard) are Python subcommands of
  `./x`; host part stdlib-only, container part runs inside `./x env`. Rust-native checks (layer check,
  benchmarks) live as Rust tests/binaries in the workspace.

## Queues and slots (A-merge-and-slots, human 2026-10-28)
Code: `tools/gate/fifolock.py` (locks, slots), `tools/gate/mergeq.py` (`./x merge`); tests `tools/gate/test_queue.py`.
All state lives in the shared gate cache `~/.cache/sim-gate` (mounted at `/gate`), as flock(2) files: released when the
process ends, however it ends, so a killed process never blocks a queue.
- FIFO lock `<name>.fifo/`: a `counter` file and one ticket file per waiting or holding process. A caller takes ticket
  n = counter + 1 under an flock on the counter (creating and locking its ticket file in the same step), waits until
  the files of all lower tickets are unlocked, holds its own for the critical section and deletes it. Strict arrival
  order; a waiter removes tickets of dead processes it finds. The ticket text names the holder (`pid N since T` or
  `pid N <worktree>`); a waiter announces it once. Users: `merge` (merge-class gate runs: `gate merge|baseline`,
  `full`), `mergeq` (`./x merge`), the gate stages `perf`, `tests-coverage`, `props`, and `slotq` (below).
- Slots: N files `slot-<i>.lock`; N is `slots = N` in `~/.cache/sim-gate/slots.toml` (default 4). A heavy command
  takes one for its whole container run: `./x gate`, `full`, `profile`, `corpus`, `regs`, `l1`, `warm`, and
  `./x env cargo|rustc|python3|valgrind ...` (build, test, profile; also `bash -c`/`sh -c` whose command string
  starts with one of them). An interactive shell or any other program, and the
  benchmark container, take none. Callers queue FIFO on `slotq`; the head looks at the slot files every 0.25 s
  (no other process polls) and the call blocks until it has one. Lock order is always merge lock, then slot.
- Every polite container gets `--cpu-shares=1024` (equal CPU weight, cgroup v2 `cpu.weight`; no hard CPU cap, human
  2026-10-28: a run alone gets the whole host, runs under contention share it equally, and `nice -n 19` keeps the
  desktop first), a fixed `--memory` = (RAM - 10 GiB) / N (with equal `--memory-swap`) and `CARGO_BUILD_JOBS` =
  cores - 3. The slots bound the concurrent heavy runs to N, so N busy slots fill the host's memory share.
- Host-wide cargo job cap (A-gate-stage-select step 2, F; human 2026-10-29; `tools/gate/jobpool.py`, tests
  `tools/gate/test_jobpool.py`): `CARGO_BUILD_JOBS` alone let N busy containers start N times (cores - 3) compiler
  jobs. Now all polite containers draw from one pool of cores - 3 job tokens (`jobserver/token-<i>.lock`, one flock per
  token, so a token dies with its holder). The `./x` client of each container creates a FIFO `jobserver/<pid>-<tag>.fifo`
  (visible in the container as `/gate/jobserver/...`) and sets `CARGO_MAKEFLAGS=--jobserver-auth=fifo:PATH`, cargo's
  jobserver protocol (cargo >= 1.74; the rustc processes it starts cooperate): cargo reads one byte per extra job and
  writes it back. A bridge thread in the client keeps exactly one byte in the FIFO while the pool has a token (it
  fetches the next token when cargo has taken the byte), and a byte written back beyond that one is read out and its
  token returned to the pool at once; so a container holds the tokens of its running jobs plus one spare, an idle one
  at most one, and the client's exit (any way) frees all. Every cargo also runs one job without a token, so the cap is
  cores - 3 plus one job per running cargo. Test binaries that nextest runs are not cargo jobs and are not capped.
  Leftover FIFOs of killed clients (`<pid>-...`, pid gone) are swept by the next client. The benchmark container
  (not polite) has none.
- `./x merge` retries a refused push under its `mergeq` ticket (gates.md "Merging"); `./x merge --ops BRANCH` pushes
  an `ops/`-only branch without taking a ticket (it runs no gate and does not compete for the machine).

## `./x perf` (A-perf-tool, human 2026-10-28)
`./x perf stat|record|report|annotate ARGS` runs `perf ARGS` in the container `./x bench` uses for its counters
(seccomp profile `tools/bench/seccomp-perf.json`, `label=disable`, same image with linux-perf), for the profile
binaries (e.g. `./x perf stat -e instructions:u,cycles:u target/release/<bin> ...`). User-space events only: the
host's `perf_event_paranoid` is 2, so use the `:u` suffix. Unlike the bench container it is polite (CPU weight,
memory share) and takes a slot like other heavy commands. The gates never use it; it is a development aid next to
`./x profile` (deterministic counts first, `perf` for hot spots). Test: `tools/gate/test_warm.py` (command line);
smoke by hand: `./x perf stat -e instructions:u true`.
