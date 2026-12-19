/* The bench peripherals' C model (bench_peripherals.h); its rules are specs/architecture/bench-board.md's "membench's
 * bench peripherals", each at the function that keeps it. The time of an access is t, the count before it. */
#include "bench_peripherals.h"

#include <stdlib.h>

enum { FLAG = 0x1, COUNTER = 0x2, FIFO = 0x3, PORT = 0x4, PORT2 = 0xD }; /* the blocks, offset / 0x1000 */

#define FLAG_BITS 0xFF01u    /* F and the eight AUX flags */
#define DELAY_BITS 0x01FFFFFFu
#define COUNTER_EN 1u
#define FIFO_READY (1u << 4)
#define FIFO_STATUS_READY 0x101u /* NE, level 1 */

struct port {
    uint32_t out, cfg[6];
};

struct bp {
    uint64_t count;
    /* BenchFlag: STATUS's bits set now; while armed, all nine set for every access at set_at or later */
    uint32_t flag_ctrl, flag_delay, flag_data, flag_status;
    int flag_armed;
    uint64_t flag_set_at;
    /* BenchCounter: the restart at `restart`, the reloads after `wrap_since` not yet read, `wrap` those before EN
     * cleared; while EN is clear, VALUE is `held` */
    uint32_t counter_ctrl, counter_reload, counter_held;
    uint64_t counter_restart, counter_wrap_since;
    int counter_wrap;
    /* BenchFifo: `next` the next item of the counting sequence */
    uint32_t fifo_ctrl, fifo_period, fifo_next;
    struct port port[2];
};

struct bp *bp_create_at(uint64_t count) {
    struct bp *bp = calloc(1, sizeof *bp); /* every register 0 */
    if (bp) bp->count = count;
    return bp;
}

struct bp *bp_create(void) { return bp_create_at(0); }

void bp_reset(struct bp *bp) { *bp = (struct bp){0}; }

/* --------------------------------------------------------------------------------------------------- BenchFlag */

/* At t: the nine flags set once t reaches the moment START armed. */
static void flag_at(struct bp *bp, uint64_t t) {
    if (bp->flag_armed && t >= bp->flag_set_at) {
        bp->flag_status |= FLAG_BITS;
        bp->flag_armed = 0;
    }
}

static uint32_t flag_read(struct bp *bp, uint32_t reg) {
    switch (reg) {
    case 0x00: return bp->flag_ctrl;
    case 0x08: return bp->flag_delay;
    case 0x0C: return bp->flag_status;
    case 0x10: return bp->flag_data;
    default: return 0; /* START reads 0 */
    }
}

static void flag_write(struct bp *bp, uint32_t reg, uint32_t value, uint64_t t) {
    switch (reg) {
    case 0x00: bp->flag_ctrl = value & 1u; break;
    case 0x04: /* START: F and AUX clear, and set at t + DELAY, the DELAY of now; a START while pending moves it */
        bp->flag_status &= ~FLAG_BITS;
        bp->flag_armed = 1;
        bp->flag_set_at = t + bp->flag_delay;
        flag_at(bp, t); /* DELAY 0 sets them at the START itself */
        break;
    case 0x08: bp->flag_delay = value & DELAY_BITS; break;
    case 0x0C: bp->flag_status &= ~value; break; /* W1C of the bits set; a pending bit stays pending */
    case 0x10: bp->flag_data = value; break;
    default: break;
    }
}

/* ------------------------------------------------------------------------------------------------ BenchCounter */

static int counter_en(const struct bp *bp) { return bp->counter_ctrl & COUNTER_EN; }

/* The reloads of the counting since its restart up to t: one at each step n = t - restart that is a multiple of
 * RELOAD + 1 above 0. */
static uint64_t counter_reloads(const struct bp *bp, uint64_t t) {
    return (t - bp->counter_restart) / ((uint64_t)bp->counter_reload + 1u);
}

static uint32_t counter_value(const struct bp *bp, uint64_t t) {
    if (!counter_en(bp)) return bp->counter_held;
    uint64_t n = t - bp->counter_restart;
    return bp->counter_reload - (uint32_t)(n % ((uint64_t)bp->counter_reload + 1u));
}

/* A reload since the restart or since the last read of STATUS that returned WRAP set, up to t. */
static int counter_wrapped(const struct bp *bp, uint64_t t) {
    return bp->counter_wrap ||
           (counter_en(bp) && counter_reloads(bp, t) > counter_reloads(bp, bp->counter_wrap_since));
}

