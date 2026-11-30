# Spike: the register options for R8 to R12, measured

Status: the report of [feature 8](../register-spike.md), a spike: study code on branches, no product change. The human
decides from it whether either option becomes a feature.

## Short answer
- **R12 is the busiest** of R8 to R12: 2.03 % of the window's generated code over all 20, the busiest in each
  benchmark but CoreMark (R9), huffbench (R10), slre and ud (R8), and crc32 (none); R8 is next with 0.78 %.
  Variant 3 maps R12.
- **Instructions** (the window, all 20; callgrind): variant 2, memory operands, -1.60 %; variant 3, one base
  pointer with R12 in r14, -1.42 %; both, -2.23 %. aha-mont64 gains most (-7.3, -3.7, -7.9 %), CoreMark -1.1, -0.5,
  -1.1 %; crc32 and nsichneu use none of R8 to R12.
- **Cycles** (`cycles:u` of the bench build's window, the median of 5 interleaved rounds; the A/A noise floor a
  median 0.23 %, at most 1.07 % per benchmark): variant 2 -0.23 % over all 20, inside the noise but on nettle-sha256
  (-4.1 %); variant 3 -1.81 %, 2+3 -1.83 %. Of variant 3's gain, nsichneu's -13.2 % is half, with no instruction
  removed; without it variant 3 is about -1.0 %.
- **Costs:** compiling about +60 host instructions a block (+0.3 %) for variant 2 and for 3, +120 for both; variant 3's
  state copy about 80 host instructions per entry from Rust, 0.1 % of a whole run.

## Branches
| Branch | Commit | Holds |
|---|---|---|
| `study/register-options` | a2cd51a3c | overhead.py's split of R8 to R12 by register (`R8-R12 operands`, a `state` line in the block map), today's report; this report |
| `study/register-options-v2` | 7bcf18cb1 | variant 2 on a2cd51a3c |
| `study/register-options-v3` | ac3db9ff0 | variant 3 on a2cd51a3c |
| `study/register-options-v23` | 4e865596e | variant 3 with variant 2 merged in, the memory operands on r15 and R12 left out |

All on `re-write` at ed927b81d. The files of this spike are in [register-options/](register-options/): the reports of
overhead.py for each variant (`v1-today.txt`, `v2-memory-operands.txt`, `v3-one-base.txt`, `v23-both.txt`),
`instructions.txt` (compare.py), `cycles.txt` and `cycles.json` (cycles.py), and the two scripts.

## The variants
- **2, memory operands** (descriptions/emit.rs, alu.rs, data.rs; 4 files, +252 -85): an `Operand::Mem` and a
  `Place::Mem` of R8 to R12, written as `op reg, [r14 + Rn]` or `op [r14 + Rd], v` by one macro, `op2!`. Data
  processing (logic, ADD, ADC, SUB, SBC, RSB), CMP, CMN, TST, MOV (register and immediate) take a register's state word
  as a source operand, and as the destination where it is also the first source (a read-modify-write). An ADD or SUB
  that sets no flag does so only where EFLAGS hold no flag (`host_flags_free`), else it keeps its `lea`. A shifted
  operand, an access's base, a three-operand form, and two memory operands keep the scratch copy.
