/* PLL1 system-clock switch for src/lazy_tests.rs: starts PLL1 from MSIS (4 MHz) as HAL_RCC_OscConfig does (PLL1CFGR:
 * PLL1SRC = MSIS, PLL1M = 1, PLL1REN; PLL1DIVR: N = 40, R = 2 -> 80 MHz, RCC-067-pll-lock, RCC-068-pll-vco-frequency), waits for PLL1RDY, selects it
 * (CFGR1.SW = 11), waits for SWS = 11 (RCC-069-sysclk-switch) and then counts in a busy loop at the PLL frequency for ever. */
#include "bench.h"

#define RCC_CR 0x000u
#define RCC_CFGR1 0x01Cu
#define RCC_PLL1CFGR 0x028u
#define RCC_PLL1DIVR 0x034u
#define CR_PLL1ON (1u << 24)
#define CR_PLL1RDY (1u << 25)
#define CFGR1_SW (3u << 0)
#define CFGR1_SWS (3u << 2)
#define PLL1CFGR_MSIS_M1_REN 0x00040001u
#define PLL1DIVR_N40_R2 0x01010227u

/* The test reads sws_seen from SRAM: SWS as the wait saw it. */
volatile uint32_t sws_seen;
static volatile uint32_t progress;

int main(void) {
    *REG(RCC_BASE + RCC_PLL1CFGR) = PLL1CFGR_MSIS_M1_REN;
    *REG(RCC_BASE + RCC_PLL1DIVR) = PLL1DIVR_N40_R2;
    *REG(RCC_BASE + RCC_CR) |= CR_PLL1ON;
    while (!(*REG(RCC_BASE + RCC_CR) & CR_PLL1RDY)) {}
    *REG(RCC_BASE + RCC_CFGR1) |= CFGR1_SW;
    uint32_t cfgr1;
    while (((cfgr1 = *REG(RCC_BASE + RCC_CFGR1)) & CFGR1_SWS) != CFGR1_SWS) {}
    sws_seen = (cfgr1 & CFGR1_SWS) >> 2;
    for (;;) progress++;
}
