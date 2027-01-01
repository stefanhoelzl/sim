/* The UARTs, UART0 and UART1 (specs/architecture/bench-peripherals.md, "The UARTs"). Each holds a receiver, whose events
 * are its samples and the idle line, and a transmitter, whose events are the bit boundaries; a transmit line is the
 * other UART's receive line. At one instant a receiver acts before the transmitter that drives its line: in a slot by
 * uart_next, and between the two by bench_board_uart_line. */
#include "bench_board_internal.h"

#define UART_EN 0x1u
#define UART_PCE 0x2u
#define UART_IDLE 0x4u
#define UART_OVR 0x100u
#define UART_FE 0x100u
#define UART_PE 0x200u

static void uart_reset(void *self) { *(struct uart *)self = (struct uart){.line = 1}; } /* a line is high at reset */

static uint32_t uart_width(uint32_t brr) { return brr < 16u ? 16u : brr; } /* BRR below 16 acts as 16 */
static uint32_t uart_bits(uint32_t cr) { return cr & UART_PCE ? 11u : 10u; }

static uint32_t parity8(uint32_t b) {
    b ^= b >> 4;
    b ^= b >> 2;
    b ^= b >> 1;
    return b & 1u;
}

/* UART X's number. */
static int uart_number(const struct bench_board *b, const struct uart *x) { return (int)(x - b->uart); }

/* The receiver's next event: the next sample of its frame at edge + floor(BRR (2i + 1) / 2), or IDLE, once the line has
 * stayed high for the length of the last frame after that frame's stop sample, or after its rise where later. *SAMPLE
 * says which. */
static uint64_t rx_next(const struct uart *r, int *sample) {
    uint64_t at = NEVER;
    *sample = 0;
    if (r->idle_armed && r->line) {
        uint64_t from = r->high_since > r->received_at ? r->high_since : r->received_at;
        at = add_sat(from, (uint64_t)r->r_bits * r->r_width);
    }
    if (r->framing) {
        uint64_t s = add_sat(r->edge, (uint64_t)r->r_width * (2u * r->r_bit + 1u) / 2u);
        if (s <= at) {
            *sample = 1;
            at = s;
        }
    }
    return at;
}

/* A sample sees the level just before its instant: receivers fire before transmitters. So a fall at a frame's last
 * sample finds the receiver hunting, and starts the next frame. */
static void rx_fire(struct bench_board *b, struct uart *r) {
    int sample;
    uint64_t t = rx_next(r, &sample);
    if (!sample) {
        r->sr |= UART_IDLE;
        r->idle_armed = 0;
        return;
    }
    uint32_t v = (uint32_t)r->line, i = r->r_bit++;
    if (i == 0) {
        if (v) { /* a start sample of 1 ends the frame unreceived */
            r->framing = 0;
            r->hunting = 1;
        } else {
            r->idle_armed = 0;
        }
        return;
    }
    if (i <= 8) {
        r->r_data |= v << (i - 1);
    } else if (i + 1 < r->r_bits) {
        r->r_pe = v != parity8(r->r_data);
    }
    if (i + 1 < r->r_bits) return;
    /* the stop sample: the frame into the FIFO with FE and PE, then the hunt for the next fall */
    r->framing = 0;
    r->hunting = 1;
    r->received_at = t;
    r->idle_armed = 1;
    if (r->rxn == UART_FIFO) {
        r->sr |= UART_OVR;
        return;
    }
    r->rxq[(r->rx_head + r->rxn++) % UART_FIFO] = (uint16_t)(r->r_data | (v ? 0 : UART_FE) | (r->r_pe ? UART_PE : 0));
    b->events[BENCH_BOARD_BYTE(uart_number(b, r))]++;
}

/* A level change of the line that UART N receives, at t: first what its receiver has due there, on the line as it was,
 * then the edge. A fall while it hunts starts a frame, with BRR and CR as they are then. */
void bench_board_uart_line(struct bench_board *b, int n, int level, uint64_t t) {
    struct uart *rx = &b->uart[n];
    int sample;
    while (is_due(rx_next(rx, &sample), t)) rx_fire(b, rx);
    if (level == rx->line) return;
    rx->line = level;
    if (level) {
        rx->high_since = t;
    } else if (rx->hunting) {
        rx->hunting = 0;
        rx->framing = 1;
        rx->edge = t;
        rx->r_width = uart_width(rx->brr);
        rx->r_bits = uart_bits(rx->cr);
        rx->r_bit = rx->r_data = rx->r_pe = 0;
    }
}

