# The budget spike: a deterministic estimate with cache and chain terms

Status: throwaway evidence for [the budget spike](../../budget.md), no tool change. `./x bench`, `tools/`, the gate, and
`bench/numbers.toml` stay as they are. The question: can a count that machine load doesn't change rank variants 3, 4,
and 6 as the measured cycles would?

## Short answer
- **The L1-I term works:** about 1.7 cycles per simulated L1-I miss, the same in every model. With feature 1 held out
  of the fit, it cuts the error on nsichneu from +14.5 to +3.5 points and on nettle-sha256 from +10.6 to +0.1.
- **The chain term gets the sign right:** about 0.16 cycles per chain load. The chain loads are the loads of a
  read-modify-write that take their bytes from another read-modify-write's store at most 64 instructions back, and
  the budget's `sub` is that chain. With the term, the held-out estimate puts 3 and 4 at -0.4 % and -1.7 %. Measured:
  -3.1 % and -3.3 %. Today's estimate says +0.9 % and 0.0 %. Of the 21 pairs of the budget's variants, 18 are in the
  measured order, against 14 for today's estimate.
- **It can't rank 3, 4, and 6:** they differ by less than the estimate can resolve. Its held-out error on the sum
  over all 20 benchmarks is 0.4 to 9 points per variant, and its error per benchmark is no better than today's
  estimate (RMS 5.3 against 4.3 points, one variant held out). It misses 4c (-2.0 % against -0.05 % measured). It puts 3
  1.3 points behind 4, where the measurement shows 0.20, within the A/A's 0.17.
- **Predictions against today (all 20):** 3 -1.56 %, 4 -2.29 %, 6 -2.41 %. Without noise: 6 - 4 = -0.12 points, 4 - 3 =
  -0.73 points. Variants 4 and 6 have the same instructions, loads, stores, and chain loads. Variant 6 has 1.6 % fewer
  L1-I misses, 0.7 % more code bytes, and 32,054 more Rust instructions.
- **Not separable:** the budget's read-modify-write adds a load, a store, and a chain load together, so the data can't
  tell a chain's cost from a store's. A model with stores in place of chains ranks the same and predicts the same
  differences (6 - 4 -0.12, 4 - 3 -0.81).

## The counts
[`measure.py`](measure.py): one callgrind run per benchmark, with the gate's 20 ELFs and the `profile` runner, in the
window. It runs `--cache-sim=yes` under `setarch -R` with an empty environment and work paths of one length.
- **Cache:** I1 and D1 32 KiB, 8 ways, 64-byte lines. The last level is 1 MiB, 8 ways, 64-byte lines, the Zen 4 L2.
  Every window fits in the 16 MiB L3 slice, so Valgrind's one last level models the L2.
- **Instructions, failed forwardings, loads, and stores:** `counts.py`'s functions on the `Ir` column. The counts of
  `today` equal the spike's [counts.txt](../counts.txt) (statemate: 9,885,040 instructions).
- **`near<N>`:** loads of a state or context word whose youngest store to their bytes holds them all and lies at most N
  instructions back. N is 16, 64, or 256, and the fit uses 64, chosen before the fit. The path back follows
  `counts.py`'s predecessor shares. **`rmw<N>`:** those loads of a read-modify-write whose store is a
  read-modify-write's.
