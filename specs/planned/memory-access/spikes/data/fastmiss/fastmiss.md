# Fast miss and the Rust bookkeeping of the hybrid map routine (feature 17, measurement)

Not merged. Branch `fastmiss` (35ca9ff9d, two commits on `fastpath-routine` 089328d9f) in worktree
`agent-a72046db60d9a937b`; scripts, raw numbers, dumps in `target/scratch/fps/` (copied from `agent-af304ae2ba091e78f`,
plus `u585p-bin.sh`, the firmware's callback variants `cb-reads`/`cb-writes`), the tree model in `target/scratch/py/`.
Host instructions under callgrind (window = generated + Rust). own, hybrid: the numbers of `maproutine.md`, same
counts; helper: `fastpath-routine` built with `FASTPATH_NO_ROUTINE`.

## Tables

### 1. The 22 baselines against main's translator, % (per access) — `fps/vsmain-fastmiss.md`

| benchmark | own | hybrid | **fastmiss** |
|---|---:|---:|---:|
| coremark | +1.84 (+0.39) | **+2.03 (+0.43)** | **+1.78 (+0.37)** |
| embench (19) | +0.01 to +0.04 | +0.01 to +0.05 | +0.01 to +0.04 |
| membench-system | +0.08 | +0.28 | +0.03 |
| membench-arrays | -0.00 | +0.03 | -0.00 |
| **within 2 %** | **22 of 22** | 21 of 22 | **22 of 22** |
| worst margin (2 % less the worst) | 0.16 (coremark) | -0.03 | **0.22 (coremark)** |
| the 20 together | +0.13 % | +0.15 % | +0.13 % |
| the 55 against df1c8ae8a | -44.73 % | -44.71 % | -44.74 % |

CoreMark's window 17 228 365 against own's 17 237 653 (-9.3 k) and hybrid's 17 270 071 (-41.7 k); `generated` equal to
own's. Bench machine (no small range): poll-short 82 967 785 (own 82 967 956), poll-long 85 912 976 (85 913 147),
membench-code 109.55 M (109.58 M).

### 2. The seven maps' worst regret (`tables.py rm ...`)

| group | own | hybrid | fastmiss |
|---|---:|---:|---:|
| {own, hybrid, fastmiss} | 0.03 % (u585s) | 0.07 % (u585s) | **0.00 %** |
| the note's group {map, cache, merge, own, hybrid, fastmiss} | 1.65 % (g0) | 1.68 % (g0) | **1.64 % (g0)** |

Sum of the 12 windows per map against own: -0.00 % on six maps, -0.02 % on u585s (hybrid +0.02 % on all).

### 3. The full-U585 plain-register map (u585p): cost per access, host instructions

Firmware `fps/fw/plainregs.c`, 60 600 word accesses in the window (101 peripherals × 6 × 100 rounds). Plain: registers
1-2, 4-5, 7-8, over the same loop on SRAM. Callback in a plain target: registers 0, 3, 6, 9-11 (`-DCALLBACK`), over
the helper build's same ELF (the routine's miss overhead). Callback in a target with no plain range: the bench blocks
at `0x4040_x000` (the register benchmarks), over the helper build, per access of the benchmark.

| access | helper | hybrid (current routine) | **fastmiss** | fastmiss, every gap a leaf |
|---|---:|---:|---:|---:|
| plain read (over SRAM) | +99.5 | +27.6 | **+28.3** | +29.7 |
| plain write | +108.3 | +24.6 | **+25.3** | +26.7 |
| callback read in a plain target (over helper) | 0 | +27.5 | **+28.1** | +29.6 |
| callback write in a plain target | 0 | +24.5 | **+25.1** | +26.6 |
| poll-short, bench blocks (per access, over helper) | 0 | +23.6 | **+14.3** | +14.3 |
| poll-long, bench blocks | 0 | +28.9 | **+18.9** | – |

fastmiss = gaps of 64 KiB or more as leaves, gap weight 16 (defaults); "every gap" = `FASTMISS_T=0` (45 gaps).

The 12 benchmarks on u585p, window, M:

| benchmark | own | helper | hybrid | **fastmiss** | fastmiss / own | fastmiss / hybrid |
|---|---:|---:|---:|---:|---:|---:|
| poll-short | 126.7 | 126.7 | 151.7 | 141.9 | **+12.0 %** | -6.5 % |
| timebase | 154.2 | 154.1 | 170.5 | 160.6 | +4.1 % | -5.8 % |
| status | 164.9 | 164.7 | 170.1 | 160.5 | -2.6 % | -5.6 % |
| items | 226.7 | 226.6 | 212.6 | 202.4 | -10.7 % | -4.8 % |
| writes | 129.4 | 129.4 | 154.4 | 144.4 | +11.5 % | -6.5 % |
| config | 254.4 | 244.1 | 190.3 | 179.8 | -29.3 % | -5.5 % |
| poll-long | 126.4 | 126.3 | 155.5 | 145.5 | **+15.1 %** | -6.5 % |
| registers | 145.6 | 144.8 | 163.1 | 153.1 | +5.1 % | -6.1 % |
| coremark | 20.04 | 19.09 | 17.39 | 17.34 | -13.5 % | -0.3 % |
| arrays-dot | 27.71 | 26.92 | 17.52 | 17.50 | -36.8 % | -0.1 % |
| statemate | 11.26 | 11.24 | 9.96 | 9.96 | -11.6 % | -0.0 % |
| membench-code | 211.2 | 189.8 | 218.3 | 206.9 | -2.0 % | -5.2 % |

### 4. Code size and translation

