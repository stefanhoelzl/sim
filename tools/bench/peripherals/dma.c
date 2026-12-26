/* BenchDma's channels (specs/architecture/bench-dma.md, "The channels"); its 2D unit is in dma_2d.c.
 *
 * Its events are the beats, a channel's at `at`, and the unit's pixels; at one instant channel 0's comes first and the
 * unit's last. A block's failing beat is planned at its start (`good`), so the bound on a line's next rise knows an
 * error's instant as it knows a block's end. */
#include "bench_board_internal.h"

#define DMA_EN (1u << 0)
#define DMA_CIRC (1u << 5)
#define DMA_LIST (1u << 6)
#define DMA_SINC (1u << 7)
#define DMA_DINC (1u << 8)
#define DMA_ENABLES 0x1Eu  /* DONEIE, HALFIE, ERRIE, MARKIE: STATUS's flags one bit higher */
#define DMA_CTRL 0xFF7FFu
#define DMA_DONE (1u << 0)
#define DMA_HALF (1u << 1)
#define DMA_ERR (1u << 2)
#define DMA_MARK (1u << 3)
#define DMA_OVR (1u << 4)
#define DMA_BEAT 4u /* cycles */
#define DMA_OWN (1u << 31)
#define DMA_UNIT 0x100u /* the 2D unit's registers */

static uint32_t beat_code(const struct channel *c) { return c->ctrl >> 9 & 3u; }
static uint32_t beat_size(const struct channel *c) { return 1u << beat_code(c); }
static uint32_t dma_request(const struct channel *c) { return c->ctrl >> 12 & 0xFu; } /* REQ */
static uint32_t request_beats(const struct channel *c) { return (c->ctrl >> 16 & 0xFu) + 1u; }
static uint32_t channel_bit(const struct bench_board *b, const struct channel *c) {
    return 1u << (c - b->dma.channel);
}

static void dma_reset(void *self) {
    struct dma *d = self;
    *d = (struct dma){0};
    for (int n = 0; n < CHANNELS; n++) d->channel[n].at = NEVER;
    bench_board_2d_reset(&d->unit);
}

/* ---------------------------------------------------------------------------------------------------- the requests */

/* The next beat a slot from now. */
static void schedule(struct bench_board *b, struct channel *c) {
    c->at = add_sat(b->now, DMA_BEAT);
    b->dma.scheduled |= channel_bit(b, c);
}

/* No beat to come, no wrap held, no level waited for. */
static void halt(struct bench_board *b, struct channel *c) {
    c->at = NEVER;
    c->left = 0;
    c->held = c->waiting = 0;
    b->dma.scheduled &= ~channel_bit(b, c);
    b->dma.level &= ~channel_bit(b, c);
}

/* The channel ends: at its last block, a stop, or an error. */
static void end(struct bench_board *b, struct channel *c) {
    halt(b, c);
    c->ctrl &= ~DMA_EN;
    b->dma.enabled &= ~channel_bit(b, c);
}

static void fail(struct bench_board *b, struct channel *c) {
    c->status |= DMA_ERR;
    end(b, c);
}

/* A request at now: its beats, or fewer where the block ends. By software one request is the block. */
static void take(struct bench_board *b, struct channel *c) {
    uint32_t beats = dma_request(c) ? request_beats(c) : c->count;
    c->left = beats < c->count ? beats : c->count;
    b->dma.level &= ~channel_bit(b, c);
    schedule(b, c);
}

/* After a start, a load, or a request's last beat: the next request, which a held wrap is, and which a level becomes
 * at the cycle's end (bench_board_dma_judge). */
static void await_request(struct bench_board *b, struct channel *c) {
    uint32_t request = dma_request(c);
    if (!request || c->held) {
        c->held = 0;
        take(b, c);
    } else if (request <= 4) {
        b->dma.level |= channel_bit(b, c);
    }
}

/* Whether the level the channel waits for is high: an item held, or a free place to send. */
static int level_high(const struct bench_board *b, const struct channel *c) {
    int request = (int)dma_request(c), n = (request - 1) % 2;
    if (!bench_board_fifo_requests(b, n)) return 0;
    return (request <= 2 ? bench_board_fifo_items(b, n) : bench_board_fifo_places(b, n)) > 0;
}

int bench_board_dma_judge(struct bench_board *b) {
    int taken = 0;
    for (int n = 0; n < CHANNELS; n++) {
        if (!(b->dma.level >> n & 1u) || !level_high(b, &b->dma.channel[n])) continue;
        take(b, &b->dma.channel[n]);
        taken = 1;
    }
    return taken;
}

static int waits_for(const struct bench_board *b, int channel, int counter) {
    return (b->dma.enabled >> channel & 1u) && dma_request(&b->dma.channel[channel]) == 5u + (uint32_t)counter;
}

