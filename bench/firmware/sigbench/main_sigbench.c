/* sigbench, version 2 (specs/planned/connections/signal-report.md at caefe55d3, "Benchmarks and kernels"): K1, K2, K4,
 * K5, and K6 in a fixed sequence, each with its repeat count; K3 left with the external connections
 * (specs/architecture/benchmarks.md, "Decisions", 2026-12-13). The proportions count events
 * (specs/architecture/bench-board.md, "Events"): a model event the firmware consumes, of the kinds each kernel
 * consumes. count = the proportion x the sequence's events / the kernel's events per call, rounded, from each kernel's
 * events per call, which QEMU -icount's debug build measured on the kernel's own ELF
 * (specs/planned/connections/sigbench-competitors-report.md at caefe55d3, "Feature 2b"). The sequence is 6 077 events,
 * its shares within 0.16 points of the report's, and about 3.9 s of guest time; K1's 10 ms periods take most of it.
 *
 * As membench's mixes (membench/membench_mix.h): every kernel's init before the window, then MEMBENCH_SCALE repeats of
 * the sequence between the triggers, then every kernel's verify (r0 is all of them) and each kernel's line
 * `checksum: 0x%08x` of its last call, in the sequence's order. A debug build (SIGBENCH_EVENTS defined) writes CLK's
 * EVENTS after the window, where a debug build of the C model prints its event counts. */
#include "bench.h"
#include "sigbench.h"

#define SEQUENCE(X)                                                                                                    \
    X(sigbench_periodic, 144) /* 21.4 % of   9 events per call: 9 wraps */                                           \
    X(sigbench_deadline, 140) /* 48.4 % of  21: 15 fast and 6 slow matches */                                       \
    X(sigbench_sampling, 7)   /* 13.6 % of 117: 16 + 32 triggered, 65 back to back, 4 by software */                 \
    X(sigbench_chain, 4)      /*  6.2 % of  96: 96 captures */                                                       \
    X(sigbench_clocks, 22)    /* 10.4 % of  29: 4 switches, 21 of TIM0's wraps, 4 of TIM3's */

#define MIX_INIT(kernel, count) kernel##_init();
#define MIX_SUM(kernel, count) uint32_t kernel##_sum = 0;
#define MIX_CALL(kernel, count)                                                                                        \
    for (uint32_t i = 0; i < (uint32_t)(count); i++) kernel##_sum = kernel##_call();
#define MIX_VERIFY(kernel, count) ok &= kernel##_verify() != 0;
#define MIX_PRINT(kernel, count) bench_printf("checksum: 0x%08x\n", (unsigned)kernel##_sum);

int main(void) {
    SEQUENCE(MIX_INIT)
    SEQUENCE(MIX_SUM)
    bench_start_trigger();
    for (uint32_t s = 0; s < (uint32_t)MEMBENCH_SCALE; s++) {
        SEQUENCE(MIX_CALL)
    }
    bench_stop_trigger();
#ifdef SIGBENCH_EVENTS
    CLK->EVENTS = 1u;
#endif
    int ok = 1;
    SEQUENCE(MIX_VERIFY)
    SEQUENCE(MIX_PRINT)
    return ok ? 0 : 1;
}
