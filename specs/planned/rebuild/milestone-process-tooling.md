# Milestone: process and tooling

Status: agreed by the human (R45, R46). The first milestone of the rebuild, before CoreMark. Built on process.md
(the process draft, version 2, and the human's answers PR2-Q1 to PR2-Q6 in decisions.md), the cleanup table the
human agreed (below), and principles.md.

## Goal
At the end, the repository works the way the rebuild will work for every later milestone: the process is written
and agreed, the agents and skills follow it, builds are native and shared across worktrees, the gate runs in tiers,
and nothing left over from legacy's process or tooling is in the way. No simulator code is written in this milestone.

Done when:
- `specs/process/` describes the agreed process (task, feature, milestone; oracle tests first; reviews by finding
  size; the gate tiers), and the agent files and skills match it;
- `AGENTS.md` is a short map and the only instruction file Claude Code and other agents load;
- a cold gate and a second worktree's gate are measured before and after the build fixes, and the second worktree
  hits the shared cache;
- `./x gate` runs the tiers of process.md section 8 on the rebuilt tree, natively, with the container only for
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
| `ops/` | 6 | the backlog moves to `specs/backlog/`, next to `specs/planned/` and `specs/architecture/` (not taken, designed, built), rewritten onto the rebuild's milestones: each topic moves to the milestone that needs it, to `ideas`, or is dropped as legacy-specific (a dead end goes to `FAILED_APPROACHES.md`); the hardware capture queue moves to `specs/hardware/capture-queue.md`; `ops/` is removed, and what refers to it (the gate's docs-only rule, `/status`, `specs/process/`, `AGENTS.md`) changes in features 3 and 4 |
| `FAILED_APPROACHES.md` | 1 | kept; cleaned, and the spikes' dead ends folded in |
| `specs/hardware/`, `sources/`, `corpus/`, `tests/vectors`, `hardware/`, `bench/firmware/` | | kept: chip knowledge, oracles, firmware |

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
- Measure first, on the current tree: a cold gate's time, a second worktree's gate at the same commit, the sccache
  hit rate, the disk per worktree, and two and four gates at once (their time, and whether a time-limited test
  fails).
- Then: Rust builds, tests, coverage, lints, and callgrind natively in the `dev` toolbox; the cargo tools (sccache,
  mold, nextest, llvm-cov, mutants, machete, Vale) pinned in a lock file and installed locally; Rust pinned by
  `rust-toolchain.toml`; the container only to build the firmware corpus, QEMU, Renode, and Unicorn's C library once
  per version into `~/.cache/sim-dev`, and for Playwright fetches of untrusted pages.
- sccache: a larger cache sized by the disk, `SCCACHE_BASEDIRS` at the workspaces' root, `CARGO_INCREMENTAL=0` for
  agent and gate builds; fewer profiles (test, one optimized profile for property tests and the speed check, the
  coverage build, release only for `./x bench`); a worktree's `target/` removed with it.
- Measure again, the same rows. A change that doesn't improve its row goes.

### 3. The gate in tiers
- `./x gate` rewritten for the tiers of process.md section 8 (task, feature, milestone), natively, on the rebuilt
  tree (`legacy/` outside it, R5).
- New checks: the oracle tests a task may not touch (a `git diff` on the paths of the plan's `Oracle tests:` line
  since its commit, PR2-Q1); the speed baseline records the valgrind version; coverage and Vale on the touched
  files at the task tier (R7); a gate that finds the disk too full says so instead of failing like a code failure.
- Gone: the plan check and the docs checks only legacy used.
- The gate's own tests first (tooling guidelines: temporary repositories, fixture copies), then the gate.

### 4. Agents, skills, and the map
- `specs/process/` written from feature 1's text; `.claude/agents/` and `.claude/skills/` rewritten for the roles
  of process.md section 7 (lead, merger, spike agent, test writer, implementer, reviewer, extractors and
  reconciler, mechanical helper), with the how-to of process-howto.md, each with the guidelines it needs
  loaded per role, not every guideline in every agent.
- Claude Code hooks for the rules a tool can check (process-howto.md "Hooks").
- `AGENTS.md` as a map of about 100 lines: what the project is, where things are, the rules without exceptions;
  `CLAUDE.md` removed after checking that Claude Code reads `AGENTS.md` (else a symlink).
- The coding guidelines' passages on legacy mechanisms (the cell-tracking recorder, the register image, the named
  legacy hot paths, the unit list) rewritten to the principles, the rest unchanged (R11).

### 5. Cleanup
- `ops/` moved as the table says, and the guidelines' pointers into the old process updated with it (exit 3's
  "`## Topic:`" becomes the milestone's file in `specs/backlog/`); `FAILED_APPROACHES.md` cleaned and the spikes'
  dead ends folded in (for example: a last-write cap, interest keyed on "disabled", whole-cache flushes on S-6
  learning, Cranelift's `preserve_all` return value).
- A root `deny.toml` with the legacy crate policy (R38 Q10), MPL-2.0 allowed for `dynasm-rs` only (R38 Q9).
- `specs/README.md` and the indexes updated; the study branches listed in `specs/planned/rebuild/spikes/README.md`.

## Measured in this milestone
The rows of feature 2, before and after; the gate's time per tier on the rebuilt tree; the number of instruction
lines every agent loads before and after feature 4 (the map and the per-role guidelines).

## Decisions
- MT-Q1 (human): the human decides when `re-write` merges into `main`.
- MT-Q2 (human yes): the features in the order above, the process first.
- The `legacy/` and `ops/` rows as the cleanup table says (human yes, R46).