int bench_board_dma_counts(const struct bench_board *b, int n) {
    if (!b->dma.enabled) return 0;
    for (int k = 0; k < CHANNELS; k++)
        if (waits_for(b, k, n)) return 1;
    return 0;
}

/* A busy channel, or one that waits at a descriptor, holds one wrap and loses a further one. */
void bench_board_dma_wrap(struct bench_board *b, int n) {
    for (int k = 0; k < CHANNELS; k++) {
        struct channel *c = &b->dma.channel[k];
        if (!waits_for(b, k, n)) continue;
        if (c->at == NEVER && !c->waiting) take(b, c);
        else if (c->held) c->status |= DMA_OVR;
        else c->held = 1;
    }
}

/* ------------------------------------------------------------------------------------------------ blocks and lists */

/* The block in SRC, DST, and COUNT at now: refused where no beat would show what is wrong, else planned. */
static void start_block(struct bench_board *b, struct channel *c) {
    if (!c->count || beat_code(c) == 3u || dma_request(c) > 7u) {
        fail(b, c);
        return;
    }
    struct run from = {c->src, beat_size(c), c->count, !(c->ctrl & DMA_SINC), 0, 0};
    struct run to = {c->dst, beat_size(c), c->count, !(c->ctrl & DMA_DINC), 1, 0};
    uint32_t read = bench_board_master_reach(b, &from), written = bench_board_master_reach(b, &to);
    c->block = c->count;
    c->block_src = c->src;
    c->block_dst = c->dst;
    c->good = read < written ? read : written;
    await_request(b, c);
}

/* The descriptor at NEXT, at now: its block, or a wait where it isn't the channel's. */
static void load(struct bench_board *b, struct channel *c) {
    uint32_t words[5];
    struct run all = {c->next, 4, 5, 0, 0, 1}, status = {c->next + 16u, 4, 1, 1, 1, 1};
    int refused = !c->next || bench_board_master_reach(b, &all) < 5 || !bench_board_master_reach(b, &status);
    for (uint32_t k = 0; k < 5 && !refused; k++) refused = bench_board_master_read(b, c->next + 4u * k, 4, &words[k]);
    if (refused) {
        fail(b, c);
        return;
    }
    c->waiting = !(words[4] & DMA_OWN);
    if (c->waiting) return;
    c->descriptor = c->next;
    c->src = words[0];
    c->dst = words[1];
    c->count = words[2];
    c->next = words[3];
    start_block(b, c);
}

static void done(struct bench_board *b, struct channel *c) {
    c->status |= DMA_DONE;
    b->events[BENCH_BOARD_BLOCKS]++;
}

/* The end of a list's block after its last beat: the status word, DONE, the next descriptor. A status word that its
 * target refuses by its state is an error in place of DONE. */
static void end_listed_block(struct bench_board *b, struct channel *c) {
    int refused = bench_board_master_write(b, c->descriptor + 16u, 4, DMA_DONE | (c->number & 0xFFFFu) << 8);
    c->number++;
    if (refused) {
        fail(b, c);
        return;
    }
    done(b, c);
    if (!c->next) end(b, c);
    else load(b, c);
}

static void end_block(struct bench_board *b, struct channel *c) {
    if (c->ctrl & DMA_LIST) {
        end_listed_block(b, c);
        return;
    }
    done(b, c);
    if (!(c->ctrl & DMA_CIRC)) {
        end(b, c);
        return;
    }
    c->src = c->block_src;
    c->dst = c->block_dst;
    c->count = c->block;
    await_request(b, c);
}

/* A read that the bus refuses moves nothing; a write that it refuses leaves the read's effect. */
static int move_unit(struct bench_board *b, struct channel *c) {
    uint32_t value, size = beat_size(c);
    if (c->block - c->count >= c->good || bench_board_master_read(b, c->src, size, &value)) return 0;
    c->count--;
    if (c->ctrl & DMA_SINC) c->src += size;
    if (bench_board_master_write(b, c->dst, size, value)) return 0;
    if (c->ctrl & DMA_DINC) c->dst += size;
    b->events[BENCH_BOARD_CHANNEL_BEATS(c - b->dma.channel)]++;
    b->events[BENCH_BOARD_BEAT_BYTES] += size;
    return 1;
}

static void beat(struct bench_board *b, struct channel *c) {
    if (!move_unit(b, c)) {
        fail(b, c);
        return;
    }
    c->at = NEVER;
    c->left--;
    b->dma.scheduled &= ~channel_bit(b, c);
    if (c->count == c->block / 2u) {
        c->status |= DMA_HALF;
        b->events[BENCH_BOARD_HALVES]++;
    }
    if (c->mark && c->block - c->count == c->mark) {
        c->status |= DMA_MARK;
        b->events[BENCH_BOARD_MARKS]++;
    }
    if (!c->count) end_block(b, c);
    else if (c->left) schedule(b, c);
    else await_request(b, c);
}

