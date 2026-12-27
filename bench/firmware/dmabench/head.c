/* dmabench-head: a packet whose head the interrupt reads while the rest arrives (the study's `radio-frame`).
 * - NimBLE's radio driver (P7, nimble/drivers/nrf5x/src/ble_phy.c:1422-1468, 1522-1541): at the address event's
 *   interrupt the core spins until the first bytes are there, reads the header from the buffer that the radio still
 *   fills, and the link layer decides by its type (ble_ll.c:1102-1117); the interrupt at the packet's end copies a kept
 *   packet out of the static buffer (ble_phy.c:520-560).
 *
 * A call receives packets of 3, 10, 27, and 34 bytes at the radio's 1 Mbit/s, a packet per tick; a channel sends
 * them from a table in flash through the wire. BenchDma has no end by a length field, so the kernel sets COUNT to the
 * length it knows from the table. The head is two bytes, a type and a length: the handler at the first byte, MARK, polls
 * COUNT until the second is there. A packet of the type DROPPED isn't kept.
 *
 * Every count of a call is fixed: 74 beats of each channel, 4 marks, 8 blocks. */
#include "dmabench.h"

#define PACKETS 4u
#define LONGEST 34u
#define HEAD 2u
#define DROPPED 3u
#define ITEM_CYCLES 1280u /* bench cycles a byte */

/* The packets: per packet its type and its length less the head's, then MB_HASH of each byte's place in the table. */
#define B(i) (uint8_t)MB_HASH(i)
#define B_8(i) B(i), B((i) + 1), B((i) + 2), B((i) + 3), B((i) + 4), B((i) + 5), B((i) + 6), B((i) + 7)
static const uint8_t air[] = {
    0, 1, B(2),
    DROPPED, 8, B_8(5),
    2, 25, B_8(15), B_8(23), B_8(31), B(39),
    5, 32, B_8(42), B_8(50), B_8(58), B_8(66),
};
static const uint8_t lengths[PACKETS] = {3, 10, 27, LONGEST};
_Static_assert(sizeof(air) == 3 + 10 + 27 + LONGEST, "the packets' bytes");

static uint8_t buffer[LONGEST] __attribute__((aligned(4))), queue[PACKETS][LONGEST];
_Static_assert(sizeof(buffer) + sizeof(queue) <= 1024u, "head's RAM");
static volatile uint32_t ended, queued;
static uint32_t length, keep, heads, seen; /* the handler's; LENGTH is set before a packet starts */
static uint32_t checksum, failures;

void dmabench_head_line1(void);
void dmabench_head_line1(void) {
    uint32_t flags = dmabench_flags(1, &failures);
    if (flags & DMA_MARK) {
        while (BDMA(1)->COUNT > length - HEAD && !(BDMA(1)->STATUS & DMA_ERR)) {}
        dmabench_barrier();
        uint32_t type = buffer[0];
        heads = mb_mix(heads, type | (uint32_t)buffer[1] << 8);
        keep = type != DROPPED;
        seen++;
    }
    if (flags & (DMA_DONE | DMA_ERR)) {
        if (keep) {
            uint8_t *slot = queue[queued];
            for (uint32_t k = 0; k < length; k++) slot[k] = buffer[k];
            queued = queued + 1u;
        }
        ended = 1;
    }
}
DMABENCH_AT(Line1_Handler, dmabench_head_line1)
DMABENCH_TICK(dmabench_head)
DMABENCH_HANDLERS(dmabench_head, .line = {[1] = dmabench_head_line1}, .tick = dmabench_head_tick)

void dmabench_head_init(void) { checksum = failures = 0; }

uint32_t dmabench_head_call(void) {
    uint32_t kept = MB_SEED, before = failures, taken = 0;
    const uint8_t *packet = air;
    heads = MB_SEED;
    queued = seen = 0;
    dmabench_periods(ITEM_CYCLES);
    BFIFO->CTRL = FIFO_DMAEN;
    BFIFO1->CTRL = FIFO_DMAEN | FIFO_WIRE;
    BDMA(1)->MARK = 1;
    dmabench_lines_on(DMABENCH_LINE(1));
    ticks_start(DMABENCH_HEAD_RELOAD);
    for (uint32_t p = 0; p < PACKETS; packet += lengths[p++]) {
        length = lengths[p];
        ended = 0;
        dmabench_start(1, DMA_DONEIE | DMA_ERRIE | DMA_MARKIE | DMA_DINC | DMA_BYTE | DMA_REQ_RX(1), &BFIFO1->RX, buffer,
                       lengths[p]);
        dmabench_start(0, DMA_SINC | DMA_BYTE | DMA_REQ_TX(0), packet, &BFIFO->TX, lengths[p]);
        DMABENCH_WFI_UNTIL(ended);
        for (; taken < queued; taken++) kept = mb_sum_bytes(kept, queue[taken], lengths[p]);
        (void)dmabench_flags(0, &failures);
        wait_ticks(1);
    }
    irqbench_systick_stop();
    dmabench_lines_off(DMABENCH_LINE(1));
    BDMA(1)->MARK = 0;
    dmabench_wire_empty();
    dmabench_fifos_reset(&failures);
    uint32_t h = mb_mix(mb_mix(mb_mix(MB_SEED, heads), kept), seen);
    return dmabench_same(dmabench_end(h, taken, failures - before), &checksum, &failures);
}

int dmabench_head_verify(void) {
    uint32_t all = MB_SEED, kept = MB_SEED, count = 0;
    const uint8_t *packet = air;
    for (uint32_t p = 0; p < PACKETS; packet += lengths[p++]) {
        all = mb_mix(all, packet[0] | (uint32_t)packet[1] << 8);
        if (packet[0] == DROPPED) continue;
        kept = mb_sum_bytes(kept, packet, lengths[p]);
        count++;
    }
    return checksum == dmabench_end(mb_mix(mb_mix(mb_mix(MB_SEED, all), kept), PACKETS), count, 0) && failures == 0 &&
           dmabench_whole();
}
