# Feature 7: spike, block placement measured

Status: draft, before its design read. Milestone: [lean-code](README.md). A spike: throwaway code on study branches, a
report, no product change; the human decides from it what is built (2026-12-03: a spike first, a variant kept only
without a loss beyond the A/A).

## Goal
Where a block starts decides which 64-byte lines its hot path touches: about 105 hot bytes touch 2 lines from a line's
first half and 3 from its second ([spikes/nsichneu/](spikes/nsichneu/README.md)). Blocks are aligned to 16 bytes
(sim-engine arena.rs:10 `ALIGN`), so a change of any block's length moves every later block, and the instruction-cache
misses move by luck: nsichneu +2 % with feature 3. Aligning every block to 64 bytes made the layout independent and cut
the modeled L1-I misses by 17 % over all 20, but lost on picojpeg (+18.8 %) and slre (+36.7 %) in the model. The spike
measures placements that should lose nowhere, and finds whether one cuts the misses on all 20 without a loss.

## Variants
All on `profile`'s tip at the spike's start, each a study branch:
1. **Today:** 16-byte alignment.
2. **64-byte alignment** of every block (the investigation's), the reference for the gain and the losses.
3. **Aligned where it saves a line:** a block moves to the next 64-byte line only where its hot path then touches fewer
   lines; its hot path's length is known when it is placed (`BlockOut` knows where its cold paths begin).
4. **Cold paths apart:** each block's cold paths (`Cold` of block.rs, written after its hot code) go to a second area of
   the arena, so the hot code of consecutive blocks lies together; the hot code jumps to them with rel32 as today.
5. **3 and 4 together.**

Each variant first correct: `./x check`, the stop and resume tests, slicing, the property tests, and the benchmarks'
self-checks and guest cycles equal today's. Variant 4 changes where code lies relative to its jumps, so the 5-byte stop
patch's rule (translator.md `no-jump-into-a-patch`) and the arena's room for two areas are checked.

## Measurement
- **First, deterministic:** the investigation's Valgrind cache model (spikes/nsichneu/cg.py with
  spikes/budget/estimate/measure.py: L1-I 32 KiB 8-way, 64-byte lines) on all 20 gate windows: L1-I misses per variant
  against today, and the arena's bytes. A variant goes on only if no benchmark has more modeled misses than today beyond
  a stated tolerance (the model is deterministic: the tolerance is for its fidelity, and the author states it from the
  investigation's hardware comparison).
- **Then cycles,** for the variants that pass: all 20 as feature 1's (5 rounds, the minimum, today twice for the A/A; no
  wait for the machine's load; flagged where noisy), with the hardware's L1-I and op-cache misses.
- The stops' cost (the `steps` runner) and the flushes for each variant that changes the arena's use.

## The report
spikes/placement.md: per variant and benchmark the modeled misses, the cycles where measured, the arena bytes, the code
each needs, and whether it loses anywhere. The human decides from it what is built.
