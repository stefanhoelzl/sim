# Spike: drop the interpreter, or keep it as the first tier

Branch `study/rebuild-startup` (worktree `wt-rebuild-startup`), from `study/rebuild-pinned` 8adac8823, commit
dee7a2131. Native backend only (`SIM_BACKEND=native`, no pins), regions on where a mode forms them, gate profile.
Ir = callgrind instructions, `--separate-threads=yes --fair-sched=yes`. Study only; nothing merges. Result files:
`spikes/startup-results/` (callgrind table `cg.tsv`, per-block execution logs `execlogs/`, counts, steady state,
cachegrind, memory, wall clock, suite logs, the scripts; the scripts are also in the branch under `spikes/startup/`).

## Summary
- Start-up code is mostly cold: on the two real start-ups (Zephyr hello_world, S4) 63 % and 75 % of the blocks run
  once, and 56 % (hello) and 100 % (S4) of the executed guest instructions are in blocks that run fewer than 70 times.
  On every other row the start-up window's instructions are 99.7 % or more in hot blocks.
- (b) native only, compiled at the first execution, costs +58 % (hello) and +64 % (S4) execution-thread Ir against
  today's lockstep, and +55 to +57 % against a threshold. It wins against today's lockstep on the compute and
  polling start-ups (-17 to -65 %), but only because the lockstep's serial virtual worker keeps hot loops
  interpreted; a threshold beats it on every row.
- (d) a threshold, interpret until N, then compile on the execution thread, is the cheapest option on every row:
  N = 8 to 32 is within 3 % of the best on every row; the curve is flat from 8 to 70. Measured break-even per block
  (median) 41 to 94 executions, so "about 70" holds.
- (c) compile on a worker with the execution thread waiting is (d) with N = 1 plus a thread round trip: its main
  Ir plus the worker Ir it waits for equals main-thread compile at the second execution within 0.7 % (C = M1 on
  every row, same installs). It gains nothing without compile-ahead.
- Steady state without the interpreter's other roles: no loop regions (the former needs interpreted dispatches)
  costs +15 % (s1) to +41 % (crc32) Ir per iteration; a counter in compiled code costs +4 to +7 % while it is on;
  shortened variants compiled natively add +2.3 % on s1 and huffbench (a compile trickle at slice stops).
- Verdict: keep an interpreter as the first tier, with a threshold (N about 8 to 32) and native compile; the
  interpreter is about 1 300 code lines plus 200 for `Resume`, and replacing all of its roles costs more than that
  in steady-state Ir or in new mechanisms (counters plus recompiles for the former, compiled continuations).

## Workloads and windows
Each row runs from reset over a fixed window of simulated time, through the board CLIs (counting hooks, as the
CLI builds them), so every configuration runs the same guest work.

| Row | Binary, window | Why the window |
|---|---|---|
| s4 | `u585-bench`, to the probe exit (52.95 us) | the whole start-up |
| hello | `u585-full`, 5 ms, Zephyr `sample.basic.helloworld` | output complete at 5 ms; nothing new translates after it (582 translations at 5, 10, 50 ms) |
| gpio | `u585-full`, 20 ms, Cube `GPIO_IOToggle` | 276 translations at 20 ms, 280 at 300 and 650 ms: main loop reached |
| s1, crc, mat, huff | `u585-cpu-only --hclk=160MHz`, warm-up slices of the perf runner x 0.25 ms: 503.75, 20.25, 18.5, 78 ms | the perf runner's quiet point (`--counts`: 2 015, 81, 74, 312 slices) |
| s3, p3 | `u585-bench`, 66 ms | the perf runner's quiet point (66 slices) |
| ktimer | `u585-full`, 300 ms, Zephyr `kernel.timer` | busy Zephyr with timers (review item 4) |

