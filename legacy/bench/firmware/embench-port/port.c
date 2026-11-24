/* Embench-IoT 1.0 port (S5, legacy/tools/bench/README.md "S5 Embench"). Replaces support/main.c and the board
 * support: the same call sequence as Embench's main (initialise_benchmark, warm_caches, benchmark, verify_benchmark)
 * and the same CPU-only rule as S1: no plat_init, no peripherals, no cycle source (a guest cycle counter would
 * differ per simulator; the measured quantity is host cost, taken around the whole run). Output and exit go through
 * semihosting (common/bench.c). Embench's own sources are compiled unmodified. */
#include "bench.h"
#include "support.h"

void initialise_board(void) {}
void start_trigger(void) {}
void stop_trigger(void) {}

/* assert_beebs() calls exit(): a failed assertion is a failed run. */
void _exit(int status) { bench_exit(status == 0); }

int main(void) {
    volatile int result;
    initialise_benchmark();
    warm_caches(WARMUP_HEAT);
    start_trigger();
    result = benchmark();
    stop_trigger();
    int correct = verify_benchmark(result);
    bench_printf("BENCH scenario=S5-%s target=%s cpu_mhz=%u correct=%d\n", EMBENCH_KERNEL, PLAT_NAME,
                 (unsigned)CPU_MHZ, correct);
    return correct > 0 ? 0 : 1; /* verify_benchmark: > 0 correct, 0 wrong, -1 not verified */
}
