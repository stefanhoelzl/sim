/* The clock block, CLK, and the bus clock (specs/architecture/bench-peripherals.md, "The clock block"). It has no event
 * of its own: a switch happens inside TIM3's update.
 *
 * A debug build (BENCH_BOARD_PRINT_EVENTS defined) prints the board's event counts to stderr at a write to CLK + 0xFFC,
 * which only a debug build of sigbench's mix makes after its window. */
#include "bench_board_internal.h"

#ifdef BENCH_BOARD_PRINT_EVENTS
#include <stdio.h>
#endif

#define CLK_SWF 0x1u
#define CLK_OVR 0x100u
#define CLK_ENR 0xFu

static void clock_block_reset(void *self) { *(struct clock_block *)self = (struct clock_block){.enr = CLK_ENR}; }

/* The bus clock is every (DIV + 1)-th tick of its source, counted from reset: since the switch at `at` it counts the
 * new source's ticks after `at`, on that grid. */
static int bus_source(const struct clock_block *c) { return c->bus_src ? CK_120M : CK_48M; }

uint64_t bench_board_bus_count(const struct bench_board *b, uint64_t t) {
    const struct clock_block *c = &b->clock_block;
    uint64_t d = (uint64_t)c->bus_div + 1u;
    return c->count + bench_board_ratio_count(bus_source(c), t) / d - bench_board_ratio_count(bus_source(c), c->at) / d;
}

uint64_t bench_board_bus_time(const struct bench_board *b, uint64_t k) {
    const struct clock_block *c = &b->clock_block;
    if (k <= c->count) return c->at;
    uint64_t d = (uint64_t)c->bus_div + 1u;
    return bench_board_ratio_time(
        bus_source(c), mul_sat(add_sat(bench_board_ratio_count(bus_source(c), c->at) / d, k - c->count), d));
}

void bench_board_clock_overrun(struct bench_board *b) {
    if (b->clock_block.sr & CLK_SWF) b->clock_block.sr |= CLK_OVR;
}

/* A SRC or DIV write takes effect at TIM3's next update: the bus clock counts the old source's ticks up to it and the
 * new source's after it; SWF, and OVR when SWF was still set. */
void bench_board_clock_switch(struct bench_board *b, uint64_t t) {
    struct clock_block *c = &b->clock_block;
    if (!c->pending) return;
    c->count = bench_board_bus_count(b, t);
    c->at = t;
    c->bus_src = c->src & 1u;
    c->bus_div = c->div;
    c->pending = 0;
    if (c->sr & CLK_SWF) c->sr |= CLK_OVR;
    c->sr |= CLK_SWF;
    b->events[BENCH_BOARD_SWITCH]++;
}

static uint32_t clock_block_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    struct clock_block *c = self;
    (void)b, (void)t;
    switch (reg) {
    case 0x00: return c->src;
    case 0x04: return c->div;
    case 0x08: { /* SWF, the source in use, OVR; the read clears SWF and OVR */
        uint32_t sr = c->sr | c->bus_src << 1;
        c->sr = 0;
        return sr;
    }
    case 0x0C: return c->enr;
    default: return 0;
    }
}

#ifdef BENCH_BOARD_PRINT_EVENTS
static void print_events(const struct bench_board *b, uint64_t t) {
    static const char *const KINDS[BENCH_BOARD_KINDS] = {
        "wrap0", "wrap1", "wrap2", "wrap3", "match0", "match1", "match2", "match3",
        "capture0", "capture1", "capture2", "capture3", "code", "switch", "byte0", "byte1", "beats",
        "beat-bytes", "pixels", "pixel-bytes", "blocks", "halves", "marks", "idles", "beats0", "beats1", "beats2", "beats3", "beats4", "beats5",
        "beats6", "beats7"};
    fprintf(stderr, "bench board events at %llu:", (unsigned long long)t);
    for (int k = 0; k < BENCH_BOARD_KINDS; k++)
        fprintf(stderr, " %s %llu", KINDS[k], (unsigned long long)bench_board_events(b, k));
    fprintf(stderr, "\n");
    fflush(stderr);
}
#endif

static void clock_block_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct clock_block *c = self;
    (void)b, (void)t;
    switch (reg) {
    case 0x00:
        c->src = value;
        c->pending = 1;
        break;
    case 0x04:
        c->div = value;
        c->pending = 1;
        break;
    case 0x0C: c->enr = value & CLK_ENR; break;
#ifdef BENCH_BOARD_PRINT_EVENTS
    case 0xFFC: print_events(b, t); break;
#endif
    default: break;
    }
}

const struct peripheral bench_board_clock_block = {
    .reset = clock_block_reset, .read = clock_block_read, .write = clock_block_write};