/* A frame from the FIFO's head at t: a start bit 0, 8 data bits LSB first, even parity with PCE, a stop bit 1, each
 * BRR cycles, with BRR and CR as they are at its start. */
static void tx_frame(struct bench_board *b, struct uart *x, uint64_t t) {
    uint32_t byte = x->txq[x->tx_head];
    x->tx_head = (x->tx_head + 1u) % UART_FIFO;
    x->txn--;
    x->busy = 1;
    x->bit = 0;
    x->start = t;
    x->width = uart_width(x->brr);
    x->bits = (int)uart_bits(x->cr);
    x->pattern = byte << 1 | (x->cr & UART_PCE ? parity8(byte) << 9 : 0) | 1u << (x->bits - 1);
    bench_board_uart_line(b, uart_number(b, x) ^ 1, 0, t);
}

static uint64_t tx_next(const struct uart *x) {
    return x->busy ? add_sat(x->start, mul_sat((uint64_t)x->bit + 1u, x->width)) : NEVER;
}

/* A bit boundary: the next bit, or the frame's end, where the next frame starts at once if the FIFO holds one; while
 * EN is clear then, the FIFO is dropped. */
static void tx_fire(struct bench_board *b, struct uart *x) {
    uint64_t t = tx_next(x);
    if (++x->bit < x->bits) {
        bench_board_uart_line(b, uart_number(b, x) ^ 1, (int)((x->pattern >> x->bit) & 1u), t);
        return;
    }
    x->busy = 0;
    if (x->txn && (x->cr & UART_EN))
        tx_frame(b, x, t);
    else
        x->txn = 0;
}

static uint64_t uart_next(const struct bench_board *b, const void *self) {
    const struct uart *x = self;
    int sample;
    uint64_t rx = rx_next(x, &sample), tx = tx_next(x);
    (void)b;
    return rx <= tx ? rx : tx;
}

static void uart_fire(struct bench_board *b, void *self) {
    struct uart *x = self;
    int sample;
    if (rx_next(x, &sample) <= tx_next(x))
        rx_fire(b, x);
    else
        tx_fire(b, x);
}

static uint32_t uart_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    struct uart *x = self;
    (void)b, (void)t;
    switch (reg) {
    case 0x00: return x->cr;
    case 0x04: return x->brr;
    case 0x0C: { /* pops the oldest frame, 0 when empty */
        if (!x->rxn) return 0;
        uint32_t v = x->rxq[x->rx_head];
        x->rx_head = (x->rx_head + 1u) % UART_FIFO;
        x->rxn--;
        return v;
    }
    case 0x10: { /* TXE, TC; IDLE and OVR, which the read clears */
        uint32_t sr = (x->txn < UART_FIFO ? 1u : 0u) | (!x->txn && !x->busy ? 2u : 0u) | x->sr;
        x->sr = 0;
        return sr;
    }
    case 0x14: return x->rxn;
    case 0x18: return x->txn;
    default: return 0;
    }
}

static void uart_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct uart *x = self;
    switch (reg) {
    case 0x00: { /* EN rising starts the receiver's hunt; EN falling drops the frame being received, and an idle
                  * line not yet reached */
        uint32_t old = x->cr;
        x->cr = value & 3u;
        if ((value & UART_EN) && !(old & UART_EN))
            x->hunting = 1;
        else if (!(value & UART_EN))
            x->hunting = x->framing = x->idle_armed = 0;
        break;
    }
    case 0x04: x->brr = value; break;
    case 0x08: /* into the FIFO, and an idle transmitter starts the frame now; nothing while EN is clear */
        if (!(x->cr & UART_EN)) break;
        if (x->txn == UART_FIFO) {
            x->sr |= UART_OVR;
            break;
        }
        x->txq[(x->tx_head + x->txn++) % UART_FIFO] = (uint8_t)value;
        if (!x->busy) tx_frame(b, x, t);
        break;
    default: break;
    }
}

const struct peripheral bench_board_uart = {
    .reset = uart_reset, .read = uart_read, .write = uart_write, .next = uart_next, .fire = uart_fire};
