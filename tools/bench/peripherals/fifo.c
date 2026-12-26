/* BenchFifo (specs/architecture/bench-peripherals.md, "BenchFifo"), two instances at the two ends of one wire. With
 * READY it is a counting sequence without time; without, items come from its source or over the wire.
 *
 * Its events are what comes to it: an item of its source, an item that the other end sent, which leaves that end's TX
 * at the same instant, and its idle event. An arrival comes before an idle event of its instant, and moves it. */
#include "bench_board_internal.h"

#define FIFO_SRC (1u << 0)
#define FIFO_IE (1u << 1)
#define FIFO_DMAEN (1u << 2)
#define FIFO_WIRE (1u << 3)
#define FIFO_READY (1u << 4)
#define FIFO_STATUS_READY 0x101u /* NE, level 1 */
#define FIFO_OVR (1u << 1)
#define FIFO_IDLE (1u << 2)
#define FIFO_TXOVR (1u << 3)
#define FIFO_FLAGS (FIFO_OVR | FIFO_IDLE | FIFO_TXOVR)

static const struct fifo FIFO_AT_RESET = {.source_at = NEVER, .idle_at = NEVER};

static void fifo_reset(void *self) { *(struct fifo *)self = FIFO_AT_RESET; }

/* A write that sets READY: the timed side at reset, CTRL, PERIOD, and the sequence kept. */
static void fifo_reset_timed(struct fifo *f) {
    struct fifo kept = FIFO_AT_RESET;
    kept.ctrl = f->ctrl;
    kept.period = f->period;
    kept.item = f->item;
    *f = kept;
}

static int fifo_index(const struct bench_board *b, const void *self) {
    return (int)((const struct fifo *)self - b->fifo);
}

static uint64_t fifo_period(const struct fifo *f) { return f->period ? f->period : 1u; }

static int fifo_sourced(uint32_t ctrl) { return (ctrl & (FIFO_SRC | FIFO_WIRE | FIFO_READY)) == FIFO_SRC; }
static int fifo_wired(uint32_t ctrl) { return (ctrl & (FIFO_WIRE | FIFO_READY)) == FIFO_WIRE; }

/* ------------------------------------------------------------------------------------------------------ the events */

/* The cycle at which the oldest item on its way to F's end, from FROM, arrives. */
static uint64_t fifo_wire_at(const struct fifo *from) { return from->on_way ? from->arrival[from->sent_head] : NEVER; }

static uint64_t fifo_next(const struct bench_board *b, const void *self) {
    const struct fifo *f = self;
    uint64_t at = fifo_wire_at(&b->fifo[!fifo_index(b, self)]);
    if (f->source_at < at) at = f->source_at;
    return f->idle_at < at ? f->idle_at : at;
}

/* An item at F at t: dropped where 8 are held, and the idle time counts from it. */
static void fifo_arrive(struct fifo *f, uint32_t item, uint64_t t) {
    if (f->items == FIFO_ITEMS) f->flags |= FIFO_OVR;
    else f->held[(f->held_head + f->items++) % FIFO_ITEMS] = item;
    f->idle_at = add_sat(t, 2u * fifo_period(f));
}

static void fifo_fire(struct bench_board *b, void *self) {
    struct fifo *f = self, *other = &b->fifo[!fifo_index(b, self)];
    uint64_t t = b->now;
    if (fifo_wire_at(other) == t) {
        uint32_t item = other->sent[other->sent_head];
        other->sent_head = (other->sent_head + 1u) % FIFO_ITEMS;
        other->on_way--;
        if (fifo_wired(f->ctrl)) fifo_arrive(f, item, t); /* else it is lost here */
    } else if (f->source_at == t) {
        fifo_arrive(f, f->source_item++, t);
        f->source_at = add_sat(t, fifo_period(f));
    } else {
        f->flags |= FIFO_IDLE;
        f->idle_at = NEVER;
        b->events[BENCH_BOARD_IDLES]++;
    }
}

/* ---------------------------------------------------------------------------------------------------- the accesses */

static uint32_t fifo_status(const struct fifo *f) {
    return (f->items ? 1u : 0u) | f->flags | f->items << 8 | f->on_way << 12;
}

