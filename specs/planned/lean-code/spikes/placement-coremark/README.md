# Variant 4 on coremark: the loss measured again

Status: throwaway evidence for [feature 7's report](../placement.md) (its question 2), no product change. The question:
variant 4 (`study/placement-4`, 6540b55c2) ran coremark +2.2 % (A/A +0.6 %) in the run of all 20 and +1.9 % (A/A
+1.7 %) in the 10-round rerun, while variant 2 (`study/placement-2`, 9056ca14c) didn't. Is the loss real, and what
causes it? Scripts with `ROOT` and `HOME` in place of the machine's paths.

## Short answer
- **The loss is not real.** 70 interleaved rounds (six runs of 10 or 20, load 3 to 26): variant 4 against today,
  paired by round, median **-1.03 %** (95 % bootstrap interval -1.98 to -0.54 %); variant 2 -0.70 %; the A/A -0.53 %.
  No run of the six puts 4 past its A/A on the slow side. The spike's own 15 coremark rounds, paired the same way, give
  4 +2.16 % with an interval of -6.0 to +3.9 %: noise. Its figures were minima of 5 and 10 runs; in the rerun today's
  minimum was one low run (1,106 M, the next 1,144 M).
- **Nothing in the code costs 2 %.** In the gate window (callgrind, deterministic) variant 4 runs +1,640,980
  instructions (+0.038 %), all compiling (`place`, `split`, `write_colds`, `place_split`, the copy) for the 454 blocks
  coremark compiles in its window. The second area runs 1,756 instructions on 438 lines, reached by 310 taken jumps
  (309 back) in the whole window: even at 1,000 cycles a round trip, 0.03 % of its 1.1 G cycles.
- **The counters move the right way:** L1-I misses -12 to -19 %, op-cache misses -13 to -22 %, front-end stalls lower,
  decoder redirects lower; the host instructions within ±0.2 % (noise around the +0.04 %); iTLB misses are thousands
  (0.01 M), mispredictions (1.5 to 1.8 M) move either way between runs. No counter names a cost.
- **What would remove it:** nothing to remove. The compile cost that is there (about 3,600 instructions a block in
  the window, the study code's copy into one buffer and the label lookups) goes away in a design that writes the two
  parts in place; its cycles are under 0.05 % here either way.
- **Variant 4 and a design note:** the coremark loss no longer stands in its way. What it gains over variant 2 is
  small: here -0.3 points on coremark, within the noise; over all 20, 0.6 points of cycles in one 5-round run (A/A
  0.30) and 7.5 points of modeled misses; for +2.5 points of arena bytes and a crate interface. A note is worth writing
  only on top of variant 2, after variant 2 is built and an all-20 run in more than 5 rounds shows 4's gain over 2
  past the A/A.

## Evidence
Runners built by [build.sh](build.sh) from the spike's commits; the bench runners equal the spike's byte for byte
(sha256 in [runners.txt](runners.txt) against [placement/runners.txt](../placement/runners.txt)).

**Cycles** ([ab.sh](ab.sh): the spike's abv.py, [nsichneu/abv2.py](../nsichneu/abv2.py) with
[lean-code/pc.py](../lean-code/pc.py), 6 counters so nothing multiplexes; the quietest core, runs with a busy SMT
sibling repeated up to 6 times, no wait for the load). Runners today, v2, v4, today2, coremark only, 2026-12-03
02:57 to 03:06. Per run the min and the median of each counter in [summary.txt](summary.txt) ([summ.py](summ.py)),
the pooled ratios by [pool.py](pool.py), the raw runs in [ab/](ab/):

| run | rounds | load | v2 | v4 | today2 | extra counters |
|---|---|---|---|---|---|---|
| ic | 10 | 5.0 | -1.2 / -1.2 | -4.6 / -1.6 | -2.3 / -1.8 | L1-I misses (0x18E/0x18), op-cache misses (0x28F/0x04) |
| br | 10 | 4.5 | +1.0 / -1.1 | -1.3 / -1.1 | +2.0 / +1.6 | mispredictions (0xC3), L2-BTB overrides (0x8B) |
| rs | 10 | 4.2 | -1.8 / -0.6 | -2.4 / -1.9 | -0.9 / -0.3 | resyncs (0x96), decoder redirects (0x91) |
| tlb | 10 | 3.8 | -1.2 / -0.9 | -1.2 / -1.1 | -4.0 / -0.1 | L1-iTLB misses (0x84), L2-iTLB misses (0xF85) |
| ic20 | 20 | 3.2 | +0.6 / -0.7 | +0.2 / -1.5 | +0.8 / -0.4 | as ic |
| icL | 10 | 22.9 | +1.4 / +4.2 | +0.6 / +1.5 | +0.7 / +0.6 | as ic, under the spike's load |

Cycles in %, min / median, against today. Variant 4's L1-I misses: -17.9, -17.3, -15.6 % (min, ic, ic20, icL);
op-cache misses -16.6, -13.3, -13.1 %.

**The window** ([cg.sh](cg.sh): callgrind of the profile runner, `--toggle-collect=*profile::window*`, setarch -R):
today and v2 4,326,228,385 instructions, v4 4,327,869,365; the functions in [window/](window/). [coldrun.py](coldrun.py)
on v4's callgrind and map: the instructions and lines run in the second area, the taken jumps between the areas.

## Limits
- Only coremark; the other 19 keep the spike's numbers.
- Cycles stay noisy (single runs up to +60 % under a busy sibling); the conclusion rests on the pooled paired median
  and on the deterministic window, not on any one run's minimum. The spike's rule, a minimum of 5 or 10 runs against
  an A/A from the same few runs, flags noise of this size: raised here as evidence, no rule changed.
