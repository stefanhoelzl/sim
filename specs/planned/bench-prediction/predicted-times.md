# Feature 1: sim's time predicted from the estimate

Status: agreed by the human (2026-12-03); the design read's seven findings folded in. Milestone: [bench-prediction](README.md). Evidence:
[spikes/bench-estimate.md](../vectors-and-speed/spikes/bench-estimate.md).

Replaced (the human, 2026-12-03): `./x bench` counts instructions and nothing else, and `./x bench-reference` only
measures ([bench-tools.md](../vectors-and-speed/bench-tools.md#changed-after-the-feature)). Why: 0 failed forwardings on
every benchmark, the estimate a constant times the generated instructions and blind to Rust, its wall-time prediction
18.1 points off in the mean.

## Goal
`./x bench-reference` ([bench-tools.md](../vectors-and-speed/bench-tools.md)) runs every stale entry. A change to sim
changes its runner's hash, the key's `simulator` part (tools/bench/sims/sim.py:17-19), so all 20 of sim's entries go
stale and need minutes on a quiet machine. The rivals' entries stay valid. sim's time is predicted instead from the
estimate of `./x bench` (0.259 cycles a generated instruction, 11 a failed forwarding; tools/bench/counts.py:22,33-35),
whose mean error per benchmark on changes it sees (1.1 to 1.7 points; byte reads 5.9) is below the reference's own
precision of 5 to 10 % (tools/bench/reference.py:35-38). A speedup at equal instructions it doesn't see
([Risks](#risks)); a perf feature measures sim (decision 4). Done when the tests below pass and `./x gate` passes.

## How
- **The tree's numbers:** the workspace discovery, `counts.OUT`, and the build log move out of `bench.main`
  (bench.py:148-155) into one function of bench.py that returns `measure`'s numbers (bench.py:123-137); `./x bench` and
  `./x bench-reference` both call it. `./x bench-reference` calls it once, before the wall-time runs, when a selected
  sim entry is stale or forced (about 10 s wall, 43 to 60 CPU s, at the command's normal priority). A failure of it
  fails the command, one line, as any other.
- **The counting code in the numbers:** `tools` (bench.py:25 `TOOLS`, counts.py's `tools()`) gains `counting`, the
  sha256 of counts.py, so `bench/numbers.toml` holds it and `differs` (bench.py:74-80) reports another one. The gate's
  speed check then fails a file of other counting code ("write it anew"), and its rises over `main`'s file are not
  comparable until `main`'s file has the hash (the human, 2026-12-03).
- **The basis:** a measured sim entry also stores its benchmark's slice of the tree's numbers: `tools`, `weights`, the
  gate ELF's hash, and the estimate. Two slices are comparable when `differs`, applied to the slices, finds nothing.
- **Predicted, not run:** a selected sim entry whose key differs only in `simulator`, and whose stored slice is
  comparable with the tree's. Its time is the basis's best of runs 1, 3, and 5 times the tree's estimate over the stored
  one; the rivals that run in the same call and the table use it. Nothing is written; the entry keeps its measured key.
- **Measured:** a selected sim entry where nothing predicts it: missing, another part of the key (`machine`,
  `measuring`, `adapter`, `elf`, `runs`), no stored slice, or one that isn't comparable. The rivals' entries run as
  today. A sim entry not selected (`--simulator qemu`) is shown as today, `stale: simulator`.
- **A predicted row:** sim's time is the predicted one, marked `~`; its real-time factor is the basis's guest cycles over
  that time; its memory and its date are the basis's; its note is `predicted: estimate -20.2 % since 2026-12-01` in place
  of `stale: simulator`, with the basis's A/A. The rivals' ratios are marked `~` (`~1.10`), and `~1.10?` where the
  basis's A/A is over its limit.
- **The options:** `--force` replaces `--all`. `--simulator` and `--benchmark` only filter.

| Command | Rivals | sim |
|---|---|---|
| `./x bench-reference` | stale entries run | predicted where possible, else measured |
| `--simulator S --benchmark B` | the same, of the named | the same, of the named |
| `--force` | every entry runs | every entry measured |
| `--force --simulator S --benchmark B` | the named run | the named measured |

## Mechanisms
Adds the prediction; replaces the rule that every stale entry of sim runs (reference.py:66-68 `to_run`). Deletes
`--all`. `bench/numbers.toml` is written anew with the counting hash. Texts that follow: reference.py's docstring (lines 1-16) and `--all`'s help (line 187), `x`'s help
(lines 16-19).

## Public API
None: `x`'s commands are tooling.

## Tests that decide "done"
- The author's, against the fake context: an entry stale only in `simulator` with a matching estimate runs nothing and
  shows the predicted ratio, exact; each other part of the key, a missing estimate, and another tool, weight, or ELF
  hash each measure; names without `--force` never measure a predicted entry; `--force` measures every entry, and with
  names only the named; a measured sim entry stores its slice; another counting hash measures; `bench/numbers.toml`
  holds the counting hash, and another one is not comparable in `./x bench` and fails the speed check; a call that only
  predicts writes nothing; no sim entry selected and stale or forced measures no estimate; a rival run while sim is
  predicted gets its ratio from the predicted time.
- Tests of feature 15's author that change (the lead decides each, rule 3): test_wall_time.py:278-281
  (`--all`), 134-142 (`to_run`'s arguments, if they change), 240-247 (the fake context gains the tree's estimate);
  test_numbers.py and tools/gate's speed tests where their fake numbers need `counting`; test_counts.py:294, the
  import guard, which now allows reference.py to import bench (the lead, 2026-12-03).
- **Against real runs, once, in the report, as evidence for the human (no pass criterion):** the committed sim
  entries are from a54f8e006, and six perf commits followed (444fe8ffb changed counts.py; the forwardings are 0 on both
  sides). Predicted from a54f8e006's and the tree's `bench/numbers.toml`, then measured with
  `--force --simulator sim` (which also writes the entries' estimates): per benchmark the predicted against the
  measured change, beside the A/A. Predicted today: aha-mont64 -20.2 % (0.88 to 1.10 times QEMU), st -6.0 %, crc32
  -5.0 %, the other 17 between 0 and -4.4 %.

## Risks
- What the estimate can't see goes into the prediction: changes of 1 to 3 % on one benchmark, instruction-cache misses
  (nsichneu), work off the critical path (slre); its weights were fitted on one CPU, in cycles, not wall time.
- Predictions drift until `--force`; the note's change since the basis is the only signal, and a change the estimate
  puts at 0 (the 64-byte block alignment, 0b5051827) keeps the old time.
- The estimate is of the gate build's window (bench.py:123-137), the time of the bench build's; the factor assumes the
  same relative change in both.
- The real-time factor uses the basis's guest cycles; a change of the timing model changes them, and only `--force`
  shows it.
- The estimate counts the generated code only: a change of Rust's share is not seen, and neither is a change to the
  bench build's runner (examples/bench.rs) that the gate build's (examples/profile) doesn't share.
- A speedup through latency or encodings at equal instructions isn't seen: with no failed forwardings the estimate is an
  instruction count. The evidence run measured sim 12 to 37 % faster since a54f8e006 against 0 to 20 % predicted,
  lean-code's cycle work (its feature 4: -3.7 % cycles, instructions equal); the spike's earlier variants, outside byte
  reads, missed by 1.5 points per benchmark.
- The 20 callgrind runs of the tree's numbers run at normal priority just before the wall-time runs.
- The committed entries have no estimate, so the first call after the feature measures sim (the report's run does).

## Decisions (the human, 2026-12-03)
1. The tree's estimate is measured by `./x bench-reference`, not read from `bench/numbers.toml`, which a dirty tree can
   leave stale. Why: about 10 s against a prediction from a wrong basis.
2. Only `--force`, or no basis, measures sim; a large predicted change is shown, never run on its own (the human,
   2026-12-03). The human accepts that a change the estimate puts at 0 keeps the old time.
3. `./x bench`'s comparison and the speed check also see the counting code (the design read's backlog finding, taken
   into this feature).
4. A feature that measures its own cycles (a perf feature) runs `./x bench-reference --force --simulator sim` on a
   quiet machine before it merges, so the basis carries what the estimate can't see (the human, 2026-12-03).
