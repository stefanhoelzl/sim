# Feature 7: spike, block placement measured

Status: agreed by the human (2026-12-03), the design read's nine findings folded in, its questions decided. Milestone:
[lean-code](README.md). A spike: throwaway code on study branches, a report, no product change; the human decides from it
what is built (2026-12-03: a spike first, a variant kept only without a loss beyond the A/A).

## Goal
Where a block starts decides which 64-byte lines its hot code touches: about 105 hot bytes touch 2 lines from a line's
first half and 3 from its second ([spikes/nsichneu/](spikes/nsichneu/README.md)). Blocks are aligned to 16 bytes
(sim-engine arena.rs:10 `ALIGN`), so a change of any block's length moves every later block, and the instruction-cache
misses move by luck: nsichneu +2 % with feature 3. On feature 3's code, aligning every block to 64 bytes cuts the modeled
L1-I misses by 17 % over all 20, picojpeg -10.5 %, slre -36.5 %; it rises only on crc32 (+11.1 % of 36 misses) and
huffbench (+4.8 % of 765) (spikes/nsichneu/model/all20/table.md, feature 3's column), for +3.3 to +4.4 % arena bytes.
The spike measures whether it, or a cheaper placement, cuts cycles on all 20 without a loss.

## Variants
All on `profile`'s tip at the spike's start (its commit named in the report; feature 5's kept stop blocks are placed like
any block, and the model is run again if feature 5 lands before the decision), each a study branch:
1. **Today:** 16-byte alignment.
2. **64-byte alignment** of every block.
3. **Aligned where it saves a line:** a block moves to the next 64-byte line only where its hot code (from its start to its
   first cold path, the offset `BlockOut` records at the first `bind_cold`, block.rs:646) then touches fewer lines. It
   still depends on earlier lengths: it tests whether fewer padding bytes keep most of 2's gain.
4. **Cold paths apart, 64-byte hot code** (decision 2): the cold paths that rarely run (`Partial`, `Unchained`, `Miss`,
   `Fault`, the slow calls, `UnalignedPcLoad`) go to a second area growing down from the arena's top; the flash read of
   `Cold::Load` stays beside the hot code, since it runs on every load from the flash. The block is assembled as one
   buffer as today and split at `finish`: the cross-area jumps and `lea`s are written as rel32 fixups the engine patches
   at placement (a list `BlockOut` keeps, since dynasm resolves labels within one buffer). One `fits` over both areas,
   `reset` and `take_back` of both; the block map and the cache model's address filter include the second area.
The cold paths executed per benchmark are counted first; 4 is built only if they are a small share of the executed
bytes. 32-byte alignment is left out: it is worse than 16 in the model (nsichneu 2 124 789 against 1 990 574). Aligning
only hot blocks can't be done at placement (blocks compile at their first run); a model-only ceiling (align the blocks hot
in a previous run's map) shows whether a hotness mechanism is worth a design.

Each variant first correct: `./x check`, the stop and resume tests, slicing, the property tests, and the benchmarks'
self-checks and guest cycles equal today's; for 4 also the stop patch's rule (translator.md `no-jump-into-a-patch`).

## Measurement
- **The model** (spikes/nsichneu/cg.py with spikes/budget/estimate/measure.py: L1-I 32 KiB 8-way, 64-byte lines) on all
  20 gate windows, each variant also with its blocks shifted by 16, 32, and 48 bytes after the stubs (study.patch's
  `SIM_SHIFT`): a result that holds across the shifts has removed the luck. A benchmark loses in the model only if (a)
  its misses exceed the worst of today's four shifts, and (b) the extra misses times 1.72 cycles (the fitted weight of
  spikes/budget/estimate/) exceed that benchmark's cycle A/A in spikes/lean-code/cycles.txt. A variant with a model loss
  doesn't go on, but for 2 (decision 1).
- **Cycles,** for the variants that go on: all 20 as feature 1's (5 rounds, the minimum, today twice for the A/A; no wait
  for the machine's load), with the hardware's L1-I and op-cache misses. A loss is a change past that benchmark's |A/A| in
  the same run; a flagged benchmark is rerun alone with 10 rounds.
- The arena's bytes with padding, the stops' cost (the `steps` runner), and the flushes for each variant.

## The report
spikes/placement.md: per variant and benchmark the modeled misses (at each shift), the cycles where measured, the arena
bytes, the code each needs, and whether it loses anywhere. The human decides from it what is built.

## Decisions (the human, 2026-12-03)
1. Variant 2 goes to cycles whatever the model says: its only model rises are on 36 and 765 misses, and the decision's
   rule is a cycle rule: yes.
2. Variant 4 changes `BlockOut`'s crate interface (fixups across areas) and `Translate`'s safety text ("they lie in the
   block's code"); built only as a study variant here, a design note if kept: measured, after the count of executed cold
   paths.
