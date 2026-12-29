# Report: fpbench, the hard-float kernels on the competitors

Status: feature 0 of the floating-point milestone, design note [fpbench.md](fpbench.md). It records where each
kernel's pattern is in its project, the sums that GCC fuses there, the FP instructions each kernel runs, the windows
per simulator, the checks of the results, and the check of the existing ELF files' bytes.

## Summary
- **Every pattern is in its project** ([the patterns](#the-patterns)). The conversions, the limits, and the order of
  the steps around CMSIS-DSP's four motor functions are the kernel's own.
- **The competitors agree.** Each ELF prints one line, the same on QEMU, QEMU `-icount`, and Renode, and on Unicorn for
  the three arithmetic kernels, with `r0` 1: 75 passes of 75 runs. The host computes the same three checksums.
- **The existing ELF files keep their bytes:** `common.elf_hash` of each of the 379 files of the five builds is the
  same before and after.
- **No value is subnormal, infinite, or NaN:** the only sticky flag of the four kernels is IXC, with flush-to-zero on
  too ([the values](#the-values)).

## How the numbers were taken
The builds, from the repository root; each prints the directory of its ELF files:

```sh
uv run --no-project python -I tools/bench/build.py                     # the gate's
uv run --no-project python -I tools/bench/build.py --bench qemu-an505  # sim, renode-l552, and unicorn alike
```

- **The runs:** `core.run_adapter(adapter, benchmark, out, index, cpus=..., elf_dir=build.elf_dir(adapter.TARGET))` of
  `tools/bench/`, for each name of `build.FPBENCH` and each adapter of `tools/bench/sims/` but sim's, with `cpus` the
  map from 1 and 2 to `core.choose_cpus` of each. It calls `common.verdict`: the stops 1, 2, 0, `r0` 1, and exactly the
  line of `expected.txt`. The window is the result's `window_s`.
- **The instructions:** a QEMU TCG plugin, on the command of the adapter `sims.qemu_icount` with `-plugin` added. It
  registers a callback on every instruction, by its address, and counts from the execution of `BKPT #1` to that of
  `BKPT #2`. The counts per address, joined with `arm-none-eabi-objdump -d` of the same ELF, give the counts per
  mnemonic. An instruction in an IT block counts also where its condition fails.
- **The host's checksums:** a `main` that calls the kernel's init, its call three times, and its verify, and prints the
  last checksum, linked with `bench/firmware/fpbench/<kernel>.c` and `bench/firmware/membench/membench_common.c` by
  `gcc -std=gnu11 -mfma -ffp-contract=off -fno-math-errno`, at `-O0` and at `-O2`. It clears MXCSR's sticky flags first
  and reads them last.
- **The values on the target:** the ELF files linked by `build.link` with `build.FP_CFLAGS` from a copy of `startup.c`
  that also sets bit 24, FZ, of FPDSCR (0xE000_EF3C) and of FPSCR after it enables the FPU, and a copy of
  `main_kernel.c` that prints FPSCR after the verify.
- **The broken kernels:** copies of a kernel's file with the one change that
  [the section on verify](#each-verify-can-fail) names, built and run the same way.
- **The ELF files' bytes:** `common.elf_hash` of every `*.elf` in `build.elf_dir()` and in `build.elf_dir(target)` for
  each of `build.BENCH_TARGETS`, at 4aadb1006 and after the change, compared by build and name.

## The patterns
CMSIS-DSP is commit `4b6f26593e9d3b24a9bc93b3646a3a859238eae2`, FreeRTOS-Kernel V11.3.3 commit
`89592801dd8b73329a7583719b7e3567b50910e5`, both in the tool cache's `cache/src-aside/`.

| Kernel | Pattern | Source |
|---|---|---|
| `fpbench-filter` | `arm_biquad_cascade_df2T_f32`, its plain loop | CMSIS-DSP `Source/FilteringFunctions/arm_biquad_cascade_df2T_f32.c:351-649`, the sample's work `:616-626` |
| `fpbench-control` | `arm_clarke_f32`, `arm_park_f32`, `arm_pid_f32`, `arm_inv_park_f32` | CMSIS-DSP `Include/dsp/controller_functions.h:649-660`, `:453-466`, `:287-305`, `:550-563` |
| `fpbench-matrix` | `arm_mat_mult_f32`, its plain loop | CMSIS-DSP `Source/MatrixFunctions/arm_mat_mult_f32.c:597-734`, the element's sum `:654`, `:696-706` |
| | `arm_quaternion_normalize_f32` | CMSIS-DSP `Source/QuaternionMathFunctions/arm_quaternion_normalize_f32.c:84-104` |
| `fpbench-switch` | PendSV's test of FType, the save of S16 to S31, LR, and R4 to R11, and their restore | FreeRTOS `portable/GCC/ARM_CM33_NTZ/non_secure/portasm.c:427-429`, `:433-434`, `:493-498`, `:502-503` |
| | the yield, and PendSV at the lowest priority | FreeRTOS `port.c:1040-1049`, `:2271` |

What the kernels leave out: CMSIS-DSP's unrolled loops (`ARM_MATH_LOOPUNROLL`), and FreeRTOS's PSPLIM, PAC, BASEPRI,
and scheduler. `fpbench-control` adds the conversions from the ADC's counts and to the timer's, the limits by compares,
and the limited output as the controller's next y[n-1], so that its integral doesn't wind up.

### The fused sums
The pinned GCC 15.2 compiled the pattern's own code with the kernels' flags but its default `-ffp-contract`. `FP_FMA`
is at each sum that it fuses there. Two more uses are the kernels' own code, in no pattern: the last two rows.

| Code | Product alone | Fused | Plain |
|---|---|---|---|
| a biquad's sample | `a2 * y` | `b0 x + d1`; `b1 x + d2`, then `+ a1 y`; `+ b2 x` | |
| Clarke | `1.1547 ib` | `+ 0.57735 ia` | |
| Park | `beta sin`, `beta cos` | `+ alpha cos`, `- alpha sin` (`VFMS`) | |
| a PID controller | `A1 x[n-1]` | `+ A0 x[n]`, `+ A2 x[n-2]` | `+ y[n-1]` |
| inverse Park | `-(vq sin)` (`VNMUL`), `vq cos` | `+ vd cos`, `+ vd sin` | |
| a matrix element | | each product onto the sum from 0 | |
| a quaternion's length | the square of element 1 | the squares of elements 0, 2, 3 | |
| a voltage to a timer's compare value, the control kernel's own | | `110 v + 2000` | |
| a thread's step, the switch kernel's own | `S2 * S17` | `S16 + S1 S30`, `S31 + S18 S3` | `S0 + S31`, `S15 - S16`, `S19 + S4` |

The filter's inner loop has the same instructions as CMSIS-DSP's, but `cmp` in place of `subs` for its count.

## The instructions
The windows of the competitor build on QEMU `-icount`. The counts per call are the same in both builds; the gate's
window is the window without the scale. No ELF has a `VMLA`, a `VMLS`, or a call of a soft-float function.

| ELF | A call | Instructions a call | Calls, gate | Window, gate | FP instructions |
|---|---|---:|---:|---:|---:|
| `fpbench-filter` | 3 axes, 32 samples, 6 stages | 8 434 | 475 | 4.01 M | 70.7 % |
| `fpbench-control` | 48 steps | 4 894 | 830 | 4.06 M | 73.3 % |
| `fpbench-matrix` | 16 steps | 14 405 | 278 | 4.00 M | 33.4 % |
| `fpbench-switch` | 130 switches | 5 822 | 680 | 3.96 M | 17.8 % |

The FP instructions of one call, by count:

| ELF | Arithmetic, compares, conversions | Moves, loads, stores |
|---|---|---|
| `fpbench-filter` | `vfma` 2 304, `vmul` 576 | `vmov.f32` 1 728, `vldmia` 576, `vstmia` 576, `vldr` 127, `vstr` 72 |
| `fpbench-control` | `vfma` 480, `vmul` 384, `vcmpe` 188, `vadd` 96, `vsub` 96, `vcvt.f32.s32` 96, `vcvt.u32.f32` 96, `vfms` 48, `vnmul` 48 | `vldr` 912, `vmov.f32` 336, `vstr` 288, `vmov` 192, `vmrs` 188, `vselgt` 92, `vldmia` 48 |
| `fpbench-matrix` | `vfma` 1 328, `vdiv` 64, `vmul` 16, `vsqrt` 16 | `vldr` 1 664, `vldmia` 1 344, `vstmia` 384 |
| `fpbench-switch` | `vadd` 256, `vfma` 256, `vsub` 128, `vmul` 128 | `vstmdb` 130 and `vldmia` 130 of S16 to S31, `vldmia` 2 and `vstmia` 2 of S0 to S31, `vpush` 1, `vpop` 1 |

- **The checksum's share** of a window is 12.7 % for the filter, 9.3 % for the control kernel, 4.5 % for the matrix
  kernel, and 8.9 % for the switch kernel, whose handler has 60.3 %.
- **In the switch kernel** one `vldmia` of S16 to S31 a call is skipped: the second thread's first frame is a basic one.

The switch kernel's handler, from the gate's build:

```text
PendSV_Handler:
  mrs      r0, PSP
  tst.w    lr, #16                FType
  it       eq
  vstmdbeq r0!, {s16-s31}         completes the lazy save of S0 to S15 and FPSCR
  mov      r3, lr
  stmdb    r0!, {r3, r4, r5, r6, r7, r8, r9, sl, fp}
  ...                             the stack pointer, the other thread, the count
  ldmia.w  r0!, {r3, r4, r5, r6, r7, r8, r9, sl, fp}
  cmp      r3, #0                 a thread that never ran
  it       eq
  orreq.w  r3, lr, #16
  tst.w    r3, #16
  it       eq
  vldmiaeq r0!, {s16-s31}
  msr      PSP, r0
  bx       r3
```

## The runs
The competitor build on an AMD Ryzen 7 7840U, five runs each, every run started at a 1-minute load of 2.6 to 3.0, with
another build on the machine at times. The times are the least and the most of the five windows, a check of the sizes
and no measurement of speed.

| ELF | Scale | Window, instructions | QEMU | QEMU `-icount` | Renode | Unicorn |
|---|---:|---:|---|---|---|---|
| `fpbench-filter` | 80 | 320 M | 0.65 to 0.66 s | 0.66 to 0.67 s | 2.9 to 3.0 s | 1.5 to 1.6 s |
| `fpbench-control` | 70 | 284 M | 0.67 to 0.72 s | 0.71 to 0.76 s | 3.5 to 4.2 s | 1.4 to 1.6 s |
| `fpbench-matrix` | 180 | 721 M | 0.67 to 0.69 s | 0.72 to 0.75 s | 3.5 to 3.8 s | 1.8 to 1.9 s |
| `fpbench-switch` | 4 | 15.8 M | 2.7 to 2.8 s | 2.8 to 2.9 s | 2.2 to 2.4 s | not run |

The shortest window on QEMU is the filter's, 0.65 s, above the 0.54 s of the shortest of the other benchmarks.

```text
fpbench-filter checksum: 0x863da32f
fpbench-control checksum: 0x796cbabb
fpbench-matrix checksum: 0x8e30ab60
fpbench-switch checksum: 0xd2cdb410
```

## The checks of the results
- **The host:** the three arithmetic kernels, built for x86-64 with GCC 13.3 and `-mfma`, print the same checksums at
  `-O0` and at `-O2`, and their verify passes.

### The values
- On the host, MXCSR's only sticky flag after init, the calls, and verify is inexact: no invalid operation, subnormal
  operand, division by zero, overflow, or underflow.
- On QEMU `-icount`, copies of all four kernels with FPSCR.FZ and FPDSCR.FZ set print the same checksums, and FPSCR
  ends with IXC alone: a subnormal operand would set IDC, a subnormal result UFC. The switch kernel's flags are those
  of its verify, which makes the threads' operations on the main stack.
- `fpbench-control`'s q voltage reaches and leaves both limits in a call.

### Each verify can fail
Copies of the switch kernel with one line broken end with `r0` 0: a handler that doesn't restore S16 to S31, one that
doesn't save them (both also on Renode), one that loses S31, one that copies S17 to S16 before its return, and one
that counts a switch twice. A call that never clears SPSEL ends in a fault. On the host, verify returns 0 for copies
of the filter and of the matrix kernel that round a fused sum twice, a matrix kernel that leaves an element out of the
length, and a control kernel without its lower limit or that never shifts x[n-1] to x[n-2].

## The existing ELF files' bytes
`common.elf_hash` of the 379 ELF files at 4aadb1006, 75 in the gate's build and 76 in each of the four competitor
builds, equals that of the same file after the change. Each build gains the four ELF files, 399 in all.

`./x test-tools tools/bench` passes, 98 tests, four of them this feature's. `./x gate` passes on 536a8c4e9, every
check, 0 skipped.
