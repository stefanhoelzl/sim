# Automated process refinement

## Metrics (per item, recorded in `ops/journal.jsonl`)
- Attempts, run time, cost.
- Rejection reasons by category.
- Escalations and spec conflicts.
- Gate times, flaky tests, sweep hits.
- Human corrections (from spot-checks and conflict resolutions).

## Retro after each batch
- The orchestrator compares the metrics with previous batches.
- It proposes changes, each with a reason and an expected effect.
- Few changes per batch (at most 3), so that their effects can be told apart.
- Only the orchestrator proposes skill and role changes. Every skill or role change is shown as a diff in the
  digest. Human feedback becomes worked examples under each skill's "Examples (added by retro)".

## Change classes
- **Applied automatically (low risk):**
  - implementation patterns;
  - item sizing and ordering;
  - sample size of the fast gate;
  - parallelism, within the configured maximum;
  - harness speed-ups, including dev-speed work items (see dev-loop.md).
- **Need human approval (high risk):**
  - all skills and role definitions, including wording, examples and checklists (human 2026-10-29): they are
    protected paths (add-only in the gate, `.claude/skills/**`, `.claude/agents/**`). The orchestrator proposes
    the change in its report and applies it via the orchestrator path with a gate exemption after the human's
    approval;
  - gates and the ratchet;
  - protected paths;
  - anti-gaming rules;
  - role permissions;
  - tolerances, allowlists, skips;
  - the retry cap and the maximum parallelism;
  - architecture.

## Versioning and revert
- The process carries a version number (`process_version` in `ops/state.json`).
- `ops/process-changes.md` records each change: what, why, expected effect, actual effect.
- A change is reverted automatically if the metrics get worse.
- Metric definitions and the revert rule are protected. Nobody "improves" a metric by
  measuring it differently.

## Process auditor
- Every 5 batches, a fresh agent audits the process and proposes structural changes.
- Those changes need human approval.
