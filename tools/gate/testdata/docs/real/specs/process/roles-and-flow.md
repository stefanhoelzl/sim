# Roles and per-item flow

## Orchestration
- The main Claude session is the orchestrator. It sequences items, dispatches roles, collects
  escalations, and owns `ops/` and the other orchestrator files (see below). It works on its own branch
  (`orchestrator`; `spec` until process v10) and only rebases it onto `main`; its branch reaches `main` through `./x merge --ops orchestrator` (ops only) or
  `./x merge orchestrator --orchestrator-branch` (gate flag `--orchestrator-branch` allows its protected-path changes).
- `main` is the integration branch. The reviewer (no harness isolation; own temporary worktree; no
  Edit/Write tools) reviews and lands an accepted branch with `./x merge <branch>`, which rebases, runs the item's
  one merge gate and pushes `<sha>:main` (`main` = `origin/main`; the local `main` is a copy, never checked out,
  updated with `git fetch origin main:main`; process v9, human 2026-10-27). All commits use the default git config.
- Merge by the orchestrator (decided 2026-10-25, human: "(a)"): the reviewer's worktree sandbox may refuse the push
  to `origin`. Then the reviewer reports `ACCEPTED` with its rebased SHA, and the orchestrator fast-forwards `main`
  to that SHA, only if it is a pure fast-forward of `main` and its diff is the reviewed change; nothing else.
- Each sub-agent runs in its own git worktree, using the Agent tool's worktree isolation (not
  CodeHydra workspaces). Each work item gets a fresh context.
- Prompts (decided 2026-10-20, human; amended 2026-10-21): the dispatch prompt names the area tags and the command
  `./x failed --tags <tag,...>`, which prints the matching FAILED_APPROACHES.md entries; the agent runs it first.
  New entries carry area tags (format: gates.md, `./x failed`).
- Requirement trace (decided 2026-10-20, human): before writing code the implementer lists every rule of the
  spec requirements / decided doc sections in scope; its report maps each rule → code location → test (or a
  DEFERRED entry / escalation). The reviewer checks the table; a rule without a test is a finding.
- Briefs (human 2026-10-28, turn-waste: implementers averaged 27 turns of searching before the first edit): the dispatch
  brief lists the files with line ranges, one example site to copy, the test command and the log path. Never resume
  a finished agent for a new step: its whole context is re-read (530 k tokens for 4 tool uses on 2026-10-28). Resume
  only for a FIXUP of its own step; otherwise start a fresh agent with the handoff note.
- Context budget and tool rules for every sub-agent (human 2026-10-28 turn-waste; tokens only, human 2026-10-30
  token-budget): at about 500 k tokens of context no new work, commit, push, handoff note and OUTCOME HANDOFF; hard
  stop at about 550 k tokens; no turn limit. Steps are sized to fit one agent (orchestrate-batch §3.8). No python unless the brief allows it;
  git as single simple commands from the worktree; wait for background runs in one step. Every agent file carries
  this as one line and lists HANDOFF in its OUTCOME line; the role files carry the details.
- Concurrency: up to `config.max_parallel_subagents` (4, human 2026-10-27) heavy agents (build, test, gate,
  measure); read-only agents need no slot (orchestrate-batch §3.4).

## Roles (each one a sub-agent with its own worktree and fresh context)
1. **Planning:** gathers docs and specs through the spec pipeline and writes the tests. It
   escalates when a question needs architecture design. Two independent planners (= the two
   independent spec extractions) and a reconciler (citation verification, SVD/HAL/errata checks,
   evidence-based conflict resolution), all spawned by the orchestrator.
