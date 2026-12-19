/* The kernels of membench-system (S1 to S8), membench-arrays (A1 to A7), and membench-registers (R1 to R6), from the
 * report's kernel tables
 * (specs/planned/memory-access/study/report.md at 53b89502d, "Kernels and proportions"); A3 is two kernels, `fft`
 * and `strided`, as the human decided. Each kernel has three entry points:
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

/* membench-registers (R1 to R6): the bench peripherals of bench_regs.h. A call that waits on their clock, their count
 * of accesses (R1, R2, R3), folds into its checksum what the wait saw at its end, never how many reads it took; every
 * call makes the same reads, so that kernel's verify prints the reads of its waits per call as the line
 * `polls: <n>`, and fails unless they divide by its calls. */
MEMBENCH_KERNEL(registers_poll_short)
MEMBENCH_KERNEL(registers_poll_long)
MEMBENCH_KERNEL(registers_timebase)
MEMBENCH_KERNEL(registers_status)
MEMBENCH_KERNEL(registers_items)
MEMBENCH_KERNEL(registers_writes)
MEMBENCH_KERNEL(registers_config)

#undef MEMBENCH_KERNEL

#endif
