/* The CoreMark port (core_portme.h), from 13e771fc7:legacy/bench/firmware/coremark-port. */
#include "bench.h"
#include "coremark.h"

/* The 2K validation run's seeds (core_main.c:312-316), and the iterations. */
volatile ee_s32 seed1_volatile = 0x3415;
volatile ee_s32 seed2_volatile = 0x3415;
volatile ee_s32 seed3_volatile = 0x66;
volatile ee_s32 seed4_volatile = ITERATIONS;
volatile ee_s32 seed5_volatile = 0;

ee_u32 default_num_contexts = 1;

/* The triggers around the timed iterations (core_main.c calls these two once each with ITERATIONS set). */
void start_time(void) { bench_start_trigger(); }
void stop_time(void) { bench_stop_trigger(); }
/* No time base: 0 ticks, so CoreMark prints its 10-second error (expected.txt). */
CORE_TICKS get_time(void) { return 0; }
secs_ret time_in_secs(CORE_TICKS ticks) { return (secs_ret)ticks; }

void portable_init(core_portable *p, int *argc, char *argv[]) {
    (void)argc;
    (void)argv;
    p->portable_id = 1;
}

void portable_fini(core_portable *p) { p->portable_id = 0; }

int ee_printf(const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    bench_vprintf(fmt, ap);
    va_end(ap);
    return 0;
}