Configurations (CLI options): A = today's gate, production with the lockstep worker (`--lockstep=5120`, K = 1);
B = `--interpreter=off` (`compile_first()`); Bp = B with shortened variants compiled natively too
(`SIM_PREFIX_NATIVE=1`, built here); C = `--lockstep=0` (worker, latency 0: the job is released at the second
execution, which waits for it); M1 = `--workers=0 --threshold=1` (main-thread compile at the second execution);
D8, D32, D70 = `--workers=0 --threshold=N`; I = `--threshold=never` (interpret only, for the distributions).

## 1. Distributions (interpret only, every execution dispatched)
| Row | whole blocks | static instrs | dyn instrs | blocks run 1 / 2-7 / 8-69 / 70-999 / >=1000 | static instrs, same buckets | dyn instrs in blocks run < 70 |
|---|---:|---:|---:|---|---|---:|
| s4 | 149 | 1 899 | 3 093 | 111 / 30 / 8 / 0 / 0 | 1 720 / 148 / 31 / 0 / 0 | 100 % |
| hello | 578 | 2 496 | 13 078 | 365 / 162 / 38 / 13 / 0 | 1 541 / 764 / 159 / 32 / 0 | 56.3 % |
| gpio | 261 | 1 843 | 1.71 M | 191 / 58 / 7 / 2 / 3 | 1 288 / 489 / 47 / 4 / 15 | 0.20 % |
| s1 | 554 | 4 579 | 47.6 M | 92 / 164 / 31 / 79 / 188 | 1 329 / 1 471 / 140 / 449 / 1 190 | 0.02 % |
| crc | 33 | 120 | 1.92 M | 11 / 15 / 0 / 4 / 3 | 33 / 60 / 0 / 11 / 16 | 0.01 % |
| mat | 45 | 231 | 1.69 M | 13 / 10 / 13 / 4 / 5 | 66 / 35 / 70 / 32 / 28 | 0.12 % |
| huff | 145 | 718 | 7.13 M | 13 / 30 / 43 / 16 / 43 | 46 / 118 / 221 / 96 / 237 | 0.10 % |
| s3 | 45 | 312 | 119 k | 34 / 5 / 0 / 0 / 6 | 242 / 52 / 0 / 0 / 18 | 0.29 % |
| p3 | 55 | 347 | 350 k | 33 / 5 / 1 / 0 / 16 | 239 / 52 / 3 / 0 / 53 | 0.10 % |
| ktimer | 1 471 | 5 702 | 22.9 M | 398 / 475 / 333 / 185 / 80 | 1 730 / 1 780 / 1 126 / 718 / 348 | 0.13 % |

- S4 is 149 whole blocks (155 translations with the shortened variants and steps), not 2 600 functions: the
  review's figure doesn't match this image (`tests/firmware/s4.elf`, "40 generated functions, each executed once").
- Shortened-variant keys and their runs in the window: s4 6/6, hello 4/15, gpio 15/30, s1 174/312, crc 12/15,
  mat 8/17, huff 35/56, s3 6/6, p3 6/6, ktimer 51/208. Identical in every configuration (guest-determined).

## 2. Per-unit costs, measured (execution thread, inclusive Ir of the anchors)
| Unit | Measured | Note |
|---|---:|---|
| translation without body (front end, passes, plan) | 21 k (hello), 30 k (s1), 40 k (s4) per block | A: `translate` minus `program` |
| interpreter program build | 4.1 k (hello), 5.0 k (s1), 6.0 k (s4) per block | not the 40 k of the brief: that figure is 10x off |
| native compile on the execution thread | 64 k (hello), 57 k (s1), 74 k (s4) per block | B: `compile_main` / translations; with install |
| native compile of a shortened variant | 52 k per key (s1), 30 k for a 1-instruction prefix (s4) | Bp minus B |
| install of a worker's job (A) | 10.7 k (s1) | |
| worker compile per job (A, C) | 47 k (crc) to 70 k (s1, regions included) | what a lockstep wait waits for |
| interpreted guest instruction | 229 (gpio), 237 (s1), 254 (huff), 332 (ktimer), 447 (hello) | slow paths and MMIO inside |
| compiled guest instruction | about 9 (compute rows) | backend spike |

