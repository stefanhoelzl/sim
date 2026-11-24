# Feature 5: cleanup
State: in progress

Status: design and plan, version 3, after two reads against the code (67035d095, 05f9d1237). Milestone: milestone-process-tooling.md
(specs/planned/rebuild/), feature 5, run by a feature lead (R59). No public API and no crate interface: the feature
moves work lists and the competitor benchmark, rewrites `FAILED_APPROACHES.md`, adds a root `deny.toml`, and updates
pointers and indexes. No task
edits a file before feature 4 has ended (the lead's word); until then only this file is committed.

## State
- Next step: the feature gate after the review's fixes; then the end report to the lead. Feature gate at 2b3715cad: gate pass 165 s; mutants: no Rust change in scope.
- Running agents: the merger, the feature gate after the review's fixes.
- Tasks done: 5 (2b3715cad), 4 (51970ff24), 3 (8075de681), 1 (a3b2f141c), 7 (c00d85a5e), 6 (70b1ad11e), 8 (7f614ba91), 2 (28be792da); each task gate pass, review accepted after small fixes.
- Base of the feature gate: c14e88266 (the branch when feature 4 ended).

## What it changes
- `ops/` goes. The backlog moves to `specs/backlog/`, one file per milestone of the rebuild, rewritten as Q1 says:
  each topic moves to the milestone that needs it, to `ideas`, or is dropped as legacy-specific. The capture queue
  moves to `specs/hardware/capture-queue.md`, its numbering kept, because the peripheral specs cite entries by number.
- Everything that names `ops/` follows: `AGENTS.md`, `specs/process/README.md` "Backlog", the coding guidelines' exit
  3, the agent files and skills (`feature-lead`, `reconciler`, `status`, `triage-divergence`), the peripheral specs'
  links, `sources/manifest.toml`, and the comment and test examples of `tools/gate/docs.py`. The gate's docs-only
  rule is already gone (feature 3, `tools/gate/test_frame.py:33`), and no tool reads `ops/`. Gate code changes in two
  places: the bench move's tool-input list, and, if Q5 says so, the link check's scope.
- `FAILED_APPROACHES.md` is cleaned as Q3 says, the dead ends of the spikes and of this milestone are folded in, the
  tags are brought to one vocabulary, and the header no longer names `./x failed --tags`, which `x` doesn't have.
- A root `deny.toml` holds legacy's crate policy with MPL-2.0 allowed for `dynasm-rs` only, as Q2 says. The gate's
  `licenses` check covers the root workspace once CoreMark creates it; nothing in the gate changes for that.
- `bench/` moves to `legacy/bench/` (D1), as the legacy tools went to `legacy/tools/` (R55, GQ1); `./x bench --build`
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
  no README check, as `ops/` today. The same holds for `specs/hardware/capture-queue.md` and all of
  `specs/hardware/**`. Their links are not checked today: `docs_check` reads only docs files
  (tools/gate/docs.py:509), and `LINK_GLOBS` (:19) only selects among them (:475). Q5 decides whether the link check
  widens to every Markdown file under `LINK_GLOBS`; task 4's oracle tests pin the answer.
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
- Paths that code reads follow, so `./x bench --build` keeps working: `x`'s `bench` (`x:1125`),
  `legacy/bench/build.py`'s `ROOT` and `FW` (`bench/build.py:21-22`), `legacy/tools/bench/bench.py` (`:37`, `:42-43`,
  `:981`), `legacy/tools/bench/test_bench.py` (`:6`, `:11`, `:570`, `:582`), the legacy firmware generators that load
  `bench/build.py` (`legacy/crates/sim-board-stm32u585/tests/firmware/gen.py:25`, `:32`, whose `ROOT` is `legacy/`,
  so they resolve after the move unchanged),
  `legacy/tools/gate/gate_legacy.py:9, 34, 37`, and `legacy/tools/docs/gen.py:45`. Comments and docs in `legacy/`
  that name a `bench/` path stay as they are (legacy is reference only and goes feature by feature).
- The full `./x bench` run is broken already and stays so: `legacy/tools/bench/bench.py:982-984` runs cargo in the
  repository root, which has no `Cargo.toml`. CoreMark's `./x bench` rewrite (D1) replaces it.
