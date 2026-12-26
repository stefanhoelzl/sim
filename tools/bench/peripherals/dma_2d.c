/* BenchDma's 2D unit (specs/architecture/bench-dma.md, "BenchDma's 2D unit"): a fill, a copy, a blend, and a blend of
 * a constant color, over memory alone. Its event is a pixel; dma.c fires it after the beats of its instant. */
#include "bench_board_internal.h"

#define UNIT_START 0x1u
#define UNIT_CTRL 0x737u
#define UNIT_ENABLES 0x6u /* DONEIE, ERRIE: STATUS2D's flags one bit higher */
#define UNIT_DONE 0x1u
#define UNIT_ERR 0x2u

enum { FILL, COPY, BLEND, BLEND_CONSTANT };
enum { FOREGROUND, BACKGROUND, OUTPUT, SURFACES };

static uint32_t unit_mode(const struct dma_2d *u) { return u->ctrl >> 4 & 3u; }
static int unit_rgb565(const struct dma_2d *u, int surface) { return u->ctrl >> (8 + surface) & 1u; }
static uint32_t unit_size(const struct dma_2d *u, int surface) { return unit_rgb565(u, surface) ? 2u : 4u; }
static uint32_t unit_width(const struct dma_2d *u) { return u->area >> 16; }
static uint32_t unit_pixels(const struct dma_2d *u) { return unit_width(u) * (u->area & 0xFFFFu); }

/* 2 cycles for each memory access of a pixel. */
static uint32_t unit_pace(const struct dma_2d *u) {
    static const uint32_t PACE[] = {[FILL] = 2, [COPY] = 4, [BLEND] = 6, [BLEND_CONSTANT] = 4};
    return PACE[unit_mode(u)];
}

static int unit_uses(const struct dma_2d *u, int surface) {
    uint32_t mode = unit_mode(u);
    if (surface == FOREGROUND) return mode == COPY || mode == BLEND;
    return surface == OUTPUT || mode >= BLEND;
}

static uint32_t unit_address(const struct dma_2d *u, int surface, uint32_t pixel) {
    uint32_t line = pixel / unit_width(u), column = pixel % unit_width(u);
    return u->base[surface] + (line * (unit_width(u) + u->skip[surface]) + column) * unit_size(u, surface);
}

void bench_board_2d_reset(struct dma_2d *u) { *u = (struct dma_2d){.alpha = 0xFFu, .at = NEVER}; }

/* ------------------------------------------------------------------------------------------------------ the pixels */

struct color {
    uint32_t a, r, g, b; /* 8 bits each */
};

static struct color color_of(uint32_t bits, int rgb565) {
    if (!rgb565) return (struct color){bits >> 24, bits >> 16 & 0xFFu, bits >> 8 & 0xFFu, bits & 0xFFu};
    uint32_t r = bits >> 11 & 0x1Fu, g = bits >> 5 & 0x3Fu, b = bits & 0x1Fu;
    return (struct color){0xFFu, r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2};
}

static uint32_t bits_of(struct color c, int rgb565) {
    if (rgb565) return c.r >> 3 << 11 | c.g >> 2 << 5 | c.b >> 3;
    return c.a << 24 | c.r << 16 | c.g << 8 | c.b;
}

/* F over the opaque background G, F's alpha times ALPHA; every division rounds down. */
static struct color blend(struct color f, struct color g, uint32_t alpha) {
    uint32_t a = f.a * alpha / 255u, rest = 255u - a;
    return (struct color){0xFFu, (f.r * a + g.r * rest) / 255u, (f.g * a + g.g * rest) / 255u,
                          (f.b * a + g.b * rest) / 255u};
}

/* The value of the next pixel, its inputs read: 0, or 1 where the bus refuses one. */
static int unit_value(struct bench_board *b, const struct dma_2d *u, uint32_t *value) {
    uint32_t inputs[2] = {0, 0}, mode = unit_mode(u);
    for (int s = FOREGROUND; s <= BACKGROUND; s++)
        if (unit_uses(u, s) && bench_board_master_read(b, unit_address(u, s, u->pixel), unit_size(u, s), &inputs[s]))
            return 1;
    int out = unit_rgb565(u, OUTPUT);
    struct color f = color_of(inputs[FOREGROUND], unit_rgb565(u, FOREGROUND));
    struct color g = color_of(inputs[BACKGROUND], unit_rgb565(u, BACKGROUND));
    if (mode == BLEND_CONSTANT) f = color_of(0xFF000000u | u->color, 0);
    if (mode == FILL) *value = u->color;
    else if (mode == COPY) *value = unit_rgb565(u, FOREGROUND) == out ? inputs[FOREGROUND] : bits_of(f, out);
    else *value = bits_of(blend(f, g, u->alpha), out);
    return 0;
}

