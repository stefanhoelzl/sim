/* BenchPort (specs/architecture/bench-peripherals.md, "BenchPort"), two instances. Nothing of it depends on time. */
#include "bench_board_internal.h"

static void port_reset(void *self) { *(struct port *)self = (struct port){0}; }

static uint32_t port_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    const struct port *p = self;
    (void)b, (void)t;
    if (reg == 0x00) return p->out;
    if (reg >= 0x08 && reg <= 0x1C) return p->cfg[(reg - 0x08) / 4];
    if (reg == 0x44) return p->burst;
    return 0; /* SETCLR and BURST read 0 */
}

static void port_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct port *p = self;
    (void)b, (void)t;
    if (reg == 0x00) p->out = value & 0xFFFFu;
    else if (reg == 0x04) p->out = (p->out | (value & 0xFFFFu)) & ~(value >> 16) & 0xFFFFu; /* a clear wins */
    else if (reg >= 0x08 && reg <= 0x1C) p->cfg[(reg - 0x08) / 4] = value;
    else if (reg == 0x40) { /* BURST: to CFG0 to CFG3 in turn */
        p->cfg[p->burst] = value;
        p->burst = (p->burst + 1u) & 3u;
    } else if (reg == 0x44) p->burst = value & 3u;
}

const struct peripheral bench_board_port = {.reset = port_reset, .read = port_read, .write = port_write};
