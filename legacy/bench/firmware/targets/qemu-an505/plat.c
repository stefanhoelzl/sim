#include "bench.h"

const struct plat_mmio plat_mmio = {
    .gpio_set = PLAT_GPIO_SET, .gpio_clr = PLAT_GPIO_CLR, .gpio_out = PLAT_GPIO_OUT,
    .uart_status = PLAT_UART_STATUS, .uart_ctrl = PLAT_UART_CTRL,
    .gpio_set_val = PLAT_GPIO_SET_VAL, .gpio_clr_val = PLAT_GPIO_CLR_VAL, .gpio_out_mask = PLAT_GPIO_OUT_MASK,
    .ctrl_bit = PLAT_CTRL_BIT,
};

void plat_init(void) {
    *REG(UART0_BASE + 0x10u) = 16u; /* BAUDDIV (minimum legal value) */
    *REG(UART0_BASE + 0x08u) = 1u;  /* CTRL: TX enable */
}

static const unsigned timer_irq[3] = {3u, 4u, 5u};

void plat_timer_start(unsigned idx, uint32_t hz) {
    uint32_t reload = PLAT_TIMER_CLK_HZ / hz - 1u;
    if (idx < 2u) {
        uint32_t base = idx ? TIMER1_BASE : TIMER0_BASE;
        *REG(base + 0x00u) = 0u;     /* CTRL: stop */
        *REG(base + 0x08u) = reload; /* RELOAD */
        *REG(base + 0x04u) = reload; /* VALUE */
        *REG(base + 0x0Cu) = 1u;     /* INTCLEAR */
        *REG(base + 0x00u) = 9u;     /* CTRL: IRQ enable | enable */
    } else {
        *REG(DUALTIMER_BASE + 0x08u) = 0u;     /* Timer1Control: stop */
        *REG(DUALTIMER_BASE + 0x00u) = reload; /* Timer1Load */
        *REG(DUALTIMER_BASE + 0x0Cu) = 1u;     /* Timer1IntClr */
        /* enable | periodic | IRQ enable | 32-bit, prescale 1 */
        *REG(DUALTIMER_BASE + 0x08u) = (1u << 7) | (1u << 6) | (1u << 5) | (1u << 1);
    }
    bench_irq_enable(timer_irq[idx]);
}

void plat_timer_stop(unsigned idx) {
    if (idx < 2u) *REG((idx ? TIMER1_BASE : TIMER0_BASE) + 0x00u) = 0u;
    else *REG(DUALTIMER_BASE + 0x08u) = 0u;
}

void plat_dma_m2m_start(const uint32_t *src, uint32_t *dst, uint32_t words) {
    static int enabled;
    if (!enabled) {
        *REG(DMA0_BASE + 0x030u) = 1u; /* DMACConfiguration: E */
        bench_irq_enable(57u);
        enabled = 1;
    }
    *REG(DMA0_BASE + 0x100u) = (uint32_t)(uintptr_t)src; /* DMACC0SrcAddr */
    *REG(DMA0_BASE + 0x104u) = (uint32_t)(uintptr_t)dst; /* DMACC0DestAddr */
    *REG(DMA0_BASE + 0x108u) = 0u;                       /* DMACC0LLI: single block */
    /* DMACC0Control: I | DI | SI | DWidth=32 | SWidth=32 | size */
    *REG(DMA0_BASE + 0x10Cu) = (1u << 31) | (1u << 27) | (1u << 26) | (2u << 21) | (2u << 18) | words;
    /* DMACC0Configuration: ITC (TC interrupt unmasked) | flow = memory-to-memory | E */
    *REG(DMA0_BASE + 0x110u) = (1u << 15) | 1u;
}
