# Process

How a change reaches `main`. The agents do the work, the human decides direction, and `./x merge` is the one thing a
machine guarantees.

The goals, in order:
1. A correct simulator: it behaves like the real chip, and a green test means that.
2. The human decides the direction: architecture and scope come to the human.
3. Little of the human's attention.
4. Fast progress: tokens and time go into the simulator.
5. Parallel work: workspaces and agents do not damage each other.

```text
 ops/backlog/ ──► design ──► design review ──► human agrees ──► plan ──► plan review
                                                                             │
                                                                             ▼
 one line to the human ◄── ./x merge ◄── last review ◄── checkpoints ◄── implementation
```

## Jobs
| Job | Does |
|---|---|
| Workspace agent | Talks to the human, writes design and plan, hands out work, merges |
| Implementer | Writes code and tests from the plan, runs the gate |
| Reviewer | Reads a design, a plan or a diff, one section of its instructions each |
| Extractor (two copies) | Reads vendor documents, writes a spec with citations and a test plan, not seeing the other's work |
| Reconciler | Settles the differences between the extractions; decides a later behavior question, fresh, against the vendor documents |

The human does not review peripheral specs, but decides which peripherals and features get modeled.

## One workspace, start to end
A workspace holds one topic, merged within a few days; a refactoring or a new concept may take longer. It has one
worktree. An implementer gets a temporary worktree only when parts touching different files run in parallel. The
workspace agent creates it from the branch's HEAD with `git worktree add`, not the harness's option, merges it back and
removes it.

A topic comes from `ops/backlog/`. The design file and the plan live in the session's scratchpad as `design.md` and
`plan.md`. After a compaction the agent reads both again. No commit exists only for tracking or operations.

For a peripheral, the workspace agent first fetches the sources with the `fetch-source` skill, so the extractors do not
collide. The plan's first part then runs two extractors, each writing only its own scratchpad directory and committing
nothing, and the reconciler. The implementer builds against their spec and tests.

1. **Design.** The workspace agent reads `FAILED_APPROACHES.md` and what the topic touches, and discusses it with the
   human. The discussion covers everything the human reviews: architecture decisions, crate interfaces, process changes,
   public API and `docs/` changes, so nothing first appears in the review. The agent then writes:
   - the doc changes on the branch, first: `specs/architecture/` and `docs/`;
   - the design file, for the human: a summary of what changes, the planned public API word for word, a pointer to the
     `docs/` text, and any checkpoints. A normal topic has none, only the last review;
   - in the design file, for the reviewers, the section "Assumptions about the code": each fact about existing code
     that a new or changed mechanism relies on, with the `file:line` that shows it. Examples: the engine's page size,
     the route a value takes today, the type a field has, which code calls a function the design removes. A mechanism
     the design names without an assumption has none checked, and the design review reports it;
   - in the design file, for the reviewers, the section "Mechanisms": one line per concept the design adds a mechanism
     for or changes, with the existing mechanism for that concept in the code (or "none"), and the phase that moves its
     last user and removes it. It's how the design keeps one mechanism per concept (coding guidelines, "Design quality
     and dead code").

   A mechanism the design introduces that no code has built yet gets a spike before the design review: the agent builds
   its core on a study branch, runs the design's own examples and edge cases against it, and brings the findings into
   the design. The design review then reads the design with the spike's findings. A phase whose mechanism is new gets
   its spike before its plan.
