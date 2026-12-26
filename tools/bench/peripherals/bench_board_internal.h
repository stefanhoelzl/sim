/* What the bench board's files share (bench_board.h; specs/architecture/bench-board.md, "The competitors' model"): the
 * interface of a peripheral, each peripheral's state, the board's, and the functions by which one peripheral acts on
 * another. A peripheral reads and writes its own state and calls these; none writes another's fields.
 *
 * Every instant here is a bench cycle since reset; bench_board.c alone turns a host's instant into one. A static name
 * is unique across the board's files, since sig_traces.c includes them all in one unit. */
#ifndef BENCH_BOARD_INTERNAL_H
#define BENCH_BOARD_INTERNAL_H

#include <stdint.h>

#include "bench_board.h"

#define NEVER UINT64_MAX /* the instant of no event */

/* Whether the event at AT is due at t: an event that never comes isn't, at the largest instant either. */
static inline int is_due(uint64_t at, uint64_t t) { return at <= t && at != NEVER; }

/* A bench peripheral. SELF is its state in struct bench_board (bench_board.c's table); reg is the register's offset in
 * its slot, a word's; t is the access's bench cycle, up to which the board has fired every event. `next` and `fire` are
 * NULL where the peripheral has no event of its own; a write to such a one moves no other's next event, since the board
 * asks no `next` again after it. */
struct peripheral {
    void (*reset)(void *self);
    uint32_t (*read)(struct bench_board *b, void *self, uint32_t reg, uint64_t t);
    void (*write)(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t);
    uint64_t (*next)(const struct bench_board *b, const void *self); /* its next event's cycle, or NEVER */
    void (*fire)(struct bench_board *b, void *self);                 /* that event */
};

extern const struct peripheral bench_board_flag, bench_board_counter, bench_board_fifo, bench_board_port,
    bench_board_timer, bench_board_converter, bench_board_clock_block;

/* ------------------------------------------------------------------------------------------ the peripherals' states */

struct flag { /* flag.c */
    uint32_t ctrl, delay, data;
    uint32_t status; /* STATUS's bits set now */
    int armed;       /* while armed, all nine flags are set for every access at set_at or later */
    uint64_t set_at;
};

struct counter { /* counter.c */
    uint32_t ctrl, reload;
    uint32_t held;                /* VALUE while EN is clear */
    uint64_t restart, wrap_since; /* the restart; the reloads after wrap_since aren't yet read */
    int wrap;                     /* a reload not yet read, from before EN cleared */
};

struct fifo { /* fifo.c */
    uint32_t ctrl, period;
    uint32_t item; /* the next item of the counting sequence */
};

struct port { /* port.c */
    uint32_t out, cfg[6];
};

enum { TIMERS = 4, TABLE_SIZE = 16, CAPTURES = 32, RING = 32 };

struct timer { /* timer.c */
    uint32_t ctrl, psc, arr, ccr, burst, table[TABLE_SIZE];
    uint32_t arr_next, psc_next; /* written while EN is set: they act at the next update */
    int arr_pending, psc_pending;
    int running;                 /* counting; EN with TRGEN waits for the trigger without counting */
    uint64_t base;               /* the source's count at the period's start */
    uint32_t held;               /* CNT while not counting */
    int matched;                 /* the count reached CCR in this period, or CCR was written at or below it */
    uint32_t sr;
    uint64_t cmpok[4];           /* the instants CMPOK sets at, unfired: at most three source ticks ahead */
    int cmpoks;
    uint32_t cap[CAPTURES], cap_head, caps;
    uint32_t step, updates;      /* the burst: the next TABLE index, the updates since its start */
    int level;                   /* the output */
};

struct converter { /* converter.c */
    uint32_t ctrl, lvl, sr;
    uint16_t ring[RING];
    uint32_t head, n;
    int converting;
    uint64_t end, en_at, tim0_start;
    uint32_t code;
};

struct clock_block { /* clock_block.c */
    uint32_t src, div, sr, enr; /* SRC and DIV as written; sr: SWF and OVR */
    int pending;
    /* the bus clock: its source (0 48 MHz, 1 120 MHz) and divider in use, since the switch at `at`, where its count
     * was `count` */
    uint32_t bus_src, bus_div;
    uint64_t at, count;
};

struct bench_board {
    uint64_t rate_cycles, rate_instructions; /* bench_board_rate's */
    uint64_t last;                           /* the previous access's cycle */
    uint64_t next;                           /* the earliest event's cycle, NEVER when none, */
    int next_slot;                           /* and the slot whose event it is */
    uint64_t events[BENCH_BOARD_KINDS];      /* a peripheral counts its own events here */
    struct flag flag;
    struct counter counter;
    struct fifo fifo;
    struct port port[2];
    struct timer timer[TIMERS];
    struct converter converter;
    struct clock_block clock_block;
};

/* ---------------------------------------------------------------------------------------------- the clocks' ratios */

/* The fixed clocks (bench_clocks.c), and the bus clock, which the clock block keeps. */
enum { CK_BENCH, CK_32K, CK_48M, CK_120M, CK_BUS };

/* a x b and a + b, held at NEVER. */
static inline uint64_t mul_sat(uint64_t a, uint64_t b) { return b && a > NEVER / b ? NEVER : a * b; }
static inline uint64_t add_sat(uint64_t a, uint64_t b) { return a > NEVER - b ? NEVER : a + b; }

/* Each clock is an exact ratio P/Q of the bench clock, anchored at reset: its count at t is floor(t P / Q), its k-th
 * tick at ceil(k Q / P). The bench clock, 32.768 kHz, 48 MHz, 120 MHz. */
static const uint64_t RATIO_P[] = {1, 16, 3, 3};
static const uint64_t RATIO_Q[] = {1, 78125, 10, 4};

/* A fixed CLOCK's ticks up to t, here since each poll of a timer's CNT asks it; and the cycle of its K-th tick. */
static inline uint64_t bench_board_ratio_count(int clock, uint64_t t) {
    return mul_sat(t, RATIO_P[clock]) / RATIO_Q[clock];
}
uint64_t bench_board_ratio_time(int clock, uint64_t k);

/* ------------------------------------------------------------------------- what a peripheral does to another, at t */

/* TIMn's update: with EN and TRGEN, a start. */
void bench_board_timer_trigger(struct bench_board *b, int n, uint64_t t);
/* An edge of the previous timer's output: TIMn counting with CAPSEL 2 captures CNT. */
void bench_board_timer_edge(struct bench_board *b, int n, uint64_t t);
/* TIM0's update: with EN in MODE 1, a conversion. */
void bench_board_converter_trigger(struct bench_board *b, uint64_t t);
/* TIM0's start, from which MODE 1 times the input. */
void bench_board_converter_origin(struct bench_board *b, uint64_t t);
/* TIM3's update: a pending SRC or DIV write takes effect. */
void bench_board_clock_switch(struct bench_board *b, uint64_t t);
/* An update of a timer on the bus clock: an overrun while SWF is set. */
void bench_board_clock_overrun(struct bench_board *b);
/* The bus clock's ticks up to t, and the cycle of its K-th tick. */
uint64_t bench_board_bus_count(const struct bench_board *b, uint64_t t);
uint64_t bench_board_bus_time(const struct bench_board *b, uint64_t k);
/* Whether TIMn's register interface is on: ENR's bit n, here since each access to a timer asks it. */
static inline int bench_board_clock_enabled(const struct bench_board *b, int n) {
    return (b->clock_block.enr >> n) & 1u;
}

#endif
