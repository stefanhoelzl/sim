/* The Embench-IoT 1.0 port, from 13e771fc7:legacy/bench/firmware/embench-port: it replaces support/main.c and the
 * board support with the same call sequence as Embench's main (initialise_benchmark, warm_caches, benchmark,
 * verify_benchmark), and the triggers around benchmark(). Embench's own sources are compiled unmodified. */
#include "bench.h"
#include "support.h"

void initialise_board(void) {}
void start_trigger(void) { bench_start_trigger(); }
void stop_trigger(void) { bench_stop_trigger(); }

/* assert_beebs() calls exit(): a failed assertion is a failed run. */
void _exit(int status) { bench_exit(status == 0); }

int main(void) {
    volatile int result;
    initialise_board();
    initialise_benchmark();
    warm_caches(WARMUP_HEAT);
    start_trigger();
    result = benchmark();
    stop_trigger();
    int correct = verify_benchmark(result);
    bench_printf("verify_benchmark: %d\n", correct);
    return correct > 0 ? 0 : 1; /* verify_benchmark: > 0 correct, 0 wrong, -1 not verified */
}
