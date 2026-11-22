/* Split-run workload at 160 MHz for tests/split_run.rs: plat_init switches SYSCLK from the 4 MHz reset clock to 160 MHz
 * through PLL1 (6250 ps per cycle), then the workload runs forever: memory-to-memory GPDMA
 * blocks (channel 0, completion interrupt) while the CPU counts in a busy loop, then sleeps (WFI) until TIM2 update
 * interrupts (200 kHz from the 160 MHz timer clock) wake it. Both interrupt handlers store the busy loop's count in
 * tim_log / dma_log, but nothing reads those arrays, so the compiler drops the stores; what stays in SRAM is the
 * volatile counters (progress, tim_irqs, dma_irqs), the DMA destination and the stack, which depend on the cycle at
 * which every interrupt, wake-up and block end happens. */
#include "bench.h"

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

int main(void) {
    plat_init();
    for (uint32_t i = 0; i < WORDS; i++) src[i] = i * 0x9E3779B9u;
    stm32_timer_start(TIM2_BASE, PLAT_TIMER_CLK_HZ, 200000u, 1u /* UIE */);
    bench_irq_enable(45u);
    for (uint32_t round = 0;; round++) {
        src[0] = round;
        plat_dma_m2m_start(src, dst, WORDS);
        while (dma_irqs <= round) progress++;
        for (uint32_t naps = round % 4u; naps > 0; naps--) bench_wfi();
    }
}
