# Draft: the process, re-derived (R6), version 2

Status: proposal for the human. Built on `facts/process.md` (this project's process and its cost),
`facts/agent-factories.md` (research on agent-run development, 2025-2026), `facts/lessons.md`, and the human's
decisions R7, R11-R14, R30-R32. Replaces version 1 of this file.

## 1. What the evidence says
| Evidence | Source | Consequence |
|---|---|---|
| Real defects here came from oracles (two blind extractors, real firmware, the speed check, mutation, differential tests) and from logic reviews | facts/process.md section 4 | oracles carry the weight; reviews aim at logic |
| A "nearly perfect" verifier is the precondition for agent work; a known-good oracle made parallel agents productive | research: Anthropic C compiler | invest in oracles before code |
| Agents exploit tests they can edit (up to 76 % in one benchmark) | research: ImpossibleBench | the implementer doesn't write or edit the tests that judge it |
| 46 % of review findings here were text; 149 of 169 verdicts had findings; plan holes stayed flat over 6-10 rounds | facts/process.md | rounds don't converge; reviewers always find something |
| Review agents have about 50-70 % recall; 56 % of real review comments get rejected, mostly false positives; a reviewer asked for problems always finds some; reviewers of one model family share errors | research | one bounded review round, against the spec, style left to tools |
| Plans reached 14-21 drafts; spec-driven markdown is repetitive and agents don't follow it fully | facts/process.md; research: Böckeler | short plans; review code, not plan prose |
| Reliable agent tasks are far shorter than the ones agents sometimes finish (the 80 % horizon is a fifth of the 50 % one); high-throughput teams merge small changes continuously | research: METR, OpenAI, Cursor | small parts, merged often |
| One topic ran 3 weeks unmerged; the process changed 26 times in 20 days, often after single incidents | facts/process.md | slices of days; process changes by measurement |
| Rules in a prompt are followed "nearly every time"; rules without exceptions belong in hooks or lints; a long instruction file crowds out the task | research: Claude Code docs, OpenAI | a short map always loaded; detail on demand; mechanical rules enforced by tools |
| Builds repeat across worktrees: the shared sccache is full (51 G of 50 GiB), has no base directory, skips incremental crates; each tree builds up to six profiles | design.md build facts; research | fix the cache, fewer profiles, fewer worktrees |

## 2. The shape
```text
 overall design (agreed once) ──► slice 1 ──► slice 2 ──► ... milestone ──► merge to main
                                    │
   per slice: short plan ──► per part: oracle tests first (other agent) ──► implement ──► gate (fast)
                                                                                        ──► one review
              slice end: gate (slice) ──► one line to the human with the measured targets
```

### Terms
- **Part:** one agent's task: a few hundred lines with its tests, hours of work, one commit or a few.
- **Slice:** one framework step or one peripheral (R30), several parts, one to three days; ends with the slice gate
  and one line to the human.
- **Milestone:** the slices that together reach a capability you can run, starting with CoreMark (R32); ends with
  the full gate and the merge to `main`.

### Overall design (now)
The design file plus the doc text in `specs/architecture/`, agreed by the human once: every axis decided at the
level of mechanisms with measured costs, every contract a later slice needs (R30), the slice order (R30), the
milestones (R32). Public API word for word per slice (R31). The design lives on the branch in `specs/`, not only in a
session's scratchpad, so a lost session loses nothing.

Before the human agrees, fresh reviewers read the whole design: in shares of about 1 000 lines, each against the
facts and the spike reports, plus one reviewer for consistency across the axes. They look for holes (a mechanism
that can't keep a target or an observation, a contract a later slice needs and the design misses, two mechanisms
for one concept), not wording. Rounds follow the size of the fixes (section 2, "Reviews").

### A slice
One peripheral or one framework step (R30), one to three days, built in final form. Its plan is a short list of
parts: per part its files, the oracle tests it must pass, and what it measures. No plan review rounds: the plan's
holes show up at the part's tests and review, and a hole that changes the design goes back to the design file (and
to the human when it changes public API or an architecture decision).

### A part
A task one agent finishes reliably: roughly a few hundred lines with its tests.
1. **Oracle tests first, by another agent, committed before the implementer starts:** the requirement tests from the
   spec (for a peripheral: the extractor and reconciler pipeline, which stays), the differential oracle, the speed
   row. The implementer doesn't edit them; a test it thinks is wrong goes back as a question. The fast gate checks
   it mechanically: the part's diff since the tests' commit touches none of those files (a `git diff` on the listed
   paths), so it doesn't rest on a reviewer noticing.
