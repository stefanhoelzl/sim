# Spike: a deterministic estimate in place of cycles for `./x bench`

Status: the report of a spike, no product or tool change. The human decides from it. Branch `study/bench-estimate`,
based on 7daf9c26e.

## Short answer
- **Byte reads:** the estimate sees them. With the brief's weights it predicts -13.8 % over all 20 in the window
  (-14.0 % in the generated code) against -39.9 % measured: the sign is right on 17 of 17 benchmarks beyond the floor, the
  rank correlation 0.91, the size a third. Instructions alone predict +0.2 %.
- **The brief's weights are off but for the forwarding:** an instruction costs 0.21 to 0.26 cycles, not 1; an L1 miss 1.4 to 1.6,
  not 10; a simulated misprediction between 0 and 1.3. Only the forwarding's 11 stands (11.4 to 11.6 fitted).
- **Instructions at 0.259 plus 11 per failed forwarding**, of the generated code, is the best simple form: -42.3 % against
  -39.9 %, V3 -2.50 against -2.31, V2 -0.63 against -0.54, the layout 0 against -0.17. Caches and branches, at the brief's
  weights, worsen it.
- **Instructions and forwardings nearly suffice:** with four fitted weights the signs are right on 64 of 71 (61 without the
  L1 and branch terms), the mean error is 2.00 points (1.74). Only the L1I term sees the nettle-sha256 of V3.
- **It does not see small changes of single benchmarks:** without byte reads its mean error is 1.14 points, against
  1.53 for predicting no change; feature 9's signs are right on 2 of 6, V3's nettle-sha256 is missed.
