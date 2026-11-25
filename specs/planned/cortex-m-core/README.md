# Milestone: a Cortex-M core that runs the compute benchmarks at 160 MHz

Status: done (R66); the human merges it into `main`. Takes the CoreMark milestone of the rebuild's plan (R30, R32)
and every item of the coremark backlog (`13e771fc7:specs/backlog/coremark.md`), each named at its feature below.

## Goal
A test runs CoreMark's ELF on a Cortex-M33 clocked at 160 MHz in the time model, with flash and SRAM, to its end;
Embench-IoT 1.0's 19 kernels, built with soft float, run the same way. The framework knows no ISA and no core: the
instruction set and the core are crates of their own, and the executor that runs guest code is replaceable, so the
JIT of a later milestone plugs in without a change to the ISA or the core.

Done when:
- CoreMark's self-check (the CRCs of its validation run) and each Embench kernel's `verify_benchmark` pass;
- every stored integer L1 vector in `tests/vectors/thumb/` whose outcome is no exception gives its stored outcome
  (the FP files, `stkof`, and exception outcomes wait for the FPU and the exception model);
- a run gives the same final state and cycles for any slicing of its time;
- the guest's cycles are exact against the cost table; each benchmark's cycles at 160 MHz are its guest time, the
  one guest time every simulator's real-time factor uses;
- `./x bench` runs the same benchmarks on QEMU, Renode, Unicorn, and our core and reports, per simulator and
  benchmark, the two metrics every later workload reuses: host instructions (user space, `perf stat`) and the
  real-time factor (guest time over wall time), both counted only between the benchmark's own start and stop
  triggers, which each simulator reports by its own means (a GDB breakpoint, a hook); one run per benchmark and
  simulator, interleaved rounds; no target (the JIT milestone sets one);
- `./x gate` passes on the tip, and the legacy crates this milestone replaces are deleted.

Out of scope: models of anything but the core and plain memory, and any model layer (ports, connections, several
active models): it is designed milestone by milestone, from the first peripheral on, each step measured (R66); a
CLI; semihosting; exceptions and interrupts; the FPU, the MPU, and TrustZone; wait states and caches (R40 item 10);
the JIT; GDB.

## Crates
| Crate | Holds |
|---|---|
| `sim` | time, the address space of plain memory regions, the IR, the `Isa` and `Executor` traits, `Core` (the ISA, its registers, the address space, the cycle budget), the translation cache, the executor conformance suite |
| `sim-engine-interpreter` | the interpreter, the first executor; `sim-engine-jit` comes beside it later |
| `sim-isa-armv8m` | the architecture, everything DDI0553 defines: decoding, lifting to the IR, the architectural registers (R0 to R15, the flags, PRIMASK, CONTROL, MSP, PSP) and the execution state (running, sleeping, halted, lockup), as state slots; its options as an `Armv8mConfig`; the translation key (the pc and ITSTATE) |
| `sim-model-cortex-m` | the implementation, everything the Cortex-M33 TRM adds: the chosen options, the vector table's address, the cost of each of the ISA's cost classes (M4 TRM Table 3-1, tagged `approx:m4`, timing-notes.md section 4); `CortexM` holds a `Core` and its executor and runs until an instant |