| | hybrid | fastmiss | fastmiss, rel32 only (`FASTMISS_LONG`) | fastmiss, every gap |
|---|---:|---:|---:|---:|
| the six routines on u585p, bytes | 83 390 | **62 654 (-24.9 %)** | 77 758 (-6.8 %) | 64 574 |
| the table (305 × 32 B) | 9 760 | 9 760 | 9 760 | 9 760 |
| a site's cold path on u585p | 13 B | 13 B | 13 B | 13 B |
| generated code, 53 benchmarks, CPU-only (own 9 205 440 B) | 9 208 960 | 9 208 960 | – | – |
| translation on CoreMark, `Engine::block` incl. (own 2 692 055) | 2 705 511 (+0.50 %) | **2 702 888 (+0.40 %)** | – | – |

Short jumps alone save 19.4 % of the routines (77 758 → 62 654 B); the tree itself 6.8 % (no leaf test for the gaps).
Per site nothing changed (the cold path is own's on the CPU-only machine, `call` + `jc` on u585p).

## What changed

1. **The tree over windows** (`crates/sim-engine/src/routine.rs`). Per small range, the window of its target(s)
   (`Source::window`, from `C::TARGETS`). The routine's tree has as leaves the windows that hold routine ranges and
   the gaps of 64 KiB or more between them (`FASTMISS_T`), split by weight (window: its range count, gap: 16,
   `FASTMISS_W`). A gap leaf is `ret` (reached by a taken `jae`, CF clear) or `clc; ret` (fell through). A window leaf
   tests the alignment once (Device memory), then a balanced tree over its own few ranges, each the range's test as
   before. An address in a smaller gap goes on to the window below it and misses in a range's limit test.
2. **Short jumps**: every tree `jae`, window `jnz`, and leaf jump is rel8 where its target is within 127 bytes; the
   writer reckons each subtree's bytes first (leaf, `cmp`, `test` sizes measured on a scratch assembler) and asserts
   the emitted bytes equal the reckoning.
3. **Refresh only on a change** (`native.rs`): after a translation the refresh visits only the writable ranges whose
   targets may hold code (read-only flash dropped from that list), compares each part's "bytes below the translated
   range" with the last refresh's, and returns at once where none moved (no words, no table write). On CoreMark the
   refresh falls from own's 47 250 to 17 775 (453 calls), hybrid's was 58 500.
4. **Cold path**: the routine's lookup is done once per cold path and shared; a signed load's extra label only where a
   routine exists. Emission is still +10.8 k over own on CoreMark (`other_regions` +5.6 k, `into_out` +5.2 k: the
   lookup and the `len < LARGE` test per site), and `execute` +8.7 k (the refresh's call shape); the refresh's -29.5 k
   more than pays for both, net -9.3 k against own.

## Tests

- Unit tests (`./x cargo nextest run --workspace --exclude sim-model-cortex-m`, `-p sim-model-cortex-m --lib`): the 29
  that fail on `fastpath-own` fail the same (`target/scratch/fails-fastmiss.txt` ⊇ `fails-own-s.txt`, nothing else
  but the next item); `sim-model-cortex-m --lib` 13 of 13; the `unit` binary of `sim-model-cortex-m` doesn't compile,
  as on `fastpath-own`. The three `compile_rules` (trybuild) time out under nextest's 10 s and pass under `cargo test`.
- The benchmark-test binaries need `SIM_BENCH`; with it, every benchmark test fails in the harness at
  `harness.rs:67` (output read from `sram.bytes()`, empty since the study moved the bytes into the region), the known
  study break, before any comparison. **The `flushes` test passes.** No test was edited.
- `./x bench`'s verdict checks every membench output line: passed.

## Findings

1. **All 22 within 2 %**: CoreMark +1.78 % (own +1.84 %, margin 0.22); the Rust bookkeeping is gone and below own:
   CoreMark's window 9.3 k under own's, the 20 together +0.13 % as own. Worst regret on the seven maps 0.00 % in
   {own, hybrid, fastmiss}, 1.64 % in the note's group (target 1.7 %).
2. **A callback access to a target with no plain range now misses after the target search**: -9 to -10 per access
   (poll-short +23.6 → +14.3 over the helper, poll-long +28.9 → +18.9); the register benchmarks -4.8 to -6.5 % against
   hybrid, but still +4 to +15 % against own on poll-short, poll-long, writes, timebase (own sends them to the
   helper: own equals the helper within 0.1 % on these).
3. **A callback register inside a plain target does not get cheaper**: +28.1 read / +25.1 write over the helper,
   hybrid +27.5 / +24.5. The window level adds no compare a range tree didn't already make (log2 101 windows + log2 3
   ranges ≈ log2 303 ranges), and a miss at a callback register between plain ones still needs its neighbour's limit
   test; the gap leaves cost the windows below them ~0.3 levels (+0.7 per plain access, +28.3/+25.3 against
   +27.6/+24.6). Making every one of the 45 gaps a leaf (so that every callback-only target misses at once) costs
   +2.1 per plain or in-target callback access and gains nothing for the bench blocks (`py/depth.py` models it).
4. What would cut the in-target cost is not a better tree (the comparison tree is within ~1 level of a two-level
   table dispatch once the table's bounds test and indirect jump are counted, `rdx` being the store's value): it is a
   per-site answer (the `cache` scheme) or no call for sites the translator knows hit callbacks. Not measured.
5. Code: the routines 25 % smaller (83.4 → 62.7 KB), most of it from rel8 jumps (19.4 %); translation +0.40 % over own
   on CoreMark (hybrid +0.50 %).