static uint32_t fifo_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    struct fifo *f = self;
    int ready = f->ctrl & FIFO_READY;
    (void)b, (void)t;
    switch (reg) {
    case 0x00: return f->ctrl;
    case 0x04: return f->period;
    case 0x08: { /* RX: the next item of the sequence while READY, which stays while not; else the oldest item, or 0 */
        if (ready) return f->item++;
        if (!f->items) return 0;
        uint32_t item = f->held[f->held_head];
        f->held_head = (f->held_head + 1u) % FIFO_ITEMS;
        f->items--;
        return item;
    }
    case 0x0C: return ready ? FIFO_STATUS_READY : fifo_status(f);
    default: return 0;
    }
}

/* TX at t: the item arrives at the other end a PERIOD after t, or after the item before it. */
static void fifo_send(struct fifo *f, uint32_t item, uint64_t t) {
    if (f->on_way == FIFO_ITEMS) {
        f->flags |= FIFO_TXOVR;
        return;
    }
    uint32_t last = (f->sent_head + f->on_way - 1u) % FIFO_ITEMS, k = (f->sent_head + f->on_way) % FIFO_ITEMS;
    f->arrival[k] = add_sat(f->on_way ? f->arrival[last] : t, fifo_period(f));
    f->sent[k] = item;
    f->on_way++;
}

static void fifo_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct fifo *f = self;
    (void)b;
    if (reg == 0x00) {
        int was = fifo_sourced(f->ctrl);
        f->ctrl = value & 0x1Fu;
        if (value & FIFO_READY) fifo_reset_timed(f);
        else if (!fifo_sourced(value)) f->source_at = NEVER;
        else if (!was) { /* a start, its count from 0 */
            f->source_item = 0;
            f->source_at = add_sat(t, fifo_period(f));
        }
    } else if (reg == 0x04) {
        f->period = value; /* for what starts after it */
    } else if (reg == 0x0C) {
        f->flags &= ~(value & FIFO_FLAGS);
    } else if (reg == 0x10 && !(f->ctrl & FIFO_READY)) {
        fifo_send(f, value, t);
    }
}

/* ------------------------------------------------------------------------------------- the requests and their bound */

int bench_board_fifo_requests(const struct bench_board *b, int n) {
    return (b->fifo[n].ctrl & (FIFO_DMAEN | FIFO_READY)) == FIFO_DMAEN;
}

/* The M-th item on its way from F, or a PERIOD for each past the last of them, or past FIRST where none is. */
static uint64_t fifo_mth(const struct fifo *f, uint64_t m, uint64_t first) {
    if (m <= f->on_way) return f->arrival[(f->sent_head + (uint32_t)m - 1u) % FIFO_ITEMS];
    uint64_t last = f->on_way ? f->arrival[(f->sent_head + f->on_way - 1u) % FIFO_ITEMS] : first;
    return add_sat(last, mul_sat(m - f->on_way, fifo_period(f)));
}

uint64_t bench_board_fifo_arrival(const struct bench_board *b, int n, uint64_t m) {
    static const uint32_t TX[FIFOS] = {0x2010, 0xC010};
    const struct fifo *f = &b->fifo[n], *other = &b->fifo[!n];
    if (!fifo_wired(f->ctrl))
        return f->source_at == NEVER ? NEVER : add_sat(f->source_at, mul_sat(m - 1u, fifo_period(f)));
    if (m > other->on_way && ((other->ctrl & FIFO_READY) || !bench_board_dma_writes(b, TX[!n]))) return NEVER;
    return fifo_mth(other, m, b->now + 1u);
}

uint64_t bench_board_fifo_departure(const struct bench_board *b, int n, uint64_t m, uint64_t first) {
    return fifo_mth(&b->fifo[n], m, first);
}

/* ------------------------------------------------------------------------------------------------ the idle event's
 * line */

static uint32_t fifo_lines(const void *self) {
    const struct fifo *f = self;
    return (f->flags & FIFO_IDLE) && (f->ctrl & FIFO_IE);
}

/* The idle time that runs, or one after the next arrival, which can end earlier where PERIOD is shorter by then. */
static uint64_t fifo_rise(const struct bench_board *b, const void *self) {
    const struct fifo *f = self;
    if (!(f->ctrl & FIFO_IE) || (f->flags & FIFO_IDLE)) return NEVER;
    uint64_t next = add_sat(bench_board_fifo_arrival(b, fifo_index(b, self), 1), 2u * fifo_period(f));
    return f->idle_at < next ? f->idle_at : next;
}

const struct peripheral bench_board_fifo = {.reset = fifo_reset,
                                            .read = fifo_read,
                                            .write = fifo_write,
                                            .next = fifo_next,
                                            .fire = fifo_fire,
                                            .lines = fifo_lines,
                                            .rise = fifo_rise};
