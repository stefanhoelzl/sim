# Feature 8: blocks aligned to 64 bytes, the measurements

Status: the author's results for [feature 8](../../block-alignment.md), on `profile` at c7af0f5a8 ("docs(lean-code):
feature 5 done, feature 8 agreed"), the feature at 92992b13f. The model first, on today's base with feature 5; then the
cycles, the stops, the flushes, and the arena's bytes. Work directories under `target/block-alignment/`, outside the
repository's files.

## Short answer
- **The model on today's base, no loss by the spike's rule:** modeled L1-I misses over all 20 -16.0, -14.7, -15.2, and
  -15.1 % at the shifts 0, 16, 32, and 48, as the spike measured without feature 5 (feature 5's kept blocks don't
  come up in the profile runner's window).
- **Cycles, round by round** (the milestone's decision): over all 20, pooled, -0.20 % (95 % range -1.26 to +0.25 %)
  against the A/A's -0.19 % (-0.87 to +0.14 %); no benchmark's range lies wholly above its A/A's. nsichneu -5.76 %
  (-27.62 to -3.12 %), statemate -6.83 %, st -4.06 %, cubic -3.03 %. The four with a median slower by over 1 % and
  past the A/A's median, rerun alone in 10 rounds: crc32 +0.07 %, nbody -0.72 %, qrduino +0.35 %, slre -1.95 %, each
  within the A/A's range.
- **Flushes:** 0 in every steps run (N = 0, 100, 1000) and in every gate window of the model's profile runs.
- **The stops' cost:** 2,248.9 host instructions a stop at N = 100, as the base and the A/A; 2,287.64 at N = 1000
  against 2,287.65 and 2,287.63.
- **Arena bytes:** +4.5 % over all 20 (2,665,168 to 2,785,024 at the end of the whole runs); code bytes per boundary
  130 on the whole and 65.0 at the least (nettle-sha256), from 124 and 63.4.
- **`./x bench`:** every count within 0.1 % of `bench/numbers.toml` (generated code +0.00 %, Rust -0.01 %): no new file.

## Runners
[build.sh](build.sh), the placement spike's with its work in `target/`, each old binary removed first; sha256s in
[runners.txt](runners.txt):

| name | commit | what |
|---|---|---|
| today | 0f0000afb (`study/block-alignment-today`) | the base with the spike's shift seam (1ed7e641c) |
| 64 | 1b12a9c14 (`study/block-alignment-64`) | today with `ALIGN` 64 (9056ca14c) |
| base | c7af0f5a8 | the base, bench and profile; steps from c95e703c0, whose code is the same |
| feat | 92992b13f | the feature |

The steps runners carry feature 5's seams ([seams.py](seams.py), stop-blocks/seams.py with the kept path at its
committed indentation, `kept nopairs`) and its steps.rs, uncommitted.

## The model
[run-model.py](run-model.py) runs [cg.py](../nsichneu/cg.py) on the 20 gate ELFs (35a1f6f80) at the four shifts,
[model.py](model.py) applies the [loss rule](../placement.md#the-loss-rule-in-the-model) with the A/A of
[cycles.txt](../lean-code/cycles.txt). Per benchmark cg.py's lines in [model/](model/), the tables in
[model.md](model.md). Misses over all 20:

| shift | today | 64 |
|---|---|---|
| 0 | 2,817,939 | 2,368,275 (-16.0 %) |
| 16 | 2,776,813 | 2,368,275 (-14.7 %) |
| 32 | 2,792,976 | 2,368,284 (-15.2 %) |
| 48 | 2,787,956 | 2,368,284 (-15.1 %) |

Losses by the rule: none. Rises past today's worst of the four shifts, each under the A/A: edn (2,346 against 2,063,
+283 misses) and crc32 (41 against 40). With 64-byte alignment the shift moves no block within its line: the four
shifts give the same misses within 9.

## Cycles
[abv.py](abv.py) (the spike's [abv2.py](../nsichneu/abv2.py) with [pc.py](../lean-code/pc.py)'s root set, L1-I and
op-cache misses counted), 5 interleaved rounds of base, base2 (the same binary, the A/A), and feat, the bench build of
cpu-only, the quietest core, a run whose SMT sibling took over 10 % of the dispatch slots repeated up to 6 times; no
wait for the load. 2026-12-03 03:19 to 03:31, load median 8.8, max 25.4; 300 runs, 561 tries, 68 over the SMT limit
after 6 tries. [ab.py](ab.py) compares each run with the base's of the same round (placement-coremark's pool.py):
the median of the ratios and a 95 % bootstrap range, per benchmark and pooled over all (benchmark, round) pairs; a loss
is a range wholly above the A/A's. Tables in [cycles.md](cycles.md), the runs in [cycles.json](cycles.json); every
self-check passed, the window guest cycles equal the base's in every run.

| benchmark | base2 | feat |
|---|---|---|
| all 20, pooled | -0.19 (-0.87 to +0.14) | -0.20 (-1.26 to +0.25) |
| nsichneu | +1.57 (-23.65 to +12.74) | -5.76 (-27.62 to -3.12) |
| statemate | -0.86 (-4.83 to +0.62) | -6.83 (-7.77 to +11.50) |
| qrduino | +0.40 (-4.75 to +5.57) | +4.81 (-2.12 to +33.01) |
| slre | -0.04 (-19.76 to +18.10) | +3.75 (-15.98 to +14.85) |

**Rerun alone,** the benchmarks whose median was over 1 % slower and past the A/A's median (crc32, nbody, qrduino,
slre), 10 interleaved rounds, 03:31 to 03:32, load median 7.7; 120 runs, none over the SMT limit
([flagged.md](flagged.md), [flagged.json](flagged.json)):

| benchmark | base2 | feat |
|---|---|---|
| crc32 | -0.18 (-2.39 to +1.06) | +0.07 (-2.05 to +0.57) |
| nbody | -0.74 (-3.12 to +0.23) | -0.72 (-2.93 to +1.73) |
| qrduino | +0.16 (-0.09 to +0.73) | +0.35 (-0.58 to +0.67) |
| slre | -1.61 (-4.33 to +1.82) | -1.95 (-4.78 to -0.45) |

The hardware's L1-I misses (median per benchmark, [cycles.md](cycles.md)) fall on nsichneu -23 %, ud -82 %, slre
-40 %, and rise on some benchmarks with few misses (aha-mont64, crc32, nbody); the cycles don't follow either.

## Stops, flushes, and arena bytes
[budget/stops.py](../budget/stops.py) with the steps runners of base, base2, 64, and feat on the 20 gate ELFs, a stop
every 100 and 1000 cycles, the host's `instructions:u`; guest cycles and stops equal in all four. Table in
[stops.md](stops.md), the data in [stops.json](stops.json). Blocks compiled per stop 0.0005 and 0.0046 in each; host
instructions a stop as in the short answer; whole runs without a stop 396,289,421 host instructions for the base,
-0.00 % for feat; 4,752 blocks and 0 flushes in each run.

## Limits
- 5 rounds give wide ranges under a busy sibling (nettle-sha256's A/A -39.6 to +55.4 %); the pooled range over all 20
  and the 10-round reruns are the evidence.
- The model has no next-line prefetch and no op cache.
