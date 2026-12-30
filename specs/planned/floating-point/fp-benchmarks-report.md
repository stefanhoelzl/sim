# Report: fpbench on sim, and the soft float's share

Status: feature 6 of the [floating-point milestone](README.md), design note [fp-benchmarks.md](fp-benchmarks.md). Every
number is of the tree at feature 6, measured on 2026-12-30. Feature 7 changes the code that they measure, so they
stay here and aren't updated.

## Summary
- **The soft float takes 84 to 91 % of the host time** in the three arithmetic kernels, and 57 % in the context switch
  ([the split](#the-split-of-a-window)).
- **Three groups of operations are above 5 % of a window's host time:** VFMA with VFMS in all four kernels, VMUL with
  VNMUL in three, and VADD with VSUB in two. Every other group is below 4 % ([the groups](#the-groups-of-operations)).
- **Native paths for the three groups** would cut the time by an estimated 12.7 to 7.7 times in the filter, 6.4 to 5.2
  in the control kernel, 4.9 to 4.2 in the matrix kernel, and 2.4 to 2.3 in the switch kernel, at 20 and at 40 host
  instructions an operation ([the projection](#with-native-paths)). No spike has measured it. Dependent chains cost more
  than a count of instructions shows: the matrix kernel's VFMAs are one serial sum through memory.
- **sim runs the kernels at 1.3 to 3.8 times real time** today. Times those ratios, that is about 6 to 19.
- **QEMU runs the three arithmetic kernels 3.4 to 5.6 times as fast as sim** today, and sim the context switch 24 times
  as fast as QEMU ([the comparison](#beside-the-competitors)). With the three groups native, the estimate puts sim ahead
  of QEMU in all four, narrowly at its slow end.
- **The groups below 5 % then weigh more.** In the control kernel they are 8 % of the window today, and would be about
  half of it once the three groups are native.

## How the numbers were taken
The host is an AMD Ryzen 7 7840U (Zen 4), kernel 7.2.11, on mains power with the platform profile `balanced`. It wasn't
quiet: the 1-minute load was 3.70 to 6.59 during the IBS profiles, and other processes, such as a callgrind of another
worktree, ran beside some of the measurements. A range in parentheses is the least and the most of the runs, beside
their median.

- **Instructions:** the runner of `./x bench` on the gate's build, under callgrind with the options of `bench.py`. The
  calls are the executions of the call instructions in the generated code, by the block map. `--separate-callers=6`
  gives each instruction of the soft float's shared functions, such as `fp_round`, to the operation that called it. The
  windows' totals are those of `./x bench` to the instruction. For the control kernel, `callgrind_annotate
  --inclusive=yes` on the file of `./x bench` gives the same calls and inclusive counts.
- **Host time:** the same runner on the competitor build's ELF files for `sim`, under
  `./x perf record -e ibs_op/swfilt=1/u -c 200000`: a sample per 200 000 cycles, 5 runs of each arithmetic kernel with
  43 000 to 76 000 samples a run, and 20 runs of the switch kernel with about 2 400. Only the samples between the
  first and the last one in the window's blocks count. A period of 50 000 cycles lost a quarter of the switch kernel's
  samples to the kernel's rate limit, so those runs were discarded; at 200 000 the samples times the period
  give the cycles of `./x perf stat`, within 2 %.
- **A shared function's samples** are divided among the operations by address, in proportion to the instructions that
  callgrind counts there for each. This concerns 38 to 61 % of a window's samples.
  [A second profile](#the-check-of-the-division) checks the division.
- **The check of the method:** IBS by micro-ops (`cnt_ctl=1`, 3 runs, 20 of the switch kernel) against callgrind's
  instructions, in percent of the window. In the arithmetic kernels they agree within 1 point, in the switch kernel
  within 3.

| Kernel | Generated code: micro-ops, instructions | Soft float | The rest of Rust |
|---|---|---|---|
| `fpbench-filter` | 7.6, 7.7 | 92.4, 92.3 | 0.0, 0.1 |
| `fpbench-control` | 10.9, 11.4 | 89.1, 88.5 | 0.0, 0.1 |
| `fpbench-matrix` | 15.4, 16.0 | 84.2, 83.8 | 0.4, 0.2 |
| `fpbench-switch` | 23.4, 25.4 | 48.6, 46.1 | 28.1, 28.5 |

### The check of the division
`./x perf record -e cycles:u -j any_call,u -c 400009` records the last 16 calls with each sample, and the newest one
from the generated code names the operation. 3 runs of each arithmetic kernel, with 22 000 to 41 000 samples a run,
and 20 of the switch kernel, with about 1 200. The shares are of the soft float's time, without the calls' own code:

| Kernel | Group | By the call | The division, same samples | The division, IBS |
|---|---|---|---:|---:|
| `fpbench-filter` | VFMA, VFMS | 84.8 % (84.8 to 85.2) | 79.8 % | 85.1 % |
| | VMUL, VNMUL | 15.2 % (14.8 to 15.2) | 20.2 % | 14.9 % |
| `fpbench-control` | VFMA, VFMS | 48.4 % (47.9 to 48.5) | 45.2 % | 49.7 % |
| | VMUL, VNMUL | 29.1 % (28.8 to 29.2) | 31.8 % | 27.5 % |
| | VADD, VSUB | 15.7 % (15.1 to 16.6) | 16.0 % | 15.2 % |
| | VCVT from an integer | 1.8 % (1.6 to 2.3) | 1.8 % | 3.7 % |
| | VCMPE | 2.3 % (2.1 to 3.1) | 1.7 % | 1.9 % |
| | VCVT to an integer | 2.4 % (2.2 to 2.9) | 3.6 % | 2.0 % |
| `fpbench-matrix` | VFMA | 94.1 % (93.4 to 94.5) | 93.9 % | 94.5 % |
| | VDIV | 3.5 % (3.5 to 4.1) | 3.8 % | 3.5 % |
| | VSQRT | 1.3 % (1.2 to 1.4) | 1.1 % | 1.2 % |
| | VMUL | 1.0 % (0.8 to 1.0) | 1.0 % | 0.8 % |
| `fpbench-switch` | VADD, VSUB | 55.6 % (51.7 to 59.1) | 51.6 % | 51.1 % |
| | VFMA | 31.6 % (29.0 to 35.3) | 32.8 % | 36.3 % |
| | VMUL | 12.9 % (10.9 to 14.8) | 16.0 % | 12.9 % |

- **The error of the division** is up to 5 points of the soft float's time on the same samples, in the filter; 3 in the
  control kernel, 4 in the switch kernel, and under 1 in the matrix kernel. The IBS division, which this report uses,
  is within 2 points of the calls in the arithmetic kernels and within 5 in the switch kernel. That is at most 3 points
  of a window.
- **No group changes its side of 5 %** by the calls: of the window, calls' own code included, the switch kernel's VMUL
  then has 8.0 %, the matrix kernel's VDIV 3.2 %, and the control kernel's VCVT from an integer 1.9 %, not 3.6 %.
- **In the switch kernel** 9 % of the soft float's samples have no soft-float call as their newest one, nearly all of
  them the FP check instead. They count as VADD, the first operation after each switch: of the 1 218, 812 lie in
  functions that VADD and VSUB alone run, 4 in one of VFMA's, and the rest in shared ones.
- `cycles:u` samples land behind the instruction that took the time, so this profile serves for the operation alone, not
  for the split of a window.

The cycles per call, by the IBS division, are no independent check, but show how the cost moves between kernels:

| Kernel | VFMA, VFMS | VMUL, VNMUL | VADD, VSUB | VMUL over VFMA |
|---|---:|---:|---:|---:|
| `fpbench-filter` | 130 | 96 | | 0.74 |
| `fpbench-control` | 132 | 93 | 112 | 0.71 |
| `fpbench-matrix` | 116 | 87 | | 0.75 |
| `fpbench-switch` | 146 | 107 | 136 | 0.73 |

An operation costs up to a quarter more in one kernel than in another, so no single cost per operation holds for all
firmware. The ratio of VMUL to VFMA stays at 0.71 to 0.75, though the kernels run from 1.2 to 83 VFMAs per VMUL. This
points to a spread that is the kernel's, common to its operations, and not to samples given to the wrong group.

## The split of a window
The instructions are of the gate's window, the host time of the competitor build's, which runs the same call 4 to 180
times as often. "Calls" is the part of the generated code that calls the soft float: 20 or 21 instructions an
operation, from the saving of the registers to the stores of the result and of FPSCR.

| Kernel | Host instructions | Generated code | Calls, within it | Soft float | The rest of Rust |
|---|---:|---|---:|---|---|
| `fpbench-filter` | 568.8 M | 8.9 % (8.7 to 9.1) | 6.2 % | 91.1 % (90.9 to 91.3) | 0.0 % |
| `fpbench-control` | 409.4 M | 11.8 % (11.5 to 12.0) | 7.8 % | 88.2 % (88.0 to 88.5) | 0.0 % |
| `fpbench-matrix` | 184.8 M | 16.1 % (16.0 to 16.4) | 5.0 % | 83.7 % (83.4 to 83.8) | 0.2 % (0.2 to 0.3) |
| `fpbench-switch` | 420.5 M | 20.9 % (18.9 to 23.5) | 3.2 % | 56.5 % (54.7 to 59.0) | 22.4 % (20.4 to 24.5) |

The rest of Rust in the switch kernel is the engine's and the exception model's work for each switch, not the soft
float's: `run_until`, the translation cache's `probe`, `resume`, `execution_priority`, and `preempting` lead it.

## The groups of operations
A group is what one native path would serve. The calls are those of the gate's window; the instructions per call
include the call's own 20 or 21. Both shares are of the whole window and include the call. **The share of host time
decides**; bold is above the milestone's 5 %.

| Kernel | Group | Calls | Instructions a call | Share of instructions | Share of host time |
|---|---|---:|---:|---:|---|
| `fpbench-filter` | VFMA, VFMS | 1 094 400 | 436 | 83.8 % | **82.2 %** (82.0 to 82.8) |
| | VMUL, VNMUL | 273 600 | 281 | 13.5 % | **15.0 %** (14.3 to 15.2) |
| `fpbench-control` | VFMA, VFMS | 438 240 | 440 | 47.1 % | **46.7 %** (46.6 to 47.8) |
| | VMUL, VNMUL | 358 560 | 280 | 24.5 % | **26.9 %** (24.7 to 27.0) |
| | VADD, VSUB | 159 360 | 369 | 14.4 % | **14.4 %** (14.2 to 14.4) |
| | VCVT from an integer | 79 680 | 144 | 2.8 % | 3.6 % (2.9 to 3.7) |
| | VCMPE | 156 040 | 88 | 3.4 % | 2.4 % (2.3 to 2.6) |
| | VCVT to an integer | 79 680 | 149 | 2.9 % | 2.1 % (2.0 to 2.8) |
| `fpbench-matrix` | VFMA | 369 184 | 418 | 83.5 % | **83.6 %** (83.4 to 83.9) |
| | VDIV | 17 792 | 338 | 3.3 % | 3.2 % (3.1 to 3.2) |
| | VSQRT | 4 448 | 344 | 0.8 % | 1.1 % (1.0 to 1.2) |
| | VMUL | 4 448 | 281 | 0.7 % | 0.8 % (0.7 to 0.8) |
| `fpbench-switch` | VADD, VSUB | 261 120 | 402 | 24.9 % | **30.2 %** (29.1 to 31.4) |
| | VFMA | 174 080 | 433 | 17.9 % | **21.5 %** (20.5 to 22.8) |
| | VMUL | 87 040 | 281 | 5.8 % | **7.9 %** (7.4 to 8.5) |

- **The margin:** the least group above the limit has 7.9 %, the largest one below it 3.6 %. Only the divided part of a
  share can be wrong by the division. To change sides, that part would have to be half as large for the switch kernel's
  VMUL, 1.5 times as large for the control kernel's VCVT from an integer, and 1.8 times for the matrix kernel's VDIV.
  Host time and instructions put every group on the same side.
- **The two directions of VCVT** are two groups, since each needs an SSE operation and a guard of its own. Together
  they have 5.7 % of the control kernel's host time.
- **VMLA and VMLS** are in no kernel, so this report says nothing about them.

## With native paths
An estimate that no spike has measured. A native operation, a guard and the SSE operation, replaces the soft float and
its call, for the groups above 5 %. Four costs of it, all else as measured:

| Kernel | Native groups | 20 instructions | 40 instructions | 10 cycles | 15 cycles |
|---|---|---:|---:|---:|---:|
| Host time, times less: | | | | | |
| `fpbench-filter` | VFMA, VMUL | 12.7 | 7.7 | 9.4 | 6.8 |
| `fpbench-control` | VFMA, VMUL, VADD | 6.4 | 5.2 | 5.1 | 4.3 |
| `fpbench-matrix` | VFMA | 4.9 | 4.2 | 4.2 | 3.7 |
| `fpbench-switch` | VADD, VFMA, VMUL | 2.4 | 2.3 | 2.2 | 2.1 |
| Real-time factor, from today's: | | | | | |
| `fpbench-filter` | 1.25 | 16 | 9.6 | 12 | 8.5 |
| `fpbench-control` | 1.52 | 9.7 | 7.9 | 7.8 | 6.5 |
| `fpbench-matrix` | 3.84 | 19 | 16 | 16 | 14 |
| `fpbench-switch` | 3.79 | 9.1 | 8.7 | 8.3 | 8.0 |

- **The instructions' time** is that of the kernel's other generated code, 0.22 to 0.32 cycles an instruction, so 20
  instructions are 4 to 6 cycles. At 20 the windows are 42.6 M, 76.9 M, 37.9 M, and 226.3 M instructions.
- **The columns by cycles** are for dependent chains, which wait for latency: each result goes through the state in
  memory to the next operation. The matrix kernel's VFMAs are one serial sum of that kind, so 20 instructions are
  optimistic there.
- **Every operation is taken to pass the guard.** That assumes FPSCR.IXC already set, rounding to nearest, every
  operand normal or zero, and a result that is finite and clear of the underflow range, or an exact zero. The kernels'
  values are normal or zero and FPSCR keeps its reset modes ([fpbench's report](fpbench-report.md#the-values)); the
  first inexact operation sets IXC in the soft float.
- **No write of FPSCR is counted,** since with IXC set a guarded operation changes no flag.
- **VFMA needs a host with FMA.** Without it the largest group of three kernels stays in soft float. Its guard also
  checks three operands where VADD's checks two, which one cost for every group leaves out.
- **The factor today** is the reference run's ([below](#beside-the-competitors)): the window's guest time at 160 MHz
  over its wall time, on a quiet machine.
- **With every group native,** at 20 instructions, the control kernel's time falls 11.5 times, not 6.4, and the matrix
  kernel's 6.5 times, not 4.9. The groups below 5 % of today's window are then a much larger part of what is left:
  the conversions and the compares about 52 % of the control kernel's, and VDIV about 16 % of the matrix kernel's.
- **The switch kernel is limited by its switches:** without any soft float, the rest of Rust and the generated code
  would still take 40 % of today's time.

## Beside the competitors
The wall time of the window in seconds, by `./x bench-reference` on 2026-12-30, on a quiet machine on mains power with
the platform profile `performance`: one run each, every one accepted at its first attempt. The entries are in
`bench/reference/reference.json`. The last column is sim's time over the ratios of [the projection](#with-native-paths),
an estimate.

| Kernel | sim | QEMU | QEMU `-icount` | Renode | Unicorn | sim with native paths |
|---|---:|---:|---:|---:|---:|---:|
| `fpbench-filter` | 3.035 | 0.545 | 0.569 | 2.498 | 1.254 | 0.24 to 0.45 |
| `fpbench-control` | 1.952 | 0.576 | 0.612 | 2.903 | 1.311 | 0.30 to 0.45 |
| `fpbench-matrix` | 2.050 | 0.589 | 0.616 | 2.794 | 1.562 | 0.42 to 0.55 |
| `fpbench-switch` | 0.102 | 2.418 | 2.407 | 1.901 | not run | 0.04 to 0.05 |

QEMU computes an operation in host FP code where its guard holds, the pattern that feature 7 would follow.

## A faster soft float
`fp_round` alone has 37 to 42 % of the host time of the three arithmetic kernels, for all operations together. Its
time and that of `rounded_sum` lie spread over shifts of 128-bit integers, with no single hot instruction. A product
of two single-precision significands fits in 64 bits, so a 64-bit rounding could serve VMUL. That would also speed up
what a guard refuses. Nothing here measures the gain.

## Limits
- IBS marks an operation when the processor dispatches it. Time that a slow operation makes later ones wait can show at
  the later ones, so the shares of VDIV and VSQRT are the least certain.
- One control run of the five took 34 % more cycles than the others, beside other load. It is in the ranges.
- The profile needs an AMD processor with IBS and the filter `swfilt`.