- `bench/build.py` stops being a tool input of the gate: `tools/gate/checks/docs.py:18` drops it, since `legacy/` is
  outside the gate (R5). `tools/gate/test_legacy_out.py` gains root `bench/` as a moved path that no live tool or `x`
  names, matched where `bench/` starts a path (not after `/`, a word character, or `-`, so `legacy/bench/` and
  `tools/bench/` don't match), and checks that `./x bench --build` runs `legacy/bench/build.py`. That scan reads the
  test modules too (`test_legacy_out.py:69-71`, `:206-209`), so the example strings `"bench/x.md"`
  (test_docs.py:103) and `"bench/other.py"` (test_docs_checks.py:281) become paths outside root `bench/`; one test
  writer writes tasks 4's and 7's oracle tests in one commit, so the pattern and the examples meet in one place.
- Text follows: `specs/process/README.md:169` (the tool inputs), the peripheral specs that cite bench firmware
  (gpdma/spec.md:15, rcc/spec.md:14, 283, tim/spec.md:19), `sources/manifest.toml:248-270`,
  specs/planned/rebuild/benchmarks.md:4 and :76 (also the stale `tools/bench/README.md`), facts/firmware.md:64, 103,
  146, and the milestone file's cleanup table. `env/Containerfile:68` stays as it is: it is an `ENV_FILES` input, and
  its tag is the corpus key (R56). The plans of done features (gate-map.md, gate-tiers.md) and the historical record
  in facts/process.md (its `ops/` mentions at :12, 67-68, 91, 93, 113) stay as written; the one exception is
  gate-tiers.md's `Oracle tests:` lines, which the lead moves to the new oracle commit.

## Decisions
- D1 (human, 2026-11-24, relayed by the lead): `bench/` moves to `legacy/bench/` in this feature, as above; each
  later milestone or feature takes back the benchmark it first needs; the rest goes with `legacy/`.
- D2 (human, 2026-11-24, R62, relayed by the lead): Q1 the backlog table as proposed; Q2 (a) the legacy skips
  dropped; Q3 (a) the 17 entries dropped; Q4 (a) CoreMark takes back embench-port with coremark-port; Q5 (a) the
  link check widens to every Markdown file `LINK_GLOBS` matches, and task 2 repoints the 143 links. Where this file
  offers a branch of Q2 to Q5, the (a) branch holds.
- D3 (lead, 2026-11-24): feature 4's leftovers join this feature: the old process words in coding-guidelines.md
  "Design quality and dead code" ("the part waits", "the item's files", "the workspace that takes up the topic",
  "the next item builds on it"; "search the workspace" means the Cargo workspace and stays) go to task 3 with the
  backlog move; the `./x failed` line (FAILED_APPROACHES.md:2) is task 6's; the mentions of process.md in
  specs/planned/rebuild/guideline-check.md:5, 59 and reuse.md:26 point at specs/process/README.md in task 8.

## Questions to the human
### Q5: the link check's scope
Gate statement 9 says links resolve, and `LINK_GLOBS` names `specs/**`, but the check reads only docs files
(tools/gate/docs.py:509), so no link in `specs/hardware/**` (the peripheral specs, the reference notes) or in a
backlog file is checked. Measured with a shell scan at 67035d095: 143 relative links in 37 files of `specs/hardware/`
point nowhere, mostly at legacy's architecture docs and crate paths (`specs/architecture/external-interfaces.md`,
`docs/reference/interfaces/uart.md`, `crates/sim-board-stm32u585/spec/ref/...`), which moved under `legacy/` or went.
- (a, recommended) Widen the link check to every Markdown file `LINK_GLOBS` matches: task 4 becomes a gate change
  (oracle tests that fail on today's code), and a mechanical task points the 143 links at their place under `legacy/`
  or at the rebuild's file, or drops a link whose target is gone. The peripheral specs are the knowledge the
  rebuild keeps; their links then stay correct.
- (b) Keep the check on docs files: the backlog, the capture queue, and `specs/hardware/**` stay unchecked, task 4
  pins that, and the broken links become a backlog item for the peripheral features.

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
| fw-bridge, hardware-captures (soc-boot) | 8 + 1 | `hardware-captures.md` | the driver-module firmware and the capture design are kept and don't belong to the boot path |
| ideas (all 5 topics) | 20 | `ideas.md`, unchanged but for legacy paths | concepts; `A-license` points at the root `deny.toml` |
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

Dead ends of the dropped items (the milestone's rule): the dropped code-health, docs-sync, ci-native, machine, and pins
items are debts or open fixes of legacy code, not approaches that failed, so they add none. The jit-perf, reactive-
state, and hybrid drops have theirs already: "A-region-flags" (FAILED_APPROACHES.md:437), the reactive-state sections
(:458 to the end of that series), and the hybrid tests (:207); task 6 keeps them as Q3's table classifies them.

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
- `DOCS_GLOBS` (tools/gate/docs.py:22-24) matches neither `specs/backlog/*.md` nor `specs/hardware/**`, so README and
  Vale don't apply; `docs_check` reads only docs files (:509), and the link check runs over those that `LINK_GLOBS`
  (:19) matches (:475), so these files' links aren't checked today; 143 relative links in 37 files of
  `specs/hardware/` point nowhere (shell scan at 67035d095). test_docs.py:101-105 lists outside paths, `ops/a.md` and
  `bench/x.md` among them, and :180 uses `ops/e.md` as a non-docs file.
- `test_legacy_out.py` scans every Python file under `tools/`, test modules included, and `x` (:69-71, :206-209).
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
| which Markdown the link check reads | docs files only (docs.py:509) | under Q5 (a): every file `LINK_GLOBS` matches | nothing removed: the scope widens (4) |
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
- [x] Task 0: oracle tests (0a 85d3d812d, 0b a54a731c4)
- [x] Task 1: backlog
- [x] Task 2: hardware specs
- [x] Task 3: pointers and indexes
- [x] Task 4: link scope
- [x] Task 5: deny.toml
- [x] Task 6: failed approaches
- [x] Task 7: bench to legacy
- [x] Task 8: rebuild texts

| Task | Builds | Files | Waits for |
|---|---|---|---|
| 0 oracle tests | two commits by the test writer, each on the branch right before its task. 0a, for task 7: root `bench/` moved, matched as "bench/ to legacy/bench/" says; `./x bench --build` runs `legacy/bench/build.py`; `bench/build.py` no tool input (test_docs_checks.py:20 docstring, :279); the examples `"bench/x.md"` (test_docs.py:103) and `"bench/other.py"` (test_docs_checks.py:281) moved outside root `bench/`. 0b, for task 4: as Q5 decides (below); the examples `ops/a.md`, `ops/e.md` (test_docs.py:102, 180) replaced; test_docs_checks.py:16's scope text to the answer | 0a: `tools/gate/test_legacy_out.py`, `tools/gate/test_docs_checks.py`, `tools/gate/test_docs.py`; 0b: `tools/gate/test_docs.py`, `tools/gate/test_docs_checks.py` | 0a: feature 4's end; 0b: 7 merged, Q5 |
| 1 backlog | the four files of Q1; the corpus and benchmark sources' pointers | `specs/backlog/*.md`, `ops/backlog/*.md`, `sources/manifest.toml` | 7 merged, Q1 |
| 2 hardware specs | `git mv` to `specs/hardware/capture-queue.md`, paths inside it that moved pointing to their place now; the capture-queue links and mentions above, the tim heading and both anchors to it; pwr's backlog pointers to `specs/backlog/soc-boot.md`; the bench citations to `legacy/bench/`; under Q5 (a), every other link in `specs/hardware/**` that points nowhere, pointed at its place under `legacy/` or the rebuild's file, or dropped where the target is gone (a mechanical helper may do this part) | `ops/hw-capture-queue.md`, `specs/hardware/**/*.md` | 7 merged, Q1, Q5 |
| 3 pointers and indexes | every live `ops/` pointer above; the process's "Backlog" example on the rebuild's milestones; the tool inputs at `specs/process/README.md:169`; exit 3: "a backlog item in the file of the milestone that needs it in `specs/backlog/`, under the topic its work belongs to, or a new topic; the feature that takes the topic owns it"; the indexes; the branch tips | `AGENTS.md`, `specs/process/README.md`, `specs/architecture/coding-guidelines.md`, `.claude/agents/{feature-lead,reconciler}.md`, `.claude/skills/{status,triage-divergence}/SKILL.md`, `specs/README.md`, `specs/planned/rebuild/spikes/README.md` | 1, 2, 7 |
| 4 link scope | as Q5 decides (below); the texts at tools/gate/docs.py:4-5, 18, 20 to the answer | `tools/gate/docs.py` | 0b; its task gate after 1 and 2 merge |
| 5 deny.toml | the root `deny.toml` as designed, Q2 applied | `deny.toml` | 0a's line, Q2, 4 merged |
| 6 failed approaches | Q3's table applied, the new entries, the vocabulary | `FAILED_APPROACHES.md` | 0a's line, Q3 |
| 7 bench to legacy | the move and the code paths of "bench/ to legacy/bench/" | `bench/`, `legacy/bench/`, `x`, `tools/gate/checks/docs.py`, `legacy/tools/bench/*.py`, `legacy/tools/gate/gate_legacy.py`, `legacy/tools/docs/gen.py`, `legacy/crates/sim-board-stm32u585/tests/firmware/*.py` | 0a |
| 8 rebuild texts | the milestone file's `Plan:` line for feature 5, its cleanup table (D1), and its stale "features 3 and 4" at :29; benchmarks.md, facts/firmware.md to `legacy/bench/` | `specs/planned/rebuild/{milestone-process-tooling,benchmarks,guideline-check,reuse}.md`, `specs/planned/rebuild/facts/firmware.md` | 7, Q4 |

Removes: task 1 `ops/backlog/`; task 2 `ops/hw-capture-queue.md`; task 7 root `bench/` and the `TOOL_FILES` entry
`bench/build.py`. No task changes a hot path, so none measures anything.

Task 4 under Q5:
- (a): `Tree` (tools/gate/docs.py:378) gains the texts of the Markdown files that `LINK_GLOBS` matches and that aren't
  docs files, empty by default; `docs_check` fills it; `check` runs `link_findings` over them as well. The README
  directories, `section_findings`, the diagram check, and the length warning keep reading the docs files only. The
  callers outside the gate (legacy/tools/gate/docs_legacy.py:237, 259-260, legacy/tools/docs/test_gen.py:475) keep
  working through the default. 0b tests through `docs_check` on a fixture worktree (`Repo`, test_docs.py:93-95): a
  broken link in `specs/backlog/x.md` or `specs/hardware/x.md` fails `links`; these files get no README,
  section, or diagram finding, and `docs.vale_files` leaves them out. They fail on today's code.
- (b): no code change but the texts, which say the check reads docs files only; 0b pins that the backlog and
  `specs/hardware/**` are outside every docs check.

Order, from the gate's rule that a change to a tool input runs every tool test at the task tier
(tools/gate/checks/docs.py:18-19, 49-53): an oracle commit whose tests fail until its task merges stops every other
task that touches a tool input (tasks 4, 5, 7) from passing its gate. So those three run one after the other:
- 0a, then the lead writes task 7's `Oracle tests:` line and moves gate-tiers.md's lines that name the three test
  files to 0a, in one branch commit; task 7 starts from that commit, which is its `--base`.
- Task 6 starts after 0a's line (it touches no tool input). After task 7 merges: tasks 1, 2, and 8 start, each from the branch's HEAD then, which is its `--base`;
  0b and its line follow the same way, then task 4. Task 4's task gate runs after tasks 1 and 2 merge: it rebases onto the
  branch, and the commit it rebased onto is its `--base`, so the lead's plan edits stay outside its range.
- Task 5 after task 4 merges; task 3 after tasks 1, 2, and 7.
- Each oracle commit that touches a path of an earlier line moves that line too (0b moves task 7's line for
  test_docs.py and test_docs_checks.py).
- Each task runs in a temporary worktree next to the workspaces (`f5-t<n>`), removed at merge. No two tasks share a
  file; 0a and 0b share test files, one after the other.
- Text tasks (1, 2, 3, 5, 6, 8): one author, one reviewer; the author runs the task gate. Task 5's author also runs
  `cargo deny check licenses bans` with the new file on a scratch workspace outside the repository (one crate
  depending on `dynasmrt`, one on another MPL-2.0 crate) and reports both results; nothing of it is committed.
- Task 4: a cheaper implementer, on trial, then a task review. Task 7: an Opus implementer (it touches `x` and legacy
  tools whose tests live in `legacy/`), then a task review; it also runs `legacy/tools/bench/test_bench.py` through
  `uv run --no-project` and reports it, though it is outside the gate (R5).
- Task 1's author re-reads `ops/backlog/` at its start and places any item added after Q1 by the table's rule.

Oracle tests: 85d3d812d tools/gate/test_legacy_out.py
Oracle tests: a54a731c4 tools/gate/test_docs.py tools/gate/test_docs_checks.py

The task gate: `./x gate --tier task --base <branch commit the task starts from> --plan
specs/planned/process-tooling/cleanup.md`. The feature gate: `--tier feature --base <the base above>`.

## Trial of the cheaper implementer
| Task | Model | Gate failures | Review findings |
|---|---|---|---|
| 7 | Opus | 0 | 0 |
| 4 | Sonnet (cheaper, on trial) | 0 | 1 small (a docstring line over 120 columns) |

## Fixes and their sizes
- Read 1 (67035d095), 9 findings: large: the link check reads only docs files, so the backlog's and
  `specs/hardware/**`'s links were never checked; the design now says so and Q5 decides the scope (1). Medium: one
  test writer commits tasks 4's and 7's oracle tests on the branch before any task, and the lead writes the lines in
  one branch commit that every task starts from (2); task 7's pattern and the example strings in one place (3); the
  legacy code that reads `bench/` (`gate_legacy.py`, `docs/gen.py`) in task 7, legacy comments and docs stay (4);
  only `./x bench --build` keeps working, the full run is broken already (5); the dropped items' dead ends routed
  (6). Small: waits (7), Q1's counts (8), text drift: the record exception, milestone:29, benchmarks.md:76,
  facts/process.md (9).
- Read 2 (05f9d1237, full), 6 findings, no large: medium: the task order deadlocked on the tool tests (oracle tests
  that fail until their task merges stop every other tool-input task), so the oracle commits come one per task and
  tasks 7, 4, 5 run in a row; task 4's rebased `--base` stated (1); task 4 under Q5 (a) detailed: where the link-only
  texts live, what stays on docs files, the test level, the legacy callers (2). Small: the scope texts named (3),
  test_docs_checks.py:20 (4), removals and "measures nothing" (5), line numbers (6). Both mediums sit in read 1's
  fixes; a fresh reader reads them.
- Read of the v3 fixes (8f7739dcb): accepted, 3 small, fixed: docs.py:509 restored; the table's waits match the
  order (tasks 1, 2, 6 after task 7 merges); task 4's gate after tasks 1 and 2 merge, and Vale pinned through
  `docs.vale_files`. The read ends: no large fix open, every medium fix read.
- Feature review (one share and consistency, at 1e50699d4): 3 small, fixed by the lead: `A-gate-one-git-runner`
  names the functions instead of drifted lines; "hw-capture-queue" in the decisions files becomes "hardware-capture
  queue entry N" (the requirement notes in gpdma/spec.md and rcc/spec.md go to `A-docs-sync-peripheral-specs`, an
  accepted spec's text); legacy/README.md lists `bench/` and `tools/`. Backlog: `A-capture-queue-name` (coremark).

## Left over
- `A-capture-queue-name` (coremark.md, exit 3): two files carry the name hardware-capture queue; pre-existing.
- The old queue name in three requirement notes (soc-boot.md `A-docs-sync-peripheral-specs`, exit 2: an accepted
  spec's text, the peripheral feature's reconciler).
- The legacy hybrid tier's flaky test (old FAILED_APPROACHES.md:231): legacy code, outside the gate (R5), no item.
- The full `./x bench` run is broken since feature 3 (cargo in a root without `Cargo.toml`): CoreMark's `./x bench`
  rewrite (D1, coremark.md has the benchmark take-back through the milestone file).
