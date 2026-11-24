/* S3-timdma: a 100 kHz timer update event requests one DMA transfer each (waveform from a RAM table to the GPIO
 * set/reset register); completion interrupt every S3_BLOCK transfers, the ISR re-arms the channel. Ends after
 * S3_TICKS transfers. */
#include "bench.h"

#if !PLAT_HAS_TIMDMA
#error "S3-timdma needs timer-triggered DMA"
#endif
#ifndef S3_TICKS
#define S3_TICKS 100000u
#endif
#define S3_BLOCK 1000u

static uint32_t wave[S3_BLOCK];
static volatile uint32_t blocks;

void PLAT_TIMDMA_HANDLER(void) {
    PLAT_TIMDMA_ACK();
    if (++blocks < S3_TICKS / S3_BLOCK) plat_timdma_rearm(wave, S3_BLOCK);
}

int main(void) {
    plat_init();
    for (uint32_t i = 0; i < S3_BLOCK; i++) wave[i] = (i & 1u) ? PLAT_GPIO_CLR_VAL : PLAT_GPIO_SET_VAL;
    plat_timdma_start(wave, PLAT_GPIO_SET, S3_BLOCK, 100000u);
    BENCH_WAIT_UNTIL(blocks >= S3_TICKS / S3_BLOCK);
    plat_timdma_stop();
    bench_printf("BENCH scenario=S3-timdma target=%s transfers=%u irqs=%u sim_us=%u\n", PLAT_NAME,
                 (unsigned)(blocks * S3_BLOCK), (unsigned)blocks, (unsigned)(S3_TICKS * 10u));
    return 0;
}
