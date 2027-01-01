/* dmabench, version 1 (specs/architecture/benchmarks.md, "dmabench"): the ten kernels in a fixed sequence, each with its
 * repeat count. The counts are frozen: a kernel's calls times the bytes that its call moves, as the C model of the
 * board counted them, are its share of the study's votes within 0.6 points (specs/planned/dma/dmabench-report.md at
 * 70e57ea9b; the shares are checked by tools/bench/test_dmabench.py). A sequence is about 1.7 MB and 4.3 s of guest time.
 * A change of a count or of a kernel makes version 2.
 *
 * As membench's mixes (membench/membench_mix.h): every kernel's init before the window, then MEMBENCH_SCALE repeats of
 * the sequence between the triggers, then every kernel's verify (r0 is all of them) and each kernel's line
 * `checksum: 0x%08x` of its last call, in the sequence's order. The kernels share the vectors of SysTick and of the
 * bench board's lines: each vector branches to the handler in the table of the kernel that runs, which the sequence sets
 * before the kernel's calls. */
#include "bench.h"
#include "dmabench.h"

#define SEQUENCE(X)                                                                                                    \
    X(dmabench_copy, 3)                                                                                                \
    X(dmabench_message_irq, 47)                                                                                        \
    X(dmabench_message_poll, 31)                                                                                       \
    X(dmabench_ring_in, 66)                                                                                            \
    X(dmabench_ring_out, 8)                                                                                            \
    X(dmabench_periph, 23)                                                                                             \
    X(dmabench_list, 13)                                                                                               \
    X(dmabench_2d_poll, 2)                                                                                             \
    X(dmabench_2d_irq, 2)                                                                                              \
    X(dmabench_head, 818)

/* The handlers of the kernel that runs. */
const struct dmabench_handlers *volatile dmabench_handlers;

/* A vector: a branch to its handler, which finds the frame and EXC_RETURN as at the vector. r12, which the frame holds,
 * is free. */
#define VECTOR(name, at)                                                                                               \
    __attribute__((naked)) void name(void) {                                                                           \
        __asm volatile("movw r12, #:lower16:dmabench_handlers\n"                                                       \
                       "movt r12, #:upper16:dmabench_handlers\n"                                                       \
                       "ldr r12, [r12]\n"                                                                              \
                       "ldr r12, [r12, %0]\n"                                                                          \
                       "bx r12\n"                                                                                      \
                       :                                                                                               \
                       : "i"(at));                                                                                     \
    }
#define LINE_VECTOR(n) VECTOR(Line##n##_Handler, offsetof(struct dmabench_handlers, line[n]))
LINE_VECTOR(0)
LINE_VECTOR(1)
LINE_VECTOR(2)
LINE_VECTOR(3)
LINE_VECTOR(4)
LINE_VECTOR(5)
LINE_VECTOR(6)
LINE_VECTOR(7)
LINE_VECTOR(8)
LINE_VECTOR(9)
VECTOR(SysTick_Handler, offsetof(struct dmabench_handlers, tick))

#define MIX_TABLE(kernel, count) extern const struct dmabench_handlers kernel##_handlers;
SEQUENCE(MIX_TABLE)

#define MIX_INIT(kernel, count) kernel##_init();
#define MIX_SUM(kernel, count) uint32_t kernel##_sum = 0;
#define MIX_CALL(kernel, count)                                                                                        \
    dmabench_handlers = &kernel##_handlers;                                                                            \
    for (uint32_t i = 0; i < (uint32_t)(count); i++) kernel##_sum = kernel##_call();
#define MIX_VERIFY(kernel, count) ok &= kernel##_verify() != 0;
#define MIX_PRINT(kernel, count) bench_printf("checksum: 0x%08x\n", (unsigned)kernel##_sum);

int main(void) {
    SEQUENCE(MIX_INIT)
    SEQUENCE(MIX_SUM)
    bench_start_trigger();
    bench_print_events();
    for (uint32_t s = 0; s < (uint32_t)MEMBENCH_SCALE; s++) {
        SEQUENCE(MIX_CALL)
    }
    bench_stop_trigger();
    bench_print_events();
    int ok = 1;
    SEQUENCE(MIX_VERIFY)
    SEQUENCE(MIX_PRINT)
    return ok ? 0 : 1;
}
