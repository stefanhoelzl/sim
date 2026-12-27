/* dmabench-copy: blocks between memories, each started in the interrupt of the one before (the study's `mem-copy`).
 * - Zephyr's loop test (R1, zephyr tests/drivers/dma/loop_transfer/src/test_dma_loop.c:33-63, 108-158): four blocks of
 *   8 192 bytes; the completion callback configures the same channel for the next block and starts it, while the thread
 *   sleeps in the idle thread's WFI (arch/arm/core/cortex_m/cpu_idle.c:61-106).
 * - Cube's DMA example (H1): one block of 32 words, whose end the interrupt turns into a RAM flag that main spins on.
 *
 * A call copies four blocks of 2 048 words from one buffer to another, the thread asleep until the fourth, then 32
 * words. The block n starts at the source's word n, so each beat changes its word, and one that didn't move leaves
 * another block's. The handler reads a word of each 64 of the block that ended before the next one overwrites it. Verify
 * compares the last call's last two blocks whole with the source.
 *
 * Every count of a call is fixed: 5 blocks, 8 224 beats. */
#include "dmabench.h"

#define WORDS 2048u
#define SHORT 32u
#define BLOCKS 4u  /* the long ones of a call */
#define STRIDE 64u /* of the words that the handler reads */
#define COPY (DMA_DONEIE | DMA_ERRIE | DMA_SINC | DMA_DINC | DMA_WORD)

static uint32_t source[WORDS + BLOCKS - 1u], target[WORDS];
_Static_assert(sizeof(source) + sizeof(target) <= 17u * 1024u, "copy's RAM");
static volatile uint32_t blocks, flag;
static uint32_t checksum, sampled, failures;

void dmabench_copy_line0(void);
void dmabench_copy_line0(void) {
    (void)dmabench_flags(0, &failures);
    uint32_t n = blocks;
    blocks = n + 1u;
    if (n < BLOCKS) {
        uint32_t h = sampled;
        for (uint32_t k = 0; k < WORDS; k += STRIDE) h = mb_mix(h, target[k]);
        sampled = h;
        if (n + 1u < BLOCKS) dmabench_start(0, COPY, source + n + 1u, target, WORDS);
    }
    if (n + 1u >= BLOCKS) flag = 1;
}
DMABENCH_AT(Line0_Handler, dmabench_copy_line0)
DMABENCH_HANDLERS(dmabench_copy, .line = {[0] = dmabench_copy_line0})

void dmabench_copy_init(void) {
    checksum = failures = 0;
    for (uint32_t k = 0; k < WORDS + BLOCKS - 1u; k++) source[k] = MB_HASH(k);
}

uint32_t dmabench_copy_call(void) {
    uint32_t before = failures;
    sampled = MB_SEED;
    blocks = flag = 0;
    dmabench_lines_on(DMABENCH_LINE(0));
    dmabench_start(0, COPY, source, target, WORDS);
    DMABENCH_WFI_UNTIL(flag);
    flag = 0;
    dmabench_start(0, COPY, source + WORDS - SHORT, target, SHORT);
    while (!flag) {}
    dmabench_barrier();
    dmabench_lines_off(DMABENCH_LINE(0));
    uint32_t h = mb_sum_words(sampled, target, SHORT);
    return dmabench_same(dmabench_end(h, blocks, failures - before), &checksum, &failures);
}

int dmabench_copy_verify(void) {
    uint32_t ok = 1;
    for (uint32_t k = 0; k < SHORT; k++) ok &= target[k] == source[WORDS - SHORT + k];
    for (uint32_t k = SHORT; k < WORDS; k++) ok &= target[k] == source[k + BLOCKS - 1u];
    return ok && failures == 0 && blocks == BLOCKS + 1u && dmabench_whole();
}
