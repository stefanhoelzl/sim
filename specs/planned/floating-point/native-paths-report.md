# Report: native paths for the FP operations

Status: feature 7 of the [floating-point milestone](README.md), design note [native-paths.md](native-paths.md). Measured
on 2026-12-30 on an AMD Ryzen 7 7840U (Zen 4), a busy machine.

## Summary
- **Every path equals the soft float** bit for bit, result and FPSCR, in every case run.
- **An ordinary operation takes 11 to 17 host instructions,** where the soft float with its call takes 89 to 664.
- **The target is reached:** by `./x bench-reference` sim takes 0.24 to 0.42 of QEMU's time in the arithmetic kernels
  ([the reference run](#the-reference-run)), 7.6 to 14 times as fast as by the soft float.
- **A host without FMA** runs them in 0.50 to 0.90 of the target's time, measured on a busy machine.

## The hand runs
A program outside the tree ran an instruction over tables of cases on the core, 12 000 at a time, on an engine with the
paths and on one whose code calls the soft float alone, and compared S0 to S3 and FPSCR. It first compared VADD with
VSUB, and saw 10 117 of 12 000 differ.

| Run | Operations | Cases of each | Differ |
|---|---|---|---:|
| Random, with FMA and without | 65 instructions, fixed point with up to three counts of fraction bits | 100 008 000 | 0 |
| Every operand, IXC 1, FZ 0 or 1 | 24 of one operand; not fixed point or VCMP with zero | all 2^32 | 0 |

- **The random cases** follow the spike's: 7 of 16 aim at a border of the range, a cancellation, or a tie of the
  double-precision form. One FPSCR in 16 has IXC 0, 3 in 64 another `RMode`, and half have FZ 1.

## Each condition of the guard
Each was taken out in turn, and the tests ran: the 44 bits of FPSCR in the table's rows and 22 others. Each makes a test
fail. Two conditions of the spike's made none fail, and are gone:
- **AHP 0 for the conversion to a half:** the formats differ from infinity on alone, which the range refuses. FZ 0 went
  with it, since a subnormal operand gives a zero, which the range refuses too.
- **The zero addend of a fused operation:** a zero result with a zero factor has one.

## The costs
Host instructions and cycles of one operation, by `./x perf stat` on 32 M in a loop of the engine's code, the loop's own
taken off, the least of 5 runs at a load of 20 to 22. "Chain" feeds each result to the next operation.

| Operation | Soft float | Native | Chain | Without FMA | FZ 1 |
|---|---|---|---|---|---|
| VADD | 400, 142 | 11, 2.1 | 12.6 | 11, 3.0 | 24, 4.8 |
| VFMA | 433, 137 | 12, 2.1 | 13.5 | 22, 3.7 | 29, 7.9 |
| VMLA | 664, 251 | 17, 4.8 | 13.0 | 17, 5.2 | 34, 11.1 |
| VCMP | 89, 24 | 14, 4.5 | | 14, 4.6 | 27, 9.1 |

## The wall time
Seconds of the window on the reference build's ELF files, the median of 7 interleaved runs, the least and the most in
parentheses, at a load of 7 to 12, the platform profile `balanced`. The soft float is 18 to 21 % slower than in the
[spike's run](spikes/native-paths.md#the-wall-time), and the paths 17 to 21 %, so the load is probably the difference.

| Form | Filter | Control | Matrix | Switch |
|---|---|---|---|---|
| **target** | **0.545** | **0.576** | **0.589** | 2.418 |
| With FMA | 0.263 (0.245 to 0.287) | 0.185 (0.172 to 0.360) | 0.300 (0.280 to 0.315) | 0.054 (0.050 to 0.055) |
| Without | 0.435 (0.406 to 0.482) | 0.290 (0.273 to 0.511) | 0.533 (0.499 to 0.551) | 0.054 (0.049 to 0.057) |
| Soft float | 3.844 (3.705 to 4.233) | 2.485 (2.286 to 3.139) | 2.660 (2.425 to 2.733) | 0.134 (0.125 to 0.137) |

## The reference run
`./x bench-reference` on 2026-12-30, seconds of the window, one accepted run each. QEMU ran again beside sim, since the
host's kernel had changed since the morning, where it took the target's times.

| Kernel | sim | QEMU, the same run | QEMU, the target | Real-time factor |
|---|---:|---:|---:|---:|
| `fpbench-filter` | 0.215 | 0.619 | 0.545 | 17.7 |
| `fpbench-control` | 0.146 | 0.619 | 0.576 | 20.2 |
| `fpbench-matrix` | 0.269 | 0.643 | 0.589 | 29.3 |

Other work kept the machine from quiet after these: the switch kernel, and Renode and Unicorn on the matrix kernel, have
their entries of the soft float's day or the older kernel, which the tool names stale.

## `./x bench`
The windows of `fpbench` fall by 94.5 % (filter), 91.4 % (control), 85.7 % (matrix), and 46.7 % (switch). No other
benchmark's generated code changes. MXCSR's test decides the others' rises, in three forms: at each entry and exit, the
design note's first; at each entry; and once a run, which is built. Against feature 6, then against `main` (be8d56dbd):

| Window | Entry and exit | Entry | Once a run | Feature 6, `main` | Entry, `main` | Once a run, `main` |
|---|---:|---:|---:|---:|---:|---:|
| `irqbench-systick-wfi` | +2.23 % | +1.80 % | +1.73 % | +1.98 % | +3.81 % | **+3.74 %** |
| `irqbench-pendsv-switch` | +0.91 % | +0.65 % | -0.19 % | +1.41 % | +2.07 % | +1.22 % |

**`irqbench-systick-wfi` stays over the milestone's 2 %:** a run of it has about one entry, and feature 6 left no room.
**One form is counted on every host:** valgrind 3.22 gives the program FMA whatever the host has (ECX `0x1ffafbff` in
`amd64g_dirtyhelper_CPUID_avx2`, `VEX/priv/guest_amd64_helpers.c`), and `HOST_FLAGS` asks for F16C.

## The largest block
48 of one instruction, in bytes, as a block and in its stepping version: 21 696 and 35 815 with FMA (VNMLA), 24 384 and
38 551 without (VFNMA, VFNMS), 4 352 and 18 487 by the soft float alone. Each has at most 96 of the 672 cold paths.

## Limits
- **Valgrind gives an exact zero of `vfnmadd` and `vfnmsub` the wrong sign:** `dis_FMA` negates the other operation's
  result, so under `./x memcheck` the tests leave out that sign, or VFMS and VFNMA. That run, of the FP, FP context, and
  MXCSR tests, passes with no memory error: 1 076 tests.
- **The soft float still runs** an accumulate that cancels to zero, as it looks like an underflow; with FZ 1 a VADD or a
  VSUB that does; and, without FMA, a sum that is a tie, frequent for operands with few fraction bits.
