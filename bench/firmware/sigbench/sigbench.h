/* The kernels of sigbench (specs/planned/connections/signal-report.md at caefe55d3, "Benchmarks and kernels"; their
 * bench peripherals: specs/architecture/bench-peripherals.md): K1 `periodic` to K6 `clocks`, the polled forms of the
 * signal patterns of open firmware; K3 `serial`'s signals and those of K5 `chain`'s key matrix leave the chip. Each
 * kernel has membench's three entry points (membench.h), so that a kernel's own ELF is built from
 * membench/main_kernel.c:
 *   <kernel>_init()   sets up the kernel's data, outside the measured window;
 *   <kernel>_call()   runs one repetition on the same script and returns that call's checksum; a call's result does
 *                     not depend on how many calls ran before it, nor on which kernel ran before it in the mix;
 *   <kernel>_verify() the kernel's self-check after the last call: 1 correct, 0 wrong.
 *
 * The rules every kernel keeps:
 * - it makes only 32-bit word accesses to a register (bench_regs.h), and polls: no exception, no WFI, no WFE;
 * - its checksum folds in only values its bench models fix at their own instants: captures, codes, received bytes,
 *   error counts of frames, counts at model events. A value read at an instant the firmware picks (a counter read, a
 *   poll's length) is checked, never folded in; no count of polls is folded in or printed;
 * - it fails its self-check on any overrun flag, on any check of its own, and on any poll that times out;
 * - each call stops every block it started and restores the shared state it changed (the clock block's source,
 *   divider, and gates), so the next call, of its own or of another kernel, starts from the same state. */
#ifndef SIGBENCH_H
#define SIGBENCH_H

#include <stdint.h>

#include "bench_regs.h"

#define SIGBENCH_KERNEL(name)                                                                                          \
    void name##_init(void);                                                                                            \
    uint32_t name##_call(void);                                                                                        \
    int name##_verify(void);

SIGBENCH_KERNEL(sigbench_periodic)
SIGBENCH_KERNEL(sigbench_deadline)
SIGBENCH_KERNEL(sigbench_serial)
SIGBENCH_KERNEL(sigbench_sampling)
SIGBENCH_KERNEL(sigbench_chain)
SIGBENCH_KERNEL(sigbench_clocks)

#undef SIGBENCH_KERNEL

/* Poll iterations before a poll gives up and counts a failure: well above the longest wait of any kernel, 10 ms of
 * guest time, at any number of instructions per iteration. */
#define SIG_TIMEOUT 0x2000000u

/* Stops timer T, empties its capture FIFO, and reads SR; returns 1 if SR held OVR. */
static inline uint32_t sig_tim_stop(struct bench_timer_regs *t) {
    t->CTRL = 0u;
    for (uint32_t n = t->CAPN; n != 0u; n--) (void)t->CAPT;
    return (t->SR & TIM_SR_OVR) != 0u;
}

/* Sets up the stopped timer T: PSC and ARR (at once, since EN is clear), a CCR, no burst. A CCR above ARR never
 * matches, so a timer that needs no match gets SIG_NO_MATCH. */
#define SIG_NO_MATCH 0xFFFFFFFFu
static inline void sig_tim_setup(struct bench_timer_regs *t, uint32_t psc, uint32_t arr, uint32_t ccr) {
    t->PSC = psc;
    t->ARR = arr;
    t->CCR = ccr;
    t->BURST = 0u;
}

/* NOW minus START of a free-running 32-bit count, signed: >= 0 once NOW is at or past START. */
static inline int32_t sig_since(uint32_t now, uint32_t start) { return (int32_t)(now - start); }

#endif
