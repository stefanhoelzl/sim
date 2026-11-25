/* The empty window of the competitor benchmark (specs/planned/cortex-m-core/competitor-benchmark.md): the two triggers
 * back to back, so a run measures what a window costs beyond the benchmark's work (the stops, the counter control,
 * and on QEMU and Renode the trigger handler). Built only by tools/bench/build.py --bench. */
#include "bench.h"

int main(void) {
    bench_start_trigger();
    bench_stop_trigger();
    bench_printf("empty\n");
    return 0;
}
