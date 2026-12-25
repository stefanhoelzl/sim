# Process

How a change reaches `main`, with the least work that still catches design issues early. The human decides the
direction, a fresh review checks each milestone's design before its first feature, one author agent per feature writes
its tests and code, two fresh reviews catch what the author can't see, and `./x gate` is what a machine guarantees. The
evidence behind it is in [the facts about the process](facts.md).

```text
 milestone design ──► milestone review (fresh, once per milestone) ──► the features, each:

 human agrees ──► design note ──► design review ──► author: tests, code, ./x check ──► ./x gate
                   (one page)      (fresh)                                                │
                                                                                           ▼
  /ship merges on human approval ◄── one commit ◄── lead checks the fixes ◄── diff review (fresh)
```

## Principles
1. **Tooling follows the product.** A check enters the gate with the first code it checks, never before.
2. **One author per feature.** One agent writes a feature's tests and code in one worktree. Every handoff costs a
   brief, a context load, a gate run, and commits.
3. **Two reviews, one round each.** A fresh reviewer reads the design note before code and the diff after it; once per
   milestone, the milestone's design before its first feature.
4. **Machines check once.** `./x check` while working, `./x gate` once on the finished tree. The gate checks the
   product, and of the tools only their few tests.
5. **One commit per feature** on the milestone branch.
6. **Thin tools.** A tool is a short list of external commands. A tool test exists only where a tool bug would pass
   something wrong silently, and runs in seconds.
7. **Clean cuts.** A feature takes the simplest path to its own "done" and deletes what it makes obsolete in the
   same commit: no compatibility layer, no second mechanism kept beside the new one, nothing carried for a later
   feature to delete. Only the milestone's end has to match the milestone's design; the features between may take
   shortcuts toward it.
8. **Parallel where independent.** What doesn't depend on unfinished work runs at once: the design notes, spikes,
   firmware, and competitor work of later features while a feature's code is built, and the code of features that
   don't build on each other. A feature's code waits only for the code it builds on. Each author works in its own
   worktree; the lead squashes the features onto the milestone branch in order, and a conflict means a rebase and
   `./x gate` again.

## Concepts
- **Feature:** one framework step or one peripheral, built by one author, one commit; the simplest form that reaches
  its "done" (principle 7).
- **Milestone:** the features that reach a capability the simulator can run. Its file in `specs/planned/` lists its
  features, one status line each.
- **Design note:** a feature's design, at most one page, in `specs/planned/<milestone>/<feature>.md`.
- **Planning:** every design not built is in `specs/planned/`, in planning until a feature builds it; the start of
  building is its sign-off. A design several features or milestones share is a file of its own beside them.
- **Oracle tests:** tests whose verdict comes from outside the author: the STM32U575's results, the vendor documents,
  the reconciler's requirement tests. The author never edits a test it didn't write.

## Roles
| Role | Does |
|---|---|
| human | agrees each design note's public API and architecture choices; decides separate CodeHydra workspaces; approves each merge into `main` |
| lead | the main session: writes the design note with the human, starts the author and the reviewers, checks the fixes, squashes, removes each worktree as soon as it is not needed, ships the milestone through `/ship`, which merges into `main` on the human's approval |
| author | one agent per feature, fresh context, in its own worktree: a spike where needed, the tests, the code |
| reviewer | read-only and fresh: the milestone review, the design review, and the diff review (`.claude/agents/reviewer.md`) |
| extractors (two, blind) and reconciler | a peripheral's requirement spec and its requirement tests (`.claude/agents/`) |

A brief states the goal, the files, the tests, the boundaries, and the output format. An author may start research
agents, never a second author. The lead runs independent work in parallel (principle 8): authors in their own git
worktrees, from the milestone branch; a separate CodeHydra workspace is the human's choice.

## A feature
1. **Design note:** the goal; the public API; the tests that decide "done"; the risks, each assumption at its
   `file:line`; the mechanisms it adds, with the one each replaces; what it deletes. For a peripheral, the note names
   the reconciler's commit in a line `Oracle tests: <commit> <path>...`. The human agrees the public API and any
   architecture choice.
2. **Design review** by one fresh reviewer, against the code, the [principles](../architecture/principles.md),
   and `FAILED_APPROACHES.md`. A finding that changes a mechanism goes back to the note and to the human; there is
   no second review. A mechanism that stays unclear gets a spike by the author, measured against its target.
