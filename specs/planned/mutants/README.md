# Milestone: the mutation run on cargo-gamma

Status: feature 1 done, the milestone awaits the merge into main. On main at 4c792dcdf. The human decides each design note's public API and architecture choices.

## Goal
The mutation run covers the code a milestone changes in every crate where a missing test can hide, the ISA and the
engine included, in under an hour, and its survivors reach the diff read sorted and fixed by the author. The evidence is the
[spike](spikes/gamma.md): cargo-mutants rebuilds for each mutant, so the ISA and the engine would cost about 1.5 h a
milestone, while cargo-gamma builds once and ran the exceptions milestone's 2280 mutants in 38 min.

Done when:
- `./x mutants --base REF` runs cargo-gamma, and cargo-mutants is gone from the tools, the data, and the docs;
- the author sorts and fixes the survivors before the diff read, which checks the sorting;
- `./x gate` passes on the tip.

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [The mutation run on cargo-gamma](gamma.md): one build, the ISA, the engine, and the model in scope, the survivors sorted and fixed by the author | design |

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
- The author of the milestone's last feature sorts the survivors before the diff read: a missing test it writes, an
  equivalent mutant it suppresses beside its code with a reason, noise it lists with a reason; a run of the survivors
  alone shows the new tests kill them. The diff read checks each suppression and each noise item. Why: the author
  fixes the gaps anyway, the diff gets finished work, and no fourth agent joins the feature; the read is the check on
  the author's judgment of its own code.
- cargo-gamma's own job count, one more than the cores. Why: the run is fastest so, and the human accepts a busy
  machine for its duration.
- No selector agent before the run, no run per feature, and no sharding. Why: with one build, choosing mutants
  beforehand saves little; sharding waits until a run needs it.
- A campaign on a whole crate runs only when the human asks.
- The exceptions milestone's 295 survivors of the spike stay out of that milestone.
- One fresh reviewer does the milestone read and the design read in one round. Why: the milestone has one feature.
