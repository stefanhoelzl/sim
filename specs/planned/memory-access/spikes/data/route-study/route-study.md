# Route study: several windows in one 16 MB, with the frameless helper

Nothing merged; branches in worktree `agent-a31d0b5f803c1a5a5`, patches in `target/scratch/rs/patches/`, raw outputs in
`target/scratch/rs/` (bench-*.txt, *-bench.txt listings, scale-*.txt, accesses.txt, the scripts).

## Tables

### 1. The realistic bench machine (`route-study-map`, 00b962f98 on c2b35af76)
Flash, SRAM, the U585's 46 nonsecure SVD windows of APB1/APB2/AHB1 in `0x4000_0000`'s 16 MB (TIM2 0x4000_0000 ..
GTZC1_MPCBB3 0x4003_3400, 1 KB to 4 KB each, the RM's gaps), and the five bench blocks as five 4 KB targets at
0x4040_1000/2000/3000/4000/D000: 53 targets, 51 in one 16 MB. A dummy answers BusFault (the route miss it replaces);
the blocks share `BenchPeripherals` (one count) through `read_block`/`write_block`. `ROUTE_STUDY_WINDOWS=N` at build
time gives N windows in that 16 MB instead (N-5 dummies of 1 KB, 2 KB apart). Benchmark tests pass (checksums,
output, cycles); `generated` equal on all 55.

| membench-registers, c2b35af76 | poll-short | timebase | status | items | writes | config | poll-long | mix |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| window M, old machine (one target) | 106.94 | 157.96 | 178.95 | 409.30 | 117.89 | 231.50 | 105.13 | 138.68 |
| window M, realistic machine | 240.01 | 303.88 | 308.43 | 551.69 | 248.70 | 371.14 | 242.32 | 274.67 |
| accesses (helper calls) | 1 060 801 | 1 680 001 | 2 000 001 | 5 710 001 | 1 370 201 | 3 004 403 | 1 010 129 | 1 489 798 |
| of them peripheral (bisected) | 982 605 | 987 005 | 960 002 | 1 026 001 | 1 001 002 | 1 048 812 | 1 008 799 | 999 995 |
| + per access | +125.4 | +86.9 | +64.7 | +24.9 | +95.5 | +46.4 | +135.8 | +91.3 |
| + per peripheral access | +135.4 | +147.8 | +134.9 | +138.8 | +130.7 | +133.1 | +136.0 | +136.0 |

Each peripheral access costs ~135 host instructions more than on the one-target machine: the cold `read_rare`
(~58/access self) and `Routes::bisect` over 53 windows (~69/access). Sum over the 55: 4 819.5 M -> 5 914.0 M (+22.7 %).
This is the new baseline below.

### 2. The schemes, each on feature-13-proto (e47ec2bb5) + the realistic map
Per access = window change / accesses against the realistic baseline (c2b35af76 + map); coremark and dot on the
CPU-only machine against c2b35af76 (instant.md's 807 554 / 215 249 accesses). `generated` equal on all 55 everywhere.

| variant (branch) | poll-short | timebase | status | items | writes | config | poll-long | mix | coremark | dot | sum 55 | windows, best .. least |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| f13 proto, bisection (`route-study-f13`) | -4.2 | -4.4 | -4.5 | -3.3 | -4.5 | -4.1 | -4.0 | -4.2 | -17.76 | -24.73 | -12.68 % | -26.71 % system-calls .. -1.67 % poll-long |
| A, pointer leaf (`route-study-a`~1) | -96.4 | -63.9 | -52.4 | -21.8 | -74.9 | -38.9 | -103.9 | -71.1 | -17.76 | -24.73 | -26.22 % | -43.30 % .. -7.06 % biquad |
| A + P (`route-study-ap`) | -100.3 | -67.3 | -55.5 | -23.9 | -77.9 | -41.4 | -107.9 | -74.5 | -17.76 | -24.73 | -27.05 % | -44.96 % .. -7.06 % |
| **A + P + K** (`route-study-apk`) | -118.9 | -82.9 | -68.1 | -33.5 | -115.2 | -58.1 | -124.9 | -90.6 | -17.76 | -24.73 | -31.59 % | -63.46 % writes .. -7.06 % |
| B + P, pointer leaf (`route-study-bptr`) | -106.8 | -71.9 | -60.2 | -27.9 | -81.2 | -45.2 | -114.9 | -79.9 | -17.76 | -24.73 | -28.36 % | -47.88 % .. -7.06 % |
| **B + P + K** (`route-study-b`) | -106.7 | -76.9 | -61.5 | -33.9 | -102.6 | -54.9 | -113.9 | -82.2 | -17.76 | -24.73 | -30.16 % | -56.53 % writes .. -7.06 % |
| **C** (`route-study-c`) | -127.1 | -88.5 | -71.3 | -32.2 | -119.8 | -60.3 | -133.9 | -95.9 | **-20.35** | **-29.05** | **-34.24 %** | -65.99 % writes .. -8.06 % biquad |

`embench-statemate`: f13, A, B 43.02 M; C 41.35 M (-1.75 per access more). Every window is lower than the baseline
in every variant.

Windows, M: poll-short f13 235.56, A+P+K 113.91, B+P+K 126.80, C 105.17 (old one-target machine at c2b 106.94; at f13
about 100.98 from the note's -5.62/access). Against the old machine, per peripheral access: A+P+K +7.1 (poll-short) ..
-47.9 (items), B+P+K +20.2 .. -50.2, C -1.8 .. -40.4. Negative numbers there are not the route: with K the
per-block closures are constants at the leaves and LLVM inlines the small bench models (and the split machine skips
`decode`), part of what feature 14 aims at.

P, K: two changes each scheme needed to be frameless (measured ablations below):
- **P**: the pointer arm (`One(i)`, i >= 8) picked by a constant `Several::<C>::POINTER` read from the slot table,
  compiled out where no slot names a target past the arms (the realistic machine: 53 targets, but slots name only 0, 1
  and SEVERAL). Without it every form keeps 3 to 5 pushes at entry for a dead call.
- **K**: each leaf reaches its target with its index a constant (`ReadLeaf`/`WriteLeaf` visitors; `read_at`,
  `write_at`, the tree's functions `#[inline(always)]`), as the arms do. With a runtime index the model is a call
  through a pointer whose `Result` returns into the helper: 3 to 5 pushes at entry on all ten forms, RAM included.

Sizes, release, realistic machine (bench-machine-profile) / CPU-only (profile):

| variant | .text bench | helpers bench (10) | .text cpu | helpers cpu |
|---|---:|---:|---:|---:|
| f13 | 595 405 | 4 438 (+545 read_rare/write_rare/bisect) | 588 285 | 1 412 |
| A + P | 605 533 | 10 404 | 586 925 | 1 412 |
| A + P + K | 595 261 | 4 097 | 586 925 | 1 412 |
| B + P (ptr) | 592 429 | 3 866 | 589 917 | 1 412 |
| B + P + K | 597 149 | 3 710 | 589 917 | 1 412 |
| C | 596 765 | 6 750 | 585 117 | 1 326 |

Rebuild of the bench runner after touching memory.rs (fat LTO, ms, three runs): f13 25.8 / 62.3 / 59.9 s, A 54.7 / 65.5 / 62.7, B 53.0 / 26.0 / 59.3, C 55.8 / 66.5 / 46.9
(`rs/ctime.txt`): the spread under the machine's load (25 to 66 s for the same tree) hides any difference between the
schemes; the fat-LTO link dominates.

### 3. The listing check (pushes or `sub rsp` before the route's first instruction, `shr $0x18` or the tree's first
`cmp $imm,%esi`; `route-pushes.sh`), forms 0 2 3 6 7 / 1 4 5 8 9

| variant | CPU-only machine | realistic bench machine |
|---|---|---|
| f13 | 0 everywhere | 3 4 4 4 4 / 4 5 5 5 5 (every path, RAM included) |
| A + P (pointer leaf) | 0 | 3 3 3 3 3 / 3 4 4 4 4 |
| A + K without P | 0 | 3 4 . 4 . / 4 . . 5 . |
| A + P + K | 0 | 0 0 0 **3 3** / 0 0 0 0 0 |
| B + P (pointer leaf) | 0 | 3 3 3 3 3 / 3 4 4 4 4 |
| B + P + K | 0 | 0 0 0 **3 3** / 0 0 0 **3 3** |
| C | 0 | 0 0 0 **3 3** / 0 0 0 0 0 |

The word reads (6, 7) push three before the route in every scheme on the realistic machine, so a word read from SRAM
pays them too: the bench model's call there returns a value into the helper (as on the old machine at f13, which the
feature-13 note leaves to feature 14). B's word writes push too (LLVM's choice; A and C shrink-wrap them onto the
peripheral leaf). The narrow forms with K fold the crowded part away: every crowded target refuses a narrow access, so
A's read::<0> is 38 instructions, the whole 16 MB a constant `Err`.

Path shapes, word read (`target/scratch/rs/{ak,b,c}-bench.txt`, read-6):
- A + P + K, SRAM: alignment test, slot load, 2 arm compares, window check, load: f13's path plus 3 pushes/pops.
  Peripheral: slot SEVERAL, instant, then the tree (6 compares against immediates for 51 windows), the leaf's window
  check with immediates, the model inlined or called directly.
- B + P + K, peripheral: slot, `blocks[top]`, `fine[block + (addr>>10 & 0x3FFF)]` with a bounds check, the region
  decode, then a tree over the index (6 compares) to reach a constant target; or one call through the pointer (B-ptr).
- C, SRAM: 1 compare against 0x2000_0000-ish pivots per level, 6 levels for 53 windows (CPU-only machine: 1 compare),
  window check, load. No table load, no chip pointer chase for the slot.

### 4. Scaling: N windows in one 16 MB (synthetic, `ROUTE_STUDY_WINDOWS`), bench machine
Host instructions per access (window / all accesses) and the ten helpers' bytes; N = 10 / 50 / 150.

| scheme | poll-short per access | writes per access | helpers bytes | pushes before route, word read |
|---|---|---|---|---|
| f13 bisection | 200.8 / 222.1 / 238.7 | 160.0 / 177.0 / 190.2 | 5 273 / 4 438 / 4 438 | 4 / 4 / 4 (all forms 3-5) |
| A + P + K | 99.3 / 107.4 / 110.2 | 61.7 / 66.3 / 67.8 | 4 566 / 4 097 / 4 089 | 3 / 3 / 3 |
| B + P + K | 108.4 / 119.6 / 119.2 | 67.0 / 78.9 / 75.2 | 4 506 / 3 698 / 3 986 | 3 / 3 / 3 |
| C | 75.0 / 99.1 / 100.5 | 59.1 / 61.7 / 63.7 | 5 473 / 6 858 / 14 198 | 0 / 3 / 3 |

- The bisection adds ~20 per peripheral access per factor of 3 to 5 in windows; the trees add one compare per doubling
  (~1.5 per access from 50 to 150), B's table nothing after the step (its index tree grows by a compare). C at 10
  windows is frameless even for the word reads (the tree small enough that LLVM shrink-wraps the model call), which is
  most of its 10 -> 50 step.
- Code per form: A and B stay flat (A's narrow forms fold the crowded tree; its word forms' tree is ~2 instructions
  per window and the dummies' leaves merge). C grows with the window count, 14 KB of helpers at 150 windows, since a
  narrow access must keep the whole tree (RAM answers it), each node `cmp`+`jcc` per form.
- Compile time: not measured per N; at 51 windows no difference shows above the noise (table 2); the tree is one instance of `split`/`leaf` per node per visitor
  per chip (about 2N per form), all inlined.

## Coverage, one instance per generic fn
- **Tree** (A, C, B's index tree): `split::<N, V>` is one generic fn; its best instance, the root of a test chip's
  tree, takes both arms when the tests touch both sides of the root pivot (the route tests do). `leaf`, `find`,
  `Visit::leaf` have one region. The node constants (`FIND`, `PIVOT`, `INDEX`) and the lists (`Crowd`, `All`, `Fine`
  keys) are constants, not instrumented. `Keys::add` and A's `crowded` are `const fn`s run only in constants: they
  need a unit test calling them at run time (both branches; `add` past `MOST`), as `Slot::table` gets through
  `Bus::new`.
- **A**: `READ`/`WRITE` pick `read_crowded` by constant, as f13's `Several`; `Wide` (sim-test-support) has a several
  slot (0x09), so its instance runs `read_crowded`. As built, `read_rare` remains for more than `MOST` crowded windows,
  which no test chip has: drop it and make overflow a compile error (`assert!` in the constant, `MOST` large), so the
  bisection goes from A's access path entirely (peek keeps `Routes::route`). Then 100 %.
- **B**: `Routes::new` and `fine` run at run time. `read_fine`'s three arms need one instance to see a window's step,
  an empty step and a several step: `Wide`'s 0x09 16 MB has targets 8 and 9 in its first 1 KB (several step, so
  `EXACT` false and `Fine::READ` = `read_rare`), empty steps above, and none with one window. A test target alone in a
  1 KB step of that 16 MB (a sim-test-support change) makes it 100 %.
- **C**: as built, `ReadLeaf::leaf`'s `TARGETS.get(index).ok_or(BusFault)?` has an `Err` region only an empty chip
  reaches, which runs no `read_at`: not 100 % in one instance. Fix: `All::KEYS` asserts at least one window (a chip
  with none fails to compile) and the leaf indexes `target::<C>(index)`. Then `Bus::read`/`::write` are a `find` call
  and 100 % follows from any chip whose tests miss and hit.
- **P**: the pointer arm's constant: `Wide` has target 8 alone in 0x08's 16 MB, so `POINTER` is true in the instance
  that runs every arm: covered. (C has no arms and no P.)
- Not measured with llvm-cov; the above is by reading the instances.

## Tests
On each scheme: sim, sim-test-support, sim-engine, sim-model-bench unit tests and the bench machine's benchmark tests
(release, `SIM_BENCH`) pass, except sim-engine's `a_translator_*costs_only_the_pages_it_uses` (2-3 tests), which fail
the same on `route-study-f13` under plain `cargo test` in parallel (`./x check`'s nextest passed them at c2b + map): not
the route. B's first build failed `route::many` (a crowded index of 254 or more in an exact chip); fixed in 0776156ea,
code unchanged on the bench machines. `route-study-bptr` still has that bug (variant only).

## Pick: C, with A + P + K as the fallback
- C is fastest on every number that matters: -34.24 % over the 55 against f13's -12.68 % (A+P+K -31.59 %, B -30.16 %),
  best per access on 7 of the 8 register benchmarks, and it also beats the table on the CPU-only machine (CoreMark
  -2.6, dot -4.3, statemate -1.75 per access more than f13): a compare against an immediate is cheaper than loading the
  chip pointer and the slot. No table, no rare path, no `Several`, no P, no arms: the route is one generic tree, the
  smallest design and the easiest coverage.
- Its cost: code per form grows with the window count (14 KB of helpers at 150 windows in one 16 MB, ~6 KB at the U585's
  51), and RAM in a chip with many windows pays log2(windows) compares (items: -32.2 against A's -33.5). A whole U585
  (~250 windows over 6 crowded 16 MB, plus secure aliases) would put ~8 compares before SRAM; the table schemes keep
  RAM at one slot load. If that matters more than the 2-4 per access C wins elsewhere, A + P + K: table first for
  RAM/flash, the inlined tree only in crowded 16 MB, flat code size, same frame result.
- B is not worth it: the fine table (16 KB per crowded 16 MB, built at run time in `Bus::new`) still needs a tree or
  a pointer call to reach a constant target, so it pays both a dependent load chain and the compares; slower than A on
  6 of 8.
- Frame: none of the schemes removes the 3 pushes on the word reads of a chip whose peripheral model is called (and B
  adds them on word writes). That is the model call (feature 14), not the route. All schemes with K keep every other
  form frameless on the realistic chip, which f13's bisection does not (3-5 pushes on every form).