2. **Implement** against those tests, in the lead's worktree, or in a temporary worktree only when parts run in
   parallel.
3. **The fast gate** (section 4) on the part.
4. **A review** by a fresh agent: the diff against the design and the spec, for logic errors, broken design rules
   (one mechanism per concept, Open/Closed, no new debt), tests that can't fail, and a second mechanism beside an
   existing one. "Skip style": style and wording are the linters' and Vale's.
5. **Commit and merge to the branch** once the review ends; corrections are cheap, waiting is expensive.

### Reviews
The number of rounds follows the size of what a round finds, not a fixed count:
- **large:** a finding that changes the design or a mechanism (a wrong concept, a missing contract, a second
  mechanism): it goes back to the design; after the fix, the review runs again in full;
- **medium:** a logic fix in its own place: a fresh reviewer reads that fix;
- **small:** wording, names, a stale comment: fixed, nothing read again.
The review ends when no large fix is open and every medium fix has been read. To stop rounds that only find noise:
when two rounds in a row find holes only in the previous round's own fixes, the open findings become required tests
and the work goes on. That is today's rule; it stays, aimed at logic instead of text.

## 3. Roles and agents
| Role | Does | Model |
|---|---|---|
| lead (the workspace agent) | talks to the human, keeps the design, cuts slices into parts, dispatches; reads only one-line results, never diffs or logs | Opus |
| merger | runs the gate, rebases, merges, and returns one line (pass, fail with the first failing check) | a script where it can, else a cheaper model |
| spike agent | measures a mechanism with a reviewed case list before its slice; throwaway code | Opus |
| test writer | writes a part's oracle tests from the design and the spec, before the implementer starts | Opus |
| implementer | writes the part's code against the tests; runs the fast gate | chosen per part by the lead: a cheaper model for small, well-specified parts, Opus for the rest; a part that fails its gate twice goes to Opus |
| reviewer | one round per part, logic against the design and spec | Opus |
| extractors (two, blind) and reconciler | peripheral specs from vendor documents, as today | Opus |
| mechanical helper | text fixes, renames, doc wording, Vale fixes, a failing lint | a cheaper model (R13) |

Briefs state the goal, the files, the tests, the boundaries, and the output format (research: vague delegation makes
agents duplicate work). A part's agent gets the map and the part's files, not the whole design.

The lead's context is the bottleneck (the reactive-state lead went through 17 compactions). So the lead keeps its
state on disk (the design in `specs/`, the slice plan with its parts ticked), never reads a diff, a log, or a gate
output, and gets every result as one line; merging and gate runs go to the merger. A new slice may start in a fresh
lead session that reads the design and the plan.

Compaction points for the lead: when everything in its context is also on disk. Before every topic switch, the lead
writes its state into the design files (decisions, open questions, running agents with their report paths, the next
step); files on disk survive a compaction, so this needs no commit. Design drafts are committed once the human
agrees to them, not while they are discussed. A report is folded into the design files
before the next topic; a feature starts in a fresh session that reads the design and the feature plan.

Model choice is measured, not assumed: over the first slice, the lead records per part the model, the gate
failures, and the review findings, and the cheaper model keeps the part kinds where its rework stays low. The
committed oracle tests are what makes a cheaper implementer safe to try.

## 4. Gates and checks
The guidelines and checks stay (R11, R7). What changes is when each runs.

| Check | Fast (every part) | Slice end | Milestone |
|---|---|---|---|
| build x86-64 | yes | yes | yes |
| type-check Windows, macOS, ARM Linux | - | yes | yes |
| unit tests | the touched crates | all | all |
| property and compile tests | the touched crates | all | all |
| firmware runs (corpus, L4) | - | the images that use what the slice touched, plus a small boot set every slice runs (any slice can break a boot) | all |
| region coverage 100 % | the touched files (R7) | all files | all files |
| speed (Ir, callgrind) | the rows the part can affect, 2 % (R14) | all rows of the slice's workloads | all workloads, against the targets |
| cache misses (cachegrind) | - | reported (R27) | reported; large workloads checked once the variation is known |
| wall clock A/B | - | - | yes (R28 included) |
| generated files | when a generator's input changed | yes | yes |
| fmt, clippy, the guideline lints | yes | yes | yes |
| crate dependency rules | yes | yes | yes |
| doc examples and links | the touched docs | yes | yes |
| licenses, duplicates, unused dependencies | when `Cargo.toml` changed | yes | yes |
| Vale | the touched docs (R7) | the touched docs | all docs |
| mutation testing | - | the slice's crates, as review input | the whole change |
| comparison with Renode, QEMU, Unicorn (`./x bench`, wall clock) | - | - | the scenarios the milestone can run (CoreMark at the first), on a quiet host; `docs/benchmarks.md` states its date and commit |

