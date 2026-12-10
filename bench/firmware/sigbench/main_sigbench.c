/* sigbench, version 1 (specs/planned/connections/signal-report.md, "Benchmarks and kernels"): K1 to K6 in a fixed
 * sequence, each with its repeat count. The proportions count events (sigbench-competitors.md, "Events"): a model event
 * the firmware consumes, of the kinds each kernel consumes. count = the proportion x the sequence's events / the
 * kernel's events per call, rounded, from the per-call estimates below, which follow each kernel's script; QEMU
 * -icount's debug build measures them (sigbench-competitors.md, "Events"), and the counts change with that measurement.
 * With these estimates the sequence is 8 755 events, its shares within 0.36 points of the report's, and about 3.9 s of
 * guest time; K1's 10 ms periods take most of it.
 *
 * As membench's mixes (membench/membench_mix.h): every kernel's init before the window, then MEMBENCH_SCALE repeats of
 * the sequence between the triggers, then every kernel's verify (r0 is all of them) and each kernel's line
 * `checksum: 0x%08x` of its last call, in the sequence's order. A debug build (SIGBENCH_EVENTS defined) writes CLK's
 * EVENTS after the window, where a debug build of the C model prints its event counts. */
#include "bench.h"
#include "sigbench.h"

#define SEQUENCE(X)                                                                                                    \
    X(sigbench_periodic, 127) /* 13.1 % of   9 events per call: 9 wraps */                                           \
    X(sigbench_deadline, 124) /* 29.7 % of  21: 15 fast and 6 slow matches */                                       \
    X(sigbench_serial, 7)     /* 28.4 % of 359: 314 bytes of matched bursts, 45 frames of mismatched ones */          \
    X(sigbench_sampling, 6)   /*  8.3 % of 116: 16 + 32 triggered, 64 back to back, 4 by software */                 \
    X(sigbench_chain, 12)     /* 14.0 % of 104: 96 captures, 8 of TIM3's wraps */                                    \
    X(sigbench_clocks, 19)    /*  6.4 % of  29: 4 switches, 21 of TIM0's wraps, 4 of TIM3's */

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
