/* irqbench, version 1 (specs/architecture/benchmarks.md, "irqbench"): the three SVC kernels in a fixed sequence, each
 * with its repeat count. The counts are frozen: each kernel takes about a third of a sequence's instructions, measured
 * on QEMU -icount (specs/planned/exceptions/irqbench-report.md at 53b89502d). A change of a count or of a kernel makes
 * version 2.
 *
 * As membench's mixes (membench/membench_mix.h): every kernel's init before the window, then MEMBENCH_SCALE repeats of
 * the sequence between the triggers, then every kernel's verify (r0 is all of them) and each kernel's line
 * `checksum: 0x%08x` of its last call, in the sequence's order. The one SVC_Handler branches to the handler of the
 * kernel that runs, the word `irqbench_handler`, which the sequence sets before each kernel's calls; each kernel's
 * handler is the function its own ELF has at the SVCall vector. */
#include "bench.h"
#include "irqbench.h"

#define SEQUENCE(X)                                                                                                    \
    X(irqbench_svc_call, 4760)                                                                                            \
    X(irqbench_svc_number, 6600)                                                                                          \
    X(irqbench_svc_unprivileged, 5950)

/* The handler of the kernel that runs. */
void (*volatile irqbench_handler)(void);

/* SVCall: a branch to the handler of the kernel that runs, which finds the frame and EXC_RETURN as at the vector. r12,
 * which the frame holds, is free. */
__attribute__((naked)) void SVC_Handler(void) {
    __asm volatile("movw r12, #:lower16:irqbench_handler\n"
                   "movt r12, #:upper16:irqbench_handler\n"
                   "ldr r12, [r12]\n"
                   "bx r12\n");
}

#define MIX_INIT(kernel, count) kernel##_init();
#define MIX_SUM(kernel, count) uint32_t kernel##_sum = 0;
#define MIX_CALL(kernel, count)                                                                                        \
    irqbench_handler = kernel##_svc;                                                                                   \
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
    int ok = 1;
    SEQUENCE(MIX_VERIFY)
    SEQUENCE(MIX_PRINT)
    return ok ? 0 : 1;
}
