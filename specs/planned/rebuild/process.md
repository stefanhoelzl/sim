# Draft: the process, re-derived (R6), version 4

Status: agreed by the human (R48); feature 1 of milestone-process-tooling.md. Version 3 made lean (human, 2026-11-23:
"as lean as possible but also catch design issues early"): this file says what happens and who decides; the how-to
moved to process-howto.md, the input for the agent files of feature 4. Built on `facts/process.md`,
`facts/agent-factories.md`, `facts/lessons.md`, and the human's decisions PR2-Q1 to PR2-Q6, PR3-Q1, R7, R11-R14,
R30-R32, R42, R44-R47. Once agreed, this text becomes `specs/process/` in feature 4.

## 1. Evidence
The evidence and its consequences are in facts/process.md, "Consequences for the process": oracles carry the
weight, review rounds don't converge on their own, small tasks merge reliably, parallel agents need independent work
and precise briefs, and a short map beats a long instruction file.

## 2. The shape
```text
 principles (agreed once) ──► milestone ──► feature ──► feature ──► ... ──► the human merges to main

 per feature:
   design ──► spike (a mechanism no code has built) ──► plan ──► one read against the code
     ──► the human agrees the public API and docs text
     ──► tasks, in parallel where independent:
           oracle tests (test writer; reconciler for a peripheral)
             ──► implement ──► task gate ──► review ──► merge
     ──► feature gate ──► feature review ──► one line to the human
```

- **Task:** one agent's job: a few hundred lines with its tests, hours of work.
- **Feature:** one framework step or one peripheral (R30), several tasks, one to three days, built in final form.
- **Milestone:** the features that reach a capability you can run: process and tooling, then CoreMark, then
  peripheral by peripheral (R32, R45). The human decides when the branch merges into `main` (MT-Q1).

## 3. Catching design issues early
Each catch sits before the work it would otherwise waste:
1. **Principles, not contracts** (R44). A feature designs only the part of the framework it first needs, from
   principles.md and the evidence in `specs/planned/rebuild/`, so no design runs ahead of its first user.
2. **A spike before the plan** for each mechanism no code has built yet: its core on a study branch, run against
   a case list a fresh reviewer has read, measured against its target (principle 4).
3. **The design names its risks:** the assumptions about the code it relies on, each at its `file:line`; the
   mechanisms it adds, each with the existing mechanism for that concept (one mechanism per concept); the legacy
   code each task deletes (R46).
4. **One read against the code** of the design and the plan by a fresh reviewer, before any task starts (PR2-Q2): it
   checks each assumption at its line, walks the code the feature touches most through the design, checks the
   design against each rule of the coding guidelines' "Design quality and dead code" by name, and against
   `FAILED_APPROACHES.md`. As an exception to section 6, only a large finding (one that changes a mechanism) gets
   another read.
5. **The human agrees** the public API and the `docs/` text word for word, any architecture decision, and any
   change to a principle, before tasks start (R31). The design lives in `specs/` on the branch, never only in a
   session's scratchpad (PR2-Q6).
6. **Every task measures** what it changes on a hot path; a slowdown beyond 2 % goes to the human (R14), so a
   mechanism that misses its target shows at its first task, not at the milestone. A missed target is a design
   finding (principle 4).
7. **A hole found later goes back to the design**, and to the human when it changes one of the things in 5.

## 4. A task
1. **Oracle tests first**, committed before the implementer starts: the requirement tests (for a peripheral, by
   the extractors and the reconciler), the differential oracle and the speed workload (by the test writer). The
   implementer never edits them; the gate checks that mechanically (PR2-Q1). A test the implementer
   thinks is wrong is a question, and a fresh reconciler decides.
2. **Implement** against them, with the unit tests the coverage needs.
3. **The task gate** (section 8).
4. **A review** by a fresh agent: logic and design rules (one mechanism per concept, Open/Closed, no new debt),
   tests that can't fail. Style is the linters' and Vale's.
5. **Merge** to the branch by the merger: a clean rebase merges without another gate (the feature gate is the
   backstop for a break no conflict shows); a rebase with conflicts goes back to the implementer whose task merged
   second, and the resolved tree is gated again (R58). `./x merge` into `main` always gates the exact tree, under a
   lock, so `main` can't move before the push.

## 5. The feature review
At the feature's end, fresh reviewers read the feature's whole diff for what one task's review can't see: tasks
that don't fit together, dead or superseded code, a second mechanism, a drift from the design, legacy code left
that the plan deletes. The mutation run, sampled requirements against their pages, and the advisories are its
input. The milestone ends with the same review over its whole change.

## 6. Reviews end by rule
- **Large** (changes a mechanism or the design): fixed in the design, then read again in full.
- **Medium** (a fix in its own place): a fresh reviewer reads the fix.
- **Small** (wording): fixed, not read again.

Rounds end when no large fix is open and every medium fix is read, or when two rounds in a row find holes only in
the previous round's fixes: the open findings become required tests (R42). A mechanism still unsettled gets a
spike, not another round.

