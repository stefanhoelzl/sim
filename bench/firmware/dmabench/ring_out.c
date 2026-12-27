/* dmabench-ring-out: rings that a peripheral empties without end, the half that was just played refilled ahead of the
 * channel (the study's `stream-out`, two rings one after the other).
 * - 4 096 halfwords at 44 100 a second: the interrupt at the half and the full ring stores the half's start in a RAM
 *   word; main spins on it, clears it, refills that half, and checks that no second half ended meanwhile. Cube's audio
 *   example (H8, SAI_AudioPlay/Src/main.c:176-198, 518-532).
 * - 512 words at 48 000 a second, halves of 1 024 bytes: the interrupt refills the half itself, as MCUXpresso calls the
 *   application (H4, drivers/sai/fsl_sai_edma.c:95-131) and MicroPython refills (L12).
 *
 * A call plays a lap of the first ring and two of the second into the first BenchFifo. A second channel, without an
 * interrupt, drains the wire's other end into a buffer of the ring's length. At each event the core adds to the checksum
 * what arrived of the half before the one that just ended, which has left the wire; the last half follows once the wire
 * is empty. The samples are a function of their position, so the second lap plays the refilled halves. The first ring's
 * one refill isn't played, and the call checks it in place.
 *
 * Every count of a call is fixed: 4 096 beats of channel 0, 1 024 of channel 2, and 5 120 of channel 1. The last event's
 * handler stops its channel before the wire frees another place. */
#include "dmabench.h"

#define HALFWORDS 4096u
#define WORDS 512u
#define LAPS 2u              /* of the second ring */
#define EVENTS 2u            /* of a lap */
#define PERIOD_44K 3628u     /* bench cycles an item: 44 100 a second */
#define PERIOD_48K 3333u     /* 48 000 a second */
#define NONE 0xFFFFFFFFu     /* no half to refill */
#define RING_IRQS (DMA_HALFIE | DMA_DONEIE | DMA_ERRIE)
#define PLAY (RING_IRQS | DMA_CIRC | DMA_SINC | DMA_REQ_TX(0))
#define DRAIN (DMA_CIRC | DMA_DINC | DMA_REQ_RX(1))

/* The two rings and what arrives of them share their memory. */
static union {
    uint16_t halfwords[HALFWORDS];
    uint32_t words[WORDS];
} ring, arrived;
_Static_assert(sizeof(ring) + sizeof(arrived) <= 20u * 1024u, "ring-out's RAM");
static volatile uint32_t half_to_refill, events;
static uint32_t checksum, sum, failures;

static inline uint32_t sample(uint32_t position) { return position * 0x9E3779B1u; }
static inline uint16_t sample_16(uint32_t position) { return (uint16_t)(sample(position) >> 16); }

/* The first ring's handler: Cube's UpdatePointer. */
void dmabench_ring_out_line0(void);
void dmabench_ring_out_line0(void) {
    uint32_t flags = dmabench_flags(0, &failures), n = events + 1u;
    if (n == EVENTS) BDMA(0)->CTRL = 0;
    half_to_refill = flags & DMA_HALF ? 0 : HALFWORDS / 2u;
    events = n;
}
DMABENCH_AT(Line0_Handler, dmabench_ring_out_line0)

static void add_halfwords(uint32_t from) {
    uint32_t h = sum;
    (void)BDMA(1)->COUNT; /* the board moves what is due before the buffer is read */
    dmabench_barrier();
    for (uint32_t k = 0; k < HALFWORDS / 2u; k++) h = mb_mix(h, arrived.halfwords[from + k]);
    sum = h;
}
static void add_words(uint32_t from) {
    uint32_t h = sum;
    (void)BDMA(1)->COUNT;
    dmabench_barrier();
    for (uint32_t k = 0; k < WORDS / 2u; k++) h = mb_mix(h, arrived.words[from + k]);
    sum = h;
}