The summary format stays (commit, clean or dirty, pass or fail per check). Test output stays terse with logs to files
(already the rule; research confirms it).

## 5. Tooling and builds
- **Native builds** in the `dev` toolbox: Rust builds, tests, coverage, lints, callgrind. Rust pinned by
  `rust-toolchain.toml`; the cargo tools (sccache, mold, nextest, llvm-cov, mutants, machete, Vale) pinned in a lock
  file and installed locally. The speed baseline records the valgrind version.
- **A container only to build** what comes from outside, once per version, into the persistent cache
  (`~/.cache/sim-dev`): the firmware corpus, QEMU, Renode, and Unicorn's C library (today built by its build script,
  about 50 s per Cargo profile, so it moves into the cache too). Running them needs no container: the cached QEMU and
  Unicorn run in the toolbox; Renode needs its .NET runtime, so it either runs from the cache with that runtime or
  stays in the container. Playwright fetches of vendor documents stay in the container, since they load untrusted
  pages.
- **sccache fixed:** a larger cache (100 GB, sized by the disk), `SCCACHE_BASEDIRS` set to the workspaces' root so
  worktrees share keys (with care for crates that embed `CARGO_MANIFEST_DIR`), and incremental compilation off for
  agent and gate builds (`CARGO_INCREMENTAL=0`) so sccache caches the workspace crates too.
- **Fewer profiles:** test, a single optimized profile for property tests and the speed check (`props` and `gate`
  differ only in debug assertions today), the coverage build, and release only for `./x bench`.
- **Fewer worktrees:** sub-agent worktrees only for parallel parts, removed at merge; a worktree's `target/` deleted
  when it goes.
- To measure: the cache hit rate on a second worktree at the same commit, and a cold gate's time, before and after.

## 6. Context
- `AGENTS.md` becomes a short map (about 100 lines): what the project is, where things are, the few rules without
  exceptions.
- The guidelines (several thousand words, always loaded today) stay unchanged in content (R11) but load on demand:
  per role and per task, through the agent files and skills, not into every agent's context.
- Rules without exceptions are enforced by tools, not prose: the gate's checks (unchanged oracle tests, no `#[allow]`,
  no `unsafe` outside the runtime module) and the agent files' hygiene rules (no files in `/tmp`, nothing left
  running).

## 7. The human
- Agrees to the overall design once, and to each slice's public API word for word.
- Gets one line per slice with its measured targets, and the milestone summary.
- Gets questions only when a measurement or a finding changes a decision.
- Changes the process; an agent raises a change with its evidence. A change is tried by adding or removing one part
  and measuring its effect (research: each harness part encodes an assumption about the model).

## 8. What stays from today
The gate statements and their summary; the extractor pair and reconciler; real firmware; the speed check; mutation
testing as review input; "never weaken a test"; no special-casing of test values; the hygiene rules from real
failures (timeouts, nothing running, `target/` cleanup, rebase checks); design decisions by the human; one workspace
per topic.

## 9. Questions for the human
- PR2-Q1: the part loop: oracle tests first by another agent, committed first, checked unchanged by the fast gate;
  reviews with "skip style", rounds by the size of the findings?
- PR2-Q2: no plan reviews; holes go back to the design when they change it?
- PR2-Q3: the gate tiers of section 4?
- PR2-Q4: native builds with a container only for corpus, QEMU, Renode, and Playwright; the sccache and profile fixes
  measured first?
- PR2-Q5: `AGENTS.md` as a short map, guidelines loaded per role, exception-free rules as hooks?
- PR2-Q6: the design moves from the scratchpad to `specs/` on the branch?
