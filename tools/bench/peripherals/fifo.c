/* BenchFifo with READY and without its source, its wires, and an overrun (specs/architecture/bench-peripherals.md,
 * "BenchFifo"). Nothing of it depends on time. */
#include "bench_board_internal.h"

#define FIFO_READY (1u << 4)
#define FIFO_STATUS_READY 0x101u /* NE, level 1 */

static void fifo_reset(void *self) { *(struct fifo *)self = (struct fifo){0}; }

static uint32_t fifo_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    struct fifo *f = self;
    int ready = f->ctrl & FIFO_READY;
    (void)b, (void)t;
    switch (reg) {
    case 0x00: return f->ctrl;
    case 0x04: return f->period;
    case 0x08: return ready ? f->item++ : 0u; /* RX: the next item while READY; the sequence stays while not */
    case 0x0C: return ready ? FIFO_STATUS_READY : 0u;
    default: return 0;
    }
}

static void fifo_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct fifo *f = self;
    (void)b, (void)t;
    if (reg == 0x00) f->ctrl = value & 0x1Fu; /* SRC, IE, DMAEN, WIRE stored; only READY acts */
    else if (reg == 0x04) f->period = value;
    /* TX: no wire; STATUS: OVR never sets */
}

const struct peripheral bench_board_fifo = {.reset = fifo_reset, .read = fifo_read, .write = fifo_write};
