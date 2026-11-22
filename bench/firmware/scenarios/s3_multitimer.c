/* S3-multitimer: three timers in parallel (100 kHz, 40 kHz, 16 kHz), short ISRs, WFI in between. Ends after
 * S3_TICKS interrupts of the 100 kHz timer. */
#include "bench.h"

#if !PLAT_HAS_TIMERS
#error "S3-multitimer needs timers"
#endif
#ifndef S3_TICKS
#define S3_TICKS 100000u
#endif

static volatile uint32_t ticks[3];

void PLAT_TIM0_HANDLER(void) {
    PLAT_TIM0_ACK();
    ticks[0]++;
}

void PLAT_TIM1_HANDLER(void) {
    PLAT_TIM1_ACK();
    ticks[1]++;
}

void PLAT_TIM2_HANDLER(void) {
    PLAT_TIM2_ACK();
    ticks[2]++;
}

int main(void) {
    plat_init();
    plat_timer_start(0, 100000u);
    plat_timer_start(1, 40000u);
    plat_timer_start(2, 16000u);
    BENCH_WAIT_UNTIL(ticks[0] >= S3_TICKS);
    for (unsigned i = 0; i < 3; i++) plat_timer_stop(i);
    uint32_t t0 = ticks[0], t1 = ticks[1], t2 = ticks[2];
    /* the slower timers must have run in parallel (expected 40 % and 16 % of t0, +-1 %) */
    int ok = t1 * 100u >= t0 * 39u && t1 * 100u <= t0 * 41u && t2 * 100u >= t0 * 15u && t2 * 100u <= t0 * 17u;
    bench_printf("BENCH scenario=S3-multitimer target=%s irqs=%u,%u,%u sim_us=%u parallel=%s\n", PLAT_NAME,
                 (unsigned)t0, (unsigned)t1, (unsigned)t2, (unsigned)(S3_TICKS * 10u), ok ? "ok" : "bad");
    return ok ? 0 : 1;
}
