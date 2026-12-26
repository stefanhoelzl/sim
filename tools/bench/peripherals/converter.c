/* The converter, ADC (specs/architecture/bench-peripherals.md, "The converter"). Its event is a conversion's end. */
#include "bench_board_internal.h"

#define CONV_EN 0x1u
#define CONV_LEVEL 0x8u
#define CONV_EOC 0x1u
#define CONV_HALF 0x2u
#define CONV_FULL 0x4u
#define CONV_OVR 0x100u
#define CONV_CYCLES 3721u

static void converter_reset(void *self) { *(struct converter *)self = (struct converter){0}; }

/* CTRL's MODE: 0 a START write, 1 TIM0's update, 2 back to back. */
static uint32_t converter_mode(uint32_t ctrl) { return (ctrl >> 1) & 3u; }

/* The input at tau: a 64-entry table in uV, 50 000 j for j < 32 and 50 000 (64 - j) after, one entry per 160 000
 * cycles, linear between, rounded down. */
static int64_t entry(uint64_t j) { return j < 32u ? 50000 * (int64_t)j : 50000 * (int64_t)(64u - j); }

static uint32_t input_uv(uint64_t tau) {
    uint64_t j = (tau / 160000u) % 64u;
    int64_t r = (int64_t)(tau % 160000u), a = entry(j), b = entry((j + 1u) % 64u);
    int64_t num = (b - a) * r, q = num / 160000;
    if (num % 160000 != 0 && num < 0) q--;
    return (uint32_t)(a + q);
}

static uint32_t converter_code(uint32_t uv) {
    uint64_t c = (uint64_t)uv * 4096u / 3300000u;
    return c > 4095u ? 4095u : (uint32_t)c;
}

/* A conversion samples at its start and ends CONV_CYCLES later; a start during one is dropped and sets OVR. The input
 * is timed from TIM0's start in MODE 1, from the EN write otherwise. */
static void converter_start(struct converter *c, uint64_t t) {
    if (c->converting) {
        c->sr |= CONV_OVR;
        return;
    }
    c->converting = 1;
    c->end = t + CONV_CYCLES;
    uint64_t from = converter_mode(c->ctrl) == 1u ? c->tim0_start : c->en_at;
    c->code = converter_code(c->ctrl & CONV_LEVEL ? c->lvl : input_uv(t - from));
}

static uint64_t converter_next(const struct bench_board *b, const void *self) {
    const struct converter *c = self;
    (void)b;
    return c->converting ? c->end : NEVER;
}

/* The conversion's end: its code into the ring (OVR when full), EOC, HALF at 16, FULL at 32; back to back the next
 * starts at once while EN is set. */
static void converter_fire(struct bench_board *b, void *self) {
    struct converter *c = self;
    uint64_t t = c->end;
    c->converting = 0;
    if (c->n == RING) {
        c->sr |= CONV_OVR;
    } else {
        c->ring[(c->head + c->n++) % RING] = (uint16_t)c->code;
        b->events[BENCH_BOARD_CODE]++;
        c->sr |= CONV_EOC | (c->n == 16 ? CONV_HALF : 0) | (c->n == RING ? CONV_FULL : 0);
    }
    if ((c->ctrl & CONV_EN) && converter_mode(c->ctrl) == 2u) converter_start(c, t);
}

static uint32_t converter_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    struct converter *c = self;
    (void)b, (void)t;
    switch (reg) {
    case 0x00: return c->ctrl;
    case 0x08: { /* pops the oldest code, 0 when empty */
        if (!c->n) return 0;
        uint32_t v = c->ring[c->head];
        c->head = (c->head + 1u) % RING;
        c->n--;
        return v;
    }
    case 0x0C: return c->n;
    case 0x10: {
        uint32_t sr = c->sr;
        c->sr = 0;
        return sr;
    }
    case 0x14: return c->lvl;
    default: return 0;
    }
}

/* EN falling lets a conversion in flight end into the ring, and starts no more. */
static void converter_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct converter *c = self;
    (void)b;
    switch (reg) {
    case 0x00: {
        uint32_t old = c->ctrl;
        c->ctrl = value & 0xFu;
        if ((value & CONV_EN) && !(old & CONV_EN)) c->en_at = t;
        if ((value & CONV_EN) && converter_mode(value) == 2u && (!(old & CONV_EN) || converter_mode(old) != 2u))
            converter_start(c, t);
        break;
    }
    case 0x04:
        if ((c->ctrl & CONV_EN) && converter_mode(c->ctrl) == 0u) converter_start(c, t);
        break;
    case 0x14: c->lvl = value; break;
    default: break;
    }
}

void bench_board_converter_trigger(struct bench_board *b, uint64_t t) {
    if ((b->converter.ctrl & CONV_EN) && converter_mode(b->converter.ctrl) == 1u) converter_start(&b->converter, t);
}

void bench_board_converter_origin(struct bench_board *b, uint64_t t) { b->converter.tim0_start = t; }

const struct peripheral bench_board_converter = {.reset = converter_reset,
                                                 .read = converter_read,
                                                 .write = converter_write,
                                                 .next = converter_next,
                                                 .fire = converter_fire};
