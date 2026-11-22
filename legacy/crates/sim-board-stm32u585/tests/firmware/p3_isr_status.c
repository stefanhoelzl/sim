/* Pattern P3, status re-reads in an interrupt handler (tools/bench/README.md "The gate's speed check"): the conditional
 * structure of HAL_TIM_IRQHandler of the STM32F4 HAL V1.7.4, the release ODrive vendors (STM32F1 HAL and ScopeMCU
 * read the same way): for each flag in the order CC1, CC2, CC3, CC4, UPDATE, BREAK, TRIGGER, COM, one TIM2_SR read
 * (__HAL_TIM_GET_FLAG), and only for a set flag a TIM2_DIER read (__HAL_TIM_GET_IT_SOURCE), then the clear
 * (__HAL_TIM_CLEAR_IT: SR = ~flag) for an enabled one. Newer STM32CubeF4 releases and the U5 HAL read SR and DIER once.
 * TIM2 raises its update interrupt at 100 kHz as S3-timer starts it, and the core idles in S3-timer's loop
 * (BENCH_WAIT_UNTIL: cpsid, compare, wfi, cpsie) with its endless bound, so the difference of the two workloads per
 * interrupt is the cost of the status reads. */
#include "bench.h"

#define P3_TICKS 0xFFFFFFFFu /* S3-timer's endless S3_TICKS (gen_perf.py ENDLESS): more than any run reaches */

#define TIM_FLAG_UPDATE (1u << 0)
#define TIM_FLAG_CC1 (1u << 1)
#define TIM_FLAG_CC2 (1u << 2)
#define TIM_FLAG_CC3 (1u << 3)
#define TIM_FLAG_CC4 (1u << 4)
#define TIM_FLAG_COM (1u << 5)
#define TIM_FLAG_TRIGGER (1u << 6)
#define TIM_FLAG_BREAK (1u << 7)

static volatile uint32_t events[8];

/* One flag of HAL_TIM_IRQHandler: the interrupt source bit of DIER sits at the flag's position in SR. */
#define TIM_HANDLE(flag, n)                                                                                     \
    do {                                                                                                        \
        if ((*REG(TIM2_BASE + TIM_SR) & (flag)) == (flag)) {                                                    \
            if ((*REG(TIM2_BASE + TIM_DIER) & (flag)) == (flag)) {                                              \
                *REG(TIM2_BASE + TIM_SR) = ~(flag);                                                             \
                events[n]++;                                                                                    \
            }                                                                                                   \
        }                                                                                                       \
    } while (0)

void PLAT_TIM0_HANDLER(void) {
    TIM_HANDLE(TIM_FLAG_CC1, 1);
    TIM_HANDLE(TIM_FLAG_CC2, 2);
    TIM_HANDLE(TIM_FLAG_CC3, 3);
    TIM_HANDLE(TIM_FLAG_CC4, 4);
    TIM_HANDLE(TIM_FLAG_UPDATE, 0);
    TIM_HANDLE(TIM_FLAG_BREAK, 7);
    TIM_HANDLE(TIM_FLAG_TRIGGER, 6);
    TIM_HANDLE(TIM_FLAG_COM, 5);
}

int main(void) {
    plat_init();
    plat_timer_start(0, 100000u);
    BENCH_WAIT_UNTIL(events[0] >= P3_TICKS);
    plat_timer_stop(0);
    return 0;
}
