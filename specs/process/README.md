# Process

How a change reaches `main`. Agents do the work, the human decides the direction, and the gate is what a machine
guarantees. The process says what happens and who decides; how each role does its work is in its agent file in
`.claude/agents/`. The evidence behind it is in [the facts about the process](../planned/rebuild/facts/process.md):
oracles carry the weight, review rounds don't converge on their own, small tasks merge reliably, parallel agents need
independent work and precise briefs, and a short map beats a long instruction file.

```text
 principles (agreed once) ──► milestone ──► feature ──► feature ──► ... ──► the human merges to main

 per feature:
   design ──► spike (a mechanism no code has built) ──► plan ──► one read against the code
     ──► the human agrees the public API and docs text
     ──► tasks, in parallel where independent:
           oracle tests (test writer; reconciler for a peripheral)
             ──► implement ──► task gate ──► task review ──► merge to the branch
     ──► feature gate ──► feature review ──► one line to the human
```

## Concepts
- **Task:** one agent's job: a few hundred lines with its tests, hours of work. Where the work is text, a task is
  larger, with the implementer as its one author, and one reviewer.
- **Feature:** one framework step or one peripheral, several tasks, one to three days, built in final form.
- **Milestone:** the features that reach a capability the simulator can run: process and tooling, then CoreMark, then
  peripheral by peripheral. Its file in `specs/planned/` lists its features and names their plans. The human decides
  when the branch merges into `main`.
- **Oracle tests:** the tests a task's code must pass, written before the code by someone other than its
  implementer: the requirement tests of a peripheral, a differential oracle, a speed workload, the tool tests.