3. **Author:** the tests first, as the first commit, then the code, with `./x check` while working. For a peripheral,
   the extractors and the reconciler write the requirement tests first.
4. **`./x gate`** once, on the finished tree. At the milestone's last feature, `./x mutants --base <milestone
   start>` runs too; the author sorts and fixes its survivors, `--survivors` reruns them and shows the fixes, and the
   sorting goes to the diff review with the full run's `survived.txt` and the rerun's `survived-rerun.txt`
   ([mutation testing](../architecture/testing.md#mutation-testing)).
5. **Diff review** by one fresh reviewer: logic, one mechanism per concept, tests that can't fail, and edited oracle
   tests (`git diff` against the commit of the first step's `Oracle tests:` line or the author's first commit).
   The author fixes; the lead checks each fix against its finding. There is no re-review.
6. **One commit:** the lead squashes the feature onto the milestone branch, its docs commits since the last feature's
   (design note, decisions, reviews, measured entries) folded into it, so a milestone is about one commit per feature.
   A commit a doc cites names that feature's commit. A conflict means a rebase and `./x gate` again.
7. **Clean up at once:** the lead removes each worktree, with its build directory and its branch, as soon as it is not
   needed: a spike's when its result is in the note or its report, or when the spike is dropped; every other one the
   feature's agents used (draft, author, reviewers) right after the squash, before the lead starts other work.
   Evidence a note or spike report cites is committed to the milestone branch first; nothing a doc cites lives only in
   a worktree. `git worktree list` then shows none of the feature's worktrees. Why: a worktree's build directory
   grows to about 20 GB, and Claude Code keeps every worktree whose commits aren't pushed, which a squash never
   changes, so what the lead leaves stays until the disk is full.

## Commit messages
Every commit on a milestone branch follows [Conventional Commits](https://www.conventionalcommits.org/):
- the title is `type(scope): summary`, with a type of `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`,
  or `chore`, and a scope naming the part it changes (`sim`, `arch`, `cortex-m`, `bench`, `gate`, `process`, ...);
  the summary is imperative and lower case, without a final period, at most 72 characters;
- a blank line, then a body wrapped at 72 that says what changed and why;
- trailers last: `Refs:` with the milestone's feature (`Refs: cortex-m-core feature 8`),
  then `Co-Authored-By:`.

A hole found later goes back to the design note, and to the human when it changes the public API or an architecture
choice.

## A milestone
Before the design note of its first feature, one fresh reviewer reads the milestone's file and the designs it names
as a whole: the milestone review, one round, against the code, the [principles](../architecture/principles.md), and
`FAILED_APPROACHES.md`. A finding that changes the design goes to the human, who decides it before the first feature's
design note. Why: a feature's design review sees only its own slice of the decisions that span the milestone.
The reviewer reads the milestone's docs uncommitted, in the lead's worktree; the lead commits them once the human has
decided the findings. Why: the commit holds the decided design, with no draft and fix-up before it.

Its docs follow the code before it ends: in a last commit, the lead moves its built design out of `specs/planned/`
([planning](#concepts)). What spans crates goes to `specs/architecture/`, what concerns one crate to that crate's
rustdoc: each design note's mechanisms, invariants, and decisions with their reasons, checked against the code, without
the history, the steps, or the reviews. The code's citations point to the new place; evidence, a spike or measured data,
stays cited at the commit before the move. The milestone's directory leaves `specs/planned/`, and the human agrees the
new `specs/architecture/` text. Why: a design note stops being true as later milestones change the code, and the code
cites what holds today.

It ends when its last feature and that commit land and its pull request's workflow passes. `/ship` merges it into
`main` once the human approves that merge; when asking for it, the lead names the benchmarks whose rises the speed line
of the workflow's summary reports, and the benchmarks that the line skipped for another ELF, with their old and new
numbers.

## Measuring
Target: at most three agents per feature outside a peripheral spec.

A feature that measures its own cycles runs `./x bench-reference --simulator sim` on a quiet machine before it merges:
`./x bench` sees no speedup at equal instructions, and scales its approximate real-time factor from that measurement.

## The gate
`./x gate --full` runs every check. For each Cargo workspace (the root one and `hardware/fw/`, by its
`[workspace.metadata.gate]`) it runs `cargo fmt --check`, clippy, the compile tests, the doctests, `cargo doc` with
the private items and warnings denied, the unit tests once under `llvm-cov` with nextest (each test binary under the
[watchdog](../architecture/testing.md#unit-tests)) at 100 % regions outside `coverage-exempt`, `cargo deny`, and
`cargo machete`; where the workspace sets them, the benchmark tests
(`bench`, in the release profile) and the speed check (the numbers of `./x bench` against `bench/numbers.toml`, which must
be current; the summary reports the rises over 2 % against `main`'s; see
[System tests](../architecture/testing.md#system-tests-the-engine-configurations-and-the-system));
then the tool tests, the build of each capture board of `hardware/boards/` (`./x board build`, every step, with the
pinned KiCad and the board's pinned downloads; a build that fails or can't run fails the gate on every host), and for
all Markdown, the link check and Vale. The summary is
`target/gate-summary.txt`, the logs are in `target/gate-logs/`. A check joins the gate in the change that adds the
first code it checks. `./x check` is the fast subset: formatting, clippy, and the unit tests under plain `cargo test`.

`./x gate` and `./x check` without `--full` are scoped to the change: the paths that differ between the merge-base
with `main` and the working tree, uncommitted edits and untracked files included. A check group, each workspace's
checks (the speed check with the root workspace's), the tool tests, or the capture boards' builds, runs unless every
changed path is on its skip list in `tools/gate/scope.toml`; the link check and Vale always run. A skipped check is a line
`<name> skip 0 s  <reason>`, the summary's first lines name the base, and its last line counts the skipped checks.
Without a ref `main`, every check runs.

## Public API
Public API is everything users of the framework use: CLI options, GDB features, file formats, and whatever a
peripheral or board author writes against. Items only other crates use are crate interfaces. The design note says
which side a changed item falls on, and the human agrees public API word for word.

## Backlog
Work no feature has taken is in `specs/backlog/`, one file per milestone, with `ideas.md` for concepts no milestone
has taken. Each file names its goal, an optional `Depends on:` line, and its topics, each a `## Topic:` section with
one line per item; `/progress milestone` shows them. The human edits these files directly; an agent edits them too,
but each edit only on the human's approval of it. The files:
- [tooling.md](../backlog/tooling.md): the tools' own debt
- [cortex-m33.md](../backlog/cortex-m33.md): the peripherals inside the Cortex-M33 are complete
- [soc-boot.md](../backlog/soc-boot.md): the STM32U585 boots peripheral by peripheral, up to Zephyr and STM32CubeU5
  examples
