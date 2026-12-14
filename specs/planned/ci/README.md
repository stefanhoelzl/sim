# Milestone: CI, the full gate on GitHub and a scoped gate locally

Status: done, features 1 to 5; merged into `main` (1a83a802c). The human agreed the design (2026-12-09); the
milestone read found 15 findings, each fixed here or decided by the human the same day.

A milestone reaches `main` through a pull request whose full gate runs on GitHub Actions. Locally, `./x gate` and
`./x check` run only what a change can affect. To get there, `x` becomes a thin dispatcher over stage modules, and
each pinned tool becomes a module that installs itself on first use, so a fresh machine, the CI runner included,
needs no `./x tools`.

```text
 ./x <command> ──► stage module ──► tool modules ──► ~/.cache/sim-dev
   (dispatch)      gate, check,      path(): fetch or build on first use,
                   bench, ...        under a lock, sha-checked; run(); env()

 feature branch ──► ./x gate (scoped: the change against the merge-base with main)
 milestone PR   ──► GitHub Actions: ./x gate --full ──► green + the human ──► /ship merges
 push to main   ──► GitHub Actions: ./x gate --full (the merged tree; warms main's caches)
```

## Goal
Done when:
- each pinned tool is a module `tools/tool/<name>.py` that installs the tool when it is missing, and `./x tools` is
  gone;
- stage modules call pinned tools only through tool modules, and `x` calls only stage modules, for every command;
- `x` runs no systemd scope; run without a terminal, a stage runs in a process group of its own, which `x` kills on
  SIGINT, SIGTERM, or SIGHUP; from a terminal, `x` execs it;
- `./x gate` and `./x check` skip a check when the change against the merge-base with `main` can't reach it, and
  `./x gate --full` runs every check;
- the speed check runs on every host with the CPU flags `bench.tools()` requires, whatever its CPU model;
- a GitHub Actions workflow runs `./x gate --full`, the speed check included, on every pull request, on every push to
  `main`, and on demand, and uploads the summary and the logs;
- the process, `AGENTS.md`, `env/README.md`, the tooling guidelines, the testing guidelines, and the reviewer's
  agent file describe this state;
- `/ship-init` has set up `.ship/` from the workflow, its local gate `./x gate`, and the milestone's own pull request
  passes the workflow.

Out of scope: hosts other than x86-64 Linux (ideas.md, `CI-requirements`); the branch ruleset and the required checks,
which `/ship-init` sets up; `./x mutants`, `./x bench-reference`, `./x hw`,
`./x corpus`, and `./x vectors` in CI; the containers' CPU and memory settings (`env_command`, `x:128`).

## Concepts
- **Tool module:** `tools/tool/<name>.py`, one per pinned tool. It reads its pin from `env/versions.toml`.
  `path()` returns the tool's executable and installs it first when it is missing: one lock per tool, so parallel
  worktrees wait instead of racing; a sha-checked download; a build where the tool needs one. `run(args, ...)` runs
  it. `env()` returns what a caller adds to `PATH`, for the tools that cargo finds by name (`cargo-nextest`,
  `cargo-llvm-cov`, `cargo-deny`, `cargo-machete`, `cargo-mutants`) and for mold. A missing tool on a machine without
  network fails in one line. One shared fetch module (download, sha256, the cache layout) serves the tool modules
  and `env/fetch.py`.
- **Stage module:** what one `x` command does: the gate and the check, the benchmark build, `./x bench`,
  `./x bench-reference`, `./x mutants`, the tool tests, the vectors, the fuzzing, cargo, and the container commands.
  It calls pinned tools only through tool modules; host programs (podman, git, uv, cc, cmake, valgrind) stay as
  they are.
- **Dispatcher:** `x` parses the command and calls its stage module; it holds no tool or install code.
- **Scoped gate:** the default `./x gate` and `./x check`. The change is the paths that differ between the
  merge-base with `main` and the working tree, uncommitted edits included. The unit is a whole check, never a part of
  one: each check has a skip list of paths known not to reach it, and it runs unless every changed path is on that
  list. A path no list names runs every check. The groups: each workspace's Rust checks (for `hardware/fw/` also the
  root crates it depends on by path, `hardware/fw/Cargo.toml:108`, `:110`), the speed check with the root
  workspace's, and the tool tests. The link check and Vale run on every change, on the whole tree.
