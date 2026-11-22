/* Pattern P2, time base reads (tools/bench/README.md "The gate's speed check"): the SysTick read of Zephyr's
 * cortex_m_systick `elapsed()` (CVR, CSR for COUNTFLAG, CVR again) and the free-running timer counter read of Embassy,
 * RIOT, ODrive and VESC (TIM2 CNT). SysTick runs on the processor clock with reload 15 999 (10 kHz at 160 MHz) and TICKINT, with a
 * handler that counts ticks, as Zephyr runs it. TIM2 counts freely (PSC 0, ARR 0xFFFFFFFF, CEN) with no update
 * interrupt and no NVIC line. The busy-wait loop folds the four values into a volatile, so the compiler keeps every
 * read. */
#include "bench.h"

#define SYST_CSR REG(0xE000E010u)
#define SYST_RVR REG(0xE000E014u)
#define SYST_CVR REG(0xE000E018u)
#define CSR_ENABLE (1u << 0)
#define CSR_TICKINT (1u << 1)
#define CSR_CLKSOURCE (1u << 2) /* processor clock */
#define TIM_CNT 0x24u

static volatile uint32_t ticks, folded;

void SysTick_Handler(void) { ticks++; }

int main(void) {
    plat_init();
    *SYST_RVR = 15999u;
    *SYST_CVR = 0u;
    *SYST_CSR = CSR_CLKSOURCE | CSR_TICKINT | CSR_ENABLE;
    *REG(TIM2_BASE + TIM_CR1) = 0u;
    *REG(TIM2_BASE + TIM_PSC) = 0u;
    *REG(TIM2_BASE + TIM_ARR) = 0xFFFFFFFFu;
    *REG(TIM2_BASE + TIM_CR1) = 1u; /* CEN */
    for (;;) {
        uint32_t before = *SYST_CVR;
        uint32_t csr = *SYST_CSR;
        uint32_t after = *SYST_CVR;
        uint32_t cnt = *REG(TIM2_BASE + TIM_CNT);
        folded = folded + (before - after) + (csr >> 16) + cnt;
    }
}