Break-even of one block (extra compile against program build plus N interpreted runs at 240 against 9 per
instruction): median 41 (s4), 57 (gpio, s3), 71 (s1, mat, huff, p3), 94 (hello, crc, ktimer) executions.

## 3. Pricing table (from the I counts and the unit costs; engine work only, translation front end excluded)
| Row | (b) native at 1st exec | (d) N = 1 | N = 8 | N = 32 | N = 70 | interpret only |
|---|---:|---:|---:|---:|---:|---:|
| s4 | 10.46 M | 3.87 M | 1.73 M | 1.75 M | 1.49 M | 1.49 M |
| hello | 40.58 M | 18.49 M | 7.76 M | 6.50 M | 6.14 M | 6.03 M |
| gpio | 33.63 M | 21.99 M | 18.15 M | 17.93 M | 18.09 M | 410.80 M |
| s1 | 466.96 M | 464.34 M | 455.88 M | 463.75 M | 477.90 M | 11 420 M |
| huff | 74.33 M | 74.31 M | 73.08 M | 73.10 M | 76.02 M | 1 712 M |
| ktimer | 309.04 M | 289.85 M | 257.77 M | 249.75 M | 255.86 M | 5 503 M |

- (a) can't be priced from counts: its install point is the lockstep schedule (5 120 guest cycles per job on one
  serial virtual worker), so it is measured only. (c) = (b) in guest behavior only if it waits at the first
  execution; then its price is (b) plus one thread round trip per block (wall time, no Ir); as built (latency 0)
  it is (d) N = 1 plus the round trip.
- The model predicts the measured differences: S4 B minus D70 is 8.8 M measured, 9.0 M priced; hello 29.0 M
  measured, 34.4 M priced. The pricing favored (d); (c) was measured as `--lockstep=0`, not built further.

