# Dev-loop speed

## Measurement
- Every gate run records:
  - duration per step, per layer and per test;
  - cache hit rates (sccache, corpus, image);
  - `cargo --timings`;
  - agent time spent working versus waiting.
- The data feeds the dashboard trend and the batch retro.

## Budgets
- Defaults are set by the human:
  - `init.sh`: under 1 min;
  - fast check: under 5 min;
  - merge gate: under 15 min;
  - full run: under 60 min.
- An overrun creates a dev-speed work item automatically. It belongs to the low-risk class
  that is applied automatically (see refinement.md).
- Gate budgets are protected metrics.

## Techniques
- Change-based test selection: a map from code area to tests, plus a rotating random sample.
  The full run catches whatever the selection misses.
- Oracle results are computed once per vector and oracle version, then stored. This covers
  Unicorn/QEMU expected values and golden outputs.
- Crate layout for incremental builds: core, JIT, peripheral API, peripheral families.
- Builds: mold/lld and tuned dev profiles.
- `cargo-nextest`, within the resource budget.
- Tiering instead of deleting: slow tests move to a later tier. Deleting a test needs a human.
- A flaky test becomes a work item. Quarantine counts as a skip, so it needs human approval.

## Escape-rate guard
- Escape rate: failures in the full run that the fast gate's test selection missed.
- If the escape rate rises, the selection is tightened automatically.
- The escape rate is a protected metric.