2. **Implementation:** implements against the tests. It cannot change them.
3. **Review:** reviews (fast gate and targeted stages), then lands via `./x merge` (the item's one merge gate)
   or rejects. It only approves, rejects or lands. It never edits code. It replaces a periodic skeptic agent.
4. **Report:** the reporter drafts the `REPORT.md` entry and the batch digest; the orchestrator
   commits them.
5. **Process auditor** (periodic, every 5 batches): fresh agent, read-only, proposes structural
   process changes (human approval).
6. **Design reviewer** (`.claude/agents/design-reviewer.md`, decided 2026-10-19, human): fresh agent, read-only,
   Opus, adversarial review of a design against the role's checklist; reports findings, decides nothing.

## Models per role (decided 2026-10-19, human)
- Thinking effort per dispatch (decided 2026-10-21, human; the orchestrator sets `effort` on every dispatch):
  design review high; implementer for framework/JIT/machine high; implementer for a peripheral with an accepted spec
  medium; reviewer first review medium; FIXUP re-check low; reconciler and test writer medium; spec correction rounds,
  small tooling, measurements and code searches low; process audit medium.
- FIXUP re-checks (decided 2026-10-21, human): the re-check of a FIXUP round runs on Sonnet; first reviews, design
  reviews and rejection re-tries stay on Opus.
The orchestrator picks the model per dispatch (agent call parameter; the design-reviewer and implementer role files set defaults):
| Task | Model |
|---|---|
| First attempt of implementers for new design (framework/core/JIT), first reviews of new design, design reviews, design drafts, reconciler | Opus |
| Implementer default (`model: sonnet` in implementer.md): fixups, migrations, coverage/perf fixes, added tests, peripheral implementers with an accepted L3 spec + tests; planners, distilling references, reporter drafts, source fetching; read-only investigations and measurements (Explore for searches) | Sonnet |
The reconciler stays on Opus: an exception to token-review P2 ("Sonnet by default"), because spec errors land in
protected tests (human 2026-10-29).
Token budget (decided 2026-10-25, human): multi-step items get a fresh implementer per step, with the previous
step's handoff (≤ 30 lines, end of its report) as context. Lookups with a known target (one file, one grep) the orchestrator
does itself; research briefs list the files and cap the report; follow-up questions go to the same agent via
SendMessage. A rejected Sonnet attempt is retried on Opus when the rejection shows a reasoning failure (wrong
design, wrong semantics), on Sonnet again when it was a slip (human 2026-10-30, token analysis T-2: Opus only for the
first row of the table; scoped items such as fixups, tooling, docs, test fixes and mechanical migrations run on
Sonnet, also when they touch framework or JIT code). The journal records the model per dispatch; the process auditor
compares attempts and rejection rates per model. First reviews (human 2026-10-30, token analysis T-5): Sonnet for
scoped items (tooling, docs, test fixes, mechanical migrations, small fixups), Opus for new design (framework, JIT,
core, new peripheral models).

## Flow per item
1. Planning: 2 independent planners, then the reconciler.
2. Review and merge of the spec and the tests. The reviewer checks that:
   - the citations are valid;
   - the spec matches the SVD;
   - every requirement has a test;
   - the tests fail on the unimplemented model.
3. Interface + tests (decided 2026-10-20, human): a test writer (planner role, `write-peripheral-tests`)
   writes the model's interface skeleton (type, constructor, ports and register block per the spec, no
   behavior) and the L3 tests as Rust code against it, 1:1 from the reviewed test plan; the tests compile and
   fail on the skeleton. Reviewed like step 2 (every planned test present, intent unchanged, fails on the
   skeleton).
   `[stub]` tests stay in the plan; they are written as code when their requirement is promoted (policy P5).
Branch bases (decided 2026-10-21, human): item, feature and test branches start from `main`, never from `orchestrator`, so they
carry only their own commits (no orchestrator commits, no `--orchestrator-branch` for item gates). The orchestrator
brings `orchestrator` (docs, ops, approved protected changes) into main as its own fast-forward: `./x merge --ops
orchestrator` for ops-only, anything else `./x merge orchestrator --orchestrator-branch` (one merge gate inside),
at least after every main change it depends on. Never `git push origin orchestrator:main`.
Gate reuse: `./x merge` skips the gate when a green record matches (gates.md "Merging"); stage-level reuse for the
same tree hash comes with A-gate-reuse (queued, human 2026-10-29 gate-runs (2)).
4. Feature branch (decided 2026-10-20, human): steps 3–7 run on `feature/<item>`, created from main. The accepted
   tests and skeleton are fast-forwarded onto it; the feature branch may be red, main never. The tests are now
   protected (`crates/sim-periph-stm32/tests/**`, add-only relative to the gate base), so the skeleton's public
   interface is fixed by them.