- **3, one base pointer** (17 files, +148 -102): `Context` holds a 256-byte copy of the state, copied in before each
  entry and back after it (`native::copy_in`, `copy_out`); r15 points at the copy, the context's other words at
  negative offsets (budget, pc, reason, the regions' host addresses within a disp8). `BlockOut::STATE` is r15, every
  `[r14 + field]` of the ISA is `[r15 + field]`, `MapReg::R14` exists, `MAP` has 11 entries, R12 in r14. `Layout` has
  a `context` offset for the slow paths' first argument (`lea rdi, [r15 + context]`). Two tests changed with the ABI:
  `a_map_register_is_none_of_the_engines` no longer lists r14, and two test layouts gained `context`.
- **2+3** (19 files, +400 -187): both, the memory operands only for R8 to R11.

## Correct first
Each variant passes `./x check` (377 tests, the ISA vectors among them), and runs all 20 benchmarks of the gate build
to `BKPT #0` with the same whole-run and window guest cycles as today (the profile's block maps). In the cycle rounds
every run of the bench build passed core.py's self-check (`verdict`).

## R8 to R12 by register
Today, the bench window, share of the generated code (loads, stores, and other instructions' memory operands);
[v1-today.txt](register-options/v1-today.txt) has the whole run and the counts.

| benchmark | R8 | R9 | R10 | R11 | R12 | all |
|---|---|---|---|---|---|---|
| aha-mont64 | 1.59 % | 2.12 % | 0.40 % | 1.91 % | 3.21 % | 9.23 % |
| coremark | 0.86 % | 1.07 % | 0.84 % | 0.52 % | 0.64 % | 3.92 % |
| crc32 | 0.00 % | 0.00 % | 0.00 % | 0.00 % | 0.00 % | 0.00 % |
| cubic | 0.07 % | 0.06 % | 0.09 % | 0.10 % | 3.26 % | 3.58 % |
| edn | 0.22 % | 0.29 % | 0.06 % | 0.03 % | 4.51 % | 5.11 % |
| huffbench | 0.65 % | 0.38 % | 1.04 % | 0.30 % | 0.56 % | 2.92 % |
| matmult-int | 0.09 % | 0.00 % | 0.00 % | 0.00 % | 1.96 % | 2.06 % |
| minver | 0.38 % | 0.37 % | 0.38 % | 0.28 % | 3.22 % | 4.63 % |
| nbody | 0.07 % | 0.05 % | 0.14 % | 0.10 % | 3.26 % | 3.62 % |
| nettle-aes | 2.40 % | 0.49 % | 0.91 % | 0.50 % | 3.75 % | 8.04 % |
| nettle-sha256 | 2.08 % | 0.85 % | 1.84 % | 0.50 % | 3.64 % | 8.91 % |
| nsichneu | 0.00 % | 0.00 % | 0.00 % | 0.00 % | 0.01 % | 0.01 % |
| picojpeg | 1.37 % | 0.39 % | 0.27 % | 0.30 % | 1.71 % | 4.04 % |
| qrduino | 0.90 % | 0.66 % | 1.00 % | 0.88 % | 2.87 % | 6.31 % |
| sglib-combined | 0.41 % | 0.31 % | 0.57 % | 0.85 % | 1.56 % | 3.69 % |
| slre | 1.70 % | 0.78 % | 0.94 % | 0.50 % | 0.37 % | 4.29 % |
| st | 0.15 % | 0.12 % | 0.07 % | 0.07 % | 3.13 % | 3.53 % |
| statemate | 0.46 % | 0.21 % | 0.35 % | 0.39 % | 0.49 % | 1.90 % |
| ud | 2.54 % | 0.80 % | 1.16 % | 1.41 % | 0.96 % | 6.87 % |
| wikisort | 0.17 % | 0.17 % | 0.02 % | 0.45 % | 1.07 % | 1.88 % |
| all 20 | 0.78 % | 0.43 % | 0.47 % | 0.43 % | 2.03 % | 4.13 % |

## Instructions
The window's host instructions (callgrind, the gate build), against today:

| benchmark | today | 2 memory operands | 3 one base | 2+3 |
|---|---|---|---|---|
| aha-mont64 | 13,662,364 | -7.28 % | -3.73 % | -7.91 % |
| coremark | 21,160,675 | -1.10 % | -0.47 % | -1.13 % |
| crc32 | 18,320,367 | -0.00 % | +0.00 % | +0.00 % |
| cubic | 18,713,787 | -1.77 % | -3.03 % | -3.21 % |
| edn | 20,316,947 | -0.30 % | -0.58 % | -0.74 % |
| huffbench | 13,813,277 | -0.62 % | -0.27 % | -0.83 % |
| matmult-int | 21,666,027 | -0.26 % | -0.25 % | -0.34 % |
| minver | 17,076,683 | -2.30 % | -2.98 % | -3.62 % |
| nbody | 11,905,926 | -1.48 % | -2.99 % | -3.15 % |
| nettle-aes | 16,552,505 | -2.93 % | -3.50 % | -4.43 % |
| nettle-sha256 | 12,331,291 | -4.37 % | -3.62 % | -5.55 % |
| nsichneu | 17,613,419 | -0.01 % | -0.01 % | -0.01 % |
| picojpeg | 18,113,737 | -1.16 % | -1.19 % | -1.81 % |
| qrduino | 14,701,767 | -1.48 % | -1.39 % | -2.00 % |
| sglib-combined | 15,706,236 | -1.10 % | -1.27 % | -1.77 % |
| slre | 15,121,338 | -2.37 % | -0.26 % | -2.50 % |
| st | 15,676,128 | -1.37 % | -2.65 % | -2.84 % |
| statemate | 11,203,689 | -0.20 % | -0.31 % | -0.45 % |
| ud | 16,357,501 | -3.04 % | -0.57 % | -3.38 % |
| wikisort | 11,396,013 | -0.93 % | -0.83 % | -1.45 % |
| all 20 | 321,409,677 | -1.60 % | -1.42 % | -2.23 % |

Where the removed instructions went:
- **Variant 2** removes 25 % of the separate loads and stores of R8 to R12 (12.9 M to 9.6 M) and folds 2.5 M more
  into other instructions as operands; guest work falls by 4.4 M, the copies out of the scratch registers. What stays
  is mostly the guest's own moves: a write of R8 to R12 is one store, a `mov r6, fp` one load (it was a load and a
  move), and an access's base, a shifted operand, and a multiply's operands keep their copy.
- **Variant 3** removes R12's 6.3 M loads and stores; 1.85 M of them come back as register moves, the `mov eax, r14d`
  before an access (access moves +0.9 M) and the copies of R12 (guest work +0.95 M).
- **2+3** leaves 4.8 M separate loads and stores (-62.5 %) and 1.4 M operands.

## Cycles
`cycles.py run`: the bench build (3000 CoreMark iterations, Embench at 600 MHz), each run core.py's `measure` as
`./x bench` runs sim (pinned to CPUs 12 and 14, perf's `cycles:u` of the emulation thread between the triggers, the
self-check, the quiet checks, and the clock check against the reference's idle clock, 4.753 GHz). 5 rounds, fixed
before the first run; in each round and benchmark the five runners (today, today again, 2, 3, 2+3) in an order that
rotates by one per round. 2026-11-30 15:13 to 16:36 CET, while other workspaces ran tests and solvers: 280 runs were
refused (most as not quiet) and repeated after a 15 s pause; the passed runs saw the others at a median of 114 % of
a CPU, at most 244 %. Each cell is the median of the 5 rounds against today's median; the `instructions:u` of the
same runs agree with callgrind's shares within 0.2 points ([cycles.txt](register-options/cycles.txt)).
| benchmark | today (M) | A/A (today-b) | 2 memory operands | 3 one base | 2+3 |
|---|---|---|---|---|---|
| coremark | 1,443.9 | -0.01 % | -0.70 % | +0.80 % | -0.38 % |
| aha-mont64 | 7,578.7 | -0.34 % | -0.55 % | -1.24 % | -1.38 % |
| crc32 | 3,255.9 | -0.03 % | +0.20 % | +0.10 % | -0.08 % |
| cubic | 6,569.5 | +0.25 % | -0.07 % | -2.17 % | -1.22 % |
| edn | 5,795.6 | -0.02 % | -0.23 % | -0.30 % | -0.05 % |
| huffbench | 2,819.0 | -0.32 % | +1.04 % | -0.10 % | -0.08 % |
| matmult-int | 7,407.9 | -0.01 % | +0.05 % | -0.18 % | -0.05 % |
| minver | 5,163.0 | -0.52 % | -0.64 % | -2.24 % | -2.17 % |
| nbody | 4,070.4 | -0.14 % | -0.69 % | -2.81 % | -2.57 % |
| nettle-aes | 2,145.1 | -0.56 % | -0.95 % | -2.08 % | -3.02 % |
| nettle-sha256 | 2,442.5 | -0.24 % | -4.06 % | -4.27 % | -5.51 % |
| nsichneu | 5,045.2 | +1.07 % | +0.85 % | -13.20 % | -11.40 % |
| picojpeg | 4,101.5 | -0.16 % | +0.53 % | +0.78 % | -1.09 % |
| qrduino | 2,561.0 | -0.18 % | +0.09 % | -0.37 % | -0.81 % |
| sglib-combined | 2,549.0 | +0.38 % | +0.65 % | -0.63 % | -0.74 % |
| slre | 2,356.9 | -0.63 % | -1.03 % | -0.74 % | -1.12 % |
| st | 7,297.5 | -0.11 % | -0.15 % | -1.41 % | -1.47 % |
| statemate | 1,407.8 | -0.07 % | +1.65 % | +0.05 % | -0.18 % |
| ud | 3,206.8 | -0.21 % | -0.46 % | -0.47 % | -0.90 % |
| wikisort | 3,854.4 | -0.38 % | -0.75 % | -1.10 % | -1.06 % |
| all 20 | 81,071.6 | -0.08 % | -0.23 % | -1.81 % | -1.83 % |

The noise floor: the A/A pair differs by a median of 0.23 % per benchmark, at most 1.07 % (nsichneu); today's 10
runs of a benchmark spread by a median of 1.9 % (max - min over the median), at most 14.7 %.
- **Variant 2** saves 1.6 % of the instructions but only 0.23 % of the cycles, inside the floor; the one clear gain is
  nettle-sha256's -4.1 %. Folding a load into an `add` or `cmp` keeps the load's micro-op and its latency, so the
  instruction count overstates the gain; huffbench and statemate run 1.0 and 1.7 % slower, beyond their A/A.
- **Variant 3** saves 1.4 % of the instructions and 1.8 % of the cycles. Half of that is nsichneu's -13.2 %, which
  removes no instruction (it uses no R8 to R12): nsichneu is mostly region checks and flag stores, and under variant 3
  the context's words it reads (a region's host address, the budget) and the state words it writes (the flags) share
  a few cache lines at one base. Why that is 13 % faster is not measured; a store to `[r14 + flag]` followed by a
  load of `[r15 + region]` 4 KiB apart (store-to-load aliasing) is a guess, which `perf` with the
  `ld_blocks.address_alias`-class events would decide. Without nsichneu, variant 3 is about -1.0 %; CoreMark runs
  0.8 % slower (its busiest are R9 and R8, so it gains little, and pays the copy and the longer stubs).
- **2+3** is -1.83 %, as variant 3 alone: the memory operands add nothing measurable on top.

## Compiling and the state copy
The whole run, all 20 (overhead.py's phases; [instructions.txt](register-options/instructions.txt)):

| variant | compiling | per block | dispatch | stubs |
|---|---|---|---|---|
| today | 96 168 072 | 20 237 | 8 104 034 | 251 863 |
| 2 | 96 462 798 | 20 299 (+0.3 %) | 8 100 336 | 251 863 |
| 3 | 96 426 159 | 20 292 (+0.3 %) | 8 561 491 | 258 006 |
| 2+3 | 96 720 332 | 20 354 (+0.6 %) | 8 517 011 | 258 006 |

- **Compiling:** variant 2's operand choice adds about 60 instructions a block; variant 3's longer map and the merge's
  check of it about as much again.
- **The state copy** (variant 3): the stubs run one instruction more per entry (an eleventh register, less the load of
  r14), so the stub phase's growth counts the entries: 6 143 over all 20 whole runs, 601 in CoreMark's. Dispatch grows
  by 457 457 over all 20, about 75 host instructions per entry; 83 in CoreMark, 86 in crc32: the two copies of the
  152-byte state, each a `memcpy` call. That is 0.1 % of a whole run, and less in a window, which enters rarely.

## Reading
The author's, for the human, who decides:
- Memory operands (variant 2) cut instructions, not cycles: within the noise over all 20, with gains and losses of
  1 to 4 % on single benchmarks. As a feature it would add a second operand path to the data-processing emitters for
  about nothing measured.
- One base pointer (variant 3) is the only variant beyond the noise, -1.8 % of the cycles, but half of it is a
  layout effect on nsichneu that has nothing to do with R8 to R12. That effect may be reachable alone, by placing the
  state and the context's hot words together (or apart by other than 4 KiB) without freeing a register; a short
  measurement of that would separate the two before variant 3 is weighed as a feature. The register itself buys about
  1 % where R12 is busy, and costs a copy of the state at each entry (about 80 host instructions) and the engine ABI
  change (`BlockOut::STATE`, `MapReg`, `Layout`, the stubs).
- The expected ceiling, about 4 % of instructions, is not reached by either: much of R8 to R12's traffic is the
  guest's own moves and writes, which stay a load or a store whatever the operand form.

## Limits
- Callgrind counts instructions; the class of an instruction comes from its operands (overhead/README.md, Limits):
  under variant 3 a move of R12 is guest work or an access move, under variant 2 an operand of R8 to R12 a class of
  its own.
- The cycles are one host's (Zen 4), with other workspaces' jobs running; the runs that the quiet and clock checks
  refused were repeated after a 15 s pause, not after core.py's `cool_down`: its clock run, the gate build's
  CoreMark (a window of about 6 ms), read 1.3 to 1.5 GHz on every run against the idle clock's 4.75, while the bench
  build's windows read 4.2 GHz, so the cool-down never passed (a first attempt stopped after its 600 s). Each run's own
  clock check stayed. The same calibration run is `./x bench-reference`'s; that it reads so low today is a question
  for the lead.
- The first two attempts of the rounds stopped (the cool-down above; then 20 refusals in a row on nbody); the driver
  then saved each benchmark's round and resumed. The 5 rounds reported are one run of it, from the start.
- Variant 3 maps the busiest register over all 20; in CoreMark, huffbench, slre, and ud another is busier, so they
  gain least from it (CoreMark -0.5 %, slre -0.3 %, ud -0.6 %).
- Variant 2 covers data processing, compares, TST, and MOV only; shifts by a register, multiplies, extends, and
  accesses keep the copy.
