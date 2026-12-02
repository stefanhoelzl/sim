/* The main of a membench kernel's own ELF, membench-<part>-<kernel> (specs/planned/memory-access/membench-data.md):
 * tools/bench/build.py compiles it once per kernel with
 *   MEMBENCH_ELF     the kernel's prefix in membench.h, as system_queue;
 *   MEMBENCH_CALLS   its calls per unit of MEMBENCH_SCALE, which size the gate's build to 3 to 6 M guest cycles;
 *   MEMBENCH_SCALE   1 in the gate's build, 600 in the competitor build, as Embench's CPU_MHZ.
 * The window between the triggers is the calls alone. Since a call's result doesn't depend on how many ran before it,
 * the line `checksum: 0x%08x` of the last call is the same in both builds; r0 is the kernel's own verify. */
#include "bench.h"
#include "membench.h"

#define MB_CAT(a, b) a##b
#define MB_NAME(kernel, entry) MB_CAT(kernel, entry)

int main(void) {
    MB_NAME(MEMBENCH_ELF, _init)();
    uint32_t checksum = 0;
    bench_start_trigger();
    for (uint32_t i = 0; i < (uint32_t)MEMBENCH_CALLS * (uint32_t)MEMBENCH_SCALE; i++)
        checksum = MB_NAME(MEMBENCH_ELF, _call)();
    bench_stop_trigger();
    int ok = MB_NAME(MEMBENCH_ELF, _verify)();
    bench_printf("checksum: 0x%08x\n", (unsigned)checksum);
    return ok ? 0 : 1;
}
