# Milestone: a Cortex-M core that runs the compute benchmarks at 160 MHz

Status: agreed by the human (R66). Takes the CoreMark milestone of the rebuild's plan (R30, R32) and every item of
[the coremark backlog](../../backlog/coremark.md), each named at its feature below.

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
| 5 | The competitor benchmark: `./x bench`, natively, with each simulator's platform layer for the ports (legacy/bench/firmware/targets/); QEMU and Unicorn as `./x tools` builds them, Renode pinned in `env/versions.toml` and installed by `./x tools` again (R65 removed it); the results table in this milestone's file (A-vectors-bench-rewrite) | each run's self-check, on every simulator | |
| 6 | Delete the legacy crates the milestone replaces (the engine, the IR, the Thumb ISA, the loader) and `specs/backlog/coremark.md`, whose items the features above take | | |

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