Each behavior cites its source, and the source decides the crate: DDI0553 for `sim-isa-armv8m`, the M33 TRM for
`sim-model-cortex-m`. The IR is [feature 1's note](framework-core.md).

## Features
| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | [The framework core](framework-core.md): the root Cargo workspace with few test binaries per crate and only the profiles the gate uses (A-test-binaries-profiles); `sim`; `sim-engine-interpreter`; the conformance suite | time against a big-integer reference; the conformance suite with expected outcomes; slicing | done |
| 2 | [`sim-isa-armv8m`](armv8m-isa.md): decoding, lifting, the L1 vector runner | `tests/vectors/thumb/` (Unicorn and QEMU agree; 4 overridden by DDI0553) | done |
| 3 | [`sim-model-cortex-m`](cortex-m-model.md): options, reset, costs, `run_until`, which ends at once for a halted or sleeping core with nothing due (A-idle-run-granules); the ELF loader | the cost table against its cited rows | done |
| 4 | [The benchmarks](benchmarks.md): the speed check joins the gate, callgrind instructions of the benchmarks against a committed baseline (testing.md L5, the interpreter being the first hot path); the CoreMark and Embench ports ending in `BKPT`, built as a corpus suite (A-coremark-embench-port); the tests run to a generous instant and read halted, `r0`, and the instant of the halt | the benchmarks' self-checks | done |
| 5 | [The competitor benchmark](competitor-benchmark.md): `./x bench`, natively, with each simulator's platform layer for the ports (`13e771fc7:legacy/bench/firmware/targets/`); QEMU and Unicorn as `./x tools` builds them, Renode pinned in `env/versions.toml` and installed by `./x tools` again (R65 removed it); the results table in this milestone's file (A-vectors-bench-rewrite) | each run's self-check, on every simulator | done |
| 6 | [Delete what the milestone replaced](legacy-cleanup.md): the legacy IR, engine, `sim-isa`, loader, and the bench parts taken back; `13e771fc7:specs/backlog/coremark.md`, whose items the features above took | the done check's grep; `git archive legacy-final` | done |

Feature 2 is the largest; its note may split it by encoding class.

## Limits
- Code runs only from read-only regions, and translations are never invalidated; a fetch from writable memory is a
  fault. The first feature whose firmware runs code from RAM adds invalidation.
- At 160 MHz silicon needs four flash wait states and the instruction cache; without them the guest's time is
  shorter than on silicon. The FLASH and ICACHE features add them.
- The cost table is the Cortex-M4's (no published M33 table) until hardware captures replace it; the divider's
  early termination and dual-issue are not modeled.
- No CoreMark score is reported, only the two metrics (the CoreMark terms in `sources/manifest.toml`).

## Measured
Feature 1, from 2026-11-24 19:40 to 23:20 UTC (facts/session-timing.py), the design discussion with the human
included: lead 3.6 h wall clock; 3 agents (one author, two reviewers), 1.1 h, of which the author 0.8 h and the
reviews 0.3 h (27 % of the agents' time, 6 % of all); Bash 0.1 h; `./x gate` 122 s, 103 s of them `hardware/fw`; one
commit. The author's "tests" commit held the whole implementation (accepted by the human, R66).

Feature 2, from 2026-11-24 23:20 to 2026-11-25 00:45 UTC: lead 1.4 h wall clock; 4 agents in that window, 1.5 h,
of which the author 1.2 h (two phases, one fix round) and three reviews 0.4 h (27 %; one of them feature 3's design
read); Bash 0.2 h; `./x gate` 21 s; one commit. 4 754 lines of product code, 2 733 of tests; 8 500 L1 vectors run.
The tests-first phase was checked before the code (433243d23: tests and stubs only).

Feature 3, from 00:45 to 01:27 UTC: the author 0.7 h (two phases, two fix rounds, `resume` added for feature 4);
three reviews in that window 0.3 h (its diff read, and the design reads of features 4 and 5); the lead 0.7 h; Bash
0.2 h; `./x gate` 23 s; one commit. 496 lines of product code at the diff read, then the fixes and `resume`.

Feature 4, the interpreter's first numbers (release profile, a 2 M-cycle window after `BKPT #1` and 500 k cycles of
warm-up): host instructions per guest cycle 195 on CoreMark, 155 crc32, 179 matmult-int, 203 huffbench, 258 nbody
(legacy's Cranelift JIT: 5.3); callgrind's spread over 5 runs 0 with the fixed-seed hasher (27 k of 449 M with
std's random one). The benchmarks' cycles between their triggers: 2.6 M (wikisort) to 5.7 M (matmult-int),
CoreMark 4 352 816. In the gate: the bench class 2 s (target 60 s), the speed check 16 s (target 30 s). The benchmarks
found a defect of feature 2: TST, TEQ, CMP, and CMN counted as pc writes inside an IT block (fixed in feature 4's
commit; the vectors' gap is tooling.md A-vectors-it-positions).

Feature 4, from 01:27 to 02:03 UTC: the author 0.6 h (two phases, the feature 2 defect, one fix round), one review
0.1 h (the diff read; its design read ran in feature 3's window), the lead 0.6 h; `./x gate` 35 s; one commit.

Feature 5, from 02:03 to 05:25 UTC: the author 3.3 h wall clock (a spike, two phases, one fix round, two full
`./x bench` runs of about 67 min each), two reviews 0.2 h, the lead's share mostly waiting; `./x gate` 35 s; one
commit.

## The competitor benchmark
`./x bench`, 2026-11-25, `target/bench/results-20261125T052329Z.txt` of eb1043086: host instructions in the window
(user space, all threads) / real-time factor (our guest time at 160 MHz over the wall time), the median of 3 rounds;
the bench build at `CPU_MHZ` 600, CoreMark at 3 000 iterations; AMD Ryzen 7 7840U, `taskset` 12,14, perf 6.8.12,
QEMU 11.1.2 (`mps2-an505`), Renode 1.17.0 (STM32L552), Unicorn 2.1.3. Every self-check passed.

| Benchmark | ours (interpreter) | QEMU | Renode | Unicorn |
|---|---:|---:|---:|---:|
| coremark | 251.6 G / 0.36 | 11.82 G / 13.58 | 25.24 G / 4.95 | 37.27 G / 3.80 |
| aha-mont64 | 713.9 G / 0.21 | 12.48 G / 29.18 | 41.94 G / 5.10 | 24.84 G / 11.98 |
| crc32 | 438.5 G / 0.55 | 37.84 G / 10.45 | 94.53 G / 3.65 | 98.79 G / 3.23 |
| cubic | 729.4 G / 0.22 | 37.85 G / 8.41 | 56.92 G / 3.75 | 84.10 G / 3.37 |
| edn | 549.6 G / 0.41 | 19.46 G / 20.52 | 41.56 G / 7.51 | 65.58 G / 5.04 |
| huffbench | 516.3 G / 0.37 | 30.62 G / 11.11 | 42.67 G / 5.82 | 85.02 G / 3.36 |
| matmult-int | 617.4 G / 0.48 | 20.35 G / 25.72 | 51.89 G / 7.10 | 167.88 G / 2.29 |
| minver | 663.3 G / 0.24 | 41.97 G / 8.07 | 63.56 G / 3.61 | 97.55 G / 2.93 |
| nbody | 489.5 G / 0.21 | 20.83 G / 11.19 | 42.57 G / 3.71 | 49.90 G / 4.00 |
| nettle-aes | 475.6 G / 0.34 | 26.08 G / 12.36 | 48.44 G / 5.89 | 57.67 G / 4.75 |
| nettle-sha256 | 432.8 G / 0.31 | 12.76 G / 21.57 | 26.93 G / 6.97 | 77.74 G / 2.97 |
| nsichneu | 567.8 G / 0.30 | 68.59 G / 4.38 | 88.58 G / 1.47 | 53.28 G / 5.39 |
| picojpeg | 623.3 G / 0.30 | 24.43 G / 14.80 | 50.46 G / 5.64 | 158.62 G / 1.93 |
| qrduino | 567.8 G / 0.29 | 37.28 G / 8.31 | 69.02 G / 3.67 | 69.42 G / 3.95 |
| sglib-combined | 466.5 G / 0.35 | 30.10 G / 9.71 | 51.85 G / 4.27 | 107.76 G / 2.35 |
| slre | 468.9 G / 0.29 | 27.07 G / 10.90 | 50.23 G / 3.08 | 100.92 G / 2.36 |
| st | 687.1 G / 0.21 | 23.44 G / 13.74 | 45.24 G / 4.16 | 52.79 G / 4.98 |
| statemate | 256.0 G / 0.63 | 17.72 G / 13.33 | 33.65 G / 5.19 | 175.47 G / 1.09 |
| ud | 531.4 G / 0.34 | 23.03 G / 16.46 | 47.63 G / 5.27 | 95.36 G / 3.18 |
| wikisort | 366.7 G / 0.29 | 18.70 G / 10.81 | 37.13 G / 4.06 | 86.39 G / 1.95 |

- Spread over the rounds: host instructions 0 % on ours, QEMU, and Unicorn, at most 3 % on Renode; the real-time
  factor mostly under 9 % (Unicorn nsichneu 23 %, QEMU nettle-sha256 13 %, ours CoreMark 13 %, Renode nettle-sha256
  11 %).
- An empty window (the trigger handlers' cost) is at most 0.26 % of a window's instructions and 0.55 % of its wall
  time (Renode); under 0.02 % elsewhere.
- QEMU's counts depend strongly on code placement: moving its trigger handler into `.text` changed crc32 from 81.7 G
  to 37.8 G (2.2 times), huffbench from 16.3 G to 30.6 G, for the same guest work. Compare QEMU's cells with that in
  mind.
- Our interpreter runs at 0.2 to 0.6 times real time at 160 MHz and needs 20 to 60 times QEMU's host instructions;
  this is the baseline the JIT milestone sets its target against.

Feature 6, from 05:25 to 06:07 UTC: the author 0.6 h (the deletions, the milestone's mutation run twice, the
survivors' tests), two reviews 0.1 h in that window; `./x gate` 39 s; one commit. The mutation run over the milestone
(`./x mutants --base a37579427`, group `sim`): 326 caught, 5 missed, each judged equivalent (conformance/cases.rs:243,
reference.rs:139, mod.rs:191, mod.rs:213, memory.rs:178); it needs the linker workaround of tooling.md
A-mutants-linker-exec.

The milestone, from 2026-11-24 19:40 to 2026-11-25 06:07 UTC, the design discussion with the human included: 18
agents (6 authors, 12 reviewers; 3 per feature), 8.6 h of agent time, of which the reviews 1.4 h (16 %) and Bash
1.0 h (12 %); the lead 10.4 h wall clock, mostly waiting on agents and the two 67-minute `./x bench` runs. Six commits,
one per feature.