/* A restart at t: VALUE is RELOAD, WRAP clear. */
static void counter_restart(struct bp *bp, uint64_t t) {
    bp->counter_restart = bp->counter_wrap_since = t;
    bp->counter_held = bp->counter_reload;
    bp->counter_wrap = 0;
}

static uint32_t counter_read(struct bp *bp, uint32_t reg, uint64_t t) {
    switch (reg) {
    case 0x00: return bp->counter_ctrl;
    case 0x04: return bp->counter_reload;
    case 0x08: return counter_value(bp, t);
    case 0x0C: /* WRAP; the read that returns it set clears it */
        if (!counter_wrapped(bp, t)) return 0;
        bp->counter_wrap = 0;
        bp->counter_wrap_since = t;
        return 1;
    case 0x10: return (uint32_t)t; /* UP, t modulo 2^32 */
    default: return 0;
    }
}

static void counter_write(struct bp *bp, uint32_t reg, uint32_t value, uint64_t t) {
    if (reg == 0x04) {
        bp->counter_reload = value;
        counter_restart(bp, t);
    } else if (reg == 0x00) {
        int was = counter_en(bp), en = value & COUNTER_EN;
        if (was && !en) { /* holds VALUE and the reloads not yet read */
            bp->counter_held = counter_value(bp, t);
            bp->counter_wrap = counter_wrapped(bp, t);
        }
        bp->counter_ctrl = value & 3u;
        if (!was && en) counter_restart(bp, t);
    }
}

/* --------------------------------------------------------------------------------------------------- BenchFifo */

static uint32_t fifo_read(struct bp *bp, uint32_t reg) {
    int ready = bp->fifo_ctrl & FIFO_READY;
    switch (reg) {
    case 0x00: return bp->fifo_ctrl;
    case 0x04: return bp->fifo_period;
    case 0x08: return ready ? bp->fifo_next++ : 0u; /* RX: the next item while READY; the sequence stays while not */
    case 0x0C: return ready ? FIFO_STATUS_READY : 0u;
    default: return 0;
    }
}

static void fifo_write(struct bp *bp, uint32_t reg, uint32_t value) {
    if (reg == 0x00) bp->fifo_ctrl = value & 0x1Fu; /* SRC, IE, DMAEN, WIRE stored; only READY acts */
    else if (reg == 0x04) bp->fifo_period = value;
    /* TX: no wire; STATUS: OVR never sets */
}

/* --------------------------------------------------------------------------------------------------- BenchPort */

static uint32_t port_read(const struct port *p, uint32_t reg) {
    if (reg == 0x00) return p->out;
    if (reg >= 0x08 && reg <= 0x1C) return p->cfg[(reg - 0x08) / 4];
    return 0; /* SETCLR reads 0 */
}

static void port_write(struct port *p, uint32_t reg, uint32_t value) {
    if (reg == 0x00) p->out = value & 0xFFFFu;
    else if (reg == 0x04) p->out = (p->out | (value & 0xFFFFu)) & ~(value >> 16) & 0xFFFFu; /* a clear wins */
    else if (reg >= 0x08 && reg <= 0x1C) p->cfg[(reg - 0x08) / 4] = value;
}

/* ---------------------------------------------------------------------------------------------- the window */

/* The block of OFFSET, or 0 for one outside the five blocks or not a word's. */
static uint32_t block_of(uint32_t offset) {
    if (offset >= BP_SIZE || (offset & 3u)) return 0;
    uint32_t block = offset >> 12;
    return block == FLAG || block == COUNTER || block == FIFO || block == PORT || block == PORT2 ? block : 0;
}

int bp_read(struct bp *bp, uint32_t offset, uint32_t *value) {
    uint32_t block = block_of(offset), reg = offset & 0xFFFu;
    if (!block) return BP_UNMAPPED;
    uint64_t t = bp->count++;
    flag_at(bp, t);
    switch (block) {
    case FLAG: *value = flag_read(bp, reg); break;
    case COUNTER: *value = counter_read(bp, reg, t); break;
    case FIFO: *value = fifo_read(bp, reg); break;
    default: *value = port_read(&bp->port[block == PORT2], reg); break;
    }
    return 0;
}

int bp_write(struct bp *bp, uint32_t offset, uint32_t value) {
    uint32_t block = block_of(offset), reg = offset & 0xFFFu;
    if (!block) return BP_UNMAPPED;
    uint64_t t = bp->count++;
    flag_at(bp, t);
    switch (block) {
    case FLAG: flag_write(bp, reg, value, t); break;
    case COUNTER: counter_write(bp, reg, value, t); break;
    case FIFO: fifo_write(bp, reg, value); break;
    default: port_write(&bp->port[block == PORT2], reg, value); break;
    }
    return 0;
}