5. Implementation: the implementer branches from the feature branch and fills in behavior only; it writes no L3
   tests and changes no protected test. Gate: `./x gate fast --base feature/<item>` plus the targeted stages
   (gates.md "Gate ladder").
6. Review: code review, fast gate and targeted stages on the feature branch; no merge gate. A rejected attempt
   restarts from the feature branch.
7. Merge: the feature branch is fast-forwarded with the accepted implementation, then merged into main through
   `./x merge feature/<item>` (tests and implementation arrive together; the one merge gate). Spec+tests branches
   whose tests fail on the skeleton land only on `feature/<item>`, never on main.
   After every change of main the orchestrator rebases `orchestrator` onto main (orchestrator rule, 2026-10-21, after a red
   protected stage: an `orchestrator` not based on main makes the item's rebase rewrite orchestrator commits, which
   are then no longer reachable from `orchestrator`). A reviewer who meets a red protected stage on orchestrator commits
   reports BLOCKED; it does not re-run the gate with another orchestrator ref.
8. Cleanup (decided 2026-10-21, human): when an item is closed (merged, or rejected for the last time), the
   orchestrator removes its agent worktrees (`git worktree remove`) and deletes its branches that are merged into
   main. Branches of rejected attempts stay as evidence. A worktree with uncommitted changes is not removed; it goes
   to the human. Reviewers remove their own temporary worktree when they finish. The orchestrator also deletes the
   item's files in its session scratchpad (logs, extracts, helper scripts); the scratchpad holds only what a
   running agent still uses. Results worth keeping go into the repo (specs/archive/reviews, tools), never only the
   scratchpad.

### Trains (human 2026-10-29 trains (b); record: `config.trains`)
- A multi-step program has one feature branch `feature/<topic>` from main (list: `config.trains.branches`).
- Each step: the implementer branches from it; the reviewer reviews on it (diff review, `./x gate fast --base
  feature/<topic>`, coverage of touched files, `./x profile` rows; no merge gate). The reviewer lands the accepted
  step by fast-forwarding `feature/<topic>` to the reviewed SHA after the fast gate and the targeted stages.
- The orchestrator rebases every feature branch onto main daily.
- At the end one `./x merge feature/<topic>` (the full merge gate) lands the program. Protected hunks that
  landed on a feature branch (`config.train_protected_hunks`) are cherry-picked onto `orchestrator` and go via
  `--orchestrator-branch`.
- A step that needs another train's unmerged step builds on that train's branch or waits; the orchestrator lists
  such links in `depends_on`.

## Item size and review by risk (process v6, human 2026-10-31)
Every fresh agent pays a fixed context cost (~30 k tokens) whatever the change size; v1.1 averaged ~4 agents per item.
- Sizing (human 2026-10-28, turn-waste; 600-1000 line items cost 3.1 M tokens per 100 lines, under 300 lines 4.6-8.2):
  target 600-1000 changed lines per item, split into steps of 300-700 lines, one fresh implementer per step. An
  item under 300 lines merges into a neighbor (same crate or seam, same kind of change; one implementer, one
  review; `config.item_sizing`). Measurements are folded into the item that acts on them
  where possible. The orchestrator bundles when it queues or picks items and journals the bundle.
- Review by risk: an item that is tooling, docs or a mechanical change (renames, call-site migrations) under ~100
  changed lines, with no change of model, core, JIT or spec semantics, has no reviewer agent. The implementer runs the
  fast gate and the targeted stages; the orchestrator checks the diff, then lands it with `./x merge <branch>` (the
  one merge gate, including the protected and sweeps stages; journal `merge`, `"review":"orchestrator"`). Anything
  else keeps the full review. In doubt: full review.
- Never without a reviewer: any item that adds or changes `unsafe` code or touches the runtime (sim-engine runtime
  module, JIT, machine run loop) (lesson A-zeroed-tables, 2026-10-29).
- Cheaper re-checks: a rebase is handled by `./x merge` (no reviewer agent). A FIXUP round resumes the same
  implementer and the same reviewer (SendMessage, context kept) only for a FIXUP of their own step, never for a new
  step. Rejections keep a fresh implementer.

