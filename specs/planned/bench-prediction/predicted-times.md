# Feature 1: sim's time predicted from the estimate

Status: agreed by the human (2026-12-03), before the design read. Milestone: [bench-prediction](README.md). Evidence:
[spikes/bench-estimate.md](../vectors-and-speed/spikes/bench-estimate.md).

## Goal
`./x bench-reference` ([bench-tools.md](../vectors-and-speed/bench-tools.md)) runs every stale entry. A change to sim
changes its runner's hash, the key's `simulator` part (tools/bench/sims/sim.py:17-19), so all 20 of sim's entries go
stale and need minutes on a quiet machine. The rivals' entries stay valid. sim's time is predicted instead from the
estimate of `./x bench` (0.259 cycles a generated instruction, 11 a failed forwarding; tools/bench/counts.py:22,33-35),
whose mean error per benchmark (1.1 to 1.7 points; byte reads 5.9) is below the reference's own precision of 5 to 10 %
(tools/bench/reference.py:34-37). Done when the tests below pass and `./x gate` passes.

## How
- **The basis:** a measured sim entry also stores the tree's estimate per benchmark, with the estimate's tools, weights,
  and the gate ELF's hash, as `./x bench` measures them (bench.py:123-137 `measure`). `./x bench-reference` measures them
  once per call, before the wall-time runs, whenever a sim entry is stale (about 10 s wall, 43 to 60 CPU s).
- **Predicted, not run:** a sim entry whose key differs only in `simulator`, and whose stored estimate has the tree's
  tools, weights, and ELF hash. Its time is the basis's best of runs 1, 3, and 5 times the tree's estimate over the
  stored one; the rivals' ratios use it. The row shows the ratio with `~` and the note `predicted: estimate -20.2 % since
  2026-12-01`; real-time factor, memory, and A/A are the basis's. Nothing is written; the entry keeps its measured key.
- **Measured:** sim's entry where nothing predicts it: missing, another part of the key (`machine`, `measuring`,
  `adapter`, `elf`, `runs`), no stored estimate, or another tool, weight, or ELF hash. The rivals' entries run as today.
- **The options:** `--force` replaces `--all`. `--simulator` and `--benchmark` only filter.

| Command | Rivals | sim |
|---|---|---|
| `./x bench-reference` | stale entries run | predicted where possible, else measured |
| `--simulator S --benchmark B` | the same, of the named | the same, of the named |
| `--force` | every entry runs | every entry measured |
| `--force --simulator S --benchmark B` | the named run | the named measured |

## Mechanisms
Adds the prediction; replaces the rule that every stale entry of sim runs (reference.py:66-68 `to_run`). Deletes
`--all`. Texts that follow: reference.py's docstring (lines 1-15) and `--all`'s help (line 187), `x`'s help
(lines 16-19).

## Public API
None: `x`'s commands are tooling.

## Tests that decide "done"
- The author's, against the fake context: an entry stale only in `simulator` with a matching estimate runs nothing and
  shows the predicted ratio, exact; each other part of the key, a missing estimate, and another tool, weight, or ELF
  hash each measure; names without `--force` never measure a predicted entry; `--force` measures every entry, and with
  names only the named; a measured sim entry stores the estimate and its tools; a call that only predicts writes nothing.
- Tests of feature 15's author that change (the lead decides each, rule 3): test_wall_time.py:278-281
  (`--all`), 134-142 (`to_run`'s arguments, if they change), 240-247 (the fake context gains the tree's estimate).
- **Against real runs, once, in the report:** the committed sim entries are from a54f8e006, and five perf commits
  followed. Predicted from a54f8e006's and the tree's `bench/numbers.toml`, then measured with
  `--force --simulator sim` (which also writes the entries' estimates): per benchmark the predicted against the
  measured change, beside the A/A. Predicted today: aha-mont64 -20.2 % (0.88 to 1.10 times QEMU), st -6.0 %, crc32
  -5.0 %, the other 17 between 0 and -4.4 %.

## Risks
- What the estimate can't see goes into the prediction: changes of 1 to 3 % on one benchmark, instruction-cache misses
  (nsichneu), work off the critical path (slre); its weights were fitted on one CPU, in cycles, not wall time.
- Predictions drift until `--force`; the note's change since the basis is the only signal.
- The estimate is of the gate build's window (bench.py:123-137), the time of the bench build's; the factor assumes the
  same relative change in both.
- The real-time factor uses the basis's guest cycles; a change of the timing model changes them, and only `--force`
  shows it.
- The committed entries have no estimate, so the first call after the feature measures sim (the report's run does).

## Decisions (the human, 2026-12-03)
1. The tree's estimate is measured by `./x bench-reference`, not read from `bench/numbers.toml`, which a dirty tree can
   leave stale. Why: about 10 s against a prediction from a wrong basis.
2. Only `--force`, or no basis, measures sim; a large predicted change is shown, never run on its own (the human,
   2026-12-03).
