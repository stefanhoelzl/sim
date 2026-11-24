# Milestone: process and tooling

Status: agreed by the human (R45, R46). The first milestone of the rebuild, before CoreMark. Built on
specs/process/README.md (written from the process draft, version 2, and the human's answers PR2-Q1 to PR2-Q6 in
decisions.md), the cleanup table the human agreed (below), and principles.md.

## Goal
At the end, the repository works the way the rebuild will work for every later milestone: the process is written
and agreed, the agents and skills follow it, builds are native, the gate runs in tiers,
and nothing left over from legacy's process or tooling is in the way. No simulator code is written in this milestone.

Done when:
- `specs/process/` describes the agreed process (task, feature, milestone; oracle tests first; reviews by finding
  size; the gate tiers), and the agent files and skills match it;
- `AGENTS.md` is a short map and the only instruction file Claude Code and other agents load;
- the build is measured in the container and natively, one build and two at once (R50);
- `./x gate` runs the tiers of specs/process/README.md "Tiers" on the rebuilt tree, natively, with the container only for
  external builds;
- every row of the cleanup table is done or has its named follow-up.

## The cleanup table (agreed, decisions.md)
| Path | Files | Decision |
|---|---:|---|
| `legacy/` | 1 463 | a tag `legacy-final` on the tree at this milestone's start keeps all of it readable; each later feature deletes the legacy parts it replaced (CoreMark the engine, IR, and backend; each peripheral feature its legacy model), so `legacy/` is empty after the last peripheral feature |
| `tools/` (gate, docs, bench, plan check) | 330 | rewritten for the gate tiers and native builds; the parts only legacy used go (plan check, the old docs checks) |
| `specs/process/`, `.claude/agents/`, `.claude/skills/` | 11 + 10 | rewritten for the agreed process: the roles, the task loop, the agent files |
| `AGENTS.md`, `CLAUDE.md` | 2 | `AGENTS.md` becomes the short map; no `CLAUDE.md` (a symlink only if Claude Code doesn't read `AGENTS.md`) |
| `env/`, `x` | 6 | the container only for building external tools; `x` without `./x env` for Rust |
| `ops/` | 6 | the backlog moves to `specs/backlog/`, next to `specs/planned/` and `specs/architecture/` (not taken, designed, built), rewritten onto the rebuild's milestones: each topic moves to the milestone that needs it, to `ideas`, or is dropped as legacy-specific (a dead end goes to `FAILED_APPROACHES.md`); the hardware capture queue moves to `specs/hardware/capture-queue.md`; `ops/` is removed, and what refers to it (the gate's docs-only rule, `/status`, `specs/process/`, `AGENTS.md`) changes in feature 5 |
| `FAILED_APPROACHES.md` | 1 | kept; cleaned, and the spikes' dead ends folded in |
| `specs/hardware/`, `sources/`, `corpus/`, `tests/vectors`, `hardware/` | | kept: chip knowledge, oracles, firmware |
| `bench/` | 42 | moves to `legacy/bench/`; each later milestone or feature takes back the benchmark it first needs (CoreMark `coremark-port`, `embench-port`, and the `./x bench` rewrite; TIM the timer scenarios; GPDMA the DMA scenarios; RCC and PWR `s4_startup`; the first peripheral milestone `s2_mmio`), and the rest goes with `legacy/` (D1 of specs/planned/process-tooling/cleanup.md) |

## Features, in order

Each feature runs under the process it defines as far as it exists: oracle tests first where a feature has code (the
gate's own tests), one review by a fresh reviewer with rounds by finding size, and the gate tier the feature can
already run.

### 1. The process, agreed
- process.md brought up to date with the decisions since version 2: the names task, feature, milestone (replacing
  part and slice); a feature plan read once by a fresh reviewer, more only on major findings (PR2-Q2); the review
  rule that ended this design's rounds (open findings become required tests after rounds find holes only in their own
  fixes, R42); principles over contracts (R44); compaction points.
- One review, then the human agrees it. Everything after this feature follows it.
- Output: the agreed process text, ready to become `specs/process/` in feature 4.

### 2. Native builds, measured first
Plan: specs/planned/process-tooling/native-builds.md

Scoped to the Rust build (R49), with plain native cargo and no build cache (R50); plan:
specs/planned/process-tooling/native-builds.md, evidence: spike-native-cache.md next to it.
- Measure first: the legacy workspace's build in the container, against the spike's native rows.
- Then: the cargo tools installed natively from `env/versions.toml`; Unicorn's C library built once in the toolbox
  if its row shows the gain; `./x cargo` running native cargo in a systemd scope (memory cap, CPU weight, nice).