## Design review (decided 2026-10-19, human)
- Before a sign-off or before recording a group of design decisions (a complete interface spec, a set of seams):
  the design reviewer reviews the draft; the human gets the sign-off question together with its findings. Single
  questions in the one-by-one discussion are not reviewed separately.
- Before dispatching an item that implements new design: a feasibility review against the actual code (crates,
  layer rules, lints, existing types).
- Coarse retroactive reviews on request (e.g. all external interfaces together: coherence, shared mechanisms,
  prior art).

## Rejection and retry
- Fix-up round (decided 2026-10-20, human): findings that are local and leave semantics unchanged (a stale doc
  line, a missing or misplaced test, a lint, a wrong count in a report) get the verdict `FIXUP` instead of a
  rejection. The orchestrator sends them to the same implementer (SendMessage, context kept); the same reviewer
  re-checks only the fix and runs only the gate stages the fix touches (human 2026-10-29 gate-runs). A fix-up round is not an attempt; at most 2 per attempt, then it is a rejection.
  Semantic, design, soundness and spec-mismatch findings stay rejections.
- After a rejection, a fresh implementer starts with the reviewer's summary and the branch diff, not the history.
  A fix-up round resumes the same agent only while its context is small; otherwise a fresh agent gets the findings
  and the diff (2026-10-25, human).
- Retry cap is 3 attempts in total. After the third failed attempt the item goes to the human list (`ops/human-list.md`).
- A crash or interruption does not count as a failed attempt (see state-and-resume.md).

## Decision rights (decided 2026-10-20, human)
- The human decides: contracts others build against (changes to signed-off interface specs, the public model API,
  new crates and layer edges, protected paths); trade-offs between goals (fidelity vs speed vs simplicity) where the
  existing principles conflict; scope (which topic milestone, what is dispatched: `config.dispatch_preference`) and process changes; anything the design reviewer and the
  orchestrator disagree on.
- The orchestrator decides and records: consequences of existing decisions; fidelity questions the sources answer
  (Arm pseudocode, TRM, RM0456; contradictions by the documented source priority, marked UNCLEAR); consistency
  fixes (names, patterns, stale docs); internal structure (non-public types, placement within allowed layers, work
  order); implementer deviations the reviewer judges technically correct that change no public API or seam.
- Safeguards: orchestrator decisions are marked "decided by orchestrator (rule …)" in the docs and the journal and
  listed in each batch digest (human veto afterwards); groups of decisions go through the design reviewer before
  implementation; an objection by the design reviewer goes to the human.

## Changes to protected paths (decided 2026-10-20, human)
- Revised 2026-10-20 (human): the orchestrator commits changes to protected paths on its own branch, outside
  `ops/` only after the human's explicit approval in chat, recorded verbatim in the journal (`"approved"`).
  The gate allows them only with `--orchestrator-branch` (protected.toml `[orchestrator] paths = ["**"]`) and only
  for commits reachable from the orchestrator branch (`--orchestrator-ref`, default `orchestrator`); an item's own
  commits stay add-only, also on a branch based on `orchestrator` (they may change only protected files they added themselves, not
  any that existed at the item's start point); human commits still pass. Why: the human-commit check is a tripwire against drifting
  sub-agents, not a security boundary (every agent runs under the same user and git config); the approval is
  what matters, not who commits. Exceptions: the delegated classes under "Who writes what" and cited,
  reconciler-verified spec amendments (below). Skills and agents are protected paths too (add-only in the gate;
  a change needs human approval and a gate exemption, human 2026-10-29). Claude Code's auto-mode classifier may still block single edits; then the
  human applies them.

## Corrections to accepted specs and tests (decided 2026-10-21, human)
- Two classes of changes to protected spec/test data:
  - **Correction / amendment** (human 2026-10-29 s2-rcc-conflicts, `config.spec_amendment_rule`): the intent is
    unchanged and a value, instant or wording is wrong, proven by the sources (RM, errata, Arm) or by another
    accepted test. An evidence-backed (cited) change to an accepted spec, verified by the reconciler, lands via the
    orchestrator path with no separate human approval (journal `"orchestrator"`, digest); the human may veto. A
    spec-side agent (test writer / reconciler) fixes plan and test.
  - **Silent or contradicting sources** (human 2026-10-29, `config.unclear_source_rule`): the reconciler takes the
    most conservative reading firmware relies on, documents it as a deviation with its evidence, adds a model
    warning where firmware could hit it and tags it `HW-CHECK` (needs a hardware test; listed in
    `ops/hw-capture-queue.md` until A-hw-checks defines the list); no human decision unless a target firmware
    depends on it.
  - **Decision:** intent, scope, an interface/contract, or a trade-off between goals: the human decides.
- Safeguards: the agent that finds the error (e.g. the implementer) never fixes it; an implementer's doubt alone is
  not enough — the source or an accepted test must prove it; if the reviewer doubts it or the fix changes what a
  test checks, it becomes a decision.
- Where the commit lands: plan changes on `orchestrator`; frozen test changes on the item's feature branch (orchestrator
  commit; the implementer rebases).

