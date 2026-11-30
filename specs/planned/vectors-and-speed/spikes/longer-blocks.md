# Feature 10: the spike, blocks across direct branches

Status: built and measured, in instructions and cycles ([Cycles](#cycles)). The spike of [feature
10](../longer-blocks.md), on `7bbe86aad`, code `2084a1f8f60e9402a219deb006f21c387a2d86b7`, branch
`study/longer-blocks`. "Model" is the d3 row of [the bound](longer-blocks-bound.md).

Both variants are correct by every test below. The generated code gains what the model said, to 0.07 points of the
window. Compiling and the rule's bookkeeping cost more than it said: over all 20, one gate run costs +0.97 % (V2,
model +0.01 %) and +3.56 % (V3, model +2.15 %); a long run gains 1.11 % and 3.68 % (model 1.07 % and 3.68 %).

## What is built
- **V2:** a block goes on across B and BL outside an IT block. **V3:** across conditional branches and CBZ/CBNZ too,
  in the statically guessed direction (a target at or below the branch is taken). `SIM_ACROSS` at the build is 0, 2,
  or 3 (also by default). **v0**, with 0, goes across nothing: its generated code, blocks, entries, and patches are
  today's in every run, so it shows what the spike's own code costs.
- **The rule d3:** `Translate::translate_across` gets the engine's answer for a key (no block starts there, at most
  one compiled block holds it); the block also ends where the next key is already in it, and at the cap. `Copies`, a
  table of the translation cache's kind, counts the copies by (pc, ITSTATE) and is cleared with the cache.
  `Translate::translate` goes across nothing, so tests that call it see today's blocks.
- **A block for one stop** goes across everything up to the stop's count, and counts nothing.
- **A side exit** is a cold path with the tracker and the known ITSTATE word as they were at the jump; it stores the
  flags and gives back the budget. `max` is the dearest of the last exit and the side exits of branches guessed not
  taken.

**The note against the code, before code.** No mechanism was inexact, so there was no question. A chained side exit
leaves with a patch armed, and that is safe: a patch is armed only with `left <= max`, so any later entry of that
block within the same run leaves as `Partial` before it reaches the patch. A target that can't be fetched needs no
lookahead: the block ends at the failed fetch with a chained exit of the same cost as the branch's.

**Simplest exact forms taken:** the resume lookup is today's (188 bytes back); the copies are a second 32 MiB zeroed
table; the keys are collected in `BlockOut`.

## Correctness
- **The property** (first commit, `1a8722d61c91e5235b5d275e0b8495763b9d64e9`,
  `crates/sim-model-cortex-m/tests/props/`): random structured programs at cap 48 against cap 1, at random deadlines,
  over the note's list, with changes of the flags or the pc between stops and flushes: 2 048 programs, and 150 000
  programs once for each variant on the final code. It passes.