/* ------------------------------------------------------------------------------------------------------ the events */

static uint64_t dma_next(const struct bench_board *b, const void *self) {
    const struct dma *d = self;
    (void)b;
    uint64_t at = d->unit.at;
    if (d->scheduled)
        for (int n = 0; n < CHANNELS; n++)
            if (d->channel[n].at < at) at = d->channel[n].at;
    return at;
}

static void dma_fire(struct bench_board *b, void *self) {
    struct dma *d = self;
    for (int n = 0; n < CHANNELS; n++) {
        if (d->channel[n].at != b->now) continue;
        beat(b, &d->channel[n]);
        return;
    }
    bench_board_2d_pixel(b, &d->unit);
}

/* ---------------------------------------------------------------------------------------------------- the accesses */

/* A write of CTRL: a start while EN is 0; while it is 1 the enables, a stop, or another look at the descriptor the
 * channel waits at. */
static void write_ctrl(struct bench_board *b, struct channel *c, uint32_t value) {
    if (c->ctrl & DMA_EN) {
        c->ctrl = (c->ctrl & ~DMA_ENABLES) | (value & DMA_ENABLES);
        if (!(value & DMA_EN)) end(b, c);
        else if (c->waiting) load(b, c);
        return;
    }
    c->ctrl = value & DMA_CTRL;
    if (!(value & DMA_EN)) return;
    b->dma.enabled |= channel_bit(b, c);
    c->number = 0;
    if (dma_request(c) >= 5u && dma_request(c) <= 7u) bench_board_counter_listen(b, (int)dma_request(c) - 5);
    if (value & DMA_LIST) load(b, c);
    else start_block(b, c);
}

static uint32_t dma_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    const struct dma *d = self;
    (void)b, (void)t;
    if (reg >= DMA_UNIT) return bench_board_2d_read(&d->unit, reg - DMA_UNIT);
    const struct channel *c = &d->channel[reg / 0x20u];
    switch (reg % 0x20u) {
    case 0x00: return c->ctrl;
    case 0x04: return c->src;
    case 0x08: return c->dst;
    case 0x0C: return c->count;
    case 0x10: return c->status;
    case 0x14: return c->next;
    case 0x18: return c->mark;
    default: return 0;
    }
}

static void dma_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct dma *d = self;
    (void)t;
    if (reg >= DMA_UNIT) {
        bench_board_2d_write(b, &d->unit, reg - DMA_UNIT, value);
        return;
    }
    struct channel *c = &d->channel[reg / 0x20u];
    uint32_t r = reg % 0x20u;
    if (r == 0x00) write_ctrl(b, c, value);
    else if (r == 0x10) c->status &= ~value;
    else if (c->ctrl & DMA_EN) return;
    else if (r == 0x04) c->src = value;
    else if (r == 0x08) c->dst = value;
    else if (r == 0x0C) c->count = value;
    else if (r == 0x14) c->next = value;
    else if (r == 0x18) c->mark = value;
}

/* ------------------------------------------------------------------------------------ the lines and their next rise */

static int channel_line(const struct channel *c) { return (c->status & (c->ctrl & DMA_ENABLES) >> 1) != 0; }

static uint32_t dma_lines(const void *self) {
    const struct dma *d = self;
    uint32_t lines = (uint32_t)bench_board_2d_line(&d->unit) << CHANNELS;
    for (int n = 0; n < CHANNELS; n++) lines |= (uint32_t)channel_line(&d->channel[n]) << n;
    return lines;
}

/* Whether a beat still to come of the channel, or of a circle's next laps, writes the register at OFFSET. */
static int channel_writes(const struct channel *c, uint32_t offset) {
    int circle = (c->ctrl & (DMA_CIRC | DMA_LIST)) == DMA_CIRC;
    uint32_t first = circle ? c->block_dst : c->dst, beats = circle ? c->block : c->count;
    uint32_t behind = BENCH_BOARD_BASE + offset - first;
    return c->ctrl & DMA_DINC ? behind < (uint64_t)beats * beat_size(c) : !behind;
}

int bench_board_dma_writes(const struct bench_board *b, uint32_t offset) {
    for (int n = 0; n < CHANNELS; n++)
        if ((b->dma.enabled >> n & 1u) && channel_writes(&b->dma.channel[n], offset)) return 1;
    return 0;
}

