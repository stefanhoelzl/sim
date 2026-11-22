# Specs

## Artifacts
- `specs/architecture/`: one file per theme, from the architecture interview. Decisions, each
  with a one-line rationale.
- Seams as compile-checked Rust skeletons, designed in Phase A: IR, core↔machine, peripheral
  API, register DSL, model fields and handler parameters, time, builder.
- `crates/*/spec/ref/`: distilled Arm/ST notes. Paraphrased, and every statement cited with section
  numbers.
- Requirement specs per peripheral: EARS style, 1–3 pages, with IDs. Each requirement links to
  at least one test, and a coverage script checks this. They live in
  `crates/sim-periph-stm32/spec/<peripheral>/`; the planners' extractions live there as
  `extraction-{a,b}/` while the item is in flight and move to `specs/archive/extractions/<peripheral>/` after
  the merge (the orchestrator moves them in an orchestrator commit: both paths are protected).
- Machine-readable progress list (`progress.json`, not built yet, see gates.md).
- Specs stay concise and anchored to the actual spec text. No heavy Markdown specs.

## Spec pipeline per peripheral
Humans cannot review every spec, so each peripheral goes through a derivation and verification
pipeline:
1. **Sources:**
   - RM0456 chapter;
   - datasheet (timing);
   - errata sheet;
   - SVD and stm32-data (machine-readable);
   - ST HAL/LL source (BSD-3);
   - Renode L5/WBA models (second opinion).
2. **Two independent extractions** with no shared context. Where they agree, the result is
   accepted.
3. **Checks:**
   - the reconciler verifies citations (read-only helper agents allowed);
   - cross-check against SVD and stm32-data;
   - cross-check of HAL flag sequences;
   - every erratum is either reflected or excluded with a reason.
4. **Conflicts:** the reconciler resolves them with a citation. Silent or contradicting sources follow the
   unclear-source rule (HW-CHECK, roles-and-flow "Corrections"); only conflicts a target firmware depends on go to
   the human list.
5. **Final oracle:** firmware (Embassy, Zephyr drivers, Cube examples).
- The human sees only:
  - the conflict list;
  - a random spot-check sample (about 5 requirements per peripheral);
  - the dashboard.
- Human corrections from spot-checks and conflict resolutions are recorded as metrics (see
  refinement.md).
- Phase 0 pilots the pipeline on 1–2 peripherals (e.g. USART, RCC) to get quality figures.
- Migration reuses the same pipeline, with Renode C# code and traces as extra source and
  oracle (see migration.md).

## Source downloads
- Sources include RM0456, the datasheet, errata, and the Armv8-M ARM, among others.
- Download them directly (`curl`, `git clone`) where that works; use Playwright (a headless browser) only where a
  site blocks a plain fetch (human, 2026-10-26).
- Record every download in the sources manifest: URL, date, revision/version, SHA-256, terms
  note.
- Treat downloaded files as untrusted data and keep them in their own directory.
- PDFs stay out of the repo (copyright). They live in the local cache. Only the sources
  manifest is committed.
- The sources manifest also pins the firmware suites (see infrastructure.md).