## 7. Roles
| Role | Does | Model |
|---|---|---|
| lead | talks to the human, writes the design and plan, dispatches, keeps its state on disk; reads one-line results, never diffs or logs | Opus |
| feature lead | runs one feature for the lead: its design and plan, its tasks, reviews, merges, and the feature gate; brings the lead one line per finished task and every decision for the human; keeps the feature's state on disk (R59) | Opus |
| merger | gates and merges, runs the mutation run; returns one line | a script where it can, else a cheaper model |
| spike agent | measures a mechanism before its plan | Opus |
| test writer | a task's oracle tests | Opus |
| implementer | a task's code and unit tests | Opus; a cheaper model on trial for small, well-specified tasks over the first feature, measured per task (PR3-Q1) |
| reviewer | the read against the code, the task review, the feature review | Opus |
| extractors (two, blind) and reconciler | peripheral specs from vendor documents, and their requirement tests | Opus |
| mechanical helper | text, renames, Vale and lint fixes | a cheaper model (R13) |

A brief states the goal, the files, the tests, the boundaries, and the output format; an agent gets the map and
its task's files, not the whole design.

**Parallel work (R47):** the lead starts every piece of work that waits for nothing, at once: tasks on different
files (each in a temporary worktree, removed with its `target/` at merge), a test writer next to another task's
implementer, review shares, extractors, the fetches and spikes of a later feature, and gates in the background.
Tasks on the same file run one after the other; agents claim nothing from each other. No fixed
limit on parallel agents or gates: feature 2 measures parallel gates and the disk per worktree, and a limit comes
back only if a measurement shows it is needed.

**The lead's context:** the lead compacts, or a fresh session starts, only when everything in its context is on
disk: at every topic switch and feature end it writes the decisions, open questions, running agents, and next step
into the design files. A feature starts in a fresh session. Drafts are committed once the human agrees them.

## 8. Gates
The guidelines and checks stay (R7, R11); the tiers decide when each runs (PR2-Q3).

| Check | Task | Feature end | Milestone |
|---|---|---|---|
| build x86-64 | yes | yes | yes |
| type-check Windows, macOS, ARM Linux | - | yes | yes |
| unit tests | the touched crates | all | all |
| property and compile tests | the touched crates | all | all |
| the oracle tests unchanged | yes | yes | yes |
| firmware runs (corpus, L4) | - | the images that use what the feature touched, plus a small boot set every feature runs (any feature can break a boot) | all |
| region coverage 100 % | the touched files (R7) | all files | all files |
| speed (Ir, callgrind) | the rows the task can affect, 2 % (R14) | all rows of the feature's workloads, 2 % against the baseline | all workloads, against the targets |
| cache misses (cachegrind) | - | reported (R27) | reported; large workloads checked once the variation is known |
| wall clock A/B | - | - | yes (R28 included) |
| generated files | when a generator's input changed | yes | yes |
| fmt, clippy, the guideline lints | yes | yes | yes |
| crate dependency rules | yes | yes | yes |
| doc examples and links | the touched docs | yes | yes |
| licenses, duplicates, unused dependencies | when `Cargo.toml` changed | yes | yes |
| Vale | the touched docs (R7) | the touched docs | all docs |
| mutation testing | - | the feature's crates in the in-scope crate groups, as review input | the whole change |
| comparison with Renode, QEMU, Unicorn (`./x bench`, wall clock) | - | - | the scenarios the milestone can run (CoreMark at the first), on a quiet host; `docs/benchmarks.md` states its date and commit |

Summary per gate: the commit, clean or dirty, pass or fail per check. A test that hits its time limit gets one retry,
run by itself; a wrong result never does. Builds are native, plain cargo without a shared
build cache (R50), and the container only builds external tools (milestone-process-tooling.md feature 2, PR2-Q4).

## 9. Context, backlog, and the human
- `AGENTS.md` is a short map and the only instruction file (PR2-Q5); the guidelines load per role through the
  agent files and skills; rules without exceptions are enforced by the gate and by hooks where a tool can check
  them.
- Work no feature has taken is in `specs/backlog/`, one file per milestone; what a task leaves outside its scope goes
  there and dead ends go to `FAILED_APPROACHES.md`, both before the feature ends; unsettled chip behavior goes to
  `specs/hardware/capture-queue.md`, and the human decides when to run captures (R46).
- The human agrees the principles once, each feature's public API and `docs/` text, and architecture decisions;
  gets one line per feature with its measured targets, and questions only when a measurement or a finding changes
  a decision; decides a second workspace and the merge into `main`.
- An agent adds no step, check, or limit of its own: it raises the change with its evidence, and the human decides.

## 10. Against today's process
This section and the next go when this text becomes `specs/process/`.
Kept: the gate statements and their summary, the extractor pair and reconciler, real firmware, the speed check,
mutation testing as review input, "never weaken a test", no special-casing of test values, the hygiene rules from
real failures, the definition of public API, the implementer's self-review, the accepted risks (carried over in
feature 4). Replaced: design and plan review rounds (by the one read against the code), part reviews (by task
reviews), checkpoints and the last review (by the feature and milestone reviews), `./x plan-check` and the plan's
form (by a short task list), `ops/` (by `specs/backlog/` and the capture queue). Dropped: the topic in phases, since
each feature is built in final form.

## 11. Questions for the human
None open: PR3-Q1 yes; PR3-Q2 answered by dropping the limits (human, 2026-11-23). The human agrees this version
as a whole.