/* Whether the channel can write a register that moves the bound of others: a pace, a source, or IDLE. */
static int moves_bounds(const struct channel *c) {
    static const uint32_t REGISTERS[] = {0x1000, 0x1004, 0xD000, 0xD004, 0xE000, 0xE004, /* CTRL, RELOAD */
                                         0x2000, 0x2004, 0x200C, 0xC000, 0xC004, 0xC00C}; /* CTRL, PERIOD, STATUS */
    for (unsigned k = 0; k < sizeof REGISTERS / sizeof REGISTERS[0]; k++)
        if (channel_writes(c, REGISTERS[k])) return 1;
    return 0;
}

/* The beats from the next one to the nearest that the host must see, UINT64_MAX where none is: one that sets a flag
 * whose enable is set, while the line is low, and the one that fails; the end of a list's block, whose next descriptor
 * isn't read yet; and each beat that moves another bound. A flag that this block has passed sets in a circle's next
 * lap, or after a list's block. */
static uint64_t beats_to_rise(const struct channel *c) {
    uint64_t left = c->count, nearest = NEVER, moved = c->block - c->count;
    int laps = (c->ctrl & (DMA_CIRC | DMA_LIST)) == DMA_CIRC;
    if (!channel_line(c)) {
        uint64_t half = c->block / 2u, lap = laps ? left : NEVER;
        if (c->ctrl & DMA_DONE << 1) nearest = left;
        if (c->ctrl & DMA_HALF << 1) {
            uint64_t at = left > half ? left - half : add_sat(lap, c->block - half);
            if (at < nearest) nearest = at;
        }
        if ((c->ctrl & DMA_MARK << 1) && c->mark && c->mark <= c->block) {
            uint64_t at = c->mark > moved ? c->mark - moved : add_sat(lap, c->mark);
            if (at < nearest) nearest = at;
        }
        if (c->good < c->block && nearest > c->good - moved)
            nearest = c->ctrl & DMA_ERR << 1 ? c->good - moved + 1u : NEVER;
    }
    if ((c->ctrl & DMA_LIST) && left < nearest) nearest = left;
    return moves_bounds(c) ? 1 : nearest;
}

/* No later than the cycle of the channel's BEATS-th beat from now: 4 cycles a beat from the next one on, and no beat
 * before its request, which a high level becomes at this cycle's end. M beats of them need a request that isn't
 * there. */
static uint64_t beat_no_later(const struct bench_board *b, const struct channel *c, uint64_t beats) {
    uint32_t request = dma_request(c), burst = request_beats(c);
    int n = (int)(request - 1u) % 2, scheduled = c->at != NEVER;
    int high = (b->dma.level & channel_bit(b, c)) && level_high(b, c);
    uint64_t first = scheduled ? c->at : b->now + (high ? DMA_BEAT : 1u);
    uint64_t base = add_sat(first, mul_sat(beats - 1u, DMA_BEAT)), asked;
    if (!request) return base;
    if (request <= 4) {
        if (!scheduled && !bench_board_fifo_requests(b, n)) return NEVER;
        uint64_t there = request <= 2 ? bench_board_fifo_items(b, n) : bench_board_fifo_places(b, n);
        if (scheduled && !there) there = 1;
        if (there >= beats || (burst > 1 && there)) return base; /* a burst's request needs one, and moves several */
        uint64_t m = burst > 1 ? 1u : beats - there;
        asked = request <= 2 ? bench_board_fifo_arrival(b, n, m) : bench_board_fifo_departure(b, n, m, first);
        asked = add_sat(asked, mul_sat(burst > 1 ? beats : 1u, DMA_BEAT));
    } else {
        uint64_t there = c->left + (c->held ? burst : 0u);
        if (there >= beats) return base;
        uint64_t m = beats - there, wraps = (m + burst - 1u) / burst;
        asked = add_sat(bench_board_counter_wrap(b, (int)request - 5, wraps), (m - (wraps - 1u) * burst) * DMA_BEAT);
    }
    return asked > base ? asked : base;
}

static uint64_t dma_rise(const struct bench_board *b, const void *self) {
    const struct dma *d = self;
    uint64_t rise = bench_board_2d_rise(&d->unit);
    if (!d->enabled) return rise;
    for (int n = 0; n < CHANNELS; n++) {
        const struct channel *c = &d->channel[n];
        if (!(d->enabled >> n & 1u) || c->waiting) continue; /* waiting: only a write goes on */
        uint64_t beats = beats_to_rise(c);
        uint64_t at = beats == NEVER ? NEVER : beat_no_later(b, c, beats);
        if (at < rise) rise = at;
    }
    return rise;
}

const struct peripheral bench_board_dma = {.reset = dma_reset,
                                           .read = dma_read,
                                           .write = dma_write,
                                           .next = dma_next,
                                           .fire = dma_fire,
                                           .lines = dma_lines,
                                           .rise = dma_rise};
