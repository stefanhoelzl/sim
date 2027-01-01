/* The main of a membench kernel's own ELF, membench-<part>-<kernel> (specs/architecture/benchmarks.md, "membench"),
 * of an irqbench kernel's, irqbench-<kernel> (specs/architecture/benchmarks.md, "irqbench"; bench/firmware/irqbench/),
 * of an fpbench kernel's, fpbench-<kernel> (specs/architecture/benchmarks.md, "fpbench"; bench/firmware/fpbench/),
 * and in the same way of sigbench's and dmabench's: tools/bench/build.py compiles it once per kernel with
 *   MEMBENCH_ELF     the kernel's prefix in membench.h, irqbench.h, fpbench.h, sigbench.h, or dmabench.h, as
 *                    system_queue;
 *   MEMBENCH_CALLS   its calls per unit of MEMBENCH_SCALE, which size the gate's build to 3 to 6 M guest cycles;
 *   MEMBENCH_SCALE   the build's scale of the kernel's part (tools/bench/build.py's MEMBENCH_SCALE and
 *                    BENCH_MEMBENCH_SCALE): for membench 1 in the gate's build and 600 in the competitor build, as
 *                    Embench's CPU_MHZ; for irqbench's SVC kernels 1 in both, and for its interrupt kernels and for
 *                    fpbench's and dmabench's kernels each kernel's own in the competitor build.
 * The window between the triggers is the calls alone. Since a call's result doesn't depend on how many ran before it,
 * the line `checksum: 0x%08x` of the last call is the same in both builds; r0 is the kernel's own verify. */
#include "bench.h"
#include "membench.h"

#define MB_CAT(a, b) a##b
#define MB_NAME(kernel, entry) MB_CAT(kernel, entry)

/* The kernel's entry points (membench.h's three), declared here too for the kernels of irqbench.h and fpbench.h. */
void MB_NAME(MEMBENCH_ELF, _init)(void);
uint32_t MB_NAME(MEMBENCH_ELF, _call)(void);
int MB_NAME(MEMBENCH_ELF, _verify)(void);

int main(void) {
    MB_NAME(MEMBENCH_ELF, _init)();
    uint32_t checksum = 0;
    bench_start_trigger();
    bench_print_events();
    for (uint32_t i = 0; i < (uint32_t)MEMBENCH_CALLS * (uint32_t)MEMBENCH_SCALE; i++)
        checksum = MB_NAME(MEMBENCH_ELF, _call)();
    bench_stop_trigger();
    bench_print_events();
    int ok = MB_NAME(MEMBENCH_ELF, _verify)();
    bench_printf("checksum: 0x%08x\n", (unsigned)checksum);
    return ok ? 0 : 1;
}
