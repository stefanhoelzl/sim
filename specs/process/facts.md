# Facts: the development process as a system, and what it cost

Repo: re-write worktree, HEAD 3b90b4008 (2026-11-21). origin/main at fcf5ca0dd (2026-11-17).
"RS" = reactive-state scratchpad (`.../workspaces-reactive-state/a44438ed-.../scratchpad/`).
M = measured (counted from files or git), E = estimate or classification by sampling.

## 1. The process as it stands

### Steps (specs/process/README.md)
| Step | What | Goal it serves (README:9-14 lists 1 correct, 2 human decides, 3 little attention, 4 fast, 5 parallel) |
|---|---|---|
| Backlog topic | `ops/backlog/<milestone>.md`, one workspace per topic, merged "within a few days" (README:32, 241-266) | 2, 5 |
| fetch-source | workspace agent fetches vendor docs first so extractors don't collide (README:39-42) | 1, 5 |
| 1 Design | doc changes on branch first; design.md with public API word for word, "Assumptions about the code" (file:line each), "Mechanisms" (README:44-62); spike for any unbuilt mechanism (README:59-62) | 1, 2 |
| 2 Design review | fresh reviewers in ~1,000-line shares + consistency reviewer; one share walks the 2-3 most-touched modules; then human reads docs/ and public API word for word in pinned tabs (README:63-69) | 1, 2 |
| 3 Plan | fixed form (parts <=60 lines, `Files:`/`Removes:`/`Tests:`, `Cost:` for hot paths with callgrind counts measured on the part's base), `./x plan-check`, then fresh plan reviewers; a design hole goes back to the design and is re-reviewed (README:70-77, 106-127) | 1, 4 |
| 4 Implementation | implementer self-reviews diff before each commit; a fresh part review per part (batches up to ~1,000 lines) before the next part builds on it (README:78-85) | 1 |
| 5 Checkpoints | implementer runs gate; fresh reviewers in ~5,000-line shares (README:86-90, 135-140) | 1 |
| 6 Last review | whole change in 5,000-line shares; `./x mutants` once; reviewer reads every test change, samples ~5 spec requirements against cited pages, runs `cargo deny check advisories` (README:91-99) | 1 |
| 7 Merge | sync, `./x merge` runs the gate on that tree, fast-forward push; one line to human (README:100-105) | 1, 3 |

Review rules (README:129-161): findings sorted hole vs text; fix size large/medium/small decides re-review (large =
full review again; medium = fresh reviewer per fix); the author records each fix's size first; a plan/diff review
also ends after two full rounds whose holes lie only in the previous round's fixes.
Topic in phases (README:162-187): design binds end state; deviations get plan entries (`DV…`) with removing phase;
each phase rebases, ends at a checkpoint with gate + review.
Process change rule (README:294-297, commit 3b90b4008): an agent adds no step, check, or limit; it raises it.
Human-accepted risks listed at README:299-311.

### Roles (README:20-29; .claude/agents/)
Workspace agent (talks to human, designs, plans, dispatches, merges); implementer (implementer.md, 72 lines:
self-review checklist of tests-can-fail, silent failure, stale text, seams, implementer.md:21-33); reviewer
(reviewer.md, 138 lines: 6 design checks + 6 named design-quality rules, 9 plan checks, 11 diff steps, verdict
<=25 lines); extractor x2 (blind to each other); reconciler (merges extractions, decides later behavior questions).
All four agents run on `model: opus` (agent frontmatter). Six skills (.claude/skills/).

### Gate statements (README:189-233; tools/gate/gate.py:655-658) and what each protects
| # | Statement | Protects |
|---|---|---|
| 1 | build x86-64 + type-check 5 other platforms | portability |
| 2 | all tests incl. property tests | correctness (goal 1) |
| 3 | real firmware (corpus) boots | correctness against real images |
| 4 | 100 % region coverage per listed file | "a green test means that" (goal 1) |
| 5 | not slower: callgrind Ir per workload vs `tools/gate/perf-baseline.json`, limit 2 % (RS gate9.log) | speed |
| 6 | generated files match generators | consistency |
| 7 | fmt + clippy (+pedantic set, complexity limits, invariant-reason checks) | design quality |
| 8 | crate-dependency layer rules, `__private` | architecture |
| 9 | doc examples compile, links resolve | docs correctness |
| 10 | licenses, no unlisted duplicate versions | legal/deps |
| 11 | no unused deps (machete) | dead code |
| 12 | Vale doc style on docs/ and specs/architecture/ | writing quality |
Gate tooling: tools/gate/*.py 9,581 lines; gate.py 706; `x` 444 (M, wc). md-only trees run 6, 7, 9, 12 only
(README:213-214). A timed-out test gets one retry.

### Rules the process enforces (coding-guidelines.md, testing.md)
No run-time checks in product code except named `invariant-not-enforced` exceptions (coding-guidelines "Invariants
by structure"); clippy complexity limits (cognitive <=10, <=60 lines, nesting <=4, <=5 args); no allocation on a
long named list of hot paths, each with a counting-allocator test ("Runtime hygiene"); one mechanism per concept,
replace-don't-add, no new debt with three exits ("Design quality and dead code"); Public API checklist with ~50
Rust API Guideline IDs; 100 % region coverage from unit tests only (testing.md:143-146); mutation run 30-min cap,
sampled beyond (testing.md:119-133).

## 2. History: how the process grew

Project start 2026-10-15 (first commit). Three eras (M, git):
- **Orchestrator era, 10-15 to 11-04.** One orchestrator session, global "slots" for agents, a FIFO merge queue,
  `ops/journal.jsonl`, `ops/state.json`, `ops/human-list.md`; agents planner, design-reviewer, process-auditor,
  reporter (removed in 54cf2565e, ed05905d3). The versioned table `ops/process-changes.md` (at 54cf2565e^) has
  26 versions in 20 days.
- **Lean rewrite, 11-05.** 163d0051d writes the lean text; 54cf2565e deletes the old tooling and records:
  481 files, -42,158 lines.
- **Workspace era, 11-05 to now.** Changes come from the reactive-state workspace's experience.

Size of process text (specs/process + .claude/agents + .claude/skills + CLAUDE.md, M via git ls-tree):
10-16: 1,012 lines; 10-20: 1,118; 10-25: 1,185; 10-28: 3,321; 10-31: 3,639; 11-03: 5,099; 11-04: 4,658;
11-05 (after rewrite): 740; 11-17: 911; 11-21: 965.

Commits touching process files (specs/process, agents, skills, AGENTS.md): 228 total (M). Per day peaks:
10-27: 23, 10-28: 31, 10-29: 28, 10-30: 21, 11-02: 21, 11-03: 14. Since 11-05: ~25 process commits, 16 of them
changing README/agents rules (M, `git log --since=2026-11-05 -- specs/process/README.md .claude/agents`).

### Main additions and triggers (process-changes.md at 54cf2565e^, WHY column; commit bodies)
| When | Addition | Trigger |
|---|---|---|
| v2 10-16 | extractor granularity rule, global timing convention, "omission hunter" replaces 2nd planner for simple peripherals | USART pilot: 91 vs 123 requirements, invented timing instants, "double extraction costly" |
| v3 10-18 | design-quality rules, complexity limits, dead-code lints | **agent failure**: duplicate `oracle-unicorn` crate, duplicate Size/AccessKind, unfixed allocation; "gate rewards minimal changes" |
| 10-18 | check `merge-base --is-ancestor` before hand-back | **agent failure**: implementer claimed rebased, was 9 commits behind (FAILED_APPROACHES.md:29-31) |
| 10-20 | delete `target/` of agent worktrees; `df -h` before gate | **failure**: ~40 worktrees x 5-11 GB filled disk, gate failed like a code failure (FAILED_APPROACHES.md:130-132) |
| Phase A | EOF/timeouts on sockets, stop monitors before hand-back | **agent failure**: `tail -f` left running; QEMU probe looped 51 min at 99 % CPU (FAILED_APPROACHES.md:16-22) |
| v13 10-27 | one full merge gate per implementer | measured: 549 transcripts, implementer merge gates 21 h (~4 per agent), 118 red full re-runs, 8 agents 370 h idle |
| v14 10-28 | merge without gate rerun when main moved only by ops/ | review ran 3 full gates (~10 min extra) because ops commits moved main |
| fcca9a03d 10-28 | "turn-waste fixes": 10 rules (turn budget, read files once, no polling, report size) | human, token review |
| v15 10-28 | every human question tracked in ops/human-list.md | human: decisions got lost between sub-agent reports |
| v17 10-30 | no new debt, three exits | debt list grew to 34 entries from SHORTCUTS lines |
| v18 10-30 | token budget 500 k, steps sized to one agent | **agent failure**: M5 handed off non-compiling tests at the 100-turn limit |
| 10-29/30 | merge-tooling, gate reuse, stage selection, slots (1a8306cfa, ec31a2e20, 0159c63a3) | gate contention |
| 10-29 | never `/tmp`; clean target/ at return (6133e2bdd, 6686f7e6e) | human |
| v5/v6 10-31 | slot filling explicit duty; review by risk, bundle small items | human saw a slot idle ~20 min; 206 dispatches for ~53 items (~4 agents/item), reviews 30-65 k tokens regardless of size |
| v22 11-02 | one workspace per topic, one review per item, one end review | "no orchestrator bottleneck, no hand-written records" |
| 11-05 | lean process (163d0051d) | human; replaces all of the above machinery |
| 11-08 | topic in phases (3fa6ac70b); holes vs text, fix size decides re-review (255566803, 040b04a42, 3635a5e8f) | RS design review rounds |
| 11-10 | spikes before design review; review end condition after two rounds of fix-only holes (f6e96c885, human) | RS plan reviews not converging |
| 11-11 | wait by PID, not `pgrep -f` (566a1444e); stop background work (233b3668b) | **agent failure**: wait loops that never end |
| 11-16 | part review after each part; 5,000-line shares at checkpoints (3c1b37281) | RS |
| 11-17 | design "Assumptions about the code", plan form + `./x plan-check`, implementer self-review (c0111e5d9) | RS measured: **87 plan reviews, 6-10 rounds per phase, holes flat across rounds, ~1,350 implementation findings**; plan holes mostly design facts never checked against the code; implementation findings mostly stale text, tests that can't fail, silent sentinels |
| 11-17 | "Mechanisms" section; design-quality rules checked by name (fcf5ca0dd) | ~30 one-mechanism/speculative-generality findings in diffs, almost none in designs |
| 11-20 | `Cost:` field for hot-path parts (6239d777e); profiling to sub-agents (cf62f03a2) | human |
| 11-21 | part without `Cost:` measures nothing (2b61607b5); agents add no own steps (3b90b4008) | the RS workspace agent had added its own rules: per-part full merge checks, sub-checkpoint 4b (RS plan.md:4112) |

Rules added in reaction to an agent failure (from the table): design-quality/complexity rules (v3), rebase check,
target/ cleanup, socket timeouts and background-process hygiene (twice: Phase A, 11-11), token budget (v18),
test-weakening rules ("never weaken a test", from A-model-v3 and A-core-ppb rejections, FAILED_APPROACHES.md:98-113),
silent-narrowing rule for test writers (FAILED_APPROACHES.md:124-128), ops/ only by orchestrator
(FAILED_APPROACHES.md:411-416), escalate deviations instead of "as built" (FAILED_APPROACHES.md:308-313),
implementer self-review checklist (c0111e5d9), "no own process steps" (3b90b4008).

## 3. Cost per step (evidence)

### Commit mix (M, subjects)
- origin/main, 4,338 commits 10-15..11-17. Subject `ops:` = 2,405 (55 %); up to 11-04 it is 2,405 of 4,119
  (58 %); after 11-05, 0 (rule "No commit exists only for tracking", README:37). `docs` 297, `process` 65, Merge 33.
  `ops:` commits per day peaked at 396 (10-28), 270 (10-29), 245 (10-27).
- Current branch over origin/main: 1,235 commits 11-06..11-21, 28 merges, ~95 subjects naming a review/fix/round,
  7 process. Diff: 1,423 files, +235,154/-161,992; crates/ +223,362/-159,439; *.md +13,354/-2,798.
- Product throughput after the rewrite: since 11-05 one topic merged end to end, hardware-capture-fw (11-13..11-16,
  FAILED_APPROACHES.md:636); reactive-state started 11-06, not merged on 11-21, its own estimate "phase 6 done
  18-30 Dec, merge ~1-15 Jan" (RS plan.md:3735). README:32 says a topic merges "within a few days".

### Gate (M, RS scratchpad: 30 distinct gate summaries found)
- Wall time: min 63 s, median ~677 s (11 min), max 3,864 s (64 min). 12 pass, 18 fail.
- Statement durations over 27 runs: tests mean 398 s (max 1,344), coverage mean 167 s (max 834), speed mean 127 s
  (max 377). Example (gate9.log): build 96, tests 383, firmware 82, coverage 196, speed 125, generated 28, lints 31,
  docs 27 s; total 970 s.
- Failing statements across those runs: speed 12, coverage 7, tests 5, style 4, docs 3, lints 2, unused-deps 1,
  firmware 1. Speed is the most frequent red.
- Orchestrator era: implementer merge gates 21 h over 549 transcripts, 118 red full re-runs (process-changes v13);
  a docs sync gate ~5-10 min blocked dispatch (v12).
- Beside the gate, the RS workspace ran its own "merge checks" per part (mcfx7/all.sh, coverage) until the human
  removed them 11-21 (RS plan.md:4098-4113); "18 unit timeouts all passed in the props run" (RS plan.md:3725).

### Reviews and plans (M from RS plan.md and files; the other agent covers RS in depth)
- 87 plan reviews, 6-10 rounds per phase, ~1,350 implementation findings (c0111e5d9 body).
- Phase 4 plan: 14 drafts, 11 plan-review rounds, ended by the two-clean-round rule (RS plan.md:2839-2842).
  Phase 1b plan reached draft 17 (RS plan.md:1588).
- RS ckrev/ (part and checkpoint reviews): 632 files; 169 verdict lines: 20 ACCEPTED, 149 FINDINGS; 543 numbered
  findings tagged 294 hole, 249 text (M, grep; tag format varies so E +-10 %).
- RS scratchpad holds 8,207 files; plan.md 4,122 lines; 17 compactions logged (RS plan.md headings).
- Part 4.13b1s ran 10 speed/fix rounds (RS plan.md:3752); per-part speed budget was +-0.1 %, raised to +0.3 % slower-
  only on 11-20 (RS plan.md:3710-3716); "two speed rounds per part" replaced by "measure once" 11-21.
- Orchestrator era: ~4 agents per item, reviews 30-65 k tokens regardless of item size (process-changes v6).

### Human questions
- RS numbered human questions run to Q45 (RS plan.md:4092-4106), plus open decisions OD4-* per phase.
- Orchestrator era needed a tracked queue because decisions got lost (v15); its audit asked to count "decisions
  brought to the human that rules/docs already answered" (v20).

## 4. Which rules caught real defects, which mostly produced rework

Real defects (evidence):
- Two independent extractors: in the USART pilot, two wrong claims (TXE stays 1, STOP decode) passed citation
  verification; only the disagreement between the two exposed them (FAILED_APPROACHES.md:6-8).
- Gate 3 (real firmware): loader passed synthetic fixtures; real Cube/Zephyr ELFs failed with Overlap in 6 images
  (FAILED_APPROACHES.md:24-27).
- Gate 5 (speed): rare-path check in `Jit::dispatch` cost +4.6 %/dispatch, rejected (FAILED_APPROACHES.md:134-135);
  A-adapter-direct-call NO-GO +20 % (FAILED_APPROACHES.md:315-318).
- Reviews found logic bugs: clock net-change applied to one of two users -> two cycle grids
  (FAILED_APPROACHES.md:281-286); round-limit exit dropping pending clocks (288-293); profiling build-id and mapping
  wrong vs spec (302-306); public API added against signed-off design (308-313); weakened/dropped tests rejected
  (98-113, 124-128). RS hole samples include real bugs: "a shared low chain id can give a wrong answer",
  "`select_on` drops the selector's expiry", "`memory_range` answers memory for every page" (RS ckrev/).
- Mutation runs: a mutated `wake < deadline` survived 229 tests -> rigs had infinite deadlines
  (FAILED_APPROACHES.md:272-274); RS phase 1 sampled 249/8,804 mutants, 4 survivors, missing tests added (RS
  plan.md:1221).
- Reviewer wrong once: a finding contradicted DDI0553 (version guard) (FAILED_APPROACHES.md:33-38).

Mostly rework or text (evidence):
- ~46 % of tagged RS review findings are "text" (249/543, M); c0111e5d9: plan findings "mostly mechanical (file
  lists, scattered deviation entries, restated decisions drifting)", plan holes "flat across rounds".
- Coverage: entries are mostly about the tool, not bugs: stale llvm-cov executables, `assert!(matches!)` leaving
  regions, per-instantiation counting of generics, proptest-only regions flipping (FAILED_APPROACHES.md:239-250,
  315-330 "Coverage", 636ff json.rs 204/205 regions). 100 % coverage did not catch a lost saturation check
  (FAILED_APPROACHES.md:98-101) nor dropped register assertions (107-110).
- Gate 5 also produces noise: ~1 % Ir deltas from inlining shifts in untouched code (FAILED_APPROACHES.md:252-255);
  many RS reds are speed rows the part didn't target (DS4-* entries, RS plan.md:3710ff).
- Process-tool commits: A-lint-tightening-4 step 6 alone had FIXUP 2 and FIXUP 5 rounds on the gate's invariant
  checker (f0af0cc25, 79f50fc9b, 0be638c56, 8ae2e17bc).

## 5. Constraints that force cost

| Constraint | Cost (evidence) | Found |
|---|---|---|
| 100 % region coverage (gate 4) | 167 s mean per gate; 7 of 18 RS gate reds; ~95 commit subjects mention coverage (M); recurring tool traps listed above | few bugs; it forces tests for `?` error paths and generics; missed lost checks twice |
| Speed gate + per-part `Cost:` and callgrind rounds | 127 s mean; 12 of 18 reds; 10 rounds on one part; ~198 subjects mention speed/perf/callgrind/Ir (M) | real regressions (+4.6 %, +20 %); also ~1 % inlining noise |
| Mutation runs | 30-min cap, sampled 249 of 8,804 in RS phase 1; hang counts as caught, hangs take >10 min (FAILED_APPROACHES.md:234-237) | a few missing tests per run |
| Vale style (gate 12) | 4 RS gate reds; 638 alerts when specs/planned was tried, ~130 left (RS plan.md:325, 347); ~39 subjects mention Vale/style; vocabulary commits (3cee3eecc, 8f0a0ead2) | wording only |
| Symbol check / docs checks (gate 9) | 3 RS reds; docs-symbols.toml known-miss list (tools/gate/docs-symbols.toml); A-docs-checks steps 1-5 built 11-01..11-04 | stale names in docs |
| Extractor x2 + reconciler | 103 subjects mention reconcile/extract (M); v2 called double extraction costly | caught 2 wrong claims in the pilot that verification missed |
| Per-part reviews + checkpoint + last review, fix-size re-reviews | 632 review files in one workspace; 149 of 169 verdicts FINDINGS; ~4 agents per item in the old era | real bugs, plus ~46 % text findings |
| Plan reviews | 87 reviews; 14 and 17 drafts for single phases | holes mostly design facts unchecked against code |
| Opus for every agent | all agent files `model: opus` | n/a |
| Human word-for-word read of docs/ and public API | Q1-Q45 in RS; design sign-off before plan | keeps direction with the human |

## Limits of these facts
- Gate numbers come from the logs left in RS scratchpad (30), not all runs. Token and wall-clock per review are not
  recorded since the journal was removed 11-05; the only token numbers are from the orchestrator era (v6, v18).
- Hole/text counts are from a grep of RS ckrev/; tag formats vary.

## Consequences for the process
The evidence behind process.md, with its sources (moved out of process.md version 4).

| Evidence | Source | Consequence |
|---|---|---|
| Real defects here came from oracles (two blind extractors, real firmware, the speed check, mutation, differential tests) and from logic reviews | facts/process.md section 4 | oracles carry the weight; reviews aim at logic |
| A "nearly perfect" verifier is the precondition for agent work; a known-good oracle made parallel agents productive | research: Anthropic C compiler | invest in oracles before code |
| Agents exploit tests they can edit (up to 76 % in one benchmark) | research: ImpossibleBench | the implementer doesn't write or edit the oracle tests that judge it |
| 46 % of review findings here were text; 149 of 169 verdicts had findings; plan holes stayed flat over 6-10 rounds | facts/process.md | rounds don't converge; reviewers always find something |
| Review agents have about 50-70 % recall; 56 % of real review comments get rejected, mostly false positives; a reviewer asked for problems always finds some; reviewers of one model family share errors | research | one bounded review, against the design and the spec, style left to tools |
| Plans reached 14-21 drafts; spec-driven markdown is repetitive and agents don't follow it fully | facts/process.md; facts/lessons.md; research: Böckeler | short plans; review code, not plan prose |
| This design's paper rounds kept finding holes; a spike in place of a third round found 12 real bugs, each turned into a design rule | `specs/decisions.md` at `e827e9bc2`: round 2 item 14, the framework-core spike entry, R42 | rounds end by rule; a mechanism is settled by measurement, not by another round |
| Reliable agent tasks are far shorter than the ones agents sometimes finish (the 80 % horizon is a fifth of the 50 % one); high-throughput teams merge small changes continuously | research: METR, OpenAI, Cursor | small tasks, merged often |
| One topic ran 3 weeks unmerged; the process changed 26 times in 20 days, often after single incidents | facts/process.md | features of days; process changes by measurement |
| Parallel agents were productive while there was much independent work; locks throttled twenty agents to the throughput of two or three, optimistic concurrency worked; vague delegation made parallel agents duplicate work | research: Anthropic C compiler, Cursor, Anthropic multi-agent research | independent tasks run at once, split by files, each with a precise brief; no locks between them |
| Rules in a prompt are followed "nearly every time"; rules without exceptions belong in hooks or lints; a long instruction file crowds out the task | research: Claude Code docs, OpenAI | a short map always loaded; detail on demand; mechanical rules enforced by tools |
| Builds repeat across worktrees: the shared sccache is full (51 G of 50 GiB), has no base directory, skips incremental crates; each tree builds up to six profiles; about 40 worktrees once filled the disk | decisions.md "Build facts"; FAILED_APPROACHES.md; research | fix the cache, fewer profiles, a worktree's `target/` goes with it |