2. **Design review.** Fresh reviewers check the design file and the doc diff, as [Reviews](#reviews) says, including
   each rule of coding guidelines "Design quality and dead code" by name. One share
   always reads the design against the code: it checks each assumption at its line, and walks the two or three models
   or modules the change touches most through the design in their source, as if it built them. Then the design file
   and the doc diff go to the human:
   - word for word, once, in pinned tabs ([env/README.md](../../env/README.md)): `docs/` and the public API;
   - as a summary, with text opened on request: architecture decisions, crate interfaces, process changes.
3. **Plan.** After the human agrees, the agent writes the plan in [the plan's form](#the-plans-form): the detail
   implementers need, what must be tested for each part, which architecture files, specs and interfaces each part must
   read, a checklist of parts, and open decisions. It runs `./x plan-check` on the plan's files and fixes every finding.
   Fresh reviewers then check the plan against the design, as [Reviews](#reviews) says.
   - A design hole that a plan review finds goes back to the design, not into the plan's text. The workspace agent fixes
     the design file and the doc diff, with the assumption that was missing, and a fresh reviewer reads that change as a
     medium fix. Then the agent writes the affected parts of the plan again from the fixed design. The fix goes to the
     human only when it changes the public API, the `docs/` text, or an architecture decision the human agreed to.
4. **Implementation.** Implementers write code and the listed tests, and review their own diff before each commit, as
   their agent file says. A deviation from the design goes to the human when
   caught, as a decision; in a topic in phases, an interim deviation goes into the plan instead, with its reason and
   its removal ([A topic in phases](#a-topic-in-phases)). The branch takes in `origin/main` regularly.
   - **Part review.** When an implementer commits a part, a fresh reviewer reads the part's diff in full next to the
     plan's part, as [Reviews](#reviews) says, and the implementer fixes its findings before the next part builds on
     that code. Small parts in a row may share one part review, up to about 1,000 lines. Parts that run in parallel
     each get their own.
5. **Checkpoints.** At each one the implementer runs the gate and passes its summary on. Fresh reviewers read the diff
   since the last checkpoint next to the design, in the larger shares of [Reviews](#reviews). Work continues once the
   review ends, and the workspace agent ticks the checkpoint's heading in the plan. A topic with no checkpoints has one
   such line each for implementation and last review. `/status` shows only those lines and the open decisions, not the
   parts.
6. **Last review.** It always reads the whole change, in the larger shares of [Reviews](#reviews). Before it, the
   implementer runs the gate and the workspace agent runs `./x mutants` once on the change. The reviewer:
   - judges each surviving break: a missing test goes back to the implementer, and an equivalent break needs a sentence
     in the verdict;
   - reads every test change first, in the diff, because inline test modules sit in source files;
   - for a peripheral spec, picks about five requirements, checks each against its cited page, and confirms each has a
     test; a wrong sample goes back to the reconciler;
   - runs `cargo deny check advisories`: a finding on a dependency the change adds or updates is a review finding, any
     other finding becomes a backlog entry, and a failed fetch is noted and holds nothing.
7. **Merge.** The agent merges without asking:
   - if `origin/main` moved, the agent syncs; if the sync changed the branch's own diff, a review reads the difference;
   - `./x merge` runs the gate on that exact tree and pushes it as a fast-forward;
   - a refused push means sync, gate, try again;
   - the human gets one line saying it merged.

### The plan's form
The plan states each fact once. It cites the design file, the docs, and the decisions by their ID or heading, and
doesn't restate them: a restated decision drifts from its source with the next fix, and a review finds the drift.
- A part is a heading that starts with `Part`, about 60 lines at most. Below the heading, three fields, each a line
  with its values in backticks, on the line or one per bullet right below it:
  - `Files:` every file the part changes: a path, a directory ending in `/`, or a glob;
  - `Removes:` every symbol the part removes or renames, by its old name, or no field when there is none;
  - `Tests:` one bullet per rule, the test's name in backticks and the rule; or `Tests: none` with its reason.

  Then the part says what to read, what to build, the deviations it adds and removes by ID, and what it measures.
- A part that changes a hot path (coding guidelines, "Type-driven design" and "Runtime hygiene") has a
  `Cost:` field: each hot operation it changes, such as an MMIO access, a place hit, or the end of a run; that
  operation's instruction count today, measured with callgrind on the part's base; the mechanism that keeps the
  count, or the added cost with its reason and the speed rows it moves. A mechanism no code has measured yet gets a
  spike before the part's plan, so the plan states measured counts, not hopes. A part without a `Cost:` field
  measures nothing; the checkpoint measures every row.
- A topic in phases has one section `Deviations` for the whole plan, with one entry per ID: a top-level bullet that
  starts with the ID, bold and as code, such as ``- **`DV2-hidden-now`**: …``. A plan split into several files keeps
  that one section.
- `./x plan-check` takes the plan's files. It reports a part without its fields, a file that names a symbol a part
  removes and is in the `Files:` of neither that part nor an earlier one, and a deviation ID in the plan or the tree
  without exactly one entry. The reviewers don't report what it reports.

### Reviews
Every review runs the same way: the design review, the plan review, a part review, a checkpoint, the last review, and
the review after a sync.
- Fresh reviewers split what is under review into shares, each reading its own share of the files in full. One more
  reviewer checks the whole for consistency: the parts agree with each other, with the design, and with the decisions.
  Under one share, one reviewer reads everything and also checks consistency.
- A share is about 1,000 lines. At a checkpoint and at the last review, a share is about 5,000 lines, because a part
  review has read every line once: these reviewers look for what one part's review can't see, such as parts that
  don't fit together, code that a later part left dead or superseded, a second mechanism beside an existing one, and
  a difference from the design across parts. Generated files that gate statement 6 compares with their generator
  count toward no share and aren't read.
- Each reviewer sorts its findings:
  - a hole: the work can't keep a promise of the design or a guideline, or can't be built as stated. In a design, an
    API that can't be built as stated; in a plan, a part of the design it misses, or a part an implementer can't build
    from the plan and its files; in a diff, code or a test that breaks the design, a guideline, or a test rule;
  - a text defect: a mismatched name, an unclear sentence, a style slip, a stale comment, or an example that doesn't
    match the design's own API.
- The human decides the holes that need a decision. The author fixes every finding: the workspace agent in a design or
  a plan, the implementer in a diff.
- The size of the fixes decides what is reviewed again:
  - large: a fix changes the design or the plan's layout, such as a new or replaced mechanism, or a rewrite across
    files; the full review runs again;
  - medium: a fix changes the work only in its own place; a fresh reviewer reads each such change;
  - small: text defects and wording; nothing is reviewed again.
- Before the next review starts, the author records each fix and its size in the plan or the design file; that size,
  not the finding, decides what the next review reads.
- The review ends when no large fix is open and a fresh reviewer has accepted each medium fix.
- A plan or diff review also ends when two full rounds in a row, each one the size rule called for, find holes only
  in mechanisms the previous round's fixes added: the workspace agent applies the open findings, each as a required
  test in its part, and implementation starts; the checkpoint review reads the result. A mechanism that needs settling
  first gets a spike instead of another round. The human is asked only when a finding changes the concept, the public
  API, or the `docs/` text.

### A topic in phases
A large topic runs in phases, in its one workspace. The design describes the end state and lists the phases as its
checkpoints: for each phase, its scope in one line, its rough size, and the phases it needs. That list is an overview
for the human to review; the human agrees to the end state and the overview, not to how each phase is cut.
- The design binds the end state, not the path to it. After the last phase, the implementation matches the accepted
  design. Between phases, the tree may differ from the design where that makes a phase simpler to build: it keeps a
  replaced mechanism, takes a shortcut, or builds an interim shape that a later phase removes.
- Each such deviation is an entry in the plan: what differs from the design, the reason (what it makes simpler), how
  it's removed, and the phase that removes it. A deviation without its entry is a finding at the checkpoint that
  shows it. An implementer who finds a new one stops, and the workspace agent adds its entry before work goes on.
- The phase that removes a deviation is the first phase whose work no longer needs it, not the last phase by
  default. The last phase removes only deviations that its own work replaces.
- The workspace agent cuts the phases while it plans and builds: it may reorder, split, merge, or move work between
  them without asking, as long as each phase needs only earlier ones. A recut moves each deviation's removal along
  with the work it belongs to. A phase that grows well past its size goes to the human.
- The plan lays out each phase: the deviations it adds and the ones it removes, which parts of the agreed pages it
  publishes, which files it rewrites, and which open questions it answers. The plan may lay out only the next phase;
  the plan review checks each phase's layout before implementers start on it.
- Each phase starts by rebasing the branch onto `origin/main` and ends at its checkpoint: the gate shows that the tree
  builds, its examples compile, and its links resolve, and a review reads the phase's diff next to the plan's layout
  of that phase. Each deviation the phase adds has its entry, and each one it was to remove is gone.
- The workspace merges once, after the last phase, as step 7 says. The last review reads the whole change next to the
  design; since each checkpoint removed its share, a difference left over is a finding against the checkpoint that
  missed it.
- A phase publishes a part of the agreed `docs/` text. A change to that text, a change to the end state, or an open
  question that turns out to be an architecture decision goes to the human.

## The gate
`./x gate` is one command with one list. These statements must hold for a tree to land:

1. It builds and passes tests on x86-64 Linux, and type-checks on Windows, macOS and ARM Linux (five other platforms).
2. All tests pass, including property tests.
3. Real firmware boots and runs correctly.
4. A test runs every line of code: 100 % region coverage on every file the coverage report lists. When this fails, the
   gate prints the uncovered lines.
5. The simulator did not get slower.
6. Generated files match their generators.
7. Code is formatted and passes lints.
8. Crate dependencies follow the architecture, and only framework crates name `sim_periph::__private`.
9. Examples in docs compile and links resolve, in `docs/` and `specs/` (not examples in `specs/planned/`).
10. Dependency licenses are acceptable, and there are no unlisted duplicate versions.
11. There are no unused dependencies.
12. Doc style rules pass, on `docs/` and `specs/architecture/`; specs and notes switch on when each is next rewritten.

Statements 1, 2, 4, 7, 10, and 11 also hold for the driver-module firmware's separate Cargo workspace,
`hardware/fw/`: its target binaries `fw` and `fw-target-test` build for `thumbv8m.main-none-eabihf` instead of the
five other platforms, its host binary `fw-host-cli` builds and passes the lints on x86-64 Linux, without a
coverage run, and every other crate of that workspace runs its tests and coverage on x86-64 Linux; the coverage
exception of the three binaries is in [driver-module firmware](../../hardware/fw/README.md#limits). Statement 9 also
runs the doctests of those crates. Statements 9 (links) and 12 (Vale) also run on every Markdown file in
`hardware/fw/`.

A tree that differs from main only in `*.md` and `ops/` runs statements 6, 7, 9 and 12 only. A test that hits its time
limit gets one retry, run by itself; a wrong result never does.

The summary holds the commit, whether the worktree was clean or dirty, pass, fail or `skipped` for each statement, and any
retried test. The reviewer compares the commit with what it reviews. A dirty run or another commit counts as no gate
result.

While working, agents run what they need with plain cargo inside `./x env`. Nothing takes a lock: parallel gates share
the machine and the cargo cache. A new workspace starts with an empty `target/`; there is no seed.

A gate that finds the firmware corpus missing builds it first, up to 45 minutes and with network access, once per
environment change. Each entry is built aside and moved into the cache in one step, so two gates can build at once. If a
download fails, the gate fails.

Statement 5 reads a committed baseline file of instruction counts per workload and measures only the tree under test. An
agreed slowdown updates that file on the branch, so it shows in the diff. A toolchain update recaptures it.

Doc style: a rule is on unless there is a stated reason. `Google.Parens` and `Google.Semicolons` are off because they flag
every use, and `Google.LyHyphens` because it flags any word ending in "ly". Project terms and acronyms go on one
allowlist. The repository uses American spelling, and "sim" instead of "ours".

## Public API
Public API is everything users of the framework use: CLI options, GDB features, file formats, and whatever a peripheral
or board author writes against, wherever it lives, including the machine builder in `sim-machine`. Items only other
crates use are crate interfaces, not public API. The design says which side a changed item falls on. The human reviews
public API in the design, and the last review finds changes to it in the diff.

## Backlog
The backlog holds work no workspace has taken: one Markdown file per milestone, `ops/backlog/<milestone>.md`. The human
edits these files directly.

```markdown
# Milestone: boot-u585
Goal: boot the full STM32U585 SoC with Zephyr and Cube examples.
Depends on: machine-control

## Topic: lazy-timers
Depends on: memory-access
Lazy timer reconciliation for all timer peripherals.

- `lazy-timers-periodic`: periodic counters only
- `lazy-timers-event` (hold: concept): event counters
```

- A topic is a `## Topic:` section. `Depends on:` is optional, and lists milestones at the top of the file and topics in
  a section.
- An item is one line: an ID in backticks, an optional `(hold: <reason>)`, a colon, and the text.
- A workspace is named after its topic. Taking the topic removes its section in the branch. A topic with unmerged
  dependencies can still be taken: its design starts, and work that needs the dependency waits until main has it.
- Work a change leaves over goes under the topic it belongs to, or a new topic, and reaches main with the merge. This
  covers debt outside the change's scope, divergences outside the topic, flaky tests, and advisories. Before merging, the
  workspace agent adds what its agents report here, and dead ends to `FAILED_APPROACHES.md`.
- A milestone is done when no topic is left in its file and no workspace works on one of its topics.

## Commands
- Every day: `./x env`, `./x gate`, `./x merge`.
- Hardware: `./x hw`, the container with USB access, under the CodeHydra lock `fw-probe`; it refuses while another
  workspace holds the lock, or another `./x hw` runs in this checkout.
- Reviewer's input: `./x mutants`, in the crate groups `tools/gate/crate-groups.toml` maps.
- Planning: `./x plan-check`, the plan's mechanical checks, on the host.
- Generators: `./x regs`, `./x docs-gen`, `./x corpus`, `./x vectors`. Whoever adds vectors or updates a reference
  simulator's version runs `./x vectors check`; the gate does not.
- Measuring: `./x bench`, `./x profile`, `./x perf`, `./x perf-baseline`. `./x bench` runs on request only;
  `docs/benchmarks.md` states its date and commit.

Manuals: `env/README.md`, `tools/bench/README.md`, `corpus/README.md`.

## Written guidance
- `AGENTS.md` reaches every agent automatically and imports the four guidelines: coding, testing, tooling, writing
  style. `CLAUDE.md` only imports `AGENTS.md`, because Claude Code reads that name. Built-in Explore and Plan agents
  skip both, so they get no guidelines.
- Agent files `implementer`, `reviewer`, `extractor` and `reconciler` hold each job's how-to.
- Skills hold other how-to: `implement-peripheral`, `triage-divergence`, `profile-performance`,
  `fetch-source`, `distill-reference`. `/status` shows the human the backlog and the plan.
- The plan names everything else an agent reads. `specs/README.md` and `docs/README.md` are the indexes.

## Files
`ops/` holds `backlog/` and `hw-capture-queue.md`, nothing per workspace. An agent adds a capture entry when documents
and reference simulators cannot settle a behavior; the human decides when to run captures.

## Changing the process
There is no regular audit; the process changes when the human notices a problem or an agent raises one. An agent
adds no step, check, or limit of its own to the process, not even inside its workspace: it raises the change, and
the human decides.

## Limits
The human accepted these risks:
- A skipped review or mutation run, or a weakened test, is not detected by a machine.
- There is no CI and GitHub cannot protect `main`, so a plain `git push` bypasses `./x merge`.
- Other platforms only type-check, so a link failure or platform-only bug shows when someone builds there.
- Both extractors can misread a source alike, and a sample of five may miss it.
- A branch can change the gate's own rules, and only the review shows it.
- A lost session loses the design file and plan.
- Slow, repeated waste goes unnoticed without an audit.
- Each new main needs another full gate, so other merges can rerun it for the last workspace.
- Parallel gates compete for the machine, so they run slower and time-limited tests can fail under load.
- A file format change not in the design shows only in the review's diff.
- Code compiled out of the host test build, by a `cfg`, has no coverage data.
