/* The empty window of the competitor benchmark (specs/architecture/benchmarks.md, "The benchmark firmware"): the two triggers
 * back to back, so a run measures what a window costs beyond the benchmark's work (the stops, the stop protocol,
 * and on QEMU and Renode the trigger handler). Built only by tools/bench/build.py --bench. */
#include "bench.h"

int main(void) {
    bench_start_trigger();
    bench_stop_trigger();
    bench_printf("empty\n");
    return 0;
}