/* The second ring's handler: the half that ended gets the samples of its next lap. */
void dmabench_ring_out_line2(void);
void dmabench_ring_out_line2(void) {
    uint32_t flags = dmabench_flags(2, &failures), n = events + 1u;
    uint32_t half = flags & DMA_HALF ? 0 : WORDS / 2u;
    if (n == LAPS * EVENTS) {
        BDMA(2)->CTRL = 0;
    } else {
        uint32_t position = (n + 1u) * (WORDS / 2u);
        for (uint32_t k = 0; k < WORDS / 2u; k++) ring.words[half + k] = sample(position + k);
    }
    if (n > 1u) add_words(half ^ WORDS / 2u);
    events = n;
}
DMABENCH_AT(Line2_Handler, dmabench_ring_out_line2)
DMABENCH_HANDLERS(dmabench_ring_out, .line = {[0] = dmabench_ring_out_line0, [2] = dmabench_ring_out_line2})

static void fifos_on(uint32_t period) {
    events = 0;
    dmabench_periods(period);
    BFIFO1->CTRL = FIFO_DMAEN | FIFO_WIRE;
    BFIFO->CTRL = FIFO_DMAEN;
}

/* A ring's end: its last items leave the wire, and the draining channel and the BenchFifos stop. */
static void fifos_off(void) {
    dmabench_wire_empty();
    dmabench_stop(1, &failures);
    dmabench_fifos_reset(&failures);
}

static void halfword_ring(void) {
    for (uint32_t k = 0; k < HALFWORDS; k++) ring.halfwords[k] = sample_16(k);
    half_to_refill = NONE;
    fifos_on(PERIOD_44K);
    dmabench_start(1, DRAIN | DMA_HALFWORD, &BFIFO1->RX, arrived.halfwords, HALFWORDS);
    dmabench_start(0, PLAY | DMA_HALFWORD, ring.halfwords, &BFIFO->TX, HALFWORDS);
    for (uint32_t n = 1; n <= EVENTS; n++) {
        uint32_t half;
        while ((half = half_to_refill) == NONE) {}
        half_to_refill = NONE;
        dmabench_barrier();
        if (n < EVENTS)
            for (uint32_t k = 0; k < HALFWORDS / 2u; k++) ring.halfwords[half + k] = sample_16(HALFWORDS + k);
        if (n > 1u) add_halfwords(half ^ HALFWORDS / 2u);
        if (half_to_refill != NONE) failures++;
    }
    fifos_off();
    add_halfwords(HALFWORDS / 2u);
    for (uint32_t k = 0; k < HALFWORDS / 2u; k++) failures += ring.halfwords[k] != sample_16(HALFWORDS + k);
}

static void word_ring(void) {
    for (uint32_t k = 0; k < WORDS; k++) ring.words[k] = sample(k);
    fifos_on(PERIOD_48K);
    dmabench_start(1, DRAIN | DMA_WORD, &BFIFO1->RX, arrived.words, WORDS);
    dmabench_start(2, PLAY | DMA_WORD, ring.words, &BFIFO->TX, WORDS);
    DMABENCH_WFI_UNTIL(events == LAPS * EVENTS);
    fifos_off();
    add_words(WORDS / 2u);
}

void dmabench_ring_out_init(void) { checksum = failures = 0; }

uint32_t dmabench_ring_out_call(void) {
    uint32_t before = failures, heard;
    sum = MB_SEED;
    dmabench_lines_on(DMABENCH_LINE(0) | DMABENCH_LINE(2));
    halfword_ring();
    heard = events;
    word_ring();
    heard += events;
    dmabench_lines_off(DMABENCH_LINE(0) | DMABENCH_LINE(2));
    return dmabench_same(dmabench_end(sum, heard, failures - before), &checksum, &failures);
}

int dmabench_ring_out_verify(void) {
    uint32_t h = MB_SEED;
    for (uint32_t k = 0; k < HALFWORDS; k++) h = mb_mix(h, sample_16(k));
    for (uint32_t k = 0; k < LAPS * WORDS; k++) h = mb_mix(h, sample(k));
    return checksum == dmabench_end(h, EVENTS + LAPS * EVENTS, 0) && failures == 0 && dmabench_whole();
}