- **Task gate, feature gate, milestone gate:** the tiers of `./x gate` ([the gate](#the-gate)).

## Roles
| Role | Does | Model |
|---|---|---|
| lead | the main session: talks to the human, dispatches features, keeps its state on disk; reads one-line results, never diffs or logs | Opus |
| feature lead | runs one feature for the lead: its design and plan, its tasks, reviews, merges, and the feature gate; brings the lead one line per finished task and every decision for the human; keeps the feature's state on disk | Opus |
| merger | gates and merges, runs the mutation run; returns one line | a script where it can, else a cheaper model |
| spike agent | measures a mechanism before its plan | Opus |
| test writer | a task's oracle tests | Opus |
| implementer | a task's code and unit tests; the text of a text task | Opus; small, well-specified tasks go to a cheaper model (Sonnet), and a task that fails its gate twice goes to Opus |
| reviewer | the read against the code, the task review, the feature review | Opus |
| extractors (two, blind) and reconciler | peripheral specs from vendor documents, and their requirement tests | Opus |
| mechanical helper | text, renames, Vale and lint fixes | a cheaper model |

A brief states the goal, the files, the tests, the boundaries, and the output format. An agent gets the map and its
task's files, not the whole design. The feature lead hands the merger the gates, rebases, and mutation runs whose
output it doesn't need in its context.

**Parallel work:** the lead and the feature lead start every piece of work that waits for nothing, at once: tasks on
different files, each in a temporary worktree removed with its `target/` at merge; a test writer next to another
task's implementer; review shares; extractors; the fetches and spikes of a later feature; gates in the background.
Tasks on the same file run one after the other, and agents claim nothing from each other. No fixed limit holds on
parallel agents or gates; a limit comes only from a measurement that shows the need.

**Context on disk:** the lead and the feature lead compact, or a fresh session starts, only when everything in their
context is on disk: at every topic switch and feature end they write the decisions, open questions, running agents,
and next step into the design and plan files. A feature starts in a fresh session. Drafts are committed once the
human agrees them.

## Instructions
- `AGENTS.md` is a short map and the only instruction file. It imports nothing.
- Each agent file names the guidelines its role reads first; skills load on demand. The lead reads this file at
  session start and after a compaction.
- The gate enforces the rules a tool can check, and a Claude Code hook reports an agent's own background tasks still
  running when it stops.

## Catching design issues early
Each catch sits before the work it would otherwise waste:
1. **Principles, not contracts.** A feature designs only the part of the framework it first needs, from
   [the principles](../planned/rebuild/principles.md) and the evidence in `specs/planned/rebuild/`, so no design runs
   ahead of its first user.
2. **A spike before the plan** for each mechanism no code has built yet: its core on a study branch, run against a
   case list a fresh reviewer has read, measured against its target.
3. **The design names its risks:** the assumptions about the code it relies on, each at its `file:line`; the
   mechanisms it adds, each with the existing mechanism for that concept and the task that removes it (one mechanism
   per concept); the legacy code each task deletes; and the side each changed item falls on
   ([public API](#public-api)).
4. **One read against the code** of the design and the plan by a fresh reviewer, before any task starts: it checks
   each assumption at its line, walks the code the feature touches most through the design, and checks the design
   against each rule of the coding guidelines' "Design quality and dead code" by name and against
   `FAILED_APPROACHES.md`. Only a large finding, one that changes a mechanism, gets another read.
5. **The human agrees** the public API and the `docs/` text word for word, any architecture decision, and any change
   to a principle, before tasks start. The design lives in `specs/` on the branch, never only in a session's
   scratchpad.
6. **Every task measures** what it changes on a hot path; a slowdown beyond 2 % goes to the human, so a mechanism
   that misses its target shows at its first task, not at the milestone. A missed target is a design finding.
7. **A hole found later goes back to the design**, and to the human when it changes one of the things in 5.

## A task
1. **Oracle tests first**, committed on the branch before the implementer starts: the requirement tests (for a
   peripheral, by the extractors and the reconciler), the differential oracle, the speed workload, and the tool tests
   (by the test writer). The implementer never edits them, and the gate checks that. A test the implementer thinks
   is wrong is a question to the feature lead, and a fresh reconciler decides; a corrected test is a commit of its
   own. Once per peripheral, the feature lead first fetches the sources with the `fetch-source` skill, so the
   extractors don't collide; then two extractors run blind, each writing only its own scratchpad directory and
   committing nothing, and the reconciler writes the spec and its requirement tests.
2. **Implement** against them, with the unit tests the coverage needs. The implementer reviews its own diff before
   each commit.
3. **The task gate** ([the gate](#the-gate)), run by the implementer on its own tree.
4. **A task review** by a fresh agent: logic and design rules (one mechanism per concept, Open/Closed, no new debt),
   and tests that can't fail. Style is the linters' and Vale's.
5. **Merge** to the branch by the merger. A clean rebase fast-forwards without another gate; the feature gate is the
   backstop for a break no conflict shows. A rebase with conflicts goes back to the implementer whose task merged
   second, and the resolved tree is gated again and read by a fresh reviewer before it fast-forwards.

## The feature review
At the feature's end, after the feature gate, fresh reviewers read the feature's whole diff for what one task's
review can't see: tasks that don't fit together, dead or superseded code, a second mechanism, a drift from the
design, legacy code left that the plan deletes. They read in shares of about 5,000 lines, in parallel, plus one
reviewer for consistency. Their input:
- the mutation run (`./x mutants`) on the feature's crates: a surviving mutant that a unit test misses goes back to
  the implementer, one only an oracle test could catch becomes a backlog item, and an equivalent one needs a
  sentence in the verdict;
- for a peripheral spec, about five requirements checked against their cited pages, each with a test; a wrong
  sample goes back to the reconciler;
- `./x cargo deny check advisories`: a finding on a dependency the feature adds or updates is a finding, any other a
  backlog item.

The feature gate runs again after the review's fixes. The milestone ends with the same review over its whole change.

## Reviews end by rule
- **Large** (changes a mechanism or the design): fixed in the design, then read again in full.
- **Medium** (a fix in its own place): a fresh reviewer reads the fix.
- **Small** (wording): fixed, not read again.

Rounds end when no large fix is open and every medium fix is read, or when two rounds in a row find holes only in
the previous round's fixes: the open findings become required tests. A mechanism still unsettled gets a spike, not
another round. The plan records each fix with its size.

## The plan's form
A feature's plan is a file in `specs/planned/`, next to its design. It states each fact once and cites the design and
the decisions rather than restating them. Per task it names its files, its oracle tests, what it measures, the legacy
code it deletes, and the tasks it waits for: detailed where tasks meet (a type, a trait, a file another task uses),
free inside a task. `/status` and the gate read these lines:
- The plan's second line is `State: not started`, `State: in progress`, or `State: done`.
- Its section `## Tasks` starts with one line per task, `- [ ] Task <n>: <title>`, or `- [x] Task <n>: <title>`
  when the task is done, before any table or text of the tasks.
- The milestone file names each feature's plan in a `Plan:` line under the feature's heading.
- Per task with oracle tests, one line `Oracle tests: <commit> <path>...`: the commit is the latest commit of those
  tests by the test writer or the reconciler. Only the feature lead writes these lines: it updates a line with each
  corrected test, and every line whose paths a later oracle commit touches. A line inside a code span or code block
  is an example, not a line.

## The gate
`./x gate --tier T [--base REF] --plan FILE...` is one command with one list of checks. It runs natively, with the
cargo settings of `./x cargo`. Each check belongs to one of these statements, which must hold for a tree to land:

1. It builds on x86-64 Linux and type-checks on each workspace's other platforms (Windows, macOS, and ARM Linux).
2. All tests pass: unit, property, and compile tests, and the tool tests (`tools/**/test_*.py`); and the oracle tests
   are unchanged.
3. Real firmware boots and runs correctly.
4. A test runs every line of code: 100 % region coverage on every file the coverage report lists. When this fails, the
   gate prints the uncovered lines.
5. The simulator did not get slower.
6. Generated files match their generators.
7. Code is formatted and passes the lints and the guideline checks.
8. Crate dependencies follow the architecture's layer rules.
9. Examples in docs compile, links resolve, every docs directory has its README, and diagrams use the allowed
   characters.
10. Dependency licenses are acceptable, and there are no unlisted duplicate versions.
11. There are no unused dependencies.
12. Doc style rules pass, on the directories `.vale.ini` switches on.

### Tiers
The tier decides what each check covers, from the change since the base:

| Statement: check | Task | Feature | Milestone |
|---|---|---|---|
| 1: build; type-check | all crates; - | all; each workspace's platforms | all |
| 2: unit tests; 4: coverage | the touched crates; their files | all | all |
| 2: property and compile tests | the touched crates | all | all |
| 2: tool tests | when a tool input changed (`tools/`, `x`, `.config/`, `corpus/build.py`, `.vale.ini`, `styles/`, `clippy.toml`, `deny.toml`) | all | all |
| 2: oracle tests unchanged | each `Oracle tests:` line of the plan, and the task doesn't change the plan file (the feature lead's own edits of its plan aren't a task's) | each line of the plan | each line of the plans the milestone file names |
| 3: firmware runs | - | the cases whose crates are touched, plus the boot set | all |
| 5: speed (callgrind) | the runners whose crates are touched, 2 % | all runners of the touched workspaces, 2 % | all, against the targets |
| 5: cache misses (cachegrind); wall clock A/B | -; - | reported; - | reported; base and HEAD interleaved |
| 6: generated files | the generators whose inputs or outputs changed | all | all |
| 7: fmt, clippy, guideline checks | all | all | all |
| 8: crate dependency rules | each workspace | each | each |
| 9: links, READMEs, diagrams; doctests | all; the touched crates | all | all |
| 10, 11: licenses, duplicates; unused dependencies | when a manifest or lock changed | all | all |
| 12: Vale | the touched docs; all switched-on docs when `.vale.ini` or `styles/` changed | as task | all switched-on docs |

Two runs belong to no statement. The mutation run (`./x mutants`) is review input at the feature and milestone ends.
The comparison with Renode, QEMU, and Unicorn (`./x bench`, wall clock) runs at the milestone on a quiet host, on the
scenarios the milestone can run, from CoreMark on, the milestone that rewrites `./x bench` and takes it back from
`legacy/bench/`. Until then, [legacy/docs/benchmarks.md](../../legacy/docs/benchmarks.md) holds the old results with
their date and commit.

### How it runs
- **Change:** the paths changed from the base to HEAD plus the worktree's changes. Per workspace, a touched crate
  owns a changed path or depends on one that does. A change to a workspace-wide path touches all crates: its
  `Cargo.toml`, `Cargo.lock`, and `deny.toml`; `.cargo/`, `rust-toolchain.toml`, and `clippy.toml` in the workspace's
  directory or any above it; and `tests/` and `env/`.
- **Base:** `--base REF`, by default the merge base of HEAD with `origin/main`; an unknown ref fails before anything
  runs. The task gate takes the branch commit the task starts from, or after a rebase the commit it was rebased
  onto, so the range holds only the task's commits; the feature gate takes the feature's start commit.
- **Plan:** `--plan` is required at every tier: the task and feature tiers take the feature's plan, the milestone
  tier the milestone file. A missing flag fails "no --plan", and a plan with no `Oracle tests:` line fails.
- **Oracle check:** for each `Oracle tests:` line, a `git diff` on its paths from its commit to the tree under test
  must be empty.
- **Workspaces:** each Cargo workspace under the root, outside `legacy/`, `testdata/`, and `target/`, describes
  itself in `[workspace.metadata.gate]` of its `Cargo.toml`: its platforms, its target-only binaries, its binaries
  outside coverage, its layer rules, its mutant groups, its perf runners, its firmware cases, its generators, and the
  crate whose doctests run the Markdown examples. The gate names no crate. All of it comes from the working tree; the
  summary flags every entry an allow-list gains or loses since the base. A tier with no workspace to check gives
  "skipped: no workspace".
- **Summary:** `target/gate-summary.txt` holds the commit, whether the worktree was clean or dirty, pass, fail, or
  `skipped` with its reason for each check, any retried test, and the allow-list changes; full logs go to
  `target/gate-logs/`. The reviewer compares the commit with what it reviews; a dirty run or another commit counts as
  no gate result.
- **Retry:** a test that hits its time limit gets one retry, run by itself; a wrong result never does.
- **Speed:** statement 5 reads the committed baseline `tools/gate/perf-baseline.json`, instruction counts per
  workload with the valgrind version that measured them, and measures only the tree under test; another valgrind
  version fails "recapture". An agreed slowdown updates that file on the branch in its own commit, so it shows in the
  diff. A toolchain update recaptures it with `./x perf-baseline`.
- **Firmware:** a gate that finds the firmware corpus missing builds it first with `./x corpus`, in the container,
  up to 45 minutes and with network access, once per environment change. Each entry is built aside and moved into
  the cache in one step, so two gates can build at once. If a download fails, the gate fails.
- **Builds:** plain cargo, natively, each worktree with its own `target/`; the container only builds external tools.
  Nothing takes a lock but `./x merge`: parallel gates share the machine. A full disk shows as the failing build's
  own error.

### The driver-module firmware
Statements 1, 2, 4, 7, 10, and 11 also hold for the driver-module firmware's Cargo workspace, `hardware/fw/`: its
target binaries `fw` and `fw-target-test` build for `thumbv8m.main-none-eabihf` instead of the other platforms, its
host binary `fw-host-cli` builds and passes the lints on x86-64 Linux, and every other crate of that workspace runs
its tests and coverage on x86-64 Linux. The three binaries are outside coverage, as
[driver-module firmware](../../hardware/fw/README.md#limits) states. Statement 9 also runs the doctests of those
crates and checks the links of every Markdown file in `hardware/fw/`.

### Merging into main
`./x merge MILESTONE_FILE` runs only when the human decides. It takes the CodeHydra lock `main-merge`, which every
workspace on the machine shares, brings `origin/main` into the branch, runs the milestone tier with `--plan
MILESTONE_FILE` on that exact commit, pushes it to `main` as a fast-forward, and releases the lock. So `main` can't
move between the gate and the push; another `./x merge` waits and reports the holder. The human gets one line saying
it merged.

## Public API
Public API is everything users of the framework use: CLI options, GDB features, file formats, and whatever a
peripheral or board author writes against, wherever it lives. Items only other crates use are crate interfaces, not
public API. The design says which side a changed item falls on. The human agrees public API in the design, word for
word, and the feature review finds changes to it in the diff.

## Backlog
The backlog holds work no feature has taken: one Markdown file per milestone, `specs/backlog/<milestone>.md`, named
like the milestone's plan file `specs/planned/rebuild/milestone-<milestone>.md` once that exists;
`specs/backlog/ideas.md` holds the concepts no milestone has taken. The human edits these files directly.

```markdown
# Milestone: soc-boot
Goal: boot the full STM32U585 SoC with Zephyr and Cube examples.
Depends on: coremark

## Topic: lazy-timers
Depends on: memory-access
Lazy timer reconciliation for all timer peripherals.

- `lazy-timers-periodic`: periodic counters only
- `lazy-timers-event` (hold: concept): event counters
```

- A topic is a `## Topic:` section. `Depends on:` is optional, and lists milestones at the top of the file and topics
  in a section.
- An item is one line: an ID in backticks, an optional `(hold: <reason>)`, a colon, and the text.
- A feature that takes a topic removes its section on the branch. A topic with unmerged dependencies can still be
  taken: its design starts, and work that needs the dependency waits until the branch has it.
- What a task leaves outside its scope goes under the topic it belongs to, or a topic of its own, and dead ends go to
  `FAILED_APPROACHES.md`, both before the feature ends. This covers debt outside the change's scope, divergences
  outside the feature, flaky tests, and advisories.
- A milestone is done when no topic is left in its file and no feature works on one of its topics.
- Chip behavior that documents and reference simulators can't settle goes to `specs/hardware/capture-queue.md`;
  the human decides when to run captures.

## The human
The human agrees the principles once, each feature's public API and `docs/` text, and architecture decisions. The
human gets one line per feature with its measured targets, and questions only when a measurement or a finding
changes a decision, and decides a second workspace and the merge into `main`. Architecture and scope questions go to
the human through the lead; behavior questions go to the vendor documents.

## Commands
- Every day: `./x cargo`, `./x gate`, `./x test-tools`, and `./x merge` (the merger, on the human's word).
- Native tools: `./x tools` installs them into `~/.cache/sim-dev`.
- The container: `./x env` for external builds and for `pdftotext`, which the skills run; `./x hw`, the container
  with USB access, under the CodeHydra lock `fw-probe`, which refuses while another workspace holds the lock or
  another `./x hw` runs in this checkout.
- Reviewer's input: `./x mutants --base REF`, in the mutant groups of the workspace data.
- Firmware: `./x corpus` builds the pinned corpus.
- Measuring: `./x perf` (perf in the perf-enabled container) and `./x perf-baseline` (the speed baseline).
- Legacy only, until CoreMark replaces them: `./x vectors` (instruction vectors) and `./x bench` (the competitor
  benchmark, [Tiers](#tiers)).
- The stop hook: Claude Code runs `./x hook stop`.

Manuals: [the environment](../../env/README.md), [the corpus](../../corpus/README.md).

## Changing the process
There is no regular audit; the process changes when the human notices a problem or an agent raises one. An agent adds
no step, check, or limit of its own to the process, not even inside its feature: it raises the change with its
evidence, and the human decides.

## Limits
The human accepted these risks:
- A skipped review or mutation run, or a weakened test outside the oracle tests, is not detected by a machine.
- There is no CI and GitHub can't protect `main`, so a plain `git push` bypasses `./x merge`.
- Other platforms only type-check, so a link failure or platform-only bug shows when someone builds there.
- Both extractors can misread a source alike, and a sample of five may miss it.
- A branch can change the gate's own rules, and only the review shows it.
- A clean rebase merges a task into the branch without a gate; the feature gate is the backstop.
- The allow-lists of the workspace data come from the working tree and are only flagged in the summary.
- A merge into `main` makes every other workspace's next `./x merge` gate a tree with that merge in it.
- Parallel gates compete for the machine, so they run slower and time-limited tests can fail under load.
- A file format change not in the design shows only in the review's diff.
- Code compiled out of the host test build, by a `cfg`, has no coverage data.
- The rule against files under `/tmp` rests on the instruction in `AGENTS.md` only.
- Claude Code loads `AGENTS.md` only where no `CLAUDE.md` applies, so a session's own settings must load it.
- The stop hook sees only the background tasks Claude Code tracks: not a process started with `&`, `nohup`, or
  `setsid`, nor a child that outlives its task.
- Small, well-specified tasks go to a cheaper implementer (Sonnet); a task that fails its gate twice goes to Opus.
- Slow, repeated waste goes unnoticed without an audit.