- **Full gate:** `./x gate --full`, every check on everything, as `./x gate` today.
- **Synthetic CPU:** the CPU valgrind shows the measured program in place of the host's; valgrind 3.22.0 gives every
  host with the CPU flags `bench.tools()` requires the same one, so the counts don't depend on the CPU model. Another
  `rustc`, valgrind, or C library still fails the check with "write it anew" (`tools/gate/speed.py`, `judge`).

## Features
Proposed; each design note may split or merge them.

| # | Feature | Status |
|---|---|---|
| 1 | [Tool modules and stage modules](tool-modules.md): a module per pinned tool and the shared fetch, the stages through them, `x` a dispatcher; `./x tools` and the systemd scope deleted | done |
| 2 | [The scoped gate](scoped-gate.md): `./x gate` and `./x check` on the change against the merge-base with `main`, `./x gate --full`, the speed check skipped on a foreign host | done |
| 3 | [The workflow](workflow.md): `.github/workflows/`, the caches, the artifacts; the end of a milestone in the process README, `AGENTS.md` rule 8, the limits, and the ideas backlog | done: its runs on `ci` (below) |
| 4 | [The slow unit tests under a target with margin](cheaper-vector-tests.md): the first CI run aborted five `sim-vectors` tests at the watchdog's 300 ms under coverage; every crate's tests at 150 ms or more of run 1 get under a measured target, the limit stays (the human, 2026-12-10) | 4a: done; 4b ([the generator](cheaper-generator.md)): done, 4 tests over 200 ms left to 4c; `./x gate` pass 345 s at 55764f027; 4c ([the redesign](generator-redesign.md)): done, every `sim-vectors` test at most 150 ms on the runner |
| 5 | [The speed check in CI](speed-in-ci.md): callgrind's counts are the same on every x86-64 host with AVX2, so the `cpu` key and the host skip go, and the workflow installs valgrind (the human, 2026-12-10) | done, its CI run with the milestone's pull request |

The order holds: feature 2 scopes the stages that feature 1 builds, and feature 3 runs the gate of feature 2. Feature 4
comes from feature 3's first run; the workflow's test runs wait for it. Each
feature updates the docs that state a fact it changes, in the same commit: feature 1 `env/README.md`, the tooling
guidelines, and `AGENTS.md`'s commands; feature 2 the process README's gate section, `specs/architecture/testing.md`,
and the reviewer's "every check passed" (`.claude/agents/reviewer.md:53`) for skipped checks; feature 3 the rest.

### Feature 1: tool modules and stage modules
- Tool modules for mold, cargo-nextest, cargo-llvm-cov, cargo-mutants, cargo-machete, cargo-deny, Vale with its
  styles and dictionaries, the Arm GNU toolchain, QEMU with the bench peripherals' device,
  Unicorn, Renode, the bench Unicorn runner, and the bench peripherals' library. Their install code moves out of `x`
  (`x:197-651`); each tool keeps its place under `~/.cache/sim-dev`, so a warm cache stays valid.
