# Spike: block placement measured

Status: the report of [feature 7](../placement-spike.md), a spike on `profile`'s tip 376b225d2 ("docs(lean-code):
feature 7's spike, agreed"); study code on branches, no product change. Feature 5's kept stop blocks aren't in this base:
the model runs again if feature 5 lands before the decision. Files in [placement/](placement/), scripts with `ROOT` in
place of the machine's paths. The human decides from it what is built.

## Short answer
- **Variant 2, every block aligned to 64 bytes** (one line, arena.rs `ALIGN`): modeled L1-I misses -16.0 % over all 20
  (-14.7 to -16.0 % at the four shifts), no loss by the rule. Cycles over all 20 -1.33 % (A/A +0.30 %), nsichneu -8.3 %,
  cubic -3.3 %; three benchmarks slower than their A/A in the run of all 20 (nbody, nettle-sha256, slre), each within
  its A/A when rerun alone in 10 rounds. Arena bytes +4.5 %; the stops' cost and the host instructions unchanged; no
  flush.
- **Variant 3, aligned where it saves a line:** keeps only two thirds of 2's gain in the model (-10.8 %) for +1.4 %
  arena bytes, and loses on minver at all four shifts (+3,221 misses over today's worst, 0.13 % of its cycles against
  its A/A 0.10 %). It doesn't go to cycles.
- **The executed cold paths that variant 4 moves are a small share:** 0.00 % of the executed bytes over all 20, at most
  0.02 % (coremark); 3.0 % of the distinct executed bytes. Variant 4 was built.
