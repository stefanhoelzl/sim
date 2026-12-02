/* The kernels of membench-system (S1 to S8) and membench-arrays (A1 to A7), from the report's kernel tables
 * (specs/planned/memory-access/study/report.md, "Kernels and proportions"); A3 is two kernels, `fft` and `strided`, as
 * the human decided. Each kernel has three entry points:
 *   <kernel>_init()   sets up the kernel's data, outside the measured window;
 *   <kernel>_call()   runs one repetition on the same input and returns that call's checksum; a call's result does not
 *                     depend on how many calls ran before it;
 *   <kernel>_verify() the kernel's self-check after the last call: 1 correct, 0 wrong. */
#ifndef MEMBENCH_H
#define MEMBENCH_H

#include <stdint.h>

#define MEMBENCH_KERNEL(name)                                                                                          \
    void name##_init(void);                                                                                            \
    uint32_t name##_call(void);                                                                                        \
    int name##_verify(void);

/* membench-system */
MEMBENCH_KERNEL(system_queue)
MEMBENCH_KERNEL(system_stream)
MEMBENCH_KERNEL(system_lists)
MEMBENCH_KERNEL(system_alloc)
MEMBENCH_KERNEL(system_packets)
MEMBENCH_KERNEL(system_calls)
MEMBENCH_KERNEL(system_copies)
MEMBENCH_KERNEL(system_interpreter)

/* membench-arrays */
MEMBENCH_KERNEL(arrays_dot)
MEMBENCH_KERNEL(arrays_biquad)
MEMBENCH_KERNEL(arrays_fft)
MEMBENCH_KERNEL(arrays_strided)
MEMBENCH_KERNEL(arrays_cipher)
MEMBENCH_KERNEL(arrays_hash)
MEMBENCH_KERNEL(arrays_bignum)
MEMBENCH_KERNEL(arrays_pixels)

#undef MEMBENCH_KERNEL

#endif