- Every path to a pinned tool outside the tool modules goes: `tools/bench/core.py:11`, `tools/bench/build.py:32`,
  `tools/bench/sims/unicorn.py:5`, `:16`, `tools/bench/sims/renode.py:24`, `:50` (which reads Renode's pin itself),
  `tools/gate/mutants.py:30`, `tools/gate/docs.py:102`, the `PATH` that `cargo_env` builds (`x:681-687`), and the
  hint "./x tools installs it" (`tools/bench/reference.py:158`). The QEMU tool module owns the key of the QEMU tree,
  `tools/bench/peripherals/qemu_tree.py:12`, which `x` imports today (`x:46-47`).
- Deleted: `./x tools` (`x:1032-1049`); the systemd scope with `scope_command`, `stop_scope`, `new_unit`,
  `cpu_weight`, and the native `nice`, `ionice`, and `CARGO_BUILD_JOBS` share (`x:653-745`); native commands run
  without them; without a terminal each runs in a process group of its own that `x` kills on a signal, as
  `bench_reference_code` does today (`x:972-998`), so stopping `x` by its PID stops its children (`AGENTS.md` rule
  7). `env/README.md` "Machine" and "Native builds" change with them.
- The design note settles: where the stage modules of today's inline commands live (cargo, vectors, fuzz, the
  container commands); how plain `cargo` outside `x` (an editor's) finds mold, which `tools/linker/cc-mold` takes
  from `~/.cache/sim-dev/bin` and which no longer arrives through `./x tools`; how `env/fetch.py`, which is part of
  the image's tag (`x:48`), uses the shared fetch.

### Feature 2: the scoped gate
- The measurement ([scoping-measurement.md](scoping-measurement.md)) found crate-level scoping not worth its
  mechanism: any change to a root crate affects at least 6 of its 9 crates through the dev-dependency cycles, which run
  99 % of the unit tests, about 8 % saved; nearly all the saving comes from whole checks (a design-only change needs
  only the docs checks, 2.5 s; `hardware/fw/` 38 s; the tool tests 31.5 s). So the gate skips whole checks (the
  human, 2026-12-09), and needs no crate graph, no declared inputs, and no coverage on a part of a workspace.
- The skip lists are the design note's, checked against the misses the measurement found: `hardware/fw/tests/cover.rs`
  through `#[path]`, `hardware/fw/README.md` as crate docs with doctests, the bench class's build inputs
  (`tools/bench/build.py`, the Arm GCC module, the benchmark sources in `sources/manifest.toml`), `tools/linker/cc-mold`,
  and what the tool tests read (every workspace manifest, `bench/firmware/*/expected.txt`,
  `bench/reference/reference.json`). `./x mutants` keeps its own diff: it needs a patch against its `--base`, not
  the paths of a change (design read).
- The speed check read the host's CPU model before it built or ran anything, so a foreign host needed no valgrind;
  feature 5 deleted that skip ([speed-in-ci.md](speed-in-ci.md)).
- The summary names each skipped check with its reason.

### Feature 3: the workflow and the process
- One gate workflow on `ubuntu-24.04` beside `.github/workflows/ssh-runner-ubuntu.yml`, with its setup steps
  and a cargo cache key of its own (the human, design read): `pull_request`, `push` to `main`, and `workflow_dispatch`. Steps: checkout, uv,
  the Rust toolchain from `rust-toolchain.toml`, the caches, `./x gate --full`, the summary into the job's step
  summary, and `target/gate-summary.txt` with `target/gate-logs/` as an artifact kept 14 days, on every run.
- Hardening: `permissions: contents: read`, no secrets, `pull_request` and never `pull_request_target`, a
  concurrency group per ref that cancels a superseded run except on `main`, a job timeout. Actions are referenced by
  their tag.
- Caches: `~/.cache/sim-dev` keyed by `env/versions.toml` and the tool modules; cargo's registry keyed by
  `Cargo.lock` and the toolchain. No target directory: `actions/checkout` sets every file's mtime to the checkout, so
  cargo rebuilds every path crate anyway (FAILED_APPROACHES.md:832-834), and a restored `llvm-cov-target` brings stale
  instrumented executables into coverage (:273-277). A pull request reads its own caches and `main`'s, which the
  push to `main` writes.
- The process README: the end of a milestone (the pull request's workflow green, a local `./x bench` against `main`
  whose benchmarks the lead names when asking for the merge, and the human's approval; `/ship` pushes, opens, and
  merges) and the limits ("There is no CI" goes; "nothing stops a push to main" stays until the
  ruleset). `AGENTS.md`: rule 8. `specs/backlog/ideas.md` `CI-requirements`: CI on x86-64 Linux exists.

## Measurements
- Feature 1 (session-timing.py from the milestone's start): wall 1.1 h for the lead and 1.1 h of subagents, of them
  0.1 h in reviews; gate pass 198 s on the author's tip.
- Feature 2, before its design note: [the scoped gate's saving](scoping-measurement.md) on memory-access's features.
- Feature 2 (session-timing.py from 2026-12-09 20:00 UTC): 2.1 h of subagents, of them 1.4 h the measurement and
  0.1 h in reviews; `./x gate --full` pass 168 s on the author's tip.
- Feature 3, its runs on `ci` under a temporary push trigger, the human's go for the pushes (2026-12-10): run 1 found the
  slow tests (feature 4) and a tool test that built QEMU; run 3 a coverage gap of non-incremental builds (the gate's
  coverage build now incremental); run 4 (48578259164) the first green, cold: the job 9 min 30 s, the gate 8 min 3 s,
  the caches saved 579 MiB (cargo) and 469 MiB (tools) in 55 s, 73 GB of 145 GB free, `target` 13 GB; run 5
  (48580576632) cached: 7 min 47 s, the gate 7 min 16 s, both caches hit; a superseded run cancelled (48582394353);
  a broken link red with its summary and logs uploaded (48582628977). `timeout-minutes` 15. sccache measured and
  dropped (FAILED_APPROACHES.md, "sccache in CI"), and so was `rust-cache` ("`Swatinem/rust-cache` in CI"); the
  runners came on five CPUs (Intel Xeon 6975P-C, Platinum 8573C and 8370C, AMD EPYC 9V74 and 9V45), which move the
  gate by about 20 %.

## Risks
- The cold full gate on a hosted runner (4 vCPU, 16 GB) takes an estimated 20 to 40 minutes; feature 3 measures it
  and sets the job timeout from the measurement.
- The unit tests' watchdog (300 ms of CPU, 30 s of wall time per test) and the gate's 180 s per test binary
  (`tools/gate/gate.py:34`) have run only on the 16-thread development machine; feature 3's first run shows whether
  they hold on 4 vCPU. A change of those limits is the human's decision (`AGENTS.md` rule 9).
- A skip list can name a path that does reach its check; the full gate on the pull request is the backstop.

## Decisions
- The local gate is scoped and CI's gate is full. Why: the full gate once per milestone on a clean machine, and
  cheap gates per feature.
- Pull requests and manual runs run the gate; a push to `main` only fills the caches that pull requests read (the
  human, 2026-12-10, after the merge). Why: the ruleset merges only an up-to-date pull request whose gate passed, by
  rebase, so the merged tree is the one already checked; without the run on `main`, every pull request's first run
  would be cold (9.5 min against 7.8 min).
- One pull request per milestone, through `/ship`. Why: the milestone is the unit that reaches `main`.
- Hosted `ubuntu-24.04`, x86-64 Linux only. Why: free for a public repository, clean on each run; the other hosts
  stay parked.
- The speed check runs in CI, inside the one gate job, no parallel job (the human, 2026-12-10). Why: under valgrind
  glibc and Rust's feature detection see valgrind's synthetic CPU, and all 55 benchmarks gave identical counts on four
  hosts of three CPU models ([speed-in-ci.md](speed-in-ci.md)); it costs 27 s to 30 s and apt's valgrind 20 s to
  40 s.
- Tools install on first use, through one module per tool; `./x tools` goes. Why: a machine fetches only what its
  commands need, and CI needs no install step.
- `x` dispatches to stage modules, and stage modules call tool modules. Why: one place per tool and per command.
- The systemd scope goes; only a process-group kill on signals replaces it, with no priority, job share, or memory
  cap. Why: the human's choice for simplicity; the group kill keeps `AGENTS.md` rule 7 (milestone read).
- A milestone ends with its pull request's workflow green and the human's approval; the speed line comes from the
  workflow's summary, with no local `./x bench` (the human, 2026-12-10). Why: the workflow runs the speed check.
- `/ship-init` runs after feature 3, before the milestone's pull request, with `./x gate` as its local gate. Why: it
  reads the workflow, and its gates must not repeat the gate's checks.
- Scoping by whole checks with skip lists, no crate graph; the docs checks always. Why: the measurement, crate-level
  scoping saved about 8 % on memory-access's features (the human, 2026-12-09).
- CI caches no target directory. Why: the checkout's mtimes rebuild the path crates anyway, and stale instrumented
  executables would reach coverage (milestone read).
- Actions by tag, not by SHA. Why: the human's choice.
