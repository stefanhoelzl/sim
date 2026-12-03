/* The main of a membench mix, membench-<part> (specs/planned/memory-access/membench-data.md, "The mixes"): a mix's
 * source defines its SEQUENCE(X) as X(kernel, repeat count) per kernel, in the order of the sequence, and expands
 * MEMBENCH_MIX_MAIN(SEQUENCE). The window between the triggers is MEMBENCH_SCALE repeats of the sequence (1 in the
 * gate's build; in the competitor build 150, membench-registers' 10); each kernel in it runs its repeat count of calls.
 * After the window every kernel verifies itself (r0 is all of them), and a kernel that polls prints its line
 * `polls: <n>` there; then the mix prints each kernel's line `checksum: 0x%08x` of its last call, in the sequence's
 * order. So a mix prints its kernels' polls lines, then their checksum lines: the lines of the kernels' own ELFs, since
 * a call's result and its polls don't depend on the calls before it. */
#ifndef MEMBENCH_MIX_H
#define MEMBENCH_MIX_H

#include "bench.h"
#include "membench.h"

#define MB_MIX_INIT(kernel, count) kernel##_init();
#define MB_MIX_SUM(kernel, count) uint32_t kernel##_sum = 0;
#define MB_MIX_CALL(kernel, count)                                                                                     \
    for (uint32_t i = 0; i < (uint32_t)(count); i++) kernel##_sum = kernel##_call();
#define MB_MIX_VERIFY(kernel, count) ok &= kernel##_verify() != 0;
#define MB_MIX_PRINT(kernel, count) bench_printf("checksum: 0x%08x\n", (unsigned)kernel##_sum);

#define MEMBENCH_MIX_MAIN(SEQUENCE)                                                                                    \
    int main(void) {                                                                                                   \
        SEQUENCE(MB_MIX_INIT)                                                                                          \
        SEQUENCE(MB_MIX_SUM)                                                                                           \
        bench_start_trigger();                                                                                         \
        for (uint32_t s = 0; s < (uint32_t)MEMBENCH_SCALE; s++) {                                                      \
            SEQUENCE(MB_MIX_CALL)                                                                                      \
        }                                                                                                              \
        bench_stop_trigger();                                                                                          \
        int ok = 1;                                                                                                    \
        SEQUENCE(MB_MIX_VERIFY)                                                                                        \
        SEQUENCE(MB_MIX_PRINT)                                                                                         \
        return ok ? 0 : 1;                                                                                             \
    }

#endif
