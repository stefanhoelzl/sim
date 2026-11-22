/* Fractional-period workload for tests/frac_clock.rs, not using plat_init's 160 MHz clock sequence: switches MSIS to 48 MHz (MSIRGSEL = 1, MSISRANGE = 0, RCC-063-msi-range),
 * a period of 20 833.3.. ps that is not a whole number of picoseconds, then runs forever: memory-to-memory GPDMA
 * blocks (channel 0, completion interrupt) while the CPU counts in a busy loop, then sleeps (WFI) until TIM2 update
 * interrupts (200 kHz from the 48 MHz timer clock) wake it. Both interrupt handlers store the busy loop's count in
 * tim_log / dma_log, but nothing reads those arrays, so the compiler drops the stores; what stays in SRAM is the
 * volatile counters (progress, tim_irqs, dma_irqs), the DMA destination and the stack, which depend on the cycle at
 * which every interrupt, wake-up and block end happens. */
#include "bench.h"

#define RCC_ICSCR1 0x008u
#define ICSCR1_MSISRANGE (0xFu << 28)
#define ICSCR1_MSIRGSEL (1u << 23)

#define WORDS 96u
#define LOG 256u

static uint32_t src[WORDS], dst[WORDS];
static uint32_t tim_log[LOG], dma_log[LOG];
static volatile uint32_t progress, tim_irqs, dma_irqs;

void PLAT_TIM0_HANDLER(void) {
    PLAT_TIM0_ACK();
    tim_log[tim_irqs % LOG] = progress;
    tim_irqs++;
}

void PLAT_DMA_HANDLER(void) {
    PLAT_DMA_ACK();
    dma_log[dma_irqs % LOG] = progress;
    dma_irqs++;
}

/* The peripheral part of the platform layer's plat_init without its clock sequence (which selects PLL1 at 160 MHz):
 * GPDMA1, GPIOA, TIM2..TIM4 and USART1 clocks on, GPIO and UART pins. SYSCLK stays MSIS at 48 MHz. */
static void init_without_pll(void) {
    *REG(RCC_BASE + 0x088u) |= 1u << 0;                           /* AHB1ENR: GPDMA1EN */
    *REG(RCC_BASE + 0x08Cu) |= 1u << 0;                           /* AHB2ENR1: GPIOAEN */
    *REG(RCC_BASE + 0x09Cu) |= (1u << 0) | (1u << 1) | (1u << 2); /* APB1ENR1: TIM2EN, TIM3EN, TIM4EN */
    *REG(RCC_BASE + 0x0A4u) |= 1u << 14;                          /* APB2ENR: USART1EN */
    stm32_gpio_uart_init();
}

int main(void) {
    *REG(RCC_BASE + RCC_ICSCR1) = (*REG(RCC_BASE + RCC_ICSCR1) & ~ICSCR1_MSISRANGE) | ICSCR1_MSIRGSEL;
    init_without_pll();
    for (uint32_t i = 0; i < WORDS; i++) src[i] = i * 0x9E3779B9u;
    stm32_timer_start(TIM2_BASE, 48000000u, 200000u, 1u /* UIE */);
    bench_irq_enable(45u);
    for (uint32_t round = 0;; round++) {
        src[0] = round;
        plat_dma_m2m_start(src, dst, WORDS);
        while (dma_irqs <= round) progress++;
        for (uint32_t naps = round % 4u; naps > 0; naps--) bench_wfi();
    }
}
