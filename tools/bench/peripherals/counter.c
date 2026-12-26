/* BenchCounter (specs/architecture/bench-peripherals.md, "BenchCounter"), three instances. VALUE, WRAP, and UP are
 * functions of the access's cycle. Its reload is an event only while a channel of BenchDma waits for it. */
#include "bench_board_internal.h"

#define COUNTER_EN 1u

static void counter_reset(void *self) { *(struct counter *)self = (struct counter){0}; }

static int counter_en(const struct counter *c) { return c->ctrl & COUNTER_EN; }

/* The reloads of the counting since its restart up to t: one at each step n = t - restart that is a multiple of
 * RELOAD + 1 above 0. */
static uint64_t counter_reloads(const struct counter *c, uint64_t t) {
    return (t - c->restart) / ((uint64_t)c->reload + 1u);
}

static uint32_t counter_value(const struct counter *c, uint64_t t) {
    if (!counter_en(c)) return c->held;
    uint64_t n = t - c->restart;
    return c->reload - (uint32_t)(n % ((uint64_t)c->reload + 1u));
}

/* A reload since the restart or since the last read of STATUS that returned WRAP set, up to t. */
static int counter_wrapped(const struct counter *c, uint64_t t) {
    return c->wrap || (counter_en(c) && counter_reloads(c, t) > counter_reloads(c, c->wrap_since));
}

/* A restart at t: VALUE is RELOAD, WRAP clear. */
static void counter_restart(struct counter *c, uint64_t t) {
    c->restart = c->wrap_since = c->requested = t;
    c->held = c->reload;
    c->wrap = 0;
}

static uint32_t counter_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    struct counter *c = self;
    (void)b;
    switch (reg) {
    case 0x00: return c->ctrl;
    case 0x04: return c->reload;
    case 0x08: return counter_value(c, t);
    case 0x0C: /* WRAP; the read that returns it set clears it */
        if (!counter_wrapped(c, t)) return 0;
        c->wrap = 0;
        c->wrap_since = t;
        return 1;
    case 0x10: return (uint32_t)t; /* UP, t modulo 2^32 */
    default: return 0;
    }
}

static void counter_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct counter *c = self;
    (void)b;
    if (reg == 0x04) {
        c->reload = value;
        counter_restart(c, t);
    } else if (reg == 0x00) {
        int was = counter_en(c), en = value & COUNTER_EN;
        if (was && !en) { /* holds VALUE and the reloads not yet read */
            c->held = counter_value(c, t);
            c->wrap = counter_wrapped(c, t);
        }
        c->ctrl = value & 3u;
        if (!was && en) counter_restart(c, t);
    }
}

void bench_board_counter_listen(struct bench_board *b, int n) { b->counter[n].requested = b->now; }

uint64_t bench_board_counter_wrap(const struct bench_board *b, int n, uint64_t j) {
    const struct counter *c = &b->counter[n];
    if (!counter_en(c)) return NEVER;
    return add_sat(c->restart, mul_sat(counter_reloads(c, c->requested) + j, (uint64_t)c->reload + 1u));
}

static int counter_index(const struct bench_board *b, const void *self) {
    return (int)((const struct counter *)self - b->counter);
}

static uint64_t counter_next(const struct bench_board *b, const void *self) {
    int n = counter_index(b, self);
    return bench_board_dma_counts(b, n) ? bench_board_counter_wrap(b, n, 1) : NEVER;
}

static void counter_fire(struct bench_board *b, void *self) {
    ((struct counter *)self)->requested = b->now;
    bench_board_dma_wrap(b, counter_index(b, self));
}

const struct peripheral bench_board_counter = {.reset = counter_reset,
                                               .read = counter_read,
                                               .write = counter_write,
                                               .next = counter_next,
                                               .fire = counter_fire};
