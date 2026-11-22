# Orchestration state and resumability

## Files
- `ops/` lives on main. Only the orchestrator writes it. It is a protected path for
  sub-agents.
- `ops/state.json` holds:
  - `focus`, `milestones`, `milestone_status`, `conflicts`, `docs_sync_pending` (`phase` and `batch` are
    unused);
  - items in flight, each with role, worktree, branch and attempt;
  - the queue: one object per item, `{id, milestone, milestone_old?, status, depends_on?, feature_branch?,
    merged_as?, steps?, text}`. `milestone` is a topic milestone (an id in `milestones`, each with
    `depends_on`); `milestone_old` keeps the old version label (v1, v1.1, v2) and decides dispatch
    (orchestrate-batch §3.5); `milestone_status` maps each topic to `started` (merged or running work) or
    `planned`; version cuts are deferred (human 2026-10-28 topic-milestones, milestone-status).
    `status` is one of `ready`, `needs-plan`, `needs-design`, `needs-human`, `blocked`, `in_progress`, `merged`,
    `done`, `dropped`, `parked`, `superseded`, `concept`, `proposal` (process v16, human 2026-10-30: no plain `todo`; every open item says
    what it waits for; `needs-human` names the human-list entry and `blocked` names the blocker in `text`). An item worked in steps or parts keeps one entry; `steps` maps each step to its
    merge SHA or state (process v4, human 2026-10-31);
  - current state only (human 2026-10-29 state-slim): `text` (~400 chars) says what the item is, its scope and
    its state, with pointers (`human <date> <decision-id>`, archive or review paths) instead of history; each
    `steps` entry is one line ("merged <sha>", "landed <sha> on feature/<x>", "running", "in review",
    "blocked: <what>"); `depends_on` lists queue ids or `<id> <step>`. History lives in the journal. A finished
    item (`done`, `merged`, `dropped`, `superseded`; `parked` stays, it may be done later, human 2026-10-29) moves to `ops/archive/queue-done.jsonl` (append-only, one object per
    line, plus `archived`) in the ops commit that finishes it;
  - retry counters;
  - `config`: limits (`max_parallel_subagents`, `retry_cap`) and the human's standing process rules (`trains`,
    `dispatch_preference`, `gate_runs`, `train_protected_hunks`, `spec_amendment_rule`, `unclear_source_rule`,
    `item_sizing`). Each rule is stated in the doc that applies it; `config` is its record.
- `ops/journal.jsonl` is an append-only log of actions. It also holds the per-item metrics
  (see refinement.md).
- Architecture escalations are `## Decisions pending` entries in `ops/human-list.md`.
- `ops/human-list.md` is the human's one queue, three sections in this order: `## Decisions pending` (questions with options, architecture escalations, 3 failed attempts, spec conflicts
  a target firmware depends on; other conflicts are HW-CHECK deviations, roles-and-flow "Corrections"), `## Debt to schedule` (open debt the human picks into the queue) and `## Discussions to do`. Format: next-decision skill.
- `ops/process-changes.md` is the log of process changes (see refinement.md).
- Also maintained: `FAILED_APPROACHES.md`. `progress.json` and `REPORT.md` are not built yet.

## Rules
- Write before acting: record the intended transition in `ops/` before doing it.
- Commit `ops/` on main at every transition. The orchestrator commits on its own branch (`orchestrator`,
  process v10) and fast-forwards main to it after every ops commit (process v7, human 2026-10-31):
  `./x merge --ops orchestrator`, then `git fetch origin main:main` (process v9: `main` = `origin/main`; the
  local `main` is a copy, never checked out). Never `git push origin orchestrator:main`. A sync that
  carries anything besides `ops/` (docs, skills, agents, `FAILED_APPROACHES.md`) goes through
  `./x merge orchestrator --orchestrator-branch` (the merge gate runs inside it). Before every dispatch,
  `origin/main == orchestrator`; agents branch from main and must see the current docs and lessons. Exception
  (process v12, human 2026-10-27): while that sync's gate is running, the orchestrator may dispatch from `origin/main`
  and puts the pending change (the rules or lessons the agent's role needs) into the brief; agents never branch
  from the orchestrator branch.
- A `merge`, `done` or drop entry in the journal and the queue entry's `status` (and `merged_as` or
  `steps`) change in the same ops commit. Journal `item` names use the queue `id`, plus
  ` step <n>` or ` part <n>` for a step.
- Keep the slots full: orchestrate-batch §3.5 (dispatch only what `config.dispatch_preference` allows).
- Archive branches: when an item is finished, its branches that live records (`ops/state.json`, `specs/`
  outside `specs/archive/`, `FAILED_APPROACHES.md`) refer to are renamed `archive/<old name>`
  and the references updated; its other branches are deleted. The journal lists the renames (process v8,
  human 2026-10-31). Files worth keeping go into the repo (`ops/archive/`), never only the scratchpad.
- Keep the orchestrator context small: sub-agent reports are short.
- Sessions run continuously. Start a fresh orchestrator session when the human asks; after a compaction run
  the resume step.

## Resume step
- Part of the `orchestrate-batch` skill. `CLAUDE.md` says to run it at session start and after
  compaction.
- Steps:
  1. Read `ops/state.json` (open queue, `in_flight`, `config`, `focus`) and the tail of `ops/journal.jsonl`.
  2. Reconcile them with the actual git worktrees and branches, and the journal with the queue:
     every journal `merge`/`done` item must match a step or an entry in `ops/archive/queue-done.jsonl`. Fix
     and list any mismatch before dispatching new work.
  3. Handle each interrupted item:
     - It has commits and the fast check passes: hand it to the reviewer.
     - Otherwise: start a fresh attempt.
- A crash is not a failed attempt. It does not count toward the retry cap of 3.
