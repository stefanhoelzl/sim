# Phases and human checkpoints

## Phase 0: specs and docs (before Phase A)
- `specs/architecture/` from the architecture interview, `specs/process/` from the process
  interview, and a short `CLAUDE.md` index.
- Core reference notes in `crates/sim-cortex-m/spec/ref/`: ARMv8-M exception pseudocode, Thumb-2/DSP/FPv5
  instruction groups, NVIC/SCB/SysTick/MPU/FPU. Paraphrased and cited.
- U585 peripheral inventory from SVD/stm32-data, plus static analysis of the acceptance ELFs
  (which register ranges they touch). Result: a v1 priority list saying, per peripheral,
  whether to model or stub it.
- Spec-pipeline pilot on 1–2 peripherals (e.g. USART, RCC). It gives quality figures before
  Phase B relies on the pipeline, and it validates the skills and roles (see skills.md).
- Infrastructure: container, pinned toolchains, oracles, firmware corpus built and cached.
- Skills and role definitions, versioned in the repo.
- Source downloads with the sources manifest (see specs.md).
- Other per-peripheral specs are written just-in-time in Phase B by the planning role.
- Runs interactively in the normal environment, not in the container.

## Phase A: core, interactive (human + Claude)
- Seams (compile-checked Rust skeletons), engine, exception model, harness, oracles, docs.
- Runs interactively in the normal environment.

## Phase B: peripherals, autonomous
- Peripheral implementations, started once the core is done.
- Orchestrator plus sub-agents, on the host in their worktrees; builds, tests and gates run in the pinned container
  (`./x env`, see infrastructure.md).
- The orchestrator session runs continuously; a fresh session starts when the human asks (resume step after
  compaction).

## Human checkpoints
- **End of Phase 0:** architecture and process docs, spec-pipeline pilot report, peripheral
  inventory. The human also sets the performance targets (see performance.md).
- **Phase A:** interactive. Seams, IR, peripheral API, harness.
- **A→B go/no-go.** All of these must hold:
  - The core is green: L1 differential tests and CMSIS CoreValidation (hello_world boot moved to v1.1, human
    2026-10-21).
  - The gates work.
  - Performance is acceptable, including translation time per block and its share of host time (JIT
    backend revisited here, engine.md).
- **Each batch in Phase B:** escalations, the human list (items that failed 3 times),
  spec conflicts a target firmware depends on (others: HW-CHECK, roles-and-flow "Corrections"), spot-check
  sample.
- **Approval only a human can give:** tolerance rules, divergence allowlists, test skips.
  Also every high-risk process change listed in refinement.md.
- **Hardware golden captures:** one-off captures on a U5 board. A human plugs in the board.