- **Variant 4, the cold paths apart and the hot code at 64 bytes:** the most in the model (-23.5 %, -22.4 to -23.5 %
  at the shifts), no loss by the rule; cycles over all 20 -1.94 % (A/A +0.30 %), nsichneu -11.3 %, cubic -4.7 %. It
  loses on coremark: +2.2 % against an A/A of 0.6 % in the run of all 20, +1.9 % against 1.7 % alone in 10 rounds. It
  costs +7.0 % arena bytes, 200 lines of change across three crates, `BlockOut`'s crate interface, and in the study
  code +8.6 % host instructions over the whole runs (compiling) and +117 a stop. One unit test fails, by layout only
  ([Correctness](#correctness)).
- **The ceiling, aligning only the blocks hot in a previous run:** the same misses as variant 2 (-16.1 %, every block
  that ran in the window; -15.7 %, the blocks of 99 % of its instructions) for +3.4 % and +2.2 % arena bytes against
  2's +4.5 %. A hotness mechanism saves 1 to 2 points of arena bytes and no misses: not worth a design.
- **Recommendation:** build variant 2. Of the variants measured in cycles it is the only one without a loss, and its change is
  one constant. Variant 4 gains another 0.6 points of cycles and 7.5 points of modeled misses, but loses on coremark
  and changes a crate interface; it would need a design note and its coremark loss explained first.

## Branches and runners
All from 376b225d2 through `study/placement-today`, which adds only the shift seam: `SIM_SHIFT` bytes after the stubs
(study.patch's `fix`, read once at the stubs). Its runners place code as `profile`'s do with the variable unset.

| branch | tip | what |
|---|---|---|
| `study/placement-today` | 1ed7e641c | today: 16-byte alignment, the shift seam |
| `study/placement-2` | 9056ca14c | `ALIGN` 64 |
| `study/placement-3` | bd0c5d4f7 | `BlockOut` records the hot code's end at the first `bind_cold`; the engine pads to the next line where the hot code then touches fewer lines |
| `study/placement-4` | 6540b55c2 | variant 4, below |
| `study/placement-ceiling` | 625fe47bf | the blocks whose guest pc is in `../hot-<SIM_ALIGN>.txt` aligned to 64 (model only) |
| `study/placement-count` | b5adab2f5 | the profile's map lists each block's cold path starts, `s` for a load's flash read |

Each runner built with the old binary removed first by [build.sh](placement/build.sh); the steps runners carry the
budget spike's seams ([budget/seams.py](budget/seams.py), [budget/steps.rs](budget/steps.rs)), uncommitted. sha256s in
[runners.txt](placement/runners.txt).

**Variant 4** as the note states it: the ISA writes the loads' flash reads first, right after the hot code, then every
other cold path; `BlockOut` records the offset of the first cold path that moves (the split) and the rel32 field of
each jump or `lea` to a label (`fixup`, and `fixup_hot` for the hot code's labels `back`, `start`, and `after`, which
can sit exactly at the split). At `place` the engine copies the block into one buffer, writes the hot part at the first
area's next free byte (the next code at the next 64-byte line, as variant 2), the rest at the bottom of a second area
that grows down from the arena's top (aligned to 16), and patches each field whose label lies in the other area. One
`fits` over both areas, `reset` and `take_back` of both; the profile's map gives the arena up to its top and a line
`bytes <first area> <second area>`, so cg.py's address filter takes in the second area.

## Correctness
`./x check`, the property tests (`-P props`, 8), the benchmarks' self-checks and window guest cycles (every cycle run,
600 runs), and the guest cycles and stops of the steps runs equal today's:
- today, 2: pass.
- 3: pass; in the first check two tests timed out at load 38 (`each_condition_after_the_compares_and_adds_matches_the_run_at_block_cap_1`
  and `..._after_the_moves_...`, 10 s), each passing alone in 2.4 and 1.6 s.
- 4: 973 of 974 unit tests pass, among them the stop and resume tests, slicing, and the stop patch's rule
  (`no_jump_lands_inside_the_patch_of_a_boundary` and its little-code twin, which check the one buffer `finish`
  returns; the fixups keep every label's place in the hot code). `the_smallest_blocks_take_at_least_64_bytes` fails:
  `B .`'s block is 16 bytes in the first area (allocations.rs:151). The bound it stands for, the cache sized for an
  arena of 64-byte blocks, holds, since the first area places each block at a 64-byte line; the test measures the
  layout. Not edited (a question below).

## The loss rule in the model
Written before any variant's numbers were compared. Per benchmark, from cg.py's `i1_gen` (the L1-I misses at the
generated code's addresses, gate window) of today at the shifts 0, 16, 32, and 48, and of the variant at the same four
shifts:
- (a) the variant's misses at a shift exceed the most of today's four;
- (b) the misses above that most, times 1.72 cycles, exceed the benchmark's A/A in
  [cycles.txt](lean-code/cycles.txt) (the column `base2`, as a share of the cycles). The extra cycles are a share of the
  gate window's cycles: the window's host instructions (cg.py's `ir`, today at shift 0) over the `ipc` of cycles.txt. An
  A/A printed as 0.0 % counts as 0.05 %, the most it rounds from.

A benchmark loses at a shift where both hold; it loses in the model if it loses at any of the four shifts. A variant
with a loss in the model doesn't go to cycles, but for variant 2 (decision 1).

## The model
[cg.py](nsichneu/cg.py) (I1 32 KiB 8-way, 64-byte lines) on the 20 gate ELFs (35a1f6f80) through
[run-model.py](placement/run-model.py); per benchmark cg.py's lines in [model/](placement/model/), the tables by
[model.py](placement/model.py) in [model.md](placement/model.md). Misses over all 20 against today at the same shift:

| shift | today | 2 | 3 | 4 | ceiling, all that ran | ceiling, 99 % |
|---|---|---|---|---|---|---|
| 0 | 2,817,996 | -16.0 % | -10.8 % | -23.5 % | -16.1 % | -15.7 % |
| 16 | 2,776,877 | -14.7 % | -9.4 % | -22.4 % | -14.9 % | -14.5 % |
| 32 | 2,793,083 | -15.2 % | -10.0 % | -22.8 % | -15.4 % | -15.0 % |
| 48 | 2,788,074 | -15.1 % | -9.8 % | -22.7 % | -15.2 % | -14.8 % |
| arena bytes (shift 0) | 2,657,168 | +4.5 % | +1.4 % | +7.0 % | +3.4 % | +2.2 % |

Today's four shifts span 2,776,877 to 2,817,996 (1.5 %); per benchmark up to a factor of 2.2 (slre 6,700 to 14,689),
the luck the note names. The arena bytes are the blocks with their padding from the first block to the next free byte
(variant 4: both areas), at the end of the gate run.
- **Losses by the rule:** 2 none, 4 none, the ceilings none; 3 minver. Rises past today's worst that stay under the A/A:
  edn under 2 (+84.5 % at shift 0, 1,278 to 2,358 misses), huffbench under 2 and 3 (up to +20.9 % of 751), crc32 under
  4 (+1 or 2 of 39).
- **Variant 4 helps most where loads go to the flash** (the cold paths move out of the lines of the flash reads that
  stay): nettle-aes -96 %, nbody -97 %, minver -95 %, slre -95 %, picojpeg -70 %, against 2's -18 %, -35 %, -72 %,
  -60 %, +16.5 %. nsichneu equals 2 (1,687,749 against 1,687,753): its 1,413 hot lines miss in each pass either way.
- **The ceiling's sets** ([hot.py](placement/hot.py), from today's map at shift 0): every block that ran in the window
  (3,521 of the 4,752 in the maps), or the fewest that hold 99 % of its generated instructions (2,191).

## The executed cold paths
[cold.py](placement/cold.py) on the count branch (its block layout checked equal to today's), the gate windows, table in
[cold.md](placement/cold.md): of the generated code's executed bytes (each instruction's length times its count) the
paths variant 4 moves are 0.00 % over all 20, at most 0.02 % (coremark); the flash reads that stay 4.1 %. Of the
distinct executed bytes the moving paths are 3.0 % (coremark 24.5 %, crc32 11.4 %), of the touched lines 4.2 %.

The share taken is the executed bytes: moving a path costs where it runs, a jump to the second area and the line it
touches there, each time. At 0.02 % at most, the choice of the bound (1 %, say) doesn't matter.

## Cycles
[abv.py](nsichneu/abv2.py) (feature 1's ab.py with the self-checks, guest cycles, and extra events), 5 interleaved
rounds, the minimum, the bench build of cpu-only, the quietest core, a run whose SMT sibling took over 10 % of the
dispatch slots repeated up to 6 times; no wait for the load (the milestone's decision). 2026-12-03 02:04 to 02:36, load
median 20.4, max 45.9; 400 runs, 1008 tries, 172 over the SMT limit after 6 tries. Today twice (`today2`, the A/A).
Extra events: L1-I misses (0x18E/0x18) and op-cache misses (0x28F/0x04). [cycles.json](placement/cycles.json), the
tables by [table.py](placement/table.py). Cycles / instructions in %, against today; `*` past the benchmark's |A/A| in
the same run.

| benchmark | today (M cycles) | today2 | 2 | 4 | SMT share |
|---|---|---|---|---|---|
| coremark | 1,123 | +0.6 / +0.2 | +0.3 / +0.0 | +2.2* / +0.1 | 5 % |
| aha-mont64 | 1,773 | -3.5 / -0.0 | -2.9 / -0.0 | -3.2 / -0.1 | 6 % |
| crc32 | 2,136 | +0.4 / +0.2 | +0.1 / +0.1 | +0.1 / +0.1 | 3 % |
| cubic | 3,022 | +0.2 / +0.1 | -3.3* / +0.1 | -4.7* / -0.1 | 34 % |
| edn | 3,568 | -0.8 / -0.1 | -2.7* / -0.2 | -2.1* / -0.2 | 32 % |
| huffbench | 2,007 | -0.0 / +0.0 | -0.0* / -0.0 | -0.9* / -0.1 | 3 % |
| matmult-int | 2,580 | -1.4 / +0.1 | +1.0 / -0.0 | +1.1 / +0.1 | 21 % |
| minver | 2,392 | +6.8 / +0.1 | -4.6 / +0.2 | -2.8 / +0.2 | 18 % |
| nbody | 1,668 | +1.0 / +0.0 | +1.1* / +0.2 | +1.9* / -0.3 | 10 % |
| nettle-aes | 2,016 | -1.6 / -0.0 | +0.2 / +0.0 | -0.9 / -0.1 | 5 % |
| nettle-sha256 | 1,628 | -1.4 / +0.1 | +2.9* / +0.1 | +1.2 / +0.1 | 16 % |
| nsichneu | 3,470 | +5.1 / +0.0 | -8.3* / +0.0 | -11.3* / +0.1 | 47 % |
| picojpeg | 2,289 | -0.1 / -0.0 | -0.0 / +0.0 | -0.7* / +0.1 | 7 % |
| qrduino | 1,919 | +0.7 / -0.0 | +0.0 / +0.1 | -0.5 / +0.2 | 3 % |
| sglib-combined | 2,081 | -0.4 / +0.2 | -1.6* / +0.1 | -0.5* / -0.0 | 5 % |
| slre | 2,238 | +0.1 / +0.0 | +3.5* / +0.2 | -3.5* / -0.1 | 12 % |
| st | 2,169 | +1.8 / -0.1 | +1.6 / -0.1 | +1.6 / -0.1 | 8 % |
| statemate | 1,281 | +0.5 / +0.1 | +0.2 / -0.1 | -1.1* / -0.2 | 6 % |
| ud | 2,218 | -4.0 / -0.0 | -2.4 / +0.2 | -0.8 / -0.1 | 6 % |
| wikisort | 1,660 | -1.7 / -0.2 | -3.3* / +0.2 | -3.8* / +0.1 | 9 % |
| all 20 | 43,236 | +0.30 / +0.03 | -1.33 / +0.05 | -1.94 / -0.00 | |

The hardware's L1-I misses over all 20: today2 +1.0 %, 2 -16.8 %, 4 -22.0 %; op-cache misses -1.2 %, -11.3 %, -18.3 %
(per benchmark in the tables of table.py). Every self-check passed; the window guest cycles equal today's in every run.

**Flagged,** the benchmarks slower than their |A/A|, rerun alone in 10 interleaved rounds, 02:36 to 02:44, load median
18.6 (flagged-*.json; 160 runs, 64 over the SMT limit after 6 tries):

| benchmark | today (M cycles) | today2 | 2 | 4 | SMT share |
|---|---|---|---|---|---|
| coremark | 1,106 | +1.7 / +0.1 | +1.1 / +0.0 | +1.9* / -0.2 | 6 % |
| nbody | 1,621 | +0.1 / -0.0 | +0.1 / +0.0 | -0.9* / +0.0 | 4 % |
| nettle-sha256 | 1,608 | +1.1 / +0.0 | +0.7 / -0.1 | -0.7 / -0.1 | 18 % |
| slre | 2,171 | +1.5 / -0.1 | +0.3 / +0.0 | -1.2 / -0.0 | 4 % |

Variant 2 is within the A/A on all three of its flagged benchmarks. Variant 4 stays slower on coremark, though its L1-I
misses fall 16.5 % and its op-cache misses 14.7 % there; coremark runs the most moved cold paths (0.02 % of its executed
bytes, 24.5 % of its distinct executed bytes), and its window compiles blocks, which variant 4 makes dearer (below).
Neither cause is measured.

## Arena bytes, stops, and flushes
[budget/stops.py](budget/stops.py) with the steps runners on the 20 gate ELFs, a stop every 100 and 1000 cycles, the
host's `instructions:u`; guest cycles and stops equal in all four variants (the data in placement/stops.json).

| N | variant | blocks compiled per stop | host instructions a stop | flushes |
|---|---|---|---|---|
| 100 | today | 0.0451 | 2,500 | 0 |
| 100 | 2 | 0.0451 | 2,500 | 0 |
| 100 | 3 | 0.0451 | 2,505 | 0 |
| 100 | 4 | 0.0451 | 2,617 | 0 |
| 1000 | today | 0.0478 | 2,519 | 0 |
| 1000 | 2 | 0.0478 | 2,519 | 0 |
| 1000 | 3 | 0.0478 | 2,524 | 0 |
| 1000 | 4 | 0.0478 | 2,642 | 0 |

Whole runs without a stop, all 20: host instructions today 396,376,159, 2 -0.00 %, 3 +0.10 %, 4 +8.56 %; 4,752
blocks and no flush in each. Variant 4's rise is compiling, about 7,100 host instructions a block in the study code
(the copy into one buffer, the label lookups, the patches); its window instructions equal today's. The arena bytes are
in [The model](#the-model); the steps runner's code bytes per boundary, at the least nettle-sha256's: today 63.4, 2 65.0,
3 64.0 (4 counts only its first area there). The boundary store's 64 bytes a boundary are held by 2 and 3.

## Limits
- **The cycles ran under load** (median 20, the milestone's decision): 172 of 400 runs kept a busy SMT sibling, and
  the A/A reaches 6.8 % (minver) and 5.1 % (nsichneu). The flagged reruns ran at load 18.6.
- **The model** has no next-line prefetch and no op cache; on hardware variant 2 cut the op-cache misses by 11 %, 4 by
  18 %.
- **The ceiling's sets are by guest pc**, from the block map, which names no key's other word; every key at a hot pc
  is aligned.
- **Variant 4's compile cost is the study code's**, not the design's: a design would write the two parts in place.

## Questions for the human
1. Build variant 2 as a feature (`ALIGN` 64, its tests and the arena's text)?
2. Variant 4: drop it, or a design note first that explains its coremark loss and its compile cost?
3. Variant 4 fails `the_smallest_blocks_take_at_least_64_bytes`, which measures a block's bytes, not the 64-byte stride
   the cache's sizing needs. If 4 goes on, that test needs rewriting against the stride.
