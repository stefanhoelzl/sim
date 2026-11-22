/* S3-timer: one timer at 100 kHz with a short ISR (acknowledge + count); the core sleeps (WFI) in between.
 * Ends after S3_TICKS interrupts (S3_TICKS / 100 kHz of simulated time). */
#include "bench.h"

#if !PLAT_HAS_TIMERS
#error "S3-timer needs timers"
#endif
#ifndef S3_TICKS
#define S3_TICKS 100000u
#endif

static volatile uint32_t ticks;

void PLAT_TIM0_HANDLER(void) {
    PLAT_TIM0_ACK();
    ticks++;
}

int main(void) {
    plat_init();
    plat_timer_start(0, 100000u);
    BENCH_WAIT_UNTIL(ticks >= S3_TICKS);
    plat_timer_stop(0);
    bench_printf("BENCH scenario=S3-timer target=%s irqs=%u sim_us=%u\n", PLAT_NAME, (unsigned)ticks,
                 (unsigned)(S3_TICKS * 10u));
    return 0;
}