- **It can fail:** of 18 mutants of the first build, 16 are killed (side exit's flags, ITSTATE word, or stores;
  refill; max; both exits' cycles; both senses of the tests; the guess's target; the clobber; IT blocks; liveness; the
  patch; a resume's charge). One is equivalent (a direct branch outside an IT block is never resolved) and one didn't
  compile (the copies not cleared on a flush), so that has no verdict; it would change cost, not behavior.
- **The variants had no wrong result** in any test. The measurements found two defects of cost, both fixed: a block
  for one stop was formed whole, across branches, and then cut (aha-mont64, a stop every cycle: +55 %), which today's
  code does too, so v0 is now cheaper than today per stop; and each instruction past a branch was looked up in the
  block though only a pc at or below the highest one can be in it. A third change keeps `Effects` in two registers.
- **Also passing in both:** the ISA vectors, the slicing properties, feature 9's tests but one (the fourth row below),
  its two invariants' tests, a test that compiling and stopping allocates nothing, the benchmark tests. Guest cycles
  equal today's in the 20 windows and 20 whole runs, in the 20 bench-build whole runs (long.txt), and in every run of
  the stops and interrupts (stops.txt).
- **Five tests fail, unedited,** in both variants; `./x check` is red by them alone. Each expects today's block
  shapes:

| test | expects | gets |
|---|---|---|
| sim-engine `an_indirect_exit_misses_the_table_once_then_hits` | 3 blocks, 5 entries, 2 patches | 2, 4, 1 |
| sim-engine `the_block_map_lists_each_cached_block...` | blocks at +0, +6, +4 | +0, +4 |
| sim-engine `allocations::compiling_allocates_nothing_once...` | 5 blocks | 3 |
| sim-engine `stops::compiling_a_block_with_local_labels...` | 7 blocks | 3 |
| sim-model-cortex-m `run::the_core_s_translator_holds_the_blocks_it_ran` | 3 heads | fewer |

  The fourth is in feature 9's test file. The two allocation tests, the third and the fourth, stop at their block
  counts, so the study's own test stands in for them. `SIM_ACROSS=0` passes every test and fails one clippy lint, on
  the constant compared.

## Instructions
Host instructions against today, callgrind, measured / model ([compare.txt](longer-blocks/compare.txt), per benchmark
too; classes in [overhead-today.txt](longer-blocks/overhead-today.txt), [-v2](longer-blocks/overhead-v2.txt),
[-v3](longer-blocks/overhead-v3.txt); overhead.py needed no change). The long run is perf's whole process on the bench
build, today's 173.3 G ([long.txt](longer-blocks/long.txt)), beside the model's generated code of one gate window.

| | | CoreMark | nsichneu | aha-mont64 | st | all 20 |
|---|---|---|---|---|---|---|
| **V2** | window | +8.25 / +7.23 % | +0.02 / +0.01 | +0.15 / +0.03 | -0.53 / -0.62 | **-0.39 / -0.53** |
| | whole run | +8.25 / +6.66 | +1.31 / -0.01 | +1.60 / +0.91 | +1.84 / +0.74 | **+0.97 / +0.01** |
| | long run | -0.47 / -0.42 | 0.00 / 0.00 | -0.03 / -0.03 | -0.68 / -0.67 | **-1.11 / -1.07** |
| **V3** | window | +5.20 / +3.86 | -0.85 / -0.94 | -9.63 / -9.87 | -2.53 / -2.48 | **-2.80 / -2.92** |
| | whole run | +8.28 / +6.21 | +21.27 / +17.95 | -4.65 / -5.65 | +3.39 / +1.98 | **+3.56 / +2.15** |
| | long run | -7.43 / -6.22 | -1.25 / -1.30 | -10.26 / -10.28 | -2.70 / -2.55 | **-3.68 / -3.68** |

The whole run gets cheaper for 5 benchmarks (V2) and 6 (V3); no long run gets dearer. Windows until the growth is
paid: 2.3 and 2.4 (model 1.2 and 1.9). v0 alone: whole run +0.30 %.

The window's generated code over all 20, the change from today:

| class | today | V2 | V3 |
|---|---|---|---|
| budget checks (charge, `js`, give-back) | 21 467 259 | -1 921 038 | -5 475 929 |
| exits (jumps) | 8 634 027 | -960 675 | -2 634 398 |
| flag stores before an exit | 19 151 947 | -469 226 | -5 369 795 |
| flag stores before an access | 8 619 983 | +135 306 | +1 893 570 |
| other flag stores | 14 817 841 | +73 681 | +421 697 |
| guest work | 116 094 852 | -115 300 | +54 629 |
| access moves | 13 188 489 | -9 480 | -124 530 |
| the rest | 94 025 477 | -10 | +2 536 |
| **generated code** | **295 999 875** | **-3 266 742** | **-11 232 220** |

## Against the model, item by item
- **The blocks are the model's:** each of V2's 4 239 and V3's 3 595 blocks holds exactly the model's instructions, and
  so do the counts of edges asked about (1 482 and 5 714).
- **Exact in the window and the whole run:** charges and `js`, jumps, give-backs. **Flag stores:** V2 11 000 fewer
  removed than the model's 271 239, V3 215 434 more than its 2 839 094 (cubic, minver, nbody, st, ud). **Flag loads
  and dropped computation:** V2 65 309 more saved, V3 14 709 fewer. In all the generated code is 54 309 and 200 725
  better. I didn't trace the flag stores' difference; those benchmarks are the soft-float ones, and the bound says
  flag places in IT blocks are approximate.
- **Compiling,** whole runs: V2 +6.48 M (model +3.94 M), V3 +25.76 M (model +21.72 M). **Dispatch,** with the marks:
  V2 +1.17 M (model -0.21 M), V3 +1.20 M (model -0.73 M). Where the 3.9 M and 6.0 M too little are:
  - v0's own code, 1.1 M: 0.65 M compiling, 0.47 M dispatch.
  - The marks: the count itself is 1.1 M and 1.5 M, 38 host instructions each (assumed 10).
  - The rest is in forming and writing the longer blocks: not split further.
- **Code bytes** are off by +1.4 and -1.5 % of today's.

| whole runs, all 20 | today | V2 | V3 |
|---|---|---|---|
| blocks | 4 752 | 4 239 (-10.8 %) | 3 595 (-24.3 %) |
| guest instructions compiled | 26 208 | 28 812 (+9.9 %) | 39 118 (+49.3 %) |
| compiling | 52.95 M | 59.44 M (+12.2 %) | 78.72 M (+48.7 %) |
| a block / a guest instruction | 11 143 / 2 021 | 14 021 / 2 063 | 21 897 / 2 012 |
| code bytes | 2.98 MB | +5.9 % | +30.8 % |
| code bytes a block | 627 | 744 | 1 085 |
| copies of an instruction | 1.19 | 1.30 | 1.64 |
| granules a block: mean, 90 %, most | 1.83, 3, 12 | 2.21, 4, 12 | 2.94, 7, 12 |
| granules in several blocks | 64.1 % | 68.9 % | 68.4 % |
| blocks a granule: mean, most | 1.97, 6 | 2.13, 7 | 2.31, 7 |
| minor page faults, CoreMark / nsichneu / st | 355 / 427 / 255 | 447 / 486 / 392 | 469 / 603 / 413 |

By benchmark, compiling grows by 34.1, 2.8, 19.0, and 18.7 % with V2 and 56.8, 85.2, 53.8, and 47.9 % with V3
(CoreMark, nsichneu, aha-mont64, st).

**How blocks end** (window entries, today / V2 / V3): a conditional 59.4 / 66.1 / 33.0 %, a B or BL 13.2 / 3.1 / 8.4
%, a loop whose head is the block's start 17.3 / 19.5 / 28.0 %, one whose head is inside 1.2 / 1.4 / 4.0 %, an
instruction already in the block 0 / 0 / 4.4 %, the cap 1.0 / 1.1 / 3.5 %, an indirect exit 7.4 / 8.3 / 18.3 %.
Entries: 9 243 633, 8 283 114, 6 609 739.

## Stops and interrupts
Feature 9's runners on the gate's ELFs ([stops.txt](longer-blocks/stops.txt)). N = 1 runs on the four named benchmarks
only, to bound the time. All 20, `steps`; v0 for today, whose runner has no such counters:

| N | | blocks kept, over N = 0 | compiled for one stop, a stop | resumes not found, a stop | host instructions a stop | all, against today |
|---|---|---|---|---|---|---|
| 100 | v0 | +1 | 0.0336 | 0.0002 | 2 416 | -4.16 % |
| | V2 | +210 | 0.0432 | 0.0004 | 2 662 | +4.22 % |
| | V3 | +328 | 0.0404 | 0.0005 | 2 715 | +6.37 % |
| 1000 | v0 | +0 | 0.0370 | 0.0005 | 2 441 | -1.96 % |
| | V2 | +119 | 0.0433 | 0.0018 | 2 678 | +1.91 % |
| | V3 | +220 | 0.0412 | 0.0024 | 2 777 | +4.98 % |
| 4000 | v0 | +0 | 0.0332 | 0.0018 | 2 433 | -0.41 % |
| | V2 | +80 | 0.0405 | 0.0054 | 2 707 | +1.58 % |
| | V3 | +155 | 0.0381 | 0.0069 | 2 904 | +4.83 % |

- `irq` compiles the same blocks plus the handler (20 over the 20 runs).
- **N = 1,** host instructions a stop, v0 / V2 / V3: CoreMark 2 026 / 2 094 / 2 192, nsichneu 1 588 / 1 610 / 2 708,
  aha-mont64 3 653 / 3 856 / 4 427, st 2 691 / 2 743 / 3 523. V3 against today: +6.8, +68.5, +3.4, +31.1 %.
- **A lost resume is rare and stays so:** it compiles a block at its pc, which the next one finds: 426 of 926 129
  stops with V3 at N = 100 (v0: 168, the 40 of two heads a run among them). What grows is a found resume: fewer heads
  start blocks, so the search goes further back, and each block on the way has more boundaries to scan.
- **A lookup by range** would end both: the copies' table already has a slot for each (pc, ITSTATE); with the boundary
  of the last block that holds it there, a resume is one probe, also past a branch, and lost only where the flags
  contradict a constant or the cycles are saturated.

## What a product version needs beyond this
1. The resume lookup above, and the key as that lookup's, not a second table of 32 MiB (17 to 176 more page faults a
   run on four benchmarks, with the code).
