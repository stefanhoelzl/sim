/* dmabench-ring-in: rings that a peripheral fills without end, read behind the channel (the study's `rx-ring` and
 * `stream-in`, one after the other).
 * - The byte ring, a UART's: the channel's interrupt at the half and the full ring and the line's idle interrupt, two
 *   handlers that each wake one task from WFE; the task reads the count left, takes the bytes behind it, and sleeps
 *   again. Embassy's ring-buffered receiver and its test, which sends blocks of 1 to 256 bytes with a pause after each
 *   (R3, R4, embassy-stm32/src/dma/gpdma/mod.rs:548-610, usart/mod.rs:44-87, usart/ringbuffered.rs:245-354).
 * - The word ring, a converter's: the interrupt at the half and the full ring takes the finished half itself:
 *   ArduPilot's sums (L8, AnalogIn.cpp:366-416), ESP's copy (H6, adc_continuous.c:65-134), at the rate and the length of
 *   Cube's ADC ring.
 *
 * A call receives 512 bytes in blocks of 1, 64, 191, and 256, sent by a channel through the wire, then 31 laps of 32
 * words of the second BenchFifo's own source. Both are counting sequences, so an item lost, doubled, or out of order
 * shows. How many bytes one wake finds depends on the firmware's instants, and isn't printed.
 *
 * Every count of a call is fixed: 512 beats of channel 0 and of channel 1, 992 of channel 2, which its last handler
 * stops before the next item; 66 halves and laps, 4 blocks sent, 4 idle events. */
#include "dmabench.h"

#define BYTES 256u        /* the byte ring */
#define WORDS 32u         /* the word ring */
#define HALVES 62u        /* of the word ring in a call: 31 laps */
#define BYTE_PERIOD 3200u /* bench cycles an item: 50 000 bytes a second within a block */
#define WORD_PERIOD 3678u /* 43 500 words a second */
#define RING_IRQS (DMA_HALFIE | DMA_DONEIE | DMA_ERRIE)

static uint8_t tx[BYTES], bytes[BYTES];
static uint32_t words[WORDS];
_Static_assert(sizeof(tx) + sizeof(bytes) + sizeof(words) <= 1024u, "ring-in's RAM");
static const uint16_t blocks[] = {1, 64, 191, 256};
#define BLOCKS (sizeof(blocks) / sizeof(blocks)[0])
static volatile uint32_t woken, idle, halves;
static uint32_t checksum, word_sum, failures;

void dmabench_ring_in_line1(void);
void dmabench_ring_in_line1(void) {
    (void)dmabench_flags(1, &failures);
    woken = 1;
    dmabench_wake();
}
void dmabench_ring_in_line9(void);
void dmabench_ring_in_line9(void) {
    BFIFO1->STATUS = FIFO_IDLE;
    idle = 1;
    woken = 1;
    dmabench_wake();
}
void dmabench_ring_in_line2(void);
void dmabench_ring_in_line2(void) {
    uint32_t flags = dmabench_flags(2, &failures) & (DMA_HALF | DMA_DONE), h = word_sum, n = halves + 1u;
    const uint32_t *half = flags == DMA_HALF ? words : words + WORDS / 2u;
    if (flags == (DMA_HALF | DMA_DONE)) failures++; /* a half late */
    for (uint32_t k = 0; k < WORDS / 2u; k++) h = mb_mix(h, half[k]);
    word_sum = h;
    if (n == HALVES) {
        BDMA(2)->CTRL = 0;
        BFIFO1->CTRL = 0;
    }
    halves = n;
    dmabench_wake();
}
DMABENCH_AT(Line1_Handler, dmabench_ring_in_line1)
DMABENCH_AT(Line2_Handler, dmabench_ring_in_line2)
DMABENCH_AT(Line9_Handler, dmabench_ring_in_line9)
DMABENCH_HANDLERS(dmabench_ring_in, .line = {[1] = dmabench_ring_in_line1, [2] = dmabench_ring_in_line2,
                                             [9] = dmabench_ring_in_line9})

void dmabench_ring_in_init(void) { checksum = failures = 0; }

/* The blocks through the byte ring; H goes on over every byte received. */
static uint32_t byte_ring(uint32_t h) {
    uint32_t sent = 0, tail = 0;
    dmabench_periods(BYTE_PERIOD);
    BFIFO->CTRL = FIFO_DMAEN;
    BFIFO1->CTRL = FIFO_DMAEN | FIFO_WIRE | FIFO_IE;
    dmabench_start(1, RING_IRQS | DMA_CIRC | DMA_DINC | DMA_BYTE | DMA_REQ_RX(1), &BFIFO1->RX, bytes, BYTES);
    for (uint32_t block = 0; block < BLOCKS; block++) {
        for (uint32_t k = 0; k < blocks[block]; k++) tx[k] = (uint8_t)sent++;
        idle = woken = 0;
        dmabench_start(0, DMA_SINC | DMA_BYTE | DMA_REQ_TX(0), tx, &BFIFO->TX, blocks[block]);
        for (uint32_t ended = 0; !ended;) {
            DMABENCH_WFE_UNTIL(woken);
            woken = 0;
            ended = idle;
            uint32_t at = BYTES - BDMA(1)->COUNT; /* in a ring COUNT never reads 0 */
            dmabench_barrier();
            for (; tail != at; tail = (tail + 1u) % BYTES) h = mb_mix(h, bytes[tail]);
        }
        (void)dmabench_flags(0, &failures);
    }
    dmabench_stop(1, &failures);
    dmabench_wire_empty();
    dmabench_fifos_reset(&failures);
    return h;
}

static void word_ring(void) {
    word_sum = MB_SEED;
    halves = 0;
    BFIFO1->PERIOD = WORD_PERIOD;
    dmabench_start(2, RING_IRQS | DMA_CIRC | DMA_DINC | DMA_WORD | DMA_REQ_RX(1), &BFIFO1->RX, words, WORDS);
    BFIFO1->CTRL = FIFO_DMAEN | FIFO_SRC;
    DMABENCH_WFE_UNTIL(halves == HALVES);
    dmabench_fifos_reset(&failures);
}

uint32_t dmabench_ring_in_call(void) {
    const uint32_t lines = DMABENCH_LINE(1) | DMABENCH_LINE(2) | DMABENCH_LINE(9);
    uint32_t before = failures;
    dmabench_lines_on(lines);
    uint32_t h = mb_mix(byte_ring(MB_SEED), BLOCKS);
    word_ring();
    dmabench_lines_off(lines);
    return dmabench_same(dmabench_end(mb_mix(h, word_sum), halves, failures - before), &checksum, &failures);
}

int dmabench_ring_in_verify(void) {
    uint32_t h = MB_SEED, w = MB_SEED;
    for (uint32_t k = 0; k < 2u * BYTES; k++) h = mb_mix(h, k % 256u);
    for (uint32_t k = 0; k < HALVES * WORDS / 2u; k++) w = mb_mix(w, k);
    return checksum == dmabench_end(mb_mix(mb_mix(h, BLOCKS), w), HALVES, 0) && failures == 0 && dmabench_whole();
}
