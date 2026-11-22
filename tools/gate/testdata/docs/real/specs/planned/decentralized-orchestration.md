# Decentralized orchestration

Status: signed off 2026-10-30 (human); not built. Builder: workspace "decentralized-process". Replaces the central orchestrator.

## In one paragraph
One CodeHydra workspace per topic. The human creates it and names the topic; its agent runs design, build and
end review for that topic and merges once. The human decides the architecture, everything between crate groups
and every exception to the quality bar; agents decide the rest and report it when they take it.

```
 human              workspace agent                 sub-agents (one at a time, same tree)
 ─────              ───────────────                 ──────────────────────────────────────
 create ws ───────▶ design talk ─▶ docs + plan ───▶ design reviewer
 sign off  ◀─────── docs + review findings
                    step 1 ───────────────────────▶ implementer ─▶ reviewer
                    step n ───────────────────────▶ ...
 answer    ◀─────── question (blocks only its step)
 end review ◀────── review set + audit
   approve ───────▶ one merge ─▶ main
   or FIXUP ──────▶ back to the steps
 delete ws
```

## Roles
| Who | Does |
|---|---|
| human | creates and deletes workspaces; signs off the design; answers questions; end review (approve or FIXUP) |
| workspace agent | design talk, plan, runs steps, rebases before each step, records, merges |
| sub-agents | design reviewer, implementer, reviewer, planner, reconciler, process auditor |

## Decisions
The agent talks with the human on the level the human decides on: what changes for users, for model authors or
for the architecture, and what it costs. Code, field names and register bits only when the human asks for them.

| Level | Who | Examples |
|---|---|---|
| goals and scope | human, before | topics, what is in a release, trade-offs between goals |
| architecture | human, before | everything in `specs/architecture/` (incl. interfaces) and `specs/planned/`; user-visible behavior; the model API |
| process | human, before | everything in `specs/process/`, skills, agents, gate rules |
| between crate groups | human, before | a type or call one group uses from another |
| quality bar | human, when it comes up | Perf-accepted, Memory-approved, removed or weakened tests, protected files |
| inside one group, within the docs | agent, reported | internal types, algorithms, data layout, file placement, source readings (silent source: cautious reading + HW-CHECK) |

- A change to the signed-off docs is a question before the work: the step stops until it is answered.
- An agent decision is posted as one line in the workspace chat when it is taken (no wait). The human can veto
  it at any time; the end review lists them again.

## Crate groups
Framework and implementations are separate groups.

| Kind | Group | Crates |
|---|---|---|
| framework | model API | sim-types, sim-time, sim-periph, sim-regs-macro, sim-iface |
| framework | execution | sim-ir, sim-isa, sim-engine |
| framework | machine | sim-machine, sim-machine-macro, sim-profile, sim-host |
| framework | front ends | sim-board, sim-cli, sim-gdb, sim-loader, sim-semihost, sim-trace |
| implementation | ISA | sim-isa-thumb |
| implementation | cores | sim-cortex-m |
| implementation | peripherals | sim-periph-stm32, sim-periph-generic, sim-svd |
| implementation | boards | sim-board-stm32u585, sim-board-armcm33 |
| tools | test tools | sim-harness, oracle-unicorn, sim-l1-format |

The model API and front ends groups are the user-facing crates: their public surface is checked against `docs/`.

## Lifecycle
1. Start: the human creates the workspace; the agent runs `./x ws-init <topic>` (records folder, plan from the
   backlog topic).
2. Design: docs only: design doc (dense, one screen per part), user docs, model API docs, plan. The design
   reviewer sub-agent checks them; the human signs off with the findings at hand. That commit is the baseline.
3. Build: steps in plan order, one at a time in the workspace tree, rebase onto main before each step.
   Peripheral items keep the spec pipeline; other items get tests from the implementer (requirement trace).
4. Questions: entry in the local `decisions.md`, asked in the chat, CodeHydra tag `decision`. An open decision
   holds back the merge.
5. End review: rebase, `./x full`, spot-check sample, process audit; the review set opens in the editor. The
   human answers approve (the agent merges) or FIXUP (back to step 3).
6. Merge once; the human deletes the workspace.

## End review
The human reviews docs, never code diffs. Every change a user or model author sees is documented, so the docs
diff shows it. User facing means the model API group and the front ends group (CLI, GDB server, loaders, semihosting,
trace, board binaries). The gate fails a change to the public surface of those groups (public API diff, CLI usage,
GDB features, file formats) without a matching change in `docs/` (user docs, model API docs, generated references).

| Class | Content |
|---|---|
| 1 | diffs since the baseline of `specs/architecture/`, `specs/planned/`, `specs/process/`, `docs/` (user docs and model API docs); agent decisions (already posted) |
| 2 | accepted regressions in words: Perf-accepted, Memory-approved, removed or weakened tests (name and reason) |
| 3 | protected changes in words: which protected specs, tests or expected data changed and why (delegated classes grouped); spec diffs only |
| 4 | process auditor proposals (time per task, unclear instructions, questions the rules answered) |
| 5 | summary per item: results, attempts, tokens, spot-check findings, backlog leftovers |

## Records
- `ops/<date>-<ws>/plan.json` and `journal.jsonl` on the workspace branch; merged with the work.
- `ops/backlog/<topic>.json`: topics not started; `./x status` reads them.
- `decisions.md` and `discussions.md`: local, untracked. Discussions: the todo gist.

## Limits
- One step at a time per workspace; parallelism comes from several workspaces.
- Dependencies only on main: a workspace never builds on another workspace's branch.
- Disk: an agent removes its extra build dirs; no dispatch below 80 GB free.

## Protected paths
Three classes, enforced by the merge gate (`tools/gate/protected.toml`).

| Class | Meaning | Paths |
|---|---|---|
| human review | agents may change them; every change needs the human's approval | `specs/architecture/**`, `specs/planned/**`, `docs/**` (incl. `docs/reference/interfaces/`), `tools/layers/layers.toml` |
| spec pipeline | only planner, reconciler and test writer change them, never the implementer | `crates/*/spec/**` (accepted specs), `crates/sim-periph-stm32/tests/**`, `crates/sim-board-stm32u585/tests/**`, `tests/vectors/**`, `tests/golden/**`, `**/regs/*.overrides.toml` |
| process | a change is a process change: approved by the human, recorded in `specs/process/process-changes.md` | `specs/process/**`, `.claude/skills/**`, `.claude/agents/**`, `tools/gate/protected.toml`, `tools/gate/coverage-allowlist.toml`, `tools/gate/coverage-baseline.json` |
| append-only | new files only | `specs/archive/**` |
| own records | a workspace writes only its own folder | `ops/<dir>/` |

## Layout
`specs/architecture/` (built, incl. `docs/reference/interfaces/README.md` as the concept), `specs/planned/` (signed off, not built),
`specs/process/`, `specs/archive/`; `docs/` for everything users and model authors read, incl. the concrete
interfaces under `docs/reference/interfaces/`.
