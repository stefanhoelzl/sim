/* dmabench-list: a ring of descriptors in RAM, which the channel and the core hand to each other by an owner bit (the
 * study's `mac-ring` and `desc-ring`).
 * - NuttX's STM32H7 Ethernet driver, the receive ring (P1, P3, nuttx arch/arm/src/stm32h7/stm32_ethernet.c): its
 *   interrupt turns itself off at the NVIC and queues a worker (:2767-2804); the worker clears the status and takes each
 *   descriptor whose owner bit is clear (:2643-2748, :2015-2018), hands it back by the owner bit and the ring's tail
 *   pointer (:1774-1806), stops at the first that is still the DMA's, and turns the interrupt on (:1784-1819).
 *
 * The line is high until the worker clears DONE, so the interrupt pends again as its handler returns, and turning it on
 * takes one more entry, which finds no flag and returns, as NuttX's does (:2774-2775).
 *
 * A call takes 24 frames, 590 and 54 bytes in words, two long ones and a short one in turn, from the first BenchFifo's
 * own source into 8 buffers. A descriptor handed back is for the frame 8 later, so the ring runs on until main stops it.
 * One interrupt may cover several frames, so the frames are counted: by their status word's number, and a counting
 * sequence over all their words, in which a lost or doubled word shows.
 *
 * The data fixes the blocks that main takes, 24. It doesn't fix the channel's beats, 2 480 and those that it makes of
 * the next frame until main stops it, nor their bytes, the halves, and the count of interrupts. */
#include "dmabench.h"

#define RING 8u
#define FRAMES 24u
#define LONG 148u     /* words */
#define SHORT 14u
#define ITEM_CYCLES 200u   /* bench cycles a word, a quarter of a 100 Mbit/s link's pace */

struct descriptor {
    const volatile uint32_t *src;
    uint32_t *dst;
    uint32_t count;
    struct descriptor *next;
    volatile uint32_t status;
};

static struct descriptor ring[RING];
static uint32_t buffers[RING][LONG];
_Static_assert(sizeof(ring) + sizeof(buffers) <= 5u * 1024u, "list's RAM");
static volatile uint32_t work;
static uint32_t checksum, failures;
#define RECEIVE (DMA_DONEIE | DMA_ERRIE | DMA_LIST | DMA_DINC | DMA_WORD | DMA_REQ_RX(0))

static uint32_t length(uint32_t frame) { return frame % 3u == 2u ? SHORT : LONG; }

void dmabench_list_line0(void);
void dmabench_list_line0(void) {
    if (!(BDMA(0)->STATUS & (DMA_DONE | DMA_ERR))) return;
    dmabench_lines_off(DMABENCH_LINE(0));
    work = 1;
}
DMABENCH_AT(Line0_Handler, dmabench_list_line0)
DMABENCH_HANDLERS(dmabench_list, .line = {[0] = dmabench_list_line0})

/* The descriptor of FRAME to the channel, the owner bit last. */
static void hand_over(uint32_t frame) {
    struct descriptor *d = &ring[frame % RING];
    d->src = &BFIFO->RX;
    d->dst = buffers[frame % RING];
    d->count = length(frame);
    d->next = &ring[(frame + 1u) % RING];
    __asm volatile("dmb" ::: "memory");
    d->status = DMA_OWN;
    __asm volatile("dmb" ::: "memory");
}

void dmabench_list_init(void) { checksum = failures = 0; }

uint32_t dmabench_list_call(void) {
    uint32_t h = MB_SEED, taken = 0, before = failures;
    for (uint32_t k = 0; k < RING; k++) hand_over(k);
    work = 0;
    BFIFO->PERIOD = ITEM_CYCLES;
    dmabench_lines_on(DMABENCH_LINE(0));
    BDMA(0)->NEXT = (uint32_t)&ring[0];
    BDMA(0)->CTRL = DMA_EN | RECEIVE;
    BFIFO->CTRL = FIFO_DMAEN | FIFO_SRC;
    while (taken < FRAMES) {
        DMABENCH_WFI_UNTIL(work);
        work = 0;
        if (dmabench_flags(0, &failures) & DMA_ERR) break;
        for (; taken < FRAMES; taken++) {
            struct descriptor *d = &ring[taken % RING];
            uint32_t status = d->status;
            if (status & DMA_OWN) break;
            dmabench_barrier();
            if (!(status & DMA_DONE)) failures++;
            h = mb_sum_words(mb_mix(h, status >> 8 & 0xFFFFu), d->dst, length(taken));
            hand_over(taken + RING);
            BDMA(0)->CTRL = DMA_EN | RECEIVE; /* the tail pointer */
        }
        if (taken < FRAMES) dmabench_lines_on(DMABENCH_LINE(0));
    }
    dmabench_stop(0, &failures);
    BFIFO->CTRL = 0;
    dmabench_lines_on(DMABENCH_LINE(0)); /* the entry that still pends comes here and finds no flag */
    dmabench_lines_off(DMABENCH_LINE(0));
    dmabench_fifos_reset(&failures);
    return dmabench_same(dmabench_end(h, taken, failures - before), &checksum, &failures);
}

int dmabench_list_verify(void) {
    uint32_t h = MB_SEED, item = 0;
    for (uint32_t f = 0; f < FRAMES; f++) {
        h = mb_mix(h, f);
        for (uint32_t k = 0; k < length(f); k++) h = mb_mix(h + k, item++); /* mb_sum_words */
    }
    return checksum == dmabench_end(h, FRAMES, 0) && failures == 0 && dmabench_whole();
}
