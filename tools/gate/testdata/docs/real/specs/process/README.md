# Development process

How Claude builds the MCU simulator (goal: boot STM32U585, Rust + Cranelift JIT) mostly on its
own, and later migrates existing peripheral libraries. Architecture lives in `specs/architecture/`.

## Overview
- **Phase 0, specs and docs:** architecture and process docs, a short CLAUDE.md index, core
  reference notes, the U585 peripheral inventory, a pilot of the spec pipeline on 1–2
  peripherals, infrastructure, skills and role definitions. Ends at a human checkpoint.
- **Phase A, interactive (human + Claude):** the core. Seams, engine, exception model,
  harness, oracles, docs. Ends with a go/no-go decision for Phase B.
- **Phase B, autonomous:** peripheral implementations. An orchestrator session sends each work
  item through planning, review, implementation and review again, in batches. Humans see a
  digest per batch.
- **Later:** peripheral library migration (Renode C# → Rust) through the same pipeline.

Core idea: an executable oracle, a near-perfect verifier and many independent failing tests,
then loop until green. A gate outside the model decides what counts as "done".

## Index
| File | Theme |
|---|---|
| [phases.md](phases.md) | Phase 0 / A / B contents, human checkpoints, go/no-go |
| [roles-and-flow.md](roles-and-flow.md) | Orchestrator and roles, flow per item, retries, escalations, reports |
| [specs.md](specs.md) | Spec artifacts, spec pipeline per peripheral, source downloads |
| [../architecture/testing.md](../architecture/testing.md) | The test concept: layers L0–L5, oracles, traces |
| [gates.md](gates.md) | Status from tests, gate ladder, ratchet, anti-gaming |
| [state-and-resume.md](state-and-resume.md) | `ops/` state, journal, resume after interruption |
| [skills.md](skills.md) | Role definitions, skills, rules for refining them |
| [refinement.md](refinement.md) | Automated process refinement |
| [performance.md](performance.md) | Perf targets, benchmarks, perf ratchet |
| [dev-loop.md](dev-loop.md) | Dev-loop speed: budgets, techniques, escape-rate guard |
| [infrastructure.md](infrastructure.md) | Local machine, container, toolchains, caches, dashboard |
| [migration.md](migration.md) | Later: migrating peripheral libraries with Renode as oracle |

## Resolved defaults (clarified after the interview)
- Retry cap = 3 attempts in total.
- Parallelism: up to `config.max_parallel_subagents` (4, human 2026-10-27) heavy agents; read-only agents
  need no slot (orchestrate-batch §3.4).
- Escape-rate guard: tightening test selection is automatic; loosening needs human approval.
- Process refinement: at most 3 process changes per batch; process auditor every 5 batches.
- Perf thresholds (>2 % instruction counts, >10 % wall-clock) are defaults until the human sets
  targets and thresholds at the end of Phase 0.
- Phase 0 installs oracle tools in the image; Phase A integrates them into the harness.
- `./x clean` also removes downloaded PDFs; they are re-fetched from `sources/manifest.toml`
  (fetch-source skill). Phase B planners may download via fetch-source inside the container, so the
  container network allowlist includes ST/Arm documentation sites.
- Locations: peripheral specs `crates/sim-periph-stm32/spec/<peripheral>/spec.md` (+ `conflicts.md`), L3 tests
  `crates/sim-periph-stm32/tests/<peripheral>/`, regression vectors `tests/vectors/`, golden outputs `tests/golden/`.
  All four are protected (add-only).
- Requirement ↔ test link: test names carry the requirement ID (e.g. `usart_012_tc_after_frame`);
  the requirement-coverage check is not built yet; the reviewer checks it by hand.
- Merging: every branch reaches main through `./x merge <branch>` (FIFO queue, rebase onto origin/main, the
  item's one merge gate, push; gates.md "Merging"). A conflict sends the item back to a fresh implementer to
  rebase; it does not count as a failed attempt.
- Retry cap 3 applies to planning as well (rejected spec/tests branch, failed reconciliation).
- No SubagentStop hook (not built yet); agents run `./x gate fast` themselves.
- Competitor benchmarking: benchmarking.md