- [hardware-captures.md](../backlog/hardware-captures.md): the HW-CHECK questions settled on a real STM32U585 through
  the capture boards
- [ideas.md](../backlog/ideas.md): concepts with no goal milestone yet

Dead ends go to `FAILED_APPROACHES.md`. Chip behavior that documents and reference simulators can't settle goes to
`specs/hardware/capture-queue.md`.

## Changing the process
An agent adds no step, check, or limit of its own; it raises the change with its evidence, and the human decides.

## Limits
The human accepted these risks:
- A skipped review, a weakened test outside the oracle tests, or an edited oracle test the diff review misses is not
  detected by a machine.
- Nothing stops a `git push` to `main` until `/ship-init` sets the branch ruleset.
- The speed check measures valgrind's synthetic CPU: a host without the CPU flags that `bench.tools()` requires
  fails it, and a valgrind with another synthetic CPU needs the file written anew.
- One review per design and per diff can miss what a second round would find; the gate and the oracles are the
  backstop.
- The tools have almost no tests; a tool bug that fails loudly shows the next time the tool runs.
- Only x86-64 Linux builds; a platform-only bug shows when someone builds elsewhere.
- Both extractors can misread a source alike.
- `cargo deny` checks licenses and bans only; security advisories, which need a download, aren't checked.

## Decisions
A decision lives in the doc it governs, in that doc's last section, `## Decisions`: one line each, with its reason
where one was given, and a milestone's in its milestone file. There is no separate log and no numbering; a reference
to a decision is a link to its doc's heading, and git history keeps how a decision came about. The process's own:
- Authors and reviewers run on Opus; small, well-specified tasks go to a cheaper model (Sonnet), and a task that fails
  its gate twice goes to Opus. Why: the trial of a cheaper implementer passed with no gate failure and one small
  finding.
- `/ship` merges into `main`, and only on the human's approval of that merge.
- The three checks by a fresh reviewer are called reviews, one round each; records before this change call them reads,
  and "design review" in older ones means the former multi-round review. Why: the name matches the reviewer's role.
