#include "bench.h"

const struct plat_mmio plat_mmio = {
    .gpio_set = PLAT_GPIO_SET, .gpio_clr = PLAT_GPIO_CLR, .gpio_out = PLAT_GPIO_OUT,
    .uart_status = PLAT_UART_STATUS, .uart_ctrl = PLAT_UART_CTRL,
    .gpio_set_val = PLAT_GPIO_SET_VAL, .gpio_clr_val = PLAT_GPIO_CLR_VAL, .gpio_out_mask = PLAT_GPIO_OUT_MASK,
    .ctrl_bit = PLAT_CTRL_BIT,
};

/* SYSCLK = 160 MHz from PLL1 as HAL_RCC_OscConfig / HAL_RCC_ClockConfig do on silicon (RM0456 Rev 7 section "Clock
 * configuration" and the flash latency table): voltage range 1 with the booster (PWR_VOSR VOS = 11, BOOSTEN), flash
 * latency 4 (FLASH_ACR) before the frequency rises, PLL1 from MSIS 4 MHz (M = 1, N = 80, R = 2: VCO 320 MHz, R 160 MHz),
 * then SW = PLL1. All bus prescalers stay 1, so HCLK, PCLK1/2 and the timer clocks are 160 MHz. */
static void plat_clock_160mhz(void) {
    *REG(RCC_BASE + RCC_AHB3ENR) |= RCC_AHB3ENR_PWREN;
    *REG(RCC_BASE + RCC_AHB1ENR) |= RCC_AHB1ENR_FLASHEN;
    *REG(PWR_BASE + PWR_VOSR) |= PWR_VOSR_VOS_RANGE1 | PWR_VOSR_BOOSTEN;
    while ((*REG(PWR_BASE + PWR_VOSR) & (PWR_VOSR_VOSRDY | PWR_VOSR_BOOSTRDY)) != (PWR_VOSR_VOSRDY | PWR_VOSR_BOOSTRDY)) {}
    *REG(FLASH_BASE + FLASH_ACR) = (*REG(FLASH_BASE + FLASH_ACR) & ~FLASH_ACR_LATENCY) | PLAT_FLASH_LATENCY;
    while ((*REG(FLASH_BASE + FLASH_ACR) & FLASH_ACR_LATENCY) != PLAT_FLASH_LATENCY) {}
    *REG(RCC_BASE + RCC_PLL1CFGR) = RCC_PLL1CFGR_MSIS_M1_REN;
    *REG(RCC_BASE + RCC_PLL1DIVR) = RCC_PLL1DIVR_N80_R2;
    *REG(RCC_BASE + RCC_CR) |= RCC_CR_PLL1ON;
    while (!(*REG(RCC_BASE + RCC_CR) & RCC_CR_PLL1RDY)) {}
    *REG(RCC_BASE + RCC_CFGR1) |= RCC_CFGR1_SW_PLL1;
    while ((*REG(RCC_BASE + RCC_CFGR1) & RCC_CFGR1_SWS) != RCC_CFGR1_SWS) {}
}

void plat_init(void) {
    plat_clock_160mhz();
    *REG(RCC_BASE + 0x088u) |= 1u << 0;                          /* AHB1ENR: GPDMA1EN */
    *REG(RCC_BASE + 0x08Cu) |= 1u << 0;                          /* AHB2ENR1: GPIOAEN */
    *REG(RCC_BASE + 0x09Cu) |= (1u << 0) | (1u << 1) | (1u << 2); /* APB1ENR1: TIM2EN, TIM3EN, TIM4EN */
    *REG(RCC_BASE + 0x0A4u) |= 1u << 14;                         /* APB2ENR: USART1EN */
    stm32_gpio_uart_init();
}

static const uint32_t timer_base[3] = {TIM2_BASE, TIM3_BASE, TIM4_BASE};

void plat_timer_start(unsigned idx, uint32_t hz) {
    stm32_timer_start(timer_base[idx], PLAT_TIMER_CLK_HZ, hz, 1u /* UIE */);
    bench_irq_enable(45u + idx);
}

void plat_timer_stop(unsigned idx) { *REG(timer_base[idx] + TIM_CR1) = 0u; }

void plat_dma_m2m_start(const uint32_t *src, uint32_t *dst, uint32_t words) {
    static int irq_on;
    uint32_t ch = GPDMA_CH(0);
    if (!irq_on) {
        bench_irq_enable(29u);
        irq_on = 1;
    }
    *REG(ch + CH_TR1) = (1u << 19) | (2u << 16) | (1u << 3) | 2u; /* DINC | DDW=32 | SINC | SDW=32 */
    *REG(ch + CH_TR2) = 1u << 9;                                 /* SWREQ: memory-to-memory */
    *REG(ch + CH_BR1) = words * 4u;                              /* BNDT (bytes) */
    *REG(ch + CH_SAR) = (uint32_t)(uintptr_t)src;
    *REG(ch + CH_DAR) = (uint32_t)(uintptr_t)dst;
    *REG(ch + CH_LLR) = 0u;
    *REG(ch + CH_CR) = (1u << 8) | 1u; /* TCIE | EN */
}

void plat_timdma_rearm(const uint32_t *src, uint32_t n) {
    uint32_t ch = GPDMA_CH(1);
    *REG(ch + CH_BR1) = n * 4u;
    *REG(ch + CH_SAR) = (uint32_t)(uintptr_t)src;
    *REG(ch + CH_CR) = (1u << 8) | 1u; /* TCIE | EN */
}

void plat_timdma_start(const uint32_t *src, volatile uint32_t *dst, uint32_t n, uint32_t hz) {
    uint32_t ch = GPDMA_CH(1);
    bench_irq_enable(30u);
    *REG(ch + CH_TR1) = (2u << 16) | (1u << 3) | 2u;          /* DDW=32 (fixed DAR) | SINC | SDW=32 */
    *REG(ch + CH_TR2) = (1u << 10) | GPDMA_REQ_TIM2_UPD;       /* DREQ (destination paced) | REQSEL */
    *REG(ch + CH_DAR) = (uint32_t)(uintptr_t)dst;
    *REG(ch + CH_LLR) = 0u;
    plat_timdma_rearm(src, n);
    stm32_timer_start(TIM2_BASE, PLAT_TIMER_CLK_HZ, hz, 1u << 8 /* UDE */);
}

void plat_timdma_stop(void) { *REG(TIM2_BASE + TIM_CR1) = 0u; }