## 4. Measured configurations: execution-thread Ir over the window
Execution thread = main-thread Ir plus, for A and C, the worker's compile Ir of the jobs the main thread waited for
(valgrind serializes threads, so a wait has no Ir of its own; in lockstep every released job is waited for, so the
worker's job Ir is the wait). Change against A in brackets.

| Row | A main | A waits | A total | C | M1 | D8 | D32 | D70 | B | Bp |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| s4 | 15.00 M | 0 | 15.00 M | 17.43 M (+16.2 %) | 17.34 M (+15.6 %) | 15.92 M (+6.1 %) | 15.82 M (+5.4 %) | **15.74 M (+5.0 %)** | 24.52 M (+63.5 %) | 24.73 M (+64.8 %) |
| hello | 50.72 M | 0 | 50.72 M | 64.03 M (+26.3 %) | 63.61 M (+25.4 %) | 52.18 M (+2.9 %) | 51.32 M (+1.2 %) | **51.20 M (+1.0 %)** | 80.20 M (+58.1 %) | 80.29 M (+58.3 %) |
| gpio | 195.93 M | 0.57 M | 196.50 M | 57.48 M (-70.7 %) | 57.20 M (-70.9 %) | 48.19 M (-75.5 %) | **47.91 M (-75.6 %)** | 47.91 M (-75.6 %) | 69.31 M (-64.7 %) | 69.83 M (-64.5 %) |
| s1 | 664.15 M | 18.55 M | 682.70 M | 544.81 M (-20.2 %) | 544.52 M (-20.2 %) | **480.89 M (-29.6 %)** | 488.62 M (-28.4 %) | 501.18 M (-26.6 %) | 558.79 M (-18.1 %) | 567.11 M (-16.9 %) |
| crc | 26.90 M | 0.33 M | 27.23 M | 21.21 M (-22.1 %) | 21.19 M (-22.2 %) | **15.96 M (-41.4 %)** | 16.11 M (-40.8 %) | 16.35 M (-40.0 %) | 22.20 M (-18.5 %) | 22.47 M (-17.5 %) |
| mat | 44.69 M | 1.34 M | 46.03 M | 23.08 M (-49.9 %) | 23.05 M (-49.9 %) | 20.12 M (-56.3 %) | **19.90 M (-56.8 %)** | 19.95 M (-56.7 %) | 24.02 M (-47.8 %) | 24.38 M (-47.0 %) |
| huff | 144.25 M | 7.00 M | 151.25 M | 94.50 M (-37.5 %) | 94.44 M (-37.6 %) | **80.84 M (-46.5 %)** | 81.26 M (-46.3 %) | 83.73 M (-44.6 %) | 95.66 M (-36.8 %) | 96.91 M (-35.9 %) |
| s3 | 234.78 M | 0.22 M | 235.00 M | 234.54 M (-0.2 %) | **234.48 M (-0.2 %)** | 234.51 M (-0.2 %) | 234.60 M (-0.2 %) | 234.74 M (-0.1 %) | 237.15 M (+0.9 %) | 237.31 M (+1.0 %) |
| p3 | 295.41 M | 0.51 M | 295.92 M | 294.16 M (-0.6 %) | **294.07 M (-0.6 %)** | 294.21 M (-0.6 %) | 294.52 M (-0.5 %) | 295.01 M (-0.3 %) | 296.64 M (+0.2 %) | 296.80 M (+0.3 %) |
| ktimer | 5 032.7 M | 33.6 M | 5 066.3 M | 4 631.9 M (-8.6 %) | 4 631.0 M (-8.6 %) | 4 609.2 M (-9.0 %) | **4 608.0 M (-9.0 %)** | 4 620.0 M (-8.8 %) | 4 636.0 M (-8.5 %) | 4 638.8 M (-8.4 %) |

Split of the execution thread (selected; all rows in `cg.tsv`):
| Row, config | interpreted | compiled | translation (incl. body) | install | compile on the thread | waits (count, Ir each) | guest instrs interpreted |
|---|---:|---:|---:|---:|---:|---:|---:|
| hello A | 5.85 M | 0 | 14.74 M | 0 | 0 | 0 | 13 093 |
| hello B | 0.01 M | 2.60 M | 49.12 M | 0 | 37.42 M | 0 | 15 |
| hello D32 | 3.55 M | 0.68 M | 14.60 M | 3.06 M | 1.12 M | 0 | 7 085 |
| hello C | 1.52 M | 1.65 M | 14.63 M | 3.22 M | 0 | 209 x 66 k | 2 712 |
| s1 A | 177.77 M | 417.04 M | 25.82 M | 2.84 M | 0 | 265 x 70 k | 749 885 |
| s1 B | 0.27 M | 489.92 M | 63.48 M | 0 | 41.24 M | 0 | 1 290 |
| s1 D8 | 3.55 M | 424.98 M | 25.51 M | 20.24 M | 17.54 M | 0 | 19 110 |
| s1 C | 1.27 M | 489.85 M | 25.61 M | 2.98 M | 0 | 305 x 63 k | 8 066 |
| gpio A | 124.20 M | 13.07 M | 9.01 M | 0.98 M | 0 | 8 x 71 k | 542 849 |

Reading:
- A's start-up cost on the compute and polling rows is the lockstep: one serial virtual worker at 5 120 guest
  cycles per job keeps gpio's polling loop interpreted for 121 k block executions (124 M Ir) and s1's hot blocks for
  a median 78 executions. Free-running production workers would install sooner, but not deterministically.
- B pays every one-shot block a native compile (hello: 37 M of 80 M) and has no loop regions (compiled code s1
  490 M against 425 M with regions, D8). Without the region loss B would still be +2.7 % on s1 against D8.
- D8/D32 interpret 2.5 % (s1, D8) to 54 % (hello, D32) of the guest instructions A interprets, and keep regions.
- The compile on the execution thread in D (s1 17.5 M, 3.6 % of the window) could go to a worker in lockstep with a
  shorter latency; not measured.

### End-to-end wall clock and memory
Interleaved, 5 rounds, median, ms. **The host was not quiet**: load average 82 to 103 on 16 cores during the rounds
(other workspaces), so single figures scatter widely and the table orders only the large differences.

| Row | A | B | M1 | D8 | D32 |
|---|---:|---:|---:|---:|---:|
| s4 | 47 | 49 | 45 | 26 | 28 |
| hello | 62 | 74 | 56 | 86 | 63 |
| gpio | 92 | 101 | 69 | 57 | 59 |
| s1 | 246 | 236 | 191 | 169 | 142 |
| crc | 56 | 28 | 28 | 39 | 43 |
| huff | 73 | 53 | 66 | 63 | 66 |
| ktimer | 1 577 | 1 603 | 1 073 | 1 513 | 1 127 |

`./x bench` was not run: it is the release-profile benchmark for `docs/benchmarks.md`, and a quiet host never came
in the session. The peak-RSS sampling (VmHWM polled every 10 ms) caught the shell before `exec` on short runs and is
not reported. Instead, from the perf runner (`SIM_COUNT_HEAP`):

| Row | config | cache blocks | code bytes | heap peak |
|---|---|---:|---:|---:|
| s4_startup | A | 155 | 156 740 (interpreter programs) | 1.66 MB |
| s4_startup | B / Bp | 155 | 73 873 / 74 275 (native code) | 1.13 MB |
| s1 set-up + 1 iteration | A / B / Bp | 1 262 / 1 083 / 1 083 | 1.00 M / 596 k / 512 k | 4.33 / 2.24 / 2.37 MB |
| huff set-up + 1 iteration | A / B / Bp | 259 | 128 k / 108 k / 96 k | 1.03 / 0.89 / 0.92 MB |

Native code is half the bytes of the interpreter programs it replaces on S4, so one-shot blocks need no cold arena
or per-block freeing for memory. Cachegrind (main and worker together; address randomization on, because
`setarch -R` is refused in the container): I1 misses s4 A 202 k, B 361 k, D32 223 k; hello A 816 k, B 1.41 M,
D32 872 k; gpio A 405 k, B 680 k, D32 399 k; LL misses within 10 % across configurations. B's extra I1 misses
are the compiler's own code (about 1.7x), not the generated code. Flushes: hello 1, ktimer 2, in every
configuration (`cachegrind.txt`, `mem.txt`).

## 5. Steady state (Ir per iteration, main thread, perf runner, difference of 10 and 40 iterations)
| Row | A (production, lockstep) | B (compile first: no regions) | Bp (B + native variants) | A + compiled entry counter (`SIM_NATIVE_COUNT`) |
|---|---:|---:|---:|---:|
| s1_coremark | 198 163 | 227 965 (+15.0 %) | 233 276 (+17.7 %) | 208 239 (+5.1 %) |
| s5_crc32 | 132 694 | 186 546 (+40.6 %) | 186 152 (+40.3 %) | 141 605 (+6.7 %) |
| s5_matmult_int | 173 829 | 208 711 (+20.1 %) | 209 629 (+20.6 %) | 181 215 (+4.2 %) |
| s5_huffbench | 200 073 | 241 686 (+20.8 %) | 247 282 (+23.6 %) | 210 992 (+5.5 %) |
| s3_timer | 3 379 360 | 3 370 578 (-0.3 %) | 3 369 177 (-0.3 %) | 3 379 184 (0.0 %) |
| p3_isr_status | 4 234 690 | 4 225 841 (-0.2 %) | 4 224 441 (-0.2 %) | 4 236 440 (0.0 %) |
| p1_uart_tx | 5 430 716 | 5 642 617 (+3.9 %) | 5 638 857 (+3.8 %) | 5 483 857 (+1.0 %) |

The compile bucket per iteration (the trickle of slice-stop blocks): s1 A 10, B 4 191, Bp 7 972; huff A 2 915,
B 5 960, Bp 10 123; s3 10 000 in all three.

## 6. The other interpreter roles without it
| Role | Built or priced | Cost of the replacement |
|---|---|---|
| Shortened variants compiled natively | built (`SIM_PREFIX_NATIVE`, B only) | start-up +0.1 to +1.5 % (s1 +8.3 M: 174 keys x 52 k); steady state +2.3 % on s1 and huff (variant compiles at slice stops: 3.8 k and 4.2 k Ir per iteration), -0.3 to +0.4 % elsewhere; s3/p3/ktimer +0.07 to +0.1 %. Guest behavior identical on all 10 rows. |
| Slice-stop suffixes | measured (B) | without a background tier the suffix rule has nothing to suppress: each new suffix is a whole block compiled at its first execution. Trickle 4.2 k (s1), 6.0 k (huff) Ir per iteration against 10 and 2.9 k under A (2.1 % and 1.5 % of steady state) |
| Loop-region former from counters in compiled code | priced; counter measured | a per-entry counter costs +4.2 to +6.7 % on the compute rows, +1.0 % p1 (measured with `SIM_NATIVE_COUNT`, 2 instructions per entry). Predecessor recording needs a store per exit and a compare per entry (about 3 to 5 Ir per transition more; s1 has 9 960 per iteration, +15 to +25 % while on). Code can't be patched (W^X), so the counters must leave by recompiling each counted block: about 60 k per hot block (s1: about 250 blocks, 15 M, 3 % of its start-up). Formation then reads compiled-code counters, which are deterministic (entries depend only on the guest program), but the walk, the cut and the trigger rules change from "interpreted dispatches" to "counted entries": regions formed equal to today's is not shown (not built). Without it: +15 to +41 %. |
| `Resume` (finish the instruction in compiled code) | priced | `Resume` exits measured: hello 26, gpio 7, ktimer 87 in B; 0 on the compute rows. The deferred stop flag costs about 5 Ir per LDM on the hot path (E2) at every multi-access instruction of every block, against about 230 Ir per `Resume` today: on ktimer about 20 k Ir for the `Resume`s against the flag tax on every LDM/STM/PUSH/POP executed. The continuations need a cold block per site (spills not free, +9 % compile per site in E2). Stalls that repeat the whole instruction (`held.rs`) and VLDM not built or measured. |
| Single step | priced | under compile-first a step is a compiled one-instruction unit already (`Length::STEP`): about 30 k Ir per new PC (1-instruction prefix compile), cached per PC; against a GDB round trip in milliseconds. The suites' GDB step, MON_STEP and C_STEP tests pass under B (below). |
| Entry stub per unchained dispatch | priced | only under the pinned contract (+7 to +23 Ir); unchained dispatches in the start-up window: s4 162, hello 875, gpio 377, ktimer 630 k: at most 20 k Ir on hello (0.03 %), 14 M on ktimer (0.3 %). |

### What must be native before the interpreter can go (no fallback)
Native falls back to Cranelift for: the image formula path (`KIND_FORMULA`, `KIND_PLACED`; 17 blocks on the 44
oracle images), `MulHi` at 8 and 16 bits and signed-unsigned 64, `Div` at 8 and 16 bits and `Saturate`, saturating
ops at 8 and 16 bits; FP runs as helpers in both. On the firmware rows none of the ops occur (0 fallback blocks on
the perf workloads); the image formula does on board images. A product without an interpreter and without
Cranelift needs these 5 ops and the formula path natively on every host (estimate 300 lines, backend spike), plus
a per-host completeness test that lowers every `Op` and `Path`. With an interpreter first tier, an unsupported op
can stay interpreted instead.

## 7. Determinism and the reference configuration (per option)
| Option | Install rule | Reference left | What replaces interpreter-against-JIT tests |
|---|---|---|---|
| (a) today | lockstep over interpreted dispatches and guest time (execution.md "Lockstep") | `compile_first()` | unchanged |
| (b) native only | at translation, always | none: B *is* `compile_first()`, so "every configuration equal to compile_first()" compares the engine with itself | the IR evaluator (L1 vectors, the `diff` fuzzer), regions on against off (needs a former first), one-instruction units against blocks (steps against wholes, split runs at every cycle) |
| (c) worker, waiting | deterministic only with a fixed wait point; at the first execution it is (b) in guest behavior; as measured (latency 0) it waits at the second execution and equals M1 exactly in installs and counters | as (b) or (d) | as (b) or (d) |
| (d) threshold N | main-thread compile at the dispatch after the N-th interpreted execution (dispatch count, deterministic); regions as today | `compile_first()` | unchanged; the interpreter stays the second implementation |

## Correctness
- Guest behavior: every configuration (I, A, B, Bp, C, M1, D8, D32, D70) gives the same console, SIM-CORE state and
  counters other than blocks/chained/interpreted/translations/flushes as B on all 10 rows (`execlogs/*.out`).
- Suites `sim-engine` (lib, jit, props), `sim-machine`, `sim-gdb`, `sim-board-stm32u585`, `sim-board-armcm33`,
  `sim-cortex-m`, `sim-harness` (L1 vectors, split runs, every configuration against `compile_first()`, GDB stepping,
  `resume::*`), gate profile:
  - native: the 3 known failures of the earlier spikes (`prof1_11`, `prof1_12`, `prof1_13`, profile figures and
    CLIF logs);
  - native + `SIM_PREFIX_NATIVE`: those 3 plus `budget::jit_mode_interprets_shortened_variants` (asserts the
    interpreted variant, the rule the flag changes), `prof1_1` and `prof1_2` (the `Interpreted` counter of the
    fixture: 67 against 0; every other counter equal).
- Fuzzers at 30 000 cases (gate profile), native, with and without `SIM_PREFIX_NATIVE`:
  `diff::jit_matches_the_evaluator`, both `fuzz::` tests and `chain::fuzz_programs_regions` pass;
  `chain::fuzz_programs` fails with the known case ("instruction at 0x2000fff8 costs 256 cycles",
  `max_block_instrs: 2`), not counted (`t30k-*.log`).
- Not run: the cross-backend oracle on the 44 board images (it compares Cranelift with native; no backend changed
  here).

## Lines
- Study code added: `study.rs` 142, wiring 39 added and 14 changed (`jit.rs`, `hybrid.rs`, `lib.rs`); scripts 140.
- What dropping the interpreter would remove: `interp.rs` 1 284 code lines, the `Resume` side of `lower/stop.rs`
  about 200, the interpreted dispatch and the lockstep of `hybrid.rs` (about 300 of its 619), and the former's
  observation (`hybrid/former.rs` 504, to be rewritten for counters). What it would add: the counter former and
  its recompiles (not built), compiled continuations per `Resume` site (not built), the 5 ops and the formula path
  natively (about 300), and the trickle of compiled suffixes and variants in steady state.

## Not measured or not built, and why
- The region former from compiled counters and its regions against today's: not built (time box); priced with the
  measured counter cost.
- Compiled continuations instead of `Resume`, stall repeats, VLDM: not built; priced from E2 and the `Resume` counts.
- Invalidation-heavy cases (RAM functions, flash programming, snapshot-restore loops, breakpoints, a
  translation-config flush): no such image or harness on this branch; only the flushes of hello (1) and ktimer (2)
  are in the measured windows. Each flush retranslates the working set: about 84 k per block under B against
  about 25 k plus interpretation under D.
- Quiet-host wall clock and `./x bench`: the host stayed at load 80 to 100.
- (c) with compile-ahead of static successors on workers: not built; without it (c) can't beat (d).
- D with the compile on a lockstep worker instead of the main thread: not measured.