- **The trace is replaceable** ([second step](#second-step-the-count-without-a-trace)): a count from one callgrind run agrees with it
  within 68 of 5.2 M failures on the seven traced runners, in 43 to 60 CPU s (6 to 10 s wall, 8 jobs) for the 20.
- **Deterministic, the trace not cheap:** callgrind's and the trace's window counts are equal in two runs. callgrind takes 69 CPU
  seconds for the 20; the trace of one variant takes 3 500 s summed over the 20 at a load average of about 25.

## The estimate and the runs
`estimate.py` runs callgrind (`--cache-sim=yes --branch-sim=yes`, `I1` and `D1` 32 KiB, 8 ways, 64-byte lines; the last level
16 MiB, 16 ways: the Ryzen 7 7840U by `lscpu -C`; the 1 MiB L2 isn't modeled) and lackey (`--trace-mem=yes`) on the gate's
ELFs (key e33c2fad7), with `--smc-check=all`, an empty environment, and `forwards.rs` reading the trace through a pipe. A load
fails if the youngest store to any of its bytes doesn't hold them all and is at most K = 64 stores old. The AMD optimization
guide's 64 entries were taken from the brief and not checked (Agner Fog, the microarchitecture manual, p. 252, gives the
11 cycles; he gives a store queue size only for Zen 2, 48); K doesn't matter, see below. The window is the `window`
function, by its entry address (valgrind loads the program at 0x108000) and the address after its call.

The runners (sha256 in [runners.txt](bench-estimate/runners.txt)) are the kept `profile` examples of the spikes: byte reads'
today, byte reads, and layout (base 470514e74); feature 9's base and feature (81d7a7862, 6be5ce673); feature 10's today
(7bbe86aad), V2, V3 (2084a1f8f); feature 8's four (a2cd51a3c, 7bcf18cb1, ac3db9ff0, 4e865596e). They were not rebuilt from
the commits. Seven have a trace; the layout and feature 8 use `static.py`'s count, on both sides (below).

```text
D=specs/planned/vectors-and-speed/spikes/bench-estimate; E=$(uv run --no-project tools/bench/build.py)
uv run --no-project $D/estimate.py reader READER           # the reader; RUNNERS/<variant>/profile are the kept runners
uv run --no-project $D/estimate.py lackey READER/forwards RUNNERS $E $D/out/lk 8 br-today ...
uv run --no-project $D/estimate.py callgrind RUNNERS $E $D/out/cg 2
uv run --no-project $D/static.py RUNNERS $E $D/out/static 3
uv run --no-project $D/counters.py RUNNERS BENCH_ELFS $D/out/counters.json br-today br-bytes f9-base_ lb-today lb-v3___ ro-v1___ ro-v3___
uv run --no-project $D/report.py $D/out > $D/report.txt    # every number below, unless another command is named
```

## Feasibility and cost
- **The window only:** callgrind collects it by its toggle. lackey has none, so it traces the whole run: 2.0 G lines for the
  20 (the window is 21 % of them), at 88 to 335 s a benchmark on the loaded machine (65 s for ud once the load eased), read
  as a stream; nothing is stored. No sampling was tried: a shorter run would leave out the benchmark's own warm-up,
  which changes the window's state, so all 20 whole runs stay.
- **Deterministic:** two callgrind runs of all 20 (br-today) are equal in all 13 events, whole window and generated code
  (the second runs aren't kept); two lackey runs of four benchmarks (f9-feat) are equal in every window count, at
  another load and with output paths of another length; the lines before the window differ by up to 468. With another
  output path's length callgrind's D1 counts differ by up to 14 misses (aha-mont64): fix the path.
- **Cross-check:** callgrind's and lackey's window instructions agree within 22 on 19 benchmarks, 1 242 on CoreMark.
- **Code:** `forwards.rs` 196 lines, `estimate.py` 167. A cheap variant, `static.py`, 90 lines: in each block, in address
  order, the state words' stores and loads, weighted by callgrind's counts, no trace (43 CPU seconds for the 20). It equals
  the trace on 10 of 20 benchmarks and misses 3 % of the pairs in br-today and 6.5 % in feature 9, those
  that cross a block or are the guest's own accesses. It is not a substitute, and its numbers
  carry a defect found in the second step: it disassembles through the zeros that align a block, which hides the first
  instructions of some. How much of its misses that is, against the block limit, was not separated.
- **The gate:** the speed check takes 3 s today (perf). A callgrind run of the 20 costs 69 CPU s, spread over cores; the trace
  58 minutes summed at this load, or about 33 minutes scaled by lines from ud's 65 s once the load eased (not measured for all 20).
  `./x bench` on the bench build (173 G instructions, 570 windows) can't run under valgrind; the estimate is of the gate build.

## The estimate against the measured cycles
Change of the sum over all 20, percent. "Brief" is the brief's weights, "i+f" instructions at 0.259 plus 11 per failed
forwarding, "four free" is weights fitted (an instruction, an L1 miss, a misprediction, a failed forwarding). Both fits use
only feature 8's base (its measured cycles per instruction, not a change), so no variant's change is fitted; the bases are nearly the same code and firmware, so this is not an independent set.

| | measured (A/A) | brief, window | brief, generated code | i+f, generated code | four free | instructions only |
|---|---|---|---|---|---|---|
| byte reads | -39.93 (0.04) | -13.82 | -13.98 | -42.34 | -46.32 | +0.18 |
| layout | -0.17 (0.04) | 0.00 | -0.01 | 0.00 | 0.00 | 0.00 |
| feature 9 | +0.12 (0.03) | -1.87 | -2.11 | -1.19 | -1.27 | -2.07 |
| 10 V2 | -0.54 (0.03) | +0.59 | -0.05 | -0.63 | -0.16 | -1.10 |
| 10 V3 | -2.31 (0.03) | -0.47 | -1.35 | -2.50 | -1.40 | -3.79 |
| 8 v2 | -0.23 (0.08) | -1.27 | -1.31 | -0.94 | -0.83 | -1.63 |
| 8 v3 | -1.81 (0.08) | -2.22 | -2.27 | -0.87 | -1.28 | -1.45 |
| 8 v2+3 | -1.83 (0.08) | -2.81 | -2.89 | -1.28 | -1.62 | -2.28 |

Single benchmarks, measured against predicted (brief, generated code / i+f): aha-mont64 -62.1 (-26.1 / -60.5), st -65.3 (-31.2 /
-66.1), nsichneu +0.5 (-1.7 / 0.0), nettle-sha256 under V3 +8.2 (+16.1 / -0.5). [report.txt](bench-estimate/report.txt) has all.

| byte reads, the main test | brief | i+f |
|---|---|---|
| rank correlation over the 20 | 0.91 | 0.92 |
| sign, beyond the floor of 1.06 % | 17 of 17 | 17 of 17 |
| mean error, points | 18.4 | 5.9 |
| largest misses, points (i+f) | | slre -22.5 for -0.9, sglib-combined -23.5 for -10.8, picojpeg -50.0 for -38.0, ud -41.5 for -30.4 |

The largest misses are where the pairs lie off the critical path: the bound's `pairs.py` had slre at 0.6 cycles saved a
pair, sglib-combined at 6.0, against 12 to 15 at aha-mont64, st, and matmult-int. One penalty for every pair can't tell.

### The gate window and the generated code
The measured cycles are of 580 windows, where compiling weighs nothing. The whole gate window puts it in: CoreMark's V2
is +10.4 % by the brief's terms in the window and +1.4 % in the generated code, measured 0.0; V3's +8.8 % against -4.3 %,
measured -8.1. The generated code is the better predictor (pooled sign agreement 64 of 71 against 61 at the brief's weights,
mean error 3.46 against 3.62).

## What each term is worth
All eight variants pooled over the benchmarks (160 changes), generated code, rank correlation / sign agreement beyond each
variant's largest A/A / mean error in points. Predicting no change has a mean error of 5.21, and 1.53 without byte reads.

| | instructions | + caches | + branches | + forwardings | i + forwardings |
|---|---|---|---|---|---|
| brief, weight 1 | 0.11 / 44 / 5.20 | 0.17 / 51 / 5.34 | 0.24 / 54 / 5.22 | 0.63 / 64 / 3.46 | 0.64 / 61 / 3.26 |
| weight fitted (0.068, i+f 0.259) | the same | 0.11 / 38 / 7.70 | 0.16 / 39 / 7.13 | 0.44 / 50 / 4.35 | 0.62 / 61 / 1.74 |
| the latter without byte reads | 0.51 / / 1.49 | 0.27 / / 4.41 | 0.20 / / 3.72 | 0.23 / / 2.56 | 0.45 / / 1.14 |

- **Forwardings** give nearly everything. Beside the instructions alone they explain 0.87 to 0.88 of the measured
  cycles per instruction over the 20 (correlation; the instructions 0.0; adding caches and branches 0.40).
- **Caches:** the L1 instruction misses are real: the machine's own counts (`counters.py`, perf) correlate with callgrind's at
  0.99 over the 20 (nsichneu 165 against 160 per 1000 instructions), data misses are near 0. At 10 cycles nsichneu's estimate is
  1.67 cycles an instruction, measured 0.44, so the weight distorts (a miss hits the L2 and prefetch). The term carries one
  result: V3's nettle-sha256, where L1I misses rise 526 k to 812 k (the machine: 202 M to 475 M); at 10 it overshoots.
- **Branches:** callgrind's predictor isn't this CPU's. Simulated and machine mispredictions correlate between -0.03 and
  0.19, and the simulation is up to 1000 times higher (aha-mont64 7.6 against 0.01 per 1000 instructions). They move with the
  blocks' addresses: feature 8 v3's nsichneu, -13.2 measured, is predicted -8.0 mostly by 332 k to 9.9 k simulated
  mispredictions, which the machine doesn't have (5.5 M to 0.2 M for 10.6 G instructions).
- **Forwardings are real:** `ls_bad_status2.stli_other` correlates at 0.99 with the trace, over 20, in every runner with
  pairs; the machine counts 1.7 to 4.6 times the trace's, 6.57 G in today and 0.90 G with byte reads (trace: 0).

### K and the penalty
The trace finds 5 240 308 failed forwardings in the window of br-today, f9-base, and lb-today alike, in the generated code.
Byte reads' all 20, w fitted: K = 64, 32, or 16 stores -43.35, 8 -43.18, 4 -40.75, 2 -27.10; K = 320 or 128 instructions -43.35,
64 -43.14, 16 -40.76, 8 -32.87. Any K from 8 to 256 stores gives the same result (no limit: -40.7); matmult-int has 736 000 older ones, more
than 256 stores back, which the bound keeps out. The penalty matters by its size: 5 -26.3, 8 -35.9, 14 -49.2, 20 -58.0 (with all terms).

## What it can't see
- Changes of single benchmarks by 1 to 3 %: feature 9's slre +2.94, sglib-combined +2.34, nettle-aes +1.91, and nsichneu
  +1.53 %, all predicted as faster (-1.6, -1.8, -0.5, -1.9 by i+f), with the failed forwardings unchanged; their cause
  (alignment, decoding, dependence chains) is in none of the terms.
- Latency and the critical path: slre's byte reads (above), feature 8 v2, whose folded loads cost what they did.
- nsichneu's -13 % in feature 8 v3, except by the branch term's accident.

## Limits
- The weights are fitted to one host's cycles; 20 benchmarks, one fitted parameter (i+f) or four.
- For feature 8 and the layout the forwardings are the static count; those changes are small and the trace might differ.
- Agreement is against the spikes' cycles, whose A/A is 0.2 % per benchmark in the median, 0.52 to 1.17 % at most.
- The wall times were taken at a load average of 25 to 50, beside other authors' lackey runs.
- A stronger check of the weights would be the machine's own counters; their counts are not deterministic.
- The "i+f" and "four free" forms, and the use of `static.py`, were chosen after the first results were seen, and fitting on
  a level was the only form tried; the brief's form alone was fixed beforehand. The static count was first planned as a
  side check; five of twelve runners (the layout and feature 8) have no trace because of its cost.

## Second step: the count without a trace
The count asked for after the first report; `paths.py` (204 lines, with `accesses()` of `static.py`) finds it. The weights
0.259 and 11 stay; no number above changes but the correction to `static.py`.

```text
uv run --no-project $D/paths.py RUNNERS $E $D/out/paths 8 > $D/paths.txt   # all 14 runners; the times are in paths.txt
uv run --no-project $D/versus.py $D/out/lk $D/out/paths > $D/versus.txt    # against the trace, per benchmark
uv run --no-project $D/redo.py $D/out > $D/redo.txt                        # the estimate i+f
```

**How it works.** One callgrind run of the window (`--dump-instr=yes --collect-jumps=yes`, no cache or branch simulation)
gives the count of every host instruction. The generated code's accesses relative to r14 and r15 are at fixed places,
so a load's fate is the first store, backwards, that touches any of its bytes. Inside a basic block that store is known;
before it, each predecessor counts by its share of the entries, and its predecessors before, as a first-order Markov
chain. callgrind's jump counts are not reliable (one jump "taken 7681 of 6789 times" in feature 9's runner), so they only
start a flow that proportional fitting brings to the exact instruction counts. Guest accesses count as touching no state.

**Against the trace** (K = 64 stores, seven runners, 140 benchmark runs), failed forwardings of the generated code:

| | trace | paths.py | difference |
|---|---|---|---|
| br-today | 5 240 308 | 5 240 249 | -59 |
| f9-base, f9-feat, lb-today | 5 240 308 | 5 240 241 | -67 |
| lb-v2 | 5 240 308 | 5 240 241 | -67 |
| lb-v3 | 5 199 511 | 5 199 443 | -68 |
| br-bytes | 58 | 0 | -58 |

- **Worst case:** sglib-combined, -58 of 107 857 (-0.05 %); the same 58 in every runner, byte reads' included, so they are
  the guest's own accesses. Every other benchmark differs by at most 5, most by 0 (entries from Rust, whose state is
  unknown, 4 to 49 a benchmark). ud and V2, which misled before, are exact.
- **The start of the flow matters little:** with every edge starting equal (a variation, not kept), cubic is 0.9 % off and the
  other benchmarks at most 0.1 %.
- **The history needed is longer than one or two blocks.** Basic blocks of history, br-today: 0 finds 32 % of the failures, 1 54 %,
  2 86 %, 4 92 %, 8 97.5 %, 16 99.1 %, 32 and 64 all but 3 or less. A guest block is several basic blocks here. The default
  is 64. It has no limit in stores; matching the trace's K = 64 shows that none is needed.
- **What it can't see:** the guest's own accesses (58 here; matmult-int's 736 000 failures are more than 256 stores old and not counted
  by the trace either); Rust's own (about 31 000 in br-today, 26 000 of them CoreMark's, compiling; outside the generated code
  in the trace too); rsp-relative accesses (the LDM stage), which had no effect on these runners; and paths whose choice depends on
  an earlier one, which the Markov chain averages: no case showed up in 140 runs, but that is the sample. Feature 8 and the
  layout have no trace to compare with; in feature 8's v3 and v2+3, r14 is a mapped guest register, so a store through r14 would be
  taken as state, and no one checked whether there is one.
