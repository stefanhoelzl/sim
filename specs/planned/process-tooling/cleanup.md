# Feature 5: cleanup
State: not started

Status: design and plan, version 1, before its read against the code. Milestone: milestone-process-tooling.md
(specs/planned/rebuild/), feature 5, run by a feature lead (R59). No public API and no crate interface: the feature
moves work lists and the competitor benchmark, rewrites `FAILED_APPROACHES.md`, adds a root `deny.toml`, and updates
pointers and indexes. No task
edits a file before feature 4 has ended (the lead's word); until then only this file is committed.

## State
- Next step: the read against the code of this file; then Q1 to Q3 to the human through the lead.
- Running agents: none.
- Tasks done: none.
- Base of the feature gate: the branch's HEAD when feature 4 ends (written here then).

## What it changes
- `ops/` goes. The backlog moves to `specs/backlog/`, one file per milestone of the rebuild, rewritten as Q1 says:
  each topic moves to the milestone that needs it, to `ideas`, or is dropped as legacy-specific. The capture queue
  moves to `specs/hardware/capture-queue.md`, its numbering kept, because the peripheral specs cite entries by number.
- Everything that names `ops/` follows: `AGENTS.md`, `specs/process/README.md` "Backlog", the coding guidelines' exit
  3, the agent files and skills (`feature-lead`, `reconciler`, `status`, `triage-divergence`), the peripheral specs'
  links, `sources/manifest.toml`, and the comment and test examples of `tools/gate/docs.py`. The gate's docs-only
  rule is already gone (feature 3, `tools/gate/test_frame.py:33`), and no tool reads `ops/`, so the move changes no
  gate code (the bench move changes one tool-input list).
- `FAILED_APPROACHES.md` is cleaned as Q3 says, the dead ends of the spikes and of this milestone are folded in, the
  tags are brought to one vocabulary, and the header no longer names `./x failed --tags`, which `x` doesn't have.
- A root `deny.toml` holds legacy's crate policy with MPL-2.0 allowed for `dynasm-rs` only, as Q2 says. The gate's
  `licenses` check covers the root workspace once CoreMark creates it; nothing in the gate changes for that.
- `bench/` moves to `legacy/bench/` (D1), as the legacy tools went to `legacy/tools/` (R55, GQ1); `./x bench`
  keeps working from there, and everything that names `bench/` follows.
- `specs/README.md` lists `backlog/` and the capture queue; `specs/planned/rebuild/spikes/README.md` names each study
  branch with its tip commit.
- Every row of the milestone's cleanup table is done or has its named follow-up ("Cleanup table" below).

## Design
### specs/backlog/
- One file per milestone, `specs/backlog/<milestone>.md`, named like the milestone's plan file
  `specs/planned/rebuild/milestone-<milestone>.md` once that exists; `ideas.md` holds concepts no milestone has taken.
  The file format is the one `specs/process/README.md` "Backlog" states (topics, items, `Depends on:`, `hold:`); only
  the path changes, and its example uses the rebuild's milestones.
- The backlog files aren't docs files: `tools/gate/docs.py` `DOCS_GLOBS` doesn't match them, so they get no Vale and
  no README check, as `ops/` today; their links are checked, since `LINK_GLOBS` covers `specs/**`. The same holds for
  `specs/hardware/capture-queue.md`. Task 4's oracle tests pin both.
- An item rewritten from legacy keeps its ID and its source in parentheses, and drops paths that no longer exist
  where the item's behavior doesn't depend on them (legacy's code stays readable at the tag `legacy-final`).
- An item a feature lead adds after Q1's table follows the table's rule for its topic (a tool or gate item goes to
  `coremark.md` topic `gate`).

### FAILED_APPROACHES.md
- Kept at the root, an index of dead ends with their reasons. One tag vocabulary in its header, every entry tagged
  from it; `[legacy]` marks an entry whose lesson belongs to a legacy mechanism the rebuild has not rebuilt, so a
  feature that rebuilds the mechanism finds it.
- Each entry as Q3's table classifies it: kept, reworded to the rebuild's terms, marked `[legacy]`, folded into
  another, or dropped (only with the human's yes).
- New entries: the spikes' dead ends and this milestone's (Q3, part B), and the coverage lesson of backlog item
  `A-docs-sync-failed-approaches`.

### deny.toml
Legacy's policy (`legacy/deny.toml`), carried over (R38 Q10): the six target triples of R4, the license allowlist,
`licenses.private` ignored (our crates are `publish = false`, the `A-license` idea), GPL only for the harness-only
`unicorn-engine`, `multiple-versions = "deny"`, and the advisories section. Added: an exception that allows MPL-2.0
for the crates of `dynasm-rs` (`dynasm`, `dynasmrt`) and no other (R38 Q9). The comments name their reasons in the
file, not `specs/architecture/dependencies.md`, which exists only under `legacy/`. Q2 decides the version-specific
`skip` entries.

### bench/ to legacy/bench/
- `git mv bench legacy/bench`: `build.py`, `firmware/{common,coremark-port,embench-port,scenarios,targets}`,
  `renode/`, `results/` (42 files). The firmware corpus (`corpus/`) stays: it is the gate's firmware oracle.
- Each later milestone or feature takes back the benchmark it first needs (D1): CoreMark `coremark-port` and the
  `./x bench` rewrite; TIM the timer scenarios; GPDMA the DMA scenarios; RCC and PWR `s4_startup`; the first
  peripheral milestone `s2_mmio`. What nothing takes back is deleted with `legacy/`. The cleanup table's
  `bench/firmware/` leaves the kept row for a row of its own with this exit.
- Paths that code reads follow, so `./x bench` and `./x bench --build` keep working: `x`'s `bench`
  (`x:1125`), `legacy/bench/build.py`'s `ROOT` and `FW` (`bench/build.py:21-22`), `legacy/tools/bench/bench.py`
  (`:37`, `:42-43`, `:981`), `legacy/tools/bench/test_bench.py` (`:6`, `:11`, `:570`, `:582`), and the legacy
  firmware generators that load `bench/build.py` (`legacy/crates/sim-board-stm32u585/tests/firmware/gen.py:25`,
  `:32`); comments in legacy code follow where they name a path.
- `bench/build.py` stops being a tool input of the gate: `tools/gate/checks/docs.py:18` drops it, since `legacy/` is
  outside the gate (R5); `tools/gate/test_legacy_out.py` gains root `bench/` as a moved path no live tool or `x`
  names, and `./x bench --build` running `legacy/bench/build.py`.
- Text follows: `specs/process/README.md:169` (the tool inputs), the peripheral specs that cite bench firmware
  (gpdma/spec.md:15, rcc/spec.md:14, 283, tim/spec.md:19), `sources/manifest.toml:248-270`,
  specs/planned/rebuild/benchmarks.md:4 (also the stale `tools/bench/README.md`), facts/firmware.md:64, 103, 146,
  and the milestone file's cleanup table. `env/Containerfile:68` stays as it is: it is an `ENV_FILES` input, and its
  tag is the corpus key (R56). The plans of done features (gate-map.md, gate-tiers.md) stay as their record.

## Decisions
- D1 (human, 2026-11-24, relayed by the lead): `bench/` moves to `legacy/bench/` in this feature, as above; each
  later milestone or feature takes back the benchmark it first needs; the rest goes with `legacy/`.

## Questions to the human
### Q4: who takes back embench-port
D1 names no taker for `bench/firmware/embench-port/`, but benchmarks.md:76's compute row measures Embench `crc32`,
`matmult-int`, `huffbench`, and `nbody`. (a, recommended) CoreMark takes it back with `coremark-port`; (b) it goes
with `legacy/` and the compute row is rewritten when a milestone measures it.

### Q1: the backlog onto the rebuild's milestones
Four files. The milestone names follow principles.md "How the work proceeds": CoreMark next, then the peripherals in
order up to the SoC boot. Rule: an item about legacy code, its crates, or its process goes, unless its behavior or
tool still exists in the rebuild; legacy keeps it readable at `legacy-final`.

| Topic (today's file) | Items | Proposed destination | Reason |
|---|---:|---|---|
| code-health (code-quality): `A-merge-lock-test-flaky`, `A-merge-sigterm-test-flaky`, `A-gate-one-git-runner`, `A-tests-live-vale-ini`, `A-invariants-cfg-test`, `A-gate-stray-profraw` | 6 | `coremark.md`, topic `gate` | the tools are the rebuilt gate's (`tools/gate/`); the last two say "verify against the rebuilt gate first" |
| docs-sync: `A-machine-doc-private-links`, `A-private-doc-links`, `A-crate-private-doc-links` | 3, as 1 | `coremark.md`, topic `gate`: `A-rustdoc-warnings`, statement 9's doc build denies rustdoc warnings | the legacy crates' broken links go with legacy; the gap in the doc build stays |
| docs-sync: `A-docs-bare-fences` | 1 | `coremark.md`, topic `gate` | the docs examples' doctests come back with CoreMark's root workspace |
| code-health: `A-bfhfnmign-resume` | 1 | `soc-boot.md`, topic `core-exceptions` | core behavior (DDI0553 §E2.1.294), reworded without legacy's JIT seam |
| code-health: `A-svd-instance-requires` | 1 | `soc-boot.md`, topic `peripheral-specs` | the SVD reader carries over (R38 Q8), and its defect with it |
| docs-sync: `A-docs-sync-on-attr`, `-gpio-reset`, `-rcc-boot`, `-peripheral-specs` | 4, as 1 | `soc-boot.md`, topic `peripheral-specs`: each peripheral feature's reconciler brings its spec to the rebuild's model API | the specs in `specs/hardware/stm32-periph/` stay; their legacy API names go with each peripheral |
| machine-control (machine-interfaces): `A-idle-run-granules` | 1 | `coremark.md`, topic `run-loop` | a run with nothing due ends at once; the run loop is CoreMark's |
| boot-u585 (soc-boot) | 10 | `soc-boot.md`, topic `boot-u585` | chip behavior and spec work, legacy paths reworded |
| firmware-suite (soc-boot) | 1 + steps S6 to S9 | `soc-boot.md`, topic `firmware-suite` | the corpus stays; `./x profile` and `/cache/pyextra` reworded |
| memory-access: `bus-filter-enforcement` | 1 | `soc-boot.md`, topic `memory-access`, still parked | trigger unchanged: the first firmware that enables the MPU |
| pins-and-interfaces (machine-interfaces): `pin-trace-observation`, `v2-uart-mechanism`, `A-chip-muxes`; benchmarks: `A-bench-s2-bitbang` | 4 | `soc-boot.md`, topic `pins-and-interfaces` | GPIO and USART features; `benchmarks.md` has no bit-bang row |
| fw-bridge, hardware-captures (soc-boot) | 7 + 1 | `hardware-captures.md` | the driver-module firmware and the capture design are kept and don't belong to the boot path |
| ideas (all 5 topics) | 18 | `ideas.md`, unchanged but for legacy paths | concepts; `A-license` points at the root `deny.toml` |
| memory-access: `A-ppb-ns-alias` | 1 | `ideas.md`, into `B-trustzone` | comes with TrustZone |
| machine-control: `A-board-files`, `A-parameter-kinds`, `A-gdb-watchpoints` | 3 | `ideas.md`, topic `machine-control` | concepts no milestone has planned |
| CI, benchmarks: `CI-requirements`, `A-bench-portable` | 2 | `ideas.md`, topic `ci` | no CI planned |
| jit-perf: `A-pgo-bolt`, `A-fp-P4` | 2 | `ideas.md`, topic `speed-ideas` | build and FP speed, measured when a milestone needs them |
| reactive-state: `A-poll-fast-forward` | 1 | `ideas.md`, into `B-busy-poll` | the same idea; R9 and R18 rule how it may come |
| guard-arena: `A-guard-arena-design`, `-g0-2`, `-page-edge` | 3, as 1 | `ideas.md`, topic `speed-ideas`, hold: concept, with its measured gains | R4 rules out host faults for MMIO; whether a RAM guard region may fault is for the design that takes it |
| code-health: `A-failed-tags-vocabulary`; docs-sync: `A-docs-sync-failed-approaches` | 2 | done in this feature (task 6) | `FAILED_APPROACHES.md` is this feature's |
| dropped, legacy-specific (code-health): `A-regs-ro-write-warn`, `A-cli-usage-line`, `A-model-api-cortex-m`, `A-scs-register-names`, `A-regs-partial-write`, `A-stubs-debug`, `A-owned-descriptions`, `A-typed-read-requests`, `A-machine-slot-index`, `A-regs-reserved-names`, `A-model-svd-defaults`, `A-accessor-timeline-capture` | 12 | dropped | each names a legacy crate, macro, CLI, or generator the rebuild designs anew |
| dropped (docs-sync): `A-docs-sync-architecture`, `A-docs-sync-chores-check`, `A-pin-planned-prose` | 3 | dropped | legacy docs and legacy's orchestrator chores |
| dropped: ci-native `A-platform-fixes-native`; exceptions-by-design `A-exceptions-by-design`; machine-control `A-typed-hand-back`; pins `A-outside-pin-net` | 4 | dropped | legacy's adapters, named exceptions, and machine API |
| dropped (jit-perf): `A-deferred-flags-design`, `A-hybrid-false-sharing`, `A-interp-after-exception`, `A-generic-slow-path-outlier`, `A-other-host-time` | 5 | dropped | the flags spike settled flags (R38 Q7); the rest measures legacy's engine |
| dropped: reactive-state (10 items besides `A-poll-fast-forward`), hybrid-n2 `A-hybrid-n2` | 11 | dropped | legacy's tracking and hybrid tier; their dead ends are in `FAILED_APPROACHES.md`, and the startup spike settled the tiers (R38 Q7) |

Proposed file heads:
- `coremark.md`: "Goal: the rebuilt core runs CoreMark, measured where the core gains performance."
- `soc-boot.md`: "Goal: boot the full STM32U585 peripheral by peripheral (NVIC and SysTick, RCC and PWR, TIM, GPIO,
  USART, GPDMA, FLASH and ICACHE): unmodified Zephyr samples and STM32CubeU5 examples run." `Depends on: coremark`.
- `hardware-captures.md`: "Goal: settle the HW-CHECK questions on a real STM32U585 through the capture boards."
- `ideas.md`: as today.

### Q2: the deny.toml skips
legacy/deny.toml's `bans.skip` (bitflags 1, hashbrown 0.16, windows-sys 0.52, syn 2) and `skip-tree` (svd-parser)
name duplicates of legacy's dependency tree (Cranelift, prost, svd-parser), which the root workspace doesn't have.
- (a, recommended) Drop them: the root tree has no dependency yet, and an entry comes back with the crate that needs
  it and its reason (dead config otherwise; cargo-deny warns on a skip that matches nothing).
- (b) Carry them over unchanged, as R38 Q10 reads literally.

### Q3: FAILED_APPROACHES.md entries dropped
The classification of every entry and the new dead ends are in
[cleanup-failed-approaches.md](cleanup-failed-approaches.md) (task 6's input): of 215 rows (sections and bullets),
KEEP 74, REWORD 56, MARK-LEGACY 43, FOLD 25 (into ten canonical entries, for example one llvm-cov entry for eleven
coverage traps), DROP 17; Task B adds 55 dead ends (spikes, decisions.md, facts/, this milestone). The 17 drops, each
superseded by a rule now written down or by a mechanism that is gone:
- agent hygiene (Phase A) and the sandbox note: `AGENTS.md` rule 7 and the stop hook; the harness's absolute paths;
- the argument-count note: the `too_many_arguments` lint;
- the full-disk merge block, the old merge gate's missing perf stage, its leftover `target/perf/base-src`, its missed
  MMIO path: worktrees removed at merge, the disk check dropped (R58), statement 5 as it is now;
- the protected-files exemptions keyed on commits, the `spec` branch not based on main, a revert that doesn't clear a
  protected-path violation, the net-diff filter on the protected history, one config read from different refs: the
  oracle check is a net `git diff`, and the gate reads its data from the working tree (R57);
- `target/` before the first `./x` disabling seeding, `/usr/bin/time` measuring podman: no seed, native builds;
- coverage that only proptests reach: testing.md, only unit tests count;
- orchestrator commits mixing `ops/` and specs: the journal is gone, a corrected test is a commit of its own;
- a deviation recorded, not escalated (machdesc-5): process "Catching design issues early" 7;
- a worktree removed while queued for `./x merge`: no merge queue; the merger removes worktrees.
The halves of six mixed bullets that name the `spec` branch, the protected stage, or the add-only rule drop with them.
- (a, recommended) drop the 17 as listed; (b) keep them under a `[legacy]` marker.

## Assumptions about the code
- bench/: 42 tracked files; `x:1125` runs `ROOT / "bench/build.py"` for `./x bench --build`, `x:1127` runs
  `legacy/tools/bench/bench.py`; bench/build.py:21-22 sets `ROOT` (its parent's parent) and `FW`, :24 imports
  `legacy/tools/bench`; legacy/tools/bench/bench.py:37 `ROOT` (parents[3]), :42-43 `bench/results` and
  `bench/renode`, :981 `bench/build.py`; tools/gate/checks/docs.py:18 lists `bench/build.py` as a tool input, pinned
  by tools/gate/test_docs_checks.py:279 (on gate-tiers.md:203's oracle line, ea382c4dd);
  tools/gate/test_legacy_out.py:42-43 `MOVED_PATH` (on gate-tiers.md:200's line, ac1a8bbf1); no gate check reads
  bench firmware (the speed check uses each workspace's perf runners).
- Links are checked over `specs/**` (tools/gate/docs.py:19); `DOCS_GLOBS` (tools/gate/docs.py:22-24) matches neither
  `specs/backlog/*.md` nor `specs/hardware/*.md`, so README and Vale don't apply; test_docs.py:101-105 lists outside
  paths, `ops/a.md` among them, and :180 uses `ops/e.md` as a non-docs file.
- No tool reads `ops/`: outside `legacy/` and fixtures, `ops/` appears only in tools/gate/docs.py:20 (a comment) and
  tools/gate/test_docs.py:102, 180 (examples). The docs-only skip is gone (tools/gate/test_frame.py:33).
- `x` has no `failed` command (grep of `x`); FAILED_APPROACHES.md:2 names `./x failed --tags`.
- The licenses check runs `cargo deny check licenses bans` in each workspace with a `deny.toml` in its directory
  (tools/gate/checks/rust.py:346-363, 377); there's no root `Cargo.toml`, so the root is no workspace until CoreMark;
  `deny.toml` is a tool input, so its change runs the tool tests (tools/gate/checks/docs.py:18).
- legacy/deny.toml holds the policy to carry over (targets, allowlist, private ignore, the unicorn exception, bans,
  advisories); hardware/fw/deny.toml is its own workspace's and stays.
- Links into the capture queue: specs/hardware/stm32-periph/gpdma/conflicts.md:77, tim/spec.md:46-47 (with the
  anchor of tim/conflicts.md:52's heading, which names `ops/hw-capture-queue.md`), tim/tests.md:15 (the same
  anchor), usart/decisions.md:90, 108, 139. Plain mentions: pwr/conflicts.md:20, tim/conflicts.md:52,
  usart/conflicts.md:57, specs/hardware/stm32u585/ref/timing-convention.md:25. Entries cited by number: gpdma 35,
  rcc 36, pwr and rcc 38, usart 34.
- Backlog paths outside `ops/`: specs/hardware/stm32-periph/pwr/decisions.md:115, 129, pwr/spec.md:189
  (`A-rcc-backup-reset`), sources/manifest.toml:435 (`ops/backlog/soc-boot.md`, the item `A-fw-reset-cause`).
- `ops/` in the live instructions: AGENTS.md:25-26, specs/process/README.md:241, 266, .claude/agents/feature-lead.md:46,
  .claude/agents/reconciler.md:36, .claude/skills/status/SKILL.md:3, 25-33, .claude/skills/triage-divergence/SKILL.md:32;
  coding-guidelines.md:91-93 (exit 3, "the workspace that takes up the topic").
- `/status` reads the milestone files `specs/planned/rebuild/milestone-*.md` (.claude/skills/status/SKILL.md:14).
- Vale is on for `specs/architecture/**` (.vale.ini), so task 3's guideline edit runs it; it's off for
  `specs/process/`, `.claude/`, and `AGENTS.md`.
- The fixture copies under tools/gate/testdata/docs/real/ name `ops/` and stay as they are (fixtures of real data).
- The ten `study/rebuild-*` branches exist with the tips backend 82ec68799, cnp 077c3ed57, core dc9ea92fb, dma
  9c8b48276, e2-slowpath 690566231, flags 8bd8825a4, irq 10434280d, mmio c6f09d535, pinned 8adac8823, startup
  dee7a2131; spikes/README.md lists them without commits.

## Mechanisms
| Concept | Today | After | Removed (task) |
|---|---|---|---|
| work not taken yet | `ops/backlog/` | `specs/backlog/` | `ops/backlog/` (1) |
| chip behavior waiting for silicon | `ops/hw-capture-queue.md` | `specs/hardware/capture-queue.md` | the old file (2) |
| dependency policy of the root workspace | `legacy/deny.toml`, outside the gate | root `deny.toml` | `legacy/deny.toml` goes with `legacy/` (R46, not this feature) |
| the competitor benchmark's firmware and builder | `bench/` at the root, a tool input of the gate | `legacy/bench/`, outside the gate; taken back per D1 | root `bench/` (7) |
| finding dead ends by area | `./x failed --tags` in the header, no such command | one tag vocabulary, read with grep | the header's command (6) |

## Cleanup table
| Row | Exit |
|---|---|
| `legacy/` | the tag and the per-feature deletion (R46): CoreMark and each peripheral feature |
| `tools/` | done (feature 3) |
| `specs/process/`, `.claude/` | done (feature 4) |
| `AGENTS.md`, `CLAUDE.md` | done (feature 4) |
| `env/`, `x` | done (features 2, 3); the container is cut down by a CoreMark follow-up (milestone feature 3) |
| `ops/` | tasks 1 to 3 |
| `FAILED_APPROACHES.md` | task 6 |
| `bench/` (D1, out of the kept row) | task 7; each benchmark's later taker per D1, the rest with `legacy/` |
| kept rows | nothing to do |

## Tasks
- [ ] Task 1: backlog
- [ ] Task 2: capture queue
- [ ] Task 3: pointers and indexes
- [ ] Task 4: docs scope tests
- [ ] Task 5: deny.toml
- [ ] Task 6: failed approaches
- [ ] Task 7: bench to legacy
- [ ] Task 8: rebuild texts

| Task | Builds | Files | Waits for |
|---|---|---|---|
| 1 backlog | the four files of Q1; `ops/backlog/` removed | `specs/backlog/*.md`, `ops/backlog/*.md`, `sources/manifest.toml` | feature 4's end, Q1 |
| 2 capture queue | `git mv` to `specs/hardware/capture-queue.md`; paths inside it that moved point to their place now; the links and mentions above, the tim heading and both anchors to it; pwr's backlog pointers to `specs/backlog/soc-boot.md` | `ops/hw-capture-queue.md`, `specs/hardware/capture-queue.md`, `specs/hardware/stm32-periph/{gpdma,pwr,rcc,tim,usart}/*.md`, `specs/hardware/stm32u585/ref/timing-convention.md` | feature 4's end |
| 3 pointers and indexes | every live `ops/` pointer above; the process's "Backlog" example on the rebuild's milestones; exit 3: "a backlog item in the file of the milestone that needs it in `specs/backlog/`, under the topic its work belongs to, or a new topic; the feature that takes the topic owns it"; the indexes; the branch tips | `AGENTS.md`, `specs/process/README.md`, `specs/architecture/coding-guidelines.md`, `.claude/agents/{feature-lead,reconciler}.md`, `.claude/skills/{status,triage-divergence}/SKILL.md`, `specs/README.md`, `specs/planned/rebuild/spikes/README.md` | feature 4's end, Q1 (the names) |
| 4 docs scope tests | oracle tests (test writer): `specs/backlog/*.md` and `specs/hardware/capture-queue.md` are no docs files, a broken link in either fails `links`; the `ops/` examples replaced. Implementer: the comment at tools/gate/docs.py:20 | `tools/gate/test_docs.py` (oracle), `tools/gate/docs.py` | feature 4's end |
| 5 deny.toml | the root `deny.toml` as designed, Q2 applied | `deny.toml` | Q2 |
| 6 failed approaches | Q3's table applied, the new entries, the vocabulary | `FAILED_APPROACHES.md` | Q3 |
| 7 bench to legacy | oracle tests (test writer): `test_legacy_out.py` (root `bench/` moved; `./x bench --build` runs `legacy/bench/build.py`), `test_docs_checks.py` (`bench/build.py` no tool input). Implementer: the move and the code paths of "bench/ to legacy/bench/" | `tools/gate/test_legacy_out.py`, `tools/gate/test_docs_checks.py` (oracle); `bench/`, `legacy/bench/`, `x`, `tools/gate/checks/docs.py`, `legacy/tools/bench/*.py`, `legacy/crates/sim-board-stm32u585/tests/firmware/*.py` | feature 4's end |
| 8 rebuild texts | the milestone file's `Plan:` line for feature 5 and its cleanup table (D1); benchmarks.md, facts/firmware.md to `legacy/bench/` | `specs/planned/rebuild/{milestone-process-tooling,benchmarks}.md`, `specs/planned/rebuild/facts/firmware.md` | task 7, Q4 |

Text that tasks 1 to 3 own also takes task 7's paths: task 1 `sources/manifest.toml:248-270`, task 2 the peripheral
specs' bench citations, task 3 `specs/process/README.md:169`; each of them then waits for task 7's merge too.

- Tasks 4 to 7 start at once when their waits clear, each in a temporary worktree next to the workspaces
  (`f5-t<n>`, from the branch's HEAD), removed at merge; tasks 1 and 2 after task 7 merges, task 3 after tasks 1 and
  7. No two tasks share a file. After task 7's and task 4's test writers commit, the lead moves the `Oracle tests:`
  lines of gate-tiers.md that name `test_legacy_out.py` and `test_docs_checks.py` to the new commit, and writes
  this plan's lines.
- Text tasks (1, 2, 3, 5, 6, 8): one author, one reviewer; the author runs the task gate. Task 5's author also runs
  `cargo deny check licenses bans` with the new file on a scratch workspace outside the repository (one crate
  depending on `dynasmrt`, one on another MPL-2.0 crate) and reports both results; nothing of it is committed.
- Task 4: the test writer commits first, the lead writes its `Oracle tests:` line, then the implementer (a cheaper
  model, on trial) and a task review. Its tests pass before the implementer starts; they pin the design's scope rule.
- Task 7: the same order, with an Opus implementer (the move touches `x` and legacy tools whose tests live in
  `legacy/`); the implementer also runs `legacy/tools/bench/test_bench.py` through `./x test-tools` or `uv run
  --no-project` and reports it, though it is outside the gate (R5).
- Task 1's author re-reads `ops/backlog/` at its start and places any item added after Q1 by the table's rule.

The task gate: `./x gate --tier task --base <branch commit the task starts from> --plan
specs/planned/process-tooling/cleanup.md`. The feature gate: `--tier feature --base <the base above>`.

## Trial of the cheaper implementer
| Task | Model | Gate failures | Review findings |
|---|---|---|---|

## Fixes and their sizes
None yet.