2. The rule as a crate interface the human agrees: `translate_across` and `BlockOut::hold`, or the formed keys given
   to the engine.
3. The invariants' tests over blocks across branches (`exit-within-max`, `no-jump-into-a-patch` run today's shape
   only; here the property covers the first by its panic, the second by its stops), the invariant that a patch armed
   at a side exit is never reached, and the five tests' new values.
4. `Boundaries::find` takes the first boundary of a pc; a pc twice in a block, in and out of an IT block, finds one
   and else compiles.
5. The `#[inline(never)]` and the counters of the study (`__private::Study`, `guest`) go; the marks and the forming
   are worth a pass.
6. The variants' constant goes; translator.md's text on block ends, the static guess's decision (principles.md,
   "Optimizations").

## Cycles
[`cycles.py`](longer-blocks/cycles.py) is study/byte-reads' script with these variants, the note's rule, and the whole
run's CPU time; its output is [cycles.txt](longer-blocks/cycles.txt), the raw runs
[cycles.json](longer-blocks/cycles.json) and [cpu.json](longer-blocks/cpu.json).

```text
X=specs/planned/vectors-and-speed/spikes/longer-blocks/cycles.py
uv run --no-project $X run RUNNERS OUT && uv run --no-project $X cpu RUNNERS OUT && uv run --no-project $X report OUT
```

