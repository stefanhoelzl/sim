# nsichneu with feature 3: the cause of +2 %

Status: throwaway evidence for [feature 3](../../minimal-encodings.md) (on its branch), no product change. The question:
why does nsichneu run 2.0 to 2.2 % more cycles with feature 3's encodings (a9d4c0c22, fix 209aeff99) than with its
base d1a4d0061, with front-end stalls up 24 per 1000 cycles?

## Short answer
- **The cause is placement, not decoding.** For nsichneu, feature 3 changes the bytes of 18 of its 688 blocks, and 321
  bytes in all (-0.09 % of 342,421). Because blocks are aligned to 16 bytes, those 18 blocks shift 633 of the later
  blocks by exactly -32 bytes. The executed instructions are equal, and so are the executed 32-byte fetch windows
  (3,226,566 against 3,226,567). Only the 64-byte lines that the hot paths touch change, and feature 3's shift happens
  to land on the worse half.
- **It is real, but small and arbitrary.** In the Valgrind cache model (deterministic), feature 3 has +0.74 % L1-I
  misses (1,990,574 to 2,005,352 in the gate window). Shifting the base's blocks by 32 bytes gives the same number,
  2,005,347, and shifting feature 3's by 32 gives the base's, 1,990,578. On hardware, the minimum L1-I misses rise by
  +1.7 to +3.0 %, the op-cache misses by +3.1 %, and L2-BTB predictions (L1-BTB misses) by +19 %. Mispredictions
  (≈0.04 M) and iTLB (56 M) don't change. Any change to code size can move nsichneu either way by about this much.
- **The mechanism that removes it: align each block's start to 64 bytes** (arena.rs `ALIGN`, today 16). Then the
  layout no longer depends on how long earlier blocks are. Base and feature 3 become equal: model 1,687,766 and
  1,687,764 misses, hardware 951.6 M and 950.7 M L1-I misses. It is also a gain: the modeled L1-I misses drop 15.2 % on
  nsichneu and 17.1 % over all 20 benchmarks. On hardware, L1-I misses drop 21 % (nsichneu) and 9 % (cubic), op-cache
  misses drop 24 % (nsichneu), and L1-BTB misses drop 77 %. The cost is +3.3 to +4.4 % arena bytes over the 20 benchmarks
  (+5.7 % for nsichneu) and nothing else. The boundary store's reserve per 48 bytes gains margin, because the bytes
  per block grow.
- **Where it belongs: a later item, not feature 3.** Feature 3 holds its done limit (+2.2 % < 3 %), and the slowdown is
  not its encodings. Block alignment is a mechanism of its own, with its own cycles A/B on all 20 benchmarks.

## Evidence
Runners (each built with the old binary removed first; [runners.txt](runners.txt)). `bench-base` and `bench-f3` equal
the feature's runners byte for byte (c6046a4e..., da65c3ae...). The `*s` and `*a` runners carry
[study.patch](study.patch) (branch `study/nsichneu-f3`, commit 48e388136). It adds `SIM_SHIFT`, bytes after the stubs,
and `SIM_ALIGN`, the block alignment; with neither set, they place code as the base does.

**The layout** (profile runner, block map of the bench build): the same 688 blocks in the same order, 18 shorter
(staged LDM/STM blocks, by 16 or 32 bytes after alignment), and start shifts of -32 bytes for 633 blocks. Start phases
mod 64 stay uniform (173/177/170/168 against 168/163/174/183). A hot block runs 17 to 23 instructions over about
105 bytes from its start: the budget check, the access, the compare, and the flag stores up to the chained jump.
It touches 2 lines from phase 0 or 16 and 3 lines from phase 32 or 48 ([perblock.txt](model/nsichneu/perblock.txt):
block 0x8000388, 2,462 to 3,693 line visits in 1,231 runs). With feature 3, 504 of the 632 executed blocks change:
+317,597 visits and -302,826, net +14,771.

**The model** ([cg.py](cg.py): callgrind `--cache-sim=yes`, the I1 32 KiB 8-way 64 B of budget/estimate/measure.py,
which `cg.py` loads from the feature branch's spikes; setarch -R; the gate window of nsichneu)
([summary.txt](model/nsichneu/summary.txt)):

| layout | base | feature 3 |
|---|---|---|
| align 16, shift 0 | 1,990,574 | 2,005,352 |
| align 16, shift 16 | 2,006,576 | 1,990,580 |
| align 16, shift 32 | 2,005,347 | 1,990,578 |
| align 16, shift 48 | 1,990,573 | 2,006,580 |
| align 32 | 2,124,789 | 2,124,786 |
| align 64 | 1,687,749 | 1,687,745 |

All 20 benchmarks, align 16 against 64 ([table.md](model/all20/table.md)): the modeled misses -15.6 % (base) and
-17.1 % (feature 3). Feature 3 at align 64 is below the base in every benchmark with more than 1,000 misses. The base
at align 64 is above it in two: picojpeg (+18.8 %, 19,636 misses) and slre (+36.7 %, 9,251), so 64 is not free of
set effects on small footprints. The arena grows +4.4 % (base) and
+3.3 % (feature 3). Without alignment, feature 3's own placement moves benchmarks with few misses by up to ±59 %
(slre, nbody). That is the same luck, on counts too small to matter.

**Hardware** ([summary.txt](ab/summary.txt)): abv2.py is the feature's abv.py with extra events
(`EXTRA=name:rawconfig`). Each benchmark ran 10 or 15 interleaved rounds on the quietest core, and a run was repeated
up to 6 times when its SMT sibling was busy; the counters below are the minima.
- `real.json`, base/base2/f3, 10 rounds: cycles base2 -0.5 %, f3 +1.55 %.
- `shift.json` and `swap.json`: shifts 0/16/32/48, L1-I misses (event 0x18E/0x18) and op-cache misses (0x28F/0x04).
- `align.json`: base, f3, and both at align 64 on nsichneu, cubic, and nettle-sha256. L1-I misses: nsichneu 1198 M,
  1235 M, 952 M, 951 M; op-cache misses: 1121 M, 1155 M, 854 M, 857 M.
- `branch.json`: L2-BTB predictions (0x8B) 29.3 M, 34.8 M, 6.6 M (f3 at align 64); mispredictions (0xC3) 0.04 M,
  0.01 M, 0.03 M; L1-iTLB misses (0x84) 56.2 M, 56.6 M, 60.4 M.

## Limits
- **The cycles of this study are noise.** The machine's 1-minute load was 17 to 34 from 22:22 to 23:43. Every run
  after the first, all 210, had its SMT sibling over 10 % of the dispatch slots (median 38 to 54 %). The cycle
  columns of shift, swap, align, and branch show swings of up to ±25 % between identical binaries. The +2 % stands on
  feature 3's own three runs, and on the counters and the model here. Align 64's cycle gain is not measured: it needs
  the all-20 A/B on a quieter machine.
- Under a busy sibling the counters are inflated too, because the L1-I, op cache, and BTB are shared between the two
  threads. Only their minima and their direction are used, and the deterministic model decides.
- Valgrind models neither the next-line prefetch nor the op cache. On hardware, the share of misses that align 64
  removes is larger than the model's (21 % against 15 %).