- **Deterministic:** two runs of all 14 runners are equal in every count, at another output path and time.
- **Cost:** 43 to 60 CPU seconds for the 20 benchmarks, 6.4 to 9.5 s wall with 8 jobs at a load average of 10 to 13 (cubic, the
  heaviest, 8.3 s CPU). callgrind with the cache and branch simulation (`estimate.py callgrind`, 8 jobs): 55 CPU s, 9.0 s wall.
  i+f needs only the first. Lackey: 3 500 s summed for one variant.

**The estimate i+f, redone** (generated code, all 20, percent):

| | measured | trace | paths.py | static.py |
|---|---|---|---|---|
| byte reads | -39.93 | -42.30 | -42.30 | -41.56 |
| layout | -0.17 | no trace | 0.00 | 0.00 |
| feature 9 | +0.12 | -1.19 | -1.19 | -2.70 |
| 10 V2 | -0.54 | -0.63 | -0.63 | +0.71 |
| 10 V3 | -2.31 | -2.50 | -2.50 | -1.06 |
| 8 v2 | -0.23 | no trace | -0.96 | -0.94 |
| 8 v3 | -1.81 | no trace | -0.85 | -0.87 |
| 8 v2+3 | -1.83 | no trace | -1.34 | -1.28 |

No benchmark's change differs from the trace's by more than 0.003 points. Pooled over all eight: rank correlation 0.63, sign 61 of 71,
mean error 1.73 points, all as with the trace (the four traced alone: 0.773, 41 of 48, 2.51, the same). The first column differs from the
table above by at most 0.04 points, the rounding of 0.259. **Feature 14** (d777c47ce and 29ae2a164, built for this step): the flag
pairs go from 5 240 241 to 0, instructions +0.18 %, the estimate -42.8 % over all 20 (st -66.3, aha-mont64 -61.0, nsichneu 0.0); it has no measured
cycles here, and byte reads' -39.9 % is the nearest.

**Candidates dropped.** Tracing less: lackey has no switch at run time; `--trace-superblocks=yes` gives 6 times fewer lines (10.9 M
for ud against 66 M) and took 38 s for it, beaten by a 2 s count that agrees to 67 in 5.2 M. Another tracer was not tried and nothing was downloaded.