**The rounds** (2026-11-30, 23:38 to 23:50 UTC): 8 of today, V2, V3, and today again, bench build. No idle clock and
no clock check (the human's decision); each run's clock is recorded, medians 4.53 to 4.55 GHz. 9 of 649 runs were
refused by the quiet checks and repeated; the load average was 1.0 to 2.2. Guest cycles are equal in all 20
benchmarks. The floor, the largest A/A of any benchmark, is 0.52 % (minver); the A/A of the total is 0.03 %.

Promised by the long run's instructions, given by the window's cycles (A/A):

| | V2: instructions / cycles | V3: instructions / cycles | A/A |
|---|---|---|---|
| CoreMark | -0.47 / 0.00 % | -7.43 / -8.06 % | +0.24 % |
| nsichneu | 0.00 / +0.16 % | -1.25 / +0.65 % | +0.44 % |
| aha-mont64 | -0.03 / -0.14 % | -10.26 / -3.03 % | -0.02 % |
| st | -0.68 / -0.17 % | -2.70 / -1.12 % | -0.30 % |
| **all 20** | **-1.11 / -0.54 %** | **-3.68 / -2.31 %** | -0.03 % |

- **CoreMark:** V2's gain in instructions gives no cycles; V3's gives more cycles than instructions.
- **nsichneu:** V2 within the A/A; V3 takes 0.65 % more cycles for 1.25 % fewer instructions.
- **aha-mont64:** V3's 10.26 % fewer instructions give 3.03 % fewer cycles.
- **st:** both give less than half of what the instructions promise; V2's 0.17 % is within the A/A.
- **The total:** V2 gives half, V3 63 % of the promise. The largest gains are slre -16.31 % (V3), statemate -8.30 %
  (V3) and -6.27 % (V2); the largest loss is nettle-sha256, +8.19 % with V3 for 0.97 % fewer instructions, which no
  count here explains.

**The whole run's CPU time,** gate build, user and system, 100 interleaved runs each, medians: V2 **+3.86 %**, V3
**+5.88 %** over the 20 (today 89.3 ms). The A/A is 0.68 % for the total and at most 7.82 % for a benchmark (minver).
These runs of 3 to 6 ms have no quiet check, and their split into user and system is too coarse to use (A/A up to 29.6
% for user, slre). V2's instructions there rise by 0.97 %; page faults and larger code aren't in that count.

**The decision rule.** It pays if the total window cycles drop beyond the floor, no benchmark gets slower beyond it,
and the whole run's CPU time doesn't rise beyond its own. The note doesn't say which A/A the CPU time's own is, and
the answer turns on it:

| | total window cycles | slower beyond 0.52 % | CPU time, largest A/A of any benchmark (7.82 %), the script's choice before the runs | CPU time, A/A of the total (0.68 %) |
|---|---|---|---|---|
| V2 | -0.54 %: beyond, by 0.02 points | none | +3.86 %: within, so it pays | beyond, so it doesn't pay |
| V3 | -2.31 %: beyond | nettle-sha256 +8.19 %, nettle-aes +1.27 %, nsichneu +0.65 % | +5.88 %: within | beyond |

V3 doesn't pay under either reading, by its three slower benchmarks. V2 pays under the script's reading and not under
the other. The script's reading is the lenient one: it holds a total against the worst single benchmark, which is
noisier than any total. Benchmark by benchmark, V2's CPU time rises beyond 7.82 % for CoreMark (+10.90 %), minver
(+11.64 %), nbody (+8.11 %), and qrduino (+8.80 %).

## Files and commands
Runners, of the gate's `release` profile: `today` is `7bbe86aad` with `steps.rs` and `irq.rs` of feature 9, V2, V3,
and v0 the code above. Their sha256 is in [`runners.txt`](longer-blocks/runners.txt); each example is `bench`,
`profile`, `steps`, or `irq`.

| File | Holds |
|---|---|
| [`steps.rs`](longer-blocks/steps.rs), [`irq.rs`](longer-blocks/irq.rs) | the runners, for `crates/sim-model-cortex-m/examples/` at the build only |
| [`compare.py`](longer-blocks/compare.py), [`compare.txt`](longer-blocks/compare.txt) | the spike against the model |
| [`stops.py`](longer-blocks/stops.py), [`stops.txt`](longer-blocks/stops.txt) | the stops and interrupts |
| [`long.py`](longer-blocks/long.py), [`long.txt`](longer-blocks/long.txt) | the long runs |
| [`cycles.py`](longer-blocks/cycles.py), [`cycles.txt`](longer-blocks/cycles.txt) | the cycle rounds and the CPU time |

```text
S=specs/planned/vectors-and-speed/spikes/longer-blocks
cp $S/*.rs crates/sim-model-cortex-m/examples/     # and remove them after the builds
for v in 0 2 3; do SIM_ACROSS=$v ./x cargo build --release -p sim-model-cortex-m --examples --features testing \
  --target-dir target/v$v; done                     # RUNNERS/<example>-v$v; <example>-today from 7bbe86aad
uv run --no-project specs/planned/vectors-and-speed/overhead/overhead.py collect RUNNERS/profile-v3 ELFS target/cg-v3
# the bound's collect on 7bbe86aad with longer-blocks-bound.patch gives SEAM_OUT (longer-blocks-bound.md)
uv run --no-project $S/compare.py guest RUNNERS ELFS target/guest
uv run --no-project $S/compare.py report target SEAM_OUT ELFS target/guest > $S/compare.txt
uv run --no-project $S/stops.py run RUNNERS ELFS target/stops
uv run --no-project $S/long.py run RUNNERS BENCH_ELFS target/long
```