- **Variant 6's context through `rsp`:** an access is placed by the depth that its block's `lea rsp`, `push`, and `pop`
  made. An access below the context (a staged LDM's slots) doesn't count, as in the variants where `rsp` isn't
  pinned. Before this rule, variant 6 showed 1.4 M failed forwardings that weren't there.
- **Deterministic:** a second run of `today` and `4` gives the same JSON byte for byte.

Sums over the 20 ([sums.txt](sums.txt), per benchmark in [counts/](counts/)):

| | instructions | failed forwardings | stores | L1-I misses | last-level misses | rmw64 | code bytes |
|---|---|---|---|---|---|---|---|
| base | 296,546,261 | 0 | 55,811,950 | 3,971,344 | 6,896 | 11,390,349 | 2,976,292 |
| today | 288,353,498 | 0 | 52,954,162 | 2,918,221 | 6,336 | 11,436,732 | 2,653,976 |
| 3 | 291,072,849 | 0 | 41,652,848 | 2,924,274 | 6,283 | 0 | 2,638,336 |
| 4 | 288,353,498 | 0 | 40,730,536 | 2,955,211 | 6,420 | 0 | 2,668,448 |
| 6 | 288,353,498 | 0 | 40,730,536 | 2,906,669 | 6,255 | 0 | 2,686,788 |

Every runner has 0 failed forwardings, so that term of today's estimate adds nothing here.

## The fit
[`fit.py`](fit.py). A point is one benchmark of one variant against its reference: 7 variants times 20 benchmarks.
- **Measured:** the change of the bench build's cycles. For the budget's variants: [cycles.json](../cycles.json),
  the minimum of 5 runs, against `today`. For feature 1: [cycles.txt](../../lean-code/cycles.txt), `all` against
  `base`. The sums reproduce the reports: 1b +0.47 %, 2 -6.74 %, 3 -3.08 %, 4 -3.28 %, 4c -0.05 %, 5 +2.12 %, feature 1
  -7.75 %.
- **The terms:** each count's change in the gate build's window, over that window's cycles. Those cycles are the
  window's host instructions times the reference's measured cycles per instruction in the bench window. Least
  squares with no constant, each point weighted the same.
- **Held out:** each variant in turn, and each benchmark in turn. Rank: the sum over all 20 per variant.

| model | weights (cycles per count) | held-out RMS, per benchmark (variant / benchmark held out) | budget pairs in order | 3, 4, 6 against today |
|---|---|---|---|---|
| today's estimate | 0.259 instruction, 11 failed forwarding | 4.29 / 4.29 points | 14 of 21 | +0.91, 0.00, 0.00 % |
| g i1 | 0.277, 1.63 | 4.48 / 4.08 | 14 | +0.99, +0.09, -0.03 % |
| **g i1 rmw64** | 0.229, 1.72, 0.157 | 5.33 / 3.94 | 18 | -1.56, -2.29, -2.41 % |
| g i1 ll rmw64 | 0.236, 1.72, -379 (noise), 0.159 | 5.36 / 3.99 | 18 | -1.54, -2.36, -2.40 % |
| g st i1 | 0.178, 0.218 a store, 1.73 | 4.26 / 3.46 | 19 | -2.65, -3.45, -3.57 % |

All 20, measured and held out (the variant left out of the fit), for g i1 rmw64: feature 1 -7.75 / -3.33, 1b +0.47 /
-0.02, 2 -6.74 / -15.67, 3 -3.08 / -0.39, 4 -3.28 / -1.73, 4c -0.05 / -1.98, 5 +2.12 / +1.73. Every model, and the
error of each benchmark held out, is in [fit.txt](fit.txt).
- The last-level misses change by under 1,000 per benchmark between the variants. Their weight is noise, so the
  headline model leaves them out.
- The store term was added after the first fit, for feature 1's aha-mont64: -38 % cycles for -19 % instructions and
  -40 % stores. No model explains that benchmark (held-out error +23 to +31 points). A store weight with the chain term
  turns the chain weight negative (the two are collinear).
- rmw16 and rmw256 in place of rmw64 change the predictions by under 0.4 points ([fit.txt](fit.txt)).

## Commands
```text
E=$(uv run --no-project tools/bench/build.py); D=specs/planned/lean-code/spikes/budget/estimate; S=SCRATCH/est
$D/build.sh $S base 00f1f0884; $D/build.sh $S all 63156ae23; $D/build.sh $S today study/budget-today
$D/build.sh $S 1b study/budget-1b   # likewise 2, 3, 4, 4c, 5, 6 from study/budget-<v>
uv run --no-project $D/measure.py "$PWD" $S/runners $E $S/out 6 base all today 1b 2 3 4 4c 5 6   # counts/
uv run --no-project $D/fit.py $D/counts > $D/fit.txt
uv run --no-project $D/sums.py $D/counts > $D/sums.txt
```
The runners' sha256 are in [runners.txt](runners.txt). Each was built with the old binary removed first. The
`profile` binaries of today, 1b, 2, 3, 4, 4c, and 5 equal the spike's ([runners.txt](../runners.txt)). Variant 6 is
`study/budget-6` at 25c4f9fa8. The ELFs have key 35a1f6f80.

## Limits
- Feature 1's parts F, FS, and FSI have no commit; they were squashed into 63156ae23. The fit uses `all` against `base`
  only.
- The counts are of the gate build's window, the cycles of the bench build's. The scale between them is the measured
  cycles per instruction of each reference.
- The measured cycles carry their noise. Their A/A is 0.17 points over all 20, crc32 moves 4.7 % with layout alone,
  and coremark's A/A is 5.2 %. Most of the per-benchmark error is of this kind, or of effects that no term sees: 4c's
  removed instructions save no cycles.
- A linear chain weight can't express a chain that is only on the critical path when blocks are short. That is a
  likely reason for the misses on 4c and on 2.
- Variant 6's cold paths are placed at depth 0, and they run rarely.

## For the choice
Trust the estimate for the sign and the size of the gain of a register for the budget, about 2 to 3 %, and for the
code-size effect on the L1-I. Don't use it to choose between 3, 4, and 6. The estimate puts 6 and 4 0.12 points apart,
far below its error. Its 3 against 4 gap rests on 3's +0.94 % instructions, which the measured cycles don't show.
