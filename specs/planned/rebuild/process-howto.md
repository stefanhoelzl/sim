# How-to for the agent files (input to feature 4)

Status: evidence, not process. The how-to that process.md version 3 carried and the lean pass moved out (human,
2026-11-23). Feature 4 of milestone-process-tooling.md writes it into the agent file of the role named in each
heading; process.md says what happens and who decides, this file says how. Reviewed in process.md v3's four rounds.

## All roles
- Tools run only through `./x`, never `python3`; where `./x` has no command yet, `uv run --no-project` (R51).

## Lead: the design and the plan
- Beyond process.md section 3.3, the design names the side each changed item falls on (public API or crate
  interface), and each "Mechanisms" line names the task that removes the existing mechanism.
- The plan is `specs/planned/<milestone>/<feature>.md`: per task its files, its oracle tests, what it measures, the
  legacy code it deletes, and the tasks it waits for. Detailed where tasks meet (a type, a trait, a file another
  task uses), free inside a task.
- Per task, one line `Oracle tests: <commit> <path> ...`: the commit is the latest commit of those tests by the
  test writer or, for a peripheral's requirement tests, the reconciler. Only the lead writes these lines: it
  updates a line with each corrected test, and every line whose paths a later oracle commit touches.
- On the trial of a cheaper implementer (PR3-Q1): per task, the model, the gate failures, and the review findings;
  a task that fails its gate twice goes to Opus.

## Test writer and reconciler
- Each commits the oracle tests it writes (the reconciler: a peripheral's requirement tests) on the branch
  before the implementer starts: in the lead's worktree when it is free, else in a temporary worktree the merger
  merges.
- A corrected test is a commit of its own, after a fresh reconciler decided the question (coding guidelines, "No
  new debt", exit 2).

## Implementer
- Starts from a commit that has the task's oracle tests; never edits them; a test it thinks is wrong goes to the
  lead as a question.
- Writes the unit tests of its own code (100 % coverage of its files) and reviews its own diff before each commit.
- A task that changes a hot path states each hot operation it changes, its instruction count on the task's base
  (callgrind), and the count after.
- Runs the task gate on its own tree.

## Merger
- Per task: rebases it onto the branch; a clean rebase fast-forwards without another gate; a rebase with conflicts
  goes back to the implementer, and the resolved tree is gated and read by a fresh reviewer before it fast-forwards
  (R58).
- At the milestone: `./x merge MILESTONE_FILE` (under the lock `main-merge`), only when the human decides.
- At feature end: the feature gate, `./x mutants` on the feature's crates in the in-scope crate groups (testing
  guidelines), the feature gate again after the feature review's fixes; the same at the milestone.
- Updates the speed baseline only for a slowdown the human agreed, in its own commit; a toolchain update
  recaptures it.
- Removes a temporary worktree with its `target/` at merge.

## Reviewer: the feature review
- Shares of about 5 000 lines in parallel, plus one reviewer for consistency.
- Surviving mutants: a missing unit test goes back to the implementer; one only an oracle test could catch becomes
  a backlog item (testing guidelines, "Mutation testing"); an equivalent one needs a sentence in the verdict.
- For a peripheral spec: about five requirements checked against their cited pages, each with a test; a wrong
  sample goes back to the reconciler.
- `cargo deny check advisories`: a finding on a dependency the feature adds or updates is a finding, any other a
  backlog entry.

## The gate (feature 3)
- The oracle check: a `git diff` on the paths of each `Oracle tests:` line from its commit to the tree under test
  must be empty, and the task must not change the plan file; the feature and milestone gates run it for every task
  of the plan.
- A gate that finds the disk too full says so instead of failing like a code failure.

## Hooks (feature 4)
- A write under `/tmp` refused; a background process still running when an agent stops reported.
