/* S3-dma: S3_BLOCKS memory-to-memory DMA transfers of S3_WORDS 32-bit words each, completion interrupt per
 * block, core sleeps (WFI) while the transfer runs. The destination is verified at the end. */
#include "bench.h"

#if !PLAT_HAS_DMA
#error "S3-dma needs DMA"
#endif
#ifndef S3_BLOCKS
#define S3_BLOCKS 4000u
#endif
#define S3_WORDS 1024u
#if S3_WORDS > PLAT_DMA_MAX_WORDS
#error "block too large for this DMA controller"
#endif

static uint32_t src[S3_WORDS], dst[2][S3_WORDS];
static volatile uint32_t done;

void PLAT_DMA_HANDLER(void) {
    PLAT_DMA_ACK();
    done++;
}

int main(void) {
    plat_init();
    for (uint32_t i = 0; i < S3_WORDS; i++) src[i] = i * 0x9E3779B9u;
    for (uint32_t b = 0; b < S3_BLOCKS; b++) {
        src[0] = b; /* each block differs */
        plat_dma_m2m_start(src, dst[b & 1u], S3_WORDS);
        BENCH_WAIT_UNTIL(done > b);
    }
    int ok = dst[(S3_BLOCKS - 1u) & 1u][0] == S3_BLOCKS - 1u && dst[S3_BLOCKS & 1u][0] == S3_BLOCKS - 2u;
    for (uint32_t i = 1; i < S3_WORDS; i++) ok &= dst[0][i] == src[i] && dst[1][i] == src[i];
    bench_printf("BENCH scenario=S3-dma target=%s blocks=%u words=%u irqs=%u data=%s\n", PLAT_NAME,
                 (unsigned)S3_BLOCKS, (unsigned)S3_WORDS, (unsigned)done, ok ? "ok" : "bad");
    return ok ? 0 : 1;
}
