#include "bench.h"

const struct plat_mmio plat_mmio = {
    .gpio_set = PLAT_GPIO_SET, .gpio_clr = PLAT_GPIO_CLR, .gpio_out = PLAT_GPIO_OUT,
    .uart_status = PLAT_UART_STATUS, .uart_ctrl = PLAT_UART_CTRL,
    .gpio_set_val = PLAT_GPIO_SET_VAL, .gpio_clr_val = PLAT_GPIO_CLR_VAL, .gpio_out_mask = PLAT_GPIO_OUT_MASK,
    .ctrl_bit = PLAT_CTRL_BIT,
};

void plat_init(void) {
    *REG(RCC_BASE + 0x48u) |= (1u << 0) | (1u << 2);           /* AHB1ENR: DMA1EN, DMAMUX1EN */
    *REG(RCC_BASE + 0x4Cu) |= 1u << 0;                         /* AHB2ENR: GPIOAEN */
    *REG(RCC_BASE + 0x58u) |= (1u << 0) | (1u << 1) | (1u << 2); /* APB1ENR1: TIM2EN, TIM3EN, TIM4EN */
    *REG(RCC_BASE + 0x60u) |= 1u << 14;                        /* APB2ENR: USART1EN */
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
    if (!irq_on) {
        bench_irq_enable(29u);
        irq_on = 1;
    }
    *REG(DMA1_BASE + 0x08u) = 0u;                         /* CCR1: disable */
    *REG(DMA1_BASE + 0x0Cu) = words;                      /* CNDTR1 */
    *REG(DMA1_BASE + 0x10u) = (uint32_t)(uintptr_t)src;   /* CPAR1 (source in memory-to-memory mode) */
    *REG(DMA1_BASE + 0x14u) = (uint32_t)(uintptr_t)dst;   /* CMAR1 */
    /* CCR1: MEM2MEM | MSIZE=32 | PSIZE=32 | MINC | PINC | TCIE | EN (DIR=0: peripheral -> memory) */
    *REG(DMA1_BASE + 0x08u) = (1u << 14) | (2u << 10) | (2u << 8) | (1u << 7) | (1u << 6) | (1u << 1) | 1u;
}