## Brief rules and resuming agents (orchestrator rules)
- Every brief says: never invoke `python3` on the host in any form, not even as a probe (`--version`, `-c 1`); read
  files with the Read tool. A denied host `python3` call stopped four agents in one day (orchestrator rule 2026-10-28).
- An agent that stopped with a clean worktree loses it (the harness removes unchanged worktrees); resuming it then
  leaves it without a worktree. Re-dispatch a fresh agent with `isolation: worktree` and the previous plan instead
  (orchestrator rule 2026-10-30).

## Escalations
- Escalations are architecture questions. The orchestrator collects them in
  `ops/human-list.md` under `## Decisions pending` and asks the human one decision at a time (`/next-decision`).
- The blocked item waits. Other items continue.

## Reports
- `REPORT.md` (not built yet) gets one entry per item: outcome, attempts, conflicts, notes.
- Each batch gets a one-screen digest: done, failed, escalations, human list. It also shows
  every skill or process change as a diff (see skills.md).
- Sub-agent reports stay short, to keep the orchestrator's context small.

## Who writes what
- Orchestrator only: `ops/*`, `REPORT.md`, `FAILED_APPROACHES.md`. Sub-agents put lessons
  failed approaches, debt and questions into their short report; the orchestrator appends them, queues the debt (or lists it under `## Debt to schedule`) and adds the questions to `ops/human-list.md`.
- `progress.json`: not built yet (to be computed by a harness script, committed by the orchestrator).
- A protected test or spec that proves wrong is corrected per "Corrections to accepted specs and tests".
- Delegated (human 2026-10-27): a **mechanical API migration** of protected tests needs no human approval when the
  API change itself is already approved (signed-off design or human decision, named in the commit). Mechanical:
  every assertion keeps its intent and strength (same rule, same exact values, no assertion dropped, no tolerance
  added); only calls, names, types or set-up change, or a removed query is replaced by checking its effect. The
  implementer keeps the protected hunks out of its commits (separate patch); the reviewer checks each hunk against
  these criteria and lists it in the report; the orchestrator commits the hunks (orchestrator commit, so the
  protected stage exempts them) quoting this rule and the approved API decision, and journals it. Anything else in
  a protected path (a changed expectation, a dropped or weakened assertion, specs, allowlists, skills, agents) still
  needs human approval.
- Delegated (human 2026-10-30): a **probe-forced design correction** needs no human approval: a change to a
  signed-off design that oracle or probe evidence forces (the design's assumption about the hardware or an oracle
  is shown wrong), that narrows no human decision and leaves the scope unchanged; also the documentation text in a
  protected path (e.g. the `tests/vectors` README) that only describes an approved or so-corrected format. The
  orchestrator applies it with the evidence named in the commit, a reviewer checks it against these criteria, and
  the orchestrator lists it in its next report to the human and journals it. New rules, new scope, or a choice
  between behaviors the evidence leaves open still go to the human.
- Delegated (human 2026-10-29): a **small mechanical change** in a protected path needs no human approval. That
  covers: making protected text agree with a decision or with the built code (e.g. a variant order, a stale name),
  attribute-only changes that the lint rules require (`#![allow]` -> `#![expect]` with the same lint and reason),
  and similar edits that change no assertion, expectation, rule or scope. The orchestrator applies it as an
  orchestrator commit naming this rule, journals it and lists it in its next report.
