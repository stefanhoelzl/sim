/* dmabench-message-poll: the exchange of message-irq with the lines' enables off, its end polled (the study's
 * `msg-block`, polled).
 * - pico-sdk's Wi-Fi bus (H10, pico_cyw43_driver/cyw43_bus_pio_spi.c:227-316): dma_channel_wait_for_finish_blocking on
 *   the transmit channel's register, then on the receive channel's, for transactions of up to a network packet.
 *
 * A call makes exchanges of 60, 404, and 1 500 bytes over the wire of the two BenchFifos, back to back. The first byte
 * of each is its number.
 *
 * Every count of a call is fixed: 6 blocks, 1 964 beats of each channel. How often it polls isn't, and isn't printed. */
#include "dmabench.h"

#define ITEM_CYCLES 64u
#define PACKET 1500u

static uint8_t tx[PACKET], rx[PACKET];
_Static_assert(sizeof(tx) + sizeof(rx) <= 3u * 1024u, "message-poll's RAM");
static const uint16_t lengths[] = {60, 404, PACKET};
#define EXCHANGES (sizeof(lengths) / sizeof(lengths)[0])
static uint32_t checksum, failures;
DMABENCH_HANDLERS(dmabench_message_poll, .tick = 0) /* no interrupt */

/* An error ends the block too; dmabench_flags counts it. */
static void wait_for_end(uint32_t channel) {
    while (!(BDMA(channel)->STATUS & (DMA_DONE | DMA_ERR))) {}
    (void)dmabench_flags(channel, &failures);
}

void dmabench_message_poll_init(void) {
    checksum = failures = 0;
    for (uint32_t k = 0; k < PACKET; k++) tx[k] = (uint8_t)MB_HASH(k);
}

uint32_t dmabench_message_poll_call(void) {
    uint32_t h = MB_SEED, before = failures;
    dmabench_periods(ITEM_CYCLES);
    BFIFO->CTRL = FIFO_DMAEN;
    BFIFO1->CTRL = FIFO_DMAEN | FIFO_WIRE;
    for (uint32_t k = 0; k < EXCHANGES; k++) {
        tx[0] = (uint8_t)k;
        dmabench_start(1, DMA_DINC | DMA_BYTE | DMA_REQ_RX(1), &BFIFO1->RX, rx, lengths[k]);
        dmabench_start(0, DMA_SINC | DMA_BYTE | DMA_REQ_TX(0), tx, &BFIFO->TX, lengths[k]);
        wait_for_end(0);
        wait_for_end(1);
        h = mb_sum_bytes(h, rx, lengths[k]);
    }
    dmabench_wire_empty();
    dmabench_fifos_reset(&failures);
    return dmabench_same(dmabench_end(h, EXCHANGES, failures - before), &checksum, &failures);
}

int dmabench_message_poll_verify(void) {
    uint32_t h = MB_SEED;
    for (uint32_t k = 0; k < EXCHANGES; k++) {
        tx[0] = (uint8_t)k;
        h = mb_sum_bytes(h, tx, lengths[k]);
    }
    return checksum == dmabench_end(h, EXCHANGES, 0) && failures == 0 && dmabench_whole();
}