- Measure again, natively, one build and two at once. Fewer test binaries per crate, the larger lever, is a design
  item of the CoreMark milestone, which also decides the profile set of the root `Cargo.toml`.

### 3. The gate in tiers
Plan: specs/planned/process-tooling/gate-tiers.md

- `./x gate` rewritten for the tiers of specs/process/README.md "Tiers" (task, feature, milestone), natively, on the rebuilt
  tree (`legacy/` outside it, R5).
- The gate's other tools natively (Vale, arm-none-eabi-gcc, valgrind, QEMU, testfloat), without the container paths
  (`/opt/vale`, `/sources`, `/cache`); the five target triples in `rust-toolchain.toml`; the speed baseline
  recaptured with the native valgrind. The container image stays unchanged (R56: its tag is the corpus key): it keeps
  its Rust and cargo tools for the corpus build, `./x hw`, `./x vectors`, and `./x bench`, and is cut down when the
  last of these leaves it (a follow-up of the CoreMark milestone, which rewrites `./x vectors` and `./x bench`).
- New checks: the oracle tests a task may not touch (a `git diff` on the paths of the plan's `Oracle tests:` line
  since its commit, PR2-Q1); the speed baseline records the valgrind version; coverage and Vale on the touched
  files at the task tier (R7); no disk check (R58).
- `./x` runs its Python through `uv` (a `uv` shebang), with a command for the tool tests, so agents run tools only
  through `./x` (R51).
- The tool tests that still name pre-legacy paths (test_bench: crates/sim-board-stm32u585/tests/firmware/gen_perf.py;
  test_firmware: crates/sim-machine/tests/firmware.py; broken since d646a121f moved them under `legacy/`) are
  rewritten or removed with the tools they test. On the host, 37 of the 530 tool tests fail (test_vale, test_mutants, test_invariants,
  test_docs_api, test_firmware), most likely for tools only the container has; the native gate makes them pass or
  removes them.
- Gone: the plan check and the docs checks only legacy used.
- The gate's own tests first (tooling guidelines: temporary repositories, fixture copies), then the gate.

### 4. Agents, skills, and the map
Plan: specs/planned/process-tooling/agents-and-map.md

- `specs/process/` written from feature 1's text; `.claude/agents/` and `.claude/skills/` rewritten for the roles
  of specs/process/README.md "Roles" (lead, feature lead, merger, spike agent, test writer, implementer, reviewer,
  extractors and reconciler, mechanical helper), with the how-to of specs/planned/process-tooling/agents-and-map.md,
  each with the guidelines it needs loaded per role, not every guideline in every agent.
- A Claude Code stop hook that reports an agent's own background tasks still running when it stops (D3 of
  specs/planned/process-tooling/agents-and-map.md).
- `AGENTS.md` as a map of about 100 lines: what the project is, where things are, the rules without exceptions;
  `CLAUDE.md` removed, with no symlink, and `AGENTS.md` loaded by the session's own settings (D4 of that
  plan).
- The coding guidelines' passages on legacy mechanisms (the cell-tracking recorder, the register image, the named
  legacy hot paths, the unit list) rewritten to the principles, the rest unchanged (R11).

### 5. Cleanup
Plan: specs/planned/process-tooling/cleanup.md

- `ops/` moved as the table says (the backlog to `specs/backlog/`, one file per milestone), and the guidelines'
  pointers into the old process updated with it (exit 3's "`## Topic:`" becomes the milestone's file in
  `specs/backlog/`); `FAILED_APPROACHES.md` cleaned and the spikes' dead ends folded in (for example: a last-write
  cap, interest keyed on "disabled", whole-cache flushes on S-6 learning, Cranelift's `preserve_all` return value).
- `bench/` moved to `legacy/bench/` as the table says, with `./x bench --build` running from there.
- A root `deny.toml` with the legacy crate policy (R38 Q10), MPL-2.0 allowed for `dynasm-rs` only (R38 Q9).
- `specs/README.md` and the indexes updated; the study branches listed in `specs/planned/rebuild/spikes/README.md`.

## Measured in this milestone
The rows of feature 2, before and after; the gate's time per tier on the rebuilt tree; the number of instruction
lines every agent loads before and after feature 4 (the map and the per-role guidelines). The rows are in
[measurements.md](../process-tooling/measurements.md).

## Decisions
- MT-Q1 (human): the human decides when `re-write` merges into `main`.
- MT-Q2 (human yes): the features in the order above, the process first.
- The `legacy/` and `ops/` rows as the cleanup table says (human yes, R46).
