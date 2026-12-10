# Milestone: the mutation run on cargo-gamma

Status: in planning. On main at 4c792dcdf. The human decides each design note's public API and architecture choices.

## Goal
The mutation run covers the code a milestone changes in every crate where a missing test can hide, the ISA and the
engine included, in under an hour, and its survivors reach the diff read sorted. The evidence is the
[spike](spikes/gamma.md): cargo-mutants rebuilds for each mutant, so the ISA and the engine would cost about 1.5 h a
milestone, while cargo-gamma builds once and ran the exceptions milestone's 2280 mutants in 38 min.

Done when:
- `./x mutants --base REF` runs cargo-gamma, and cargo-mutants is gone from the tools, the data, and the docs;
- a fresh triage agent sorts the survivors before the diff read;
- `./x gate` passes on the tip.

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [The mutation run on cargo-gamma](gamma.md): one build, the ISA, the engine, and the model in scope, a triage agent for the survivors | design |

## Decisions
The human's, 2026-12-10, from the [spike](spikes/gamma.md).
- cargo-gamma replaces cargo-mutants in one change, without a fallback. Why: one build for every mutant, and it
  generates the kinds that found the exceptions milestone's gaps (deleted statements, `Some` to `None`).
- The run stays once per milestone, at its last feature, on the milestone's diff; review input, not a gate. Why: a
  run per feature costs 15 to 30 min each, and a milestone's run covers each changed line once.
- The scope adds sim-isa-armv8m, sim-engine, and sim-model-cortex-m; sim-macros and sim-test-support stay out. Why:
  their exclusion was never measured, and the campaign on the ISA found about 30 missing tests.
- An optimized profile with debug assertions, and cargo-gamma's own runner, never nextest. Why: in the dev profile
  the watchdog's aborts count as kills; under nextest the baseline trips the watchdog.
- cargo-gamma's default mutators without the two string-literal ones. Why: 25 of 295 survivors, each a `Debug` or a
  name string.
- A fresh triage agent sorts the survivors into missing tests, equivalent mutants, and noise, one reason each; the
  diff read decides. The author suppresses an accepted equivalent mutant beside its code with a reason. Why: about 300
  survivors a milestone are too many for one read.
- No selector agent before the run, no run per feature, and no sharding. Why: with one build, choosing mutants
  beforehand saves little; sharding waits until a run needs it.
- A campaign on a whole crate runs only when the human asks.
- The exceptions milestone's 295 survivors of the spike stay out of that milestone.
- One fresh reviewer does the milestone read and the design read in one round. Why: the milestone has one feature.
