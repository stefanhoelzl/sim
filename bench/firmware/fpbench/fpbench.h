/* The kernels of fpbench: hard-float patterns of open firmware for a core with the FPv5 single-precision FPU
 * (specs/architecture/benchmarks.md, "fpbench"). Each kernel has membench's three entry points (membench.h), so that
 * its ELF is built from membench/main_kernel.c:
 *   <kernel>_init()   sets up the kernel's data, outside the measured window;
 *   <kernel>_call()   runs the kernel's pattern on the same input and returns that call's checksum; a call's result
 *                     does not depend on how many calls ran before it;
 *   <kernel>_verify() the kernel's self-check after the last call: 1 correct, 0 wrong.
 * The rules of every kernel:
 * - Which sums are fused is explicit, FP_FMA, since tools/bench/build.py builds with -ffp-contract=off: the sums that
 *   the pinned GCC fuses by default in the pattern's own code. So the call and verify round alike whatever the shape of
 *   their code, and the mix of instructions is that of firmware. Two uses are in no pattern, but in the kernels' own
 *   code: control.c's conversions of the voltages to the timer's compare values, and steps() of switch.c, whose fused
 *   sums mirror the VFMAs of the threads' assembly.
 * - Values are normal or zero: no NaN, infinity, or subnormal reaches an operation or leaves one. FPSCR keeps its
 *   reset modes.
 * - A checksum is of the results' bits, never of FPSCR, EXC_RETURN, or a frame. */
#ifndef FPBENCH_H
#define FPBENCH_H

#include <stdint.h>

#define FPBENCH_KERNEL(name)                                                                                           \
    void name##_init(void);                                                                                            \
    uint32_t name##_call(void);                                                                                        \
    int name##_verify(void);

FPBENCH_KERNEL(fpbench_filter)
FPBENCH_KERNEL(fpbench_control)
FPBENCH_KERNEL(fpbench_matrix)
FPBENCH_KERNEL(fpbench_switch)

#undef FPBENCH_KERNEL

/* A * B + SUM, rounded once: a VFMA, or with a negated A a VFMS. */
#define FP_FMA(a, b, sum) __builtin_fmaf((a), (b), (sum))

#endif