static void unit_end(struct dma_2d *u, uint32_t flag) {
    u->status |= flag;
    u->ctrl &= ~UNIT_START;
    u->at = NEVER;
}

void bench_board_2d_pixel(struct bench_board *b, struct dma_2d *u) {
    uint32_t value, size = unit_size(u, OUTPUT);
    if (u->pixel >= u->good || unit_value(b, u, &value) ||
        bench_board_master_write(b, unit_address(u, OUTPUT, u->pixel), size, value)) {
        unit_end(u, UNIT_ERR);
        return;
    }
    b->events[BENCH_BOARD_PIXELS]++;
    b->events[BENCH_BOARD_PIXEL_BYTES] += size;
    if (++u->pixel == unit_pixels(u)) unit_end(u, UNIT_DONE);
    else u->at = add_sat(b->now, unit_pace(u));
}

/* ------------------------------------------------------------------------------------------------------- the start */

/* The pixels before the first whose address on SURFACE is refused, at most those of the operation. */
static uint32_t unit_reach(const struct bench_board *b, const struct dma_2d *u, int surface) {
    uint32_t pixels = unit_pixels(u), run = u->skip[surface] ? unit_width(u) : pixels;
    for (uint32_t first = 0; first < pixels; first += run) {
        struct run line = {unit_address(u, surface, first), unit_size(u, surface), run, 0, surface == OUTPUT, 1};
        uint32_t good = bench_board_master_reach(b, &line);
        if (good < run) return first + good;
    }
    return pixels;
}

static void unit_start(struct bench_board *b, struct dma_2d *u) {
    int grows = 0; /* an RGB565 input into an ARGB8888 output, which the unit doesn't have */
    for (int s = FOREGROUND; s <= BACKGROUND; s++)
        grows |= unit_uses(u, s) && unit_rgb565(u, s) && !unit_rgb565(u, OUTPUT);
    if (!unit_pixels(u) || grows) {
        unit_end(u, UNIT_ERR);
        return;
    }
    u->pixel = 0;
    u->good = unit_pixels(u);
    for (int s = FOREGROUND; s < SURFACES; s++) {
        uint32_t good = unit_uses(u, s) ? unit_reach(b, u, s) : u->good;
        if (good < u->good) u->good = good;
    }
    u->at = add_sat(b->now, unit_pace(u));
}

/* ---------------------------------------------------------------------------------- the accesses, REG from CTRL2D on
 * */

uint32_t bench_board_2d_read(const struct dma_2d *u, uint32_t reg) {
    switch (reg) {
    case 0x00: return u->ctrl;
    case 0x04: return u->status;
    case 0x08: return u->area;
    case 0x24: return u->color;
    case 0x28: return u->alpha;
    default: break;
    }
    if (reg < 0x0C || reg > 0x20) return 0;
    uint32_t k = (reg - 0x0Cu) / 4u;
    return k % 2u ? u->skip[k / 2u] : u->base[k / 2u];
}

void bench_board_2d_write(struct bench_board *b, struct dma_2d *u, uint32_t reg, uint32_t value) {
    if (reg == 0x04) u->status &= ~value;
    if (reg == 0x04 || (u->ctrl & UNIT_START)) return;
    if (reg == 0x00) {
        u->ctrl = value & UNIT_CTRL;
        if (value & UNIT_START) unit_start(b, u);
    } else if (reg == 0x08) {
        u->area = value;
    } else if (reg == 0x24) {
        u->color = value;
    } else if (reg == 0x28) {
        u->alpha = value & 0xFFu;
    } else if (reg >= 0x0C && reg <= 0x20) {
        uint32_t k = (reg - 0x0Cu) / 4u;
        if (k % 2u) u->skip[k / 2u] = value;
        else u->base[k / 2u] = value;
    }
}

/* -------------------------------------------------------------------------------------------------------- the line */

int bench_board_2d_line(const struct dma_2d *u) { return (u->status & (u->ctrl & UNIT_ENABLES) >> 1) != 0; }

/* The last pixel, or the one that fails: whichever comes, where its enable is set. */
uint64_t bench_board_2d_rise(const struct dma_2d *u) {
    if (u->at == NEVER || bench_board_2d_line(u)) return NEVER;
    int fails = u->good < unit_pixels(u);
    if (!(u->ctrl & (fails ? UNIT_ERR : UNIT_DONE) << 1)) return NEVER;
    uint64_t last = fails ? u->good : unit_pixels(u) - 1u;
    return add_sat(u->at, (last - u->pixel) * unit_pace(u));
}
