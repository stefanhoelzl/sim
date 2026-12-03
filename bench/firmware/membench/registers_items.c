/* R4 `items` (membench-registers): facts D, data with a side effect, and `item-handle`'s register side.
 *
 * The table's items and their code:
 * - per item, status read: `rx_item` and `tx_item` each read `BenchFifo.STATUS` through the handle's `instance`
 *   pointer (a base from a pointer plus a constant offset, Cube's `huart->Instance->...`) and check `OVR` (W1C);
 * - pop or push: `rx_item` pops `RX` (a read that acts) while `NE`; `tx_item` pushes `TX` (a write that acts);
 * - buffer pointer, count, and state in a `volatile` RAM handle: `struct fifo_handle`, 152 B, fields of 8, 16, and
 *   32 bits at fixed offsets; per item the handler loads the state, the instance, the pointer and the count, and
 *   stores the pointer, the count, and at the end the state (Cube's `UART_RxISR_8BIT` and `UART_TxISR_8BIT`);
 * - `READY` on: `RX` always has the next item of the counting sequence and `NE` reads 1, with no time involved.
 * A call receives `ITEMS` bytes into the first half of a 256 B buffer while it sends the `ITEMS` bytes of the second
 * half, one received and one sent item per step, a full-duplex handler's order. The counting sequence goes on across
 * calls, so the checksum folds in each received byte less the call's first one (the same in every call, and any wrong
 * or lost item changes it), the status flags each item read (the level masked: `READY` leaves it undefined), and the
 * bytes sent. Each call sets the `READY` it depends on, so it runs with its own in a mix. */
#include "membench.h"
#include "membench_common.h"
#include "bench_regs.h"

#define ITEMS 128u
#define STATE_READY 0x20u
#define STATE_BUSY 0x22u
#define ERR_OVR 0x08u

/* The driver's handle, Cube's layout in kind: the instance, the set-up words, then the transfer fields. */
struct fifo_handle {
    struct bench_fifo_regs *instance;
    uint32_t init[8];         /* the configuration, set-up only */
    uint32_t advanced[6];     /* more of it, set-up only */
    const uint8_t *tx_ptr;
    uint16_t tx_size;
    uint16_t tx_count;
    uint8_t *rx_ptr;
    uint16_t rx_size;
    uint16_t rx_count;
    uint32_t mask;
    uint32_t fifo_mode;
    uint16_t rx_per_irq, tx_per_irq;
    uint8_t lock;
    uint8_t g_state;
    uint8_t rx_state;
    uint8_t tx_state;
    uint32_t error;
    uint32_t reserved[14];    /* the callbacks' slots, not used here */
};
_Static_assert(sizeof(struct fifo_handle) == 152u, "the handle's size");

static volatile struct fifo_handle handle;
static uint8_t buffer[2u * ITEMS]; /* the received half, then the half to send */
static uint32_t flags_seen;        /* OR of the status flags the last call read */

/* One received item: status, pop, pointer, count, state. Returns the status flags read. */
static MB_NOINLINE uint32_t rx_item(volatile struct fifo_handle *h) {
    if (h->rx_state != STATE_BUSY) return 0u;
    struct bench_fifo_regs *f = h->instance;
    uint32_t s = f->STATUS;
    if (s & FIFO_OVR) {
        f->STATUS = FIFO_OVR;
        h->error |= ERR_OVR;
    }
    if (s & FIFO_NE) {
        uint8_t *p = h->rx_ptr;
        *p = (uint8_t)f->RX;
        h->rx_ptr = p + 1;
        uint16_t c = (uint16_t)(h->rx_count - 1u);
        h->rx_count = c;
        if (c == 0u) h->rx_state = STATE_READY;
    }
    return s & FIFO_FLAGS;
}

/* One sent item: status, pointer, push, count, state. Returns the status flags read. */
static MB_NOINLINE uint32_t tx_item(volatile struct fifo_handle *h) {
    if (h->tx_state != STATE_BUSY) return 0u;
    struct bench_fifo_regs *f = h->instance;
    uint32_t s = f->STATUS;
    if (s & FIFO_OVR) {
        f->STATUS = FIFO_OVR;
        h->error |= ERR_OVR;
    }
    const uint8_t *p = h->tx_ptr;
    f->TX = *p;
    h->tx_ptr = p + 1;
    uint16_t c = (uint16_t)(h->tx_count - 1u);
    h->tx_count = c;
    if (c == 0u) h->tx_state = STATE_READY;
    return s & FIFO_FLAGS;
}

void registers_items_init(void) {
    BFIFO->CTRL = FIFO_READY;
    uint32_t s = 0x7A3u;
    for (uint32_t i = 0; i < ITEMS; i++) buffer[ITEMS + i] = (uint8_t)mb_rand(&s);
    handle.instance = BFIFO;
    for (uint32_t i = 0; i < 8u; i++) handle.init[i] = MB_HASH(i);
    handle.mask = 0xFFu;
    handle.lock = 0u;
    handle.g_state = STATE_READY;
    handle.rx_state = handle.tx_state = STATE_READY;
}

uint32_t registers_items_call(void) {
    volatile struct fifo_handle *h = &handle;
    BFIFO->CTRL = FIFO_READY;
    /* the two transfers' starts, as HAL_..._Receive_IT and _Transmit_IT */
    h->rx_ptr = buffer;
    h->rx_size = h->rx_count = ITEMS;
    h->tx_ptr = buffer + ITEMS;
    h->tx_size = h->tx_count = ITEMS;
    h->error = 0u;
    h->rx_state = h->tx_state = STATE_BUSY;
    uint32_t hs = MB_SEED, flags = 0u;
    for (uint32_t i = 0; i < ITEMS; i++) {
        uint32_t a = rx_item(h), b = tx_item(h);
        flags |= a | b;
        hs = mb_mix(hs, a | (b << 4));
    }
    flags_seen = flags;
    uint8_t first = buffer[0];
    for (uint32_t i = 0; i < ITEMS; i++) hs = mb_mix(hs, (uint8_t)(buffer[i] - first) | (buffer[ITEMS + i] << 8));
    hs = mb_mix(hs, h->error);
    return mb_mix(hs, (uint32_t)h->rx_count | ((uint32_t)h->tx_count << 16));
}

int registers_items_verify(void) {
    if (handle.rx_state != STATE_READY || handle.tx_state != STATE_READY || handle.rx_count || handle.tx_count ||
        handle.error || flags_seen != FIFO_NE)
        return 0;
    for (uint32_t i = 0; i < ITEMS; i++)
        if ((uint8_t)(buffer[i] - buffer[0]) != i) return 0;
    return 1;
}
