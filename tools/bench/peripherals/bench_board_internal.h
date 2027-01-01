/* What the bench board's files share (bench_board.h; specs/architecture/bench-competitors.md, "The competitors'
 * model"): the interface of a peripheral, each peripheral's state, the board's, and the functions by which one
 * peripheral acts on another. A peripheral reads and writes its own state and calls these; none writes another's
 * fields.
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
 * NULL where the peripheral has no event of its own; a write to such a one, and a read of any, moves no next event,
 * since the board asks no `next` again after it. An event's cycle is b->now while it fires. `lines` and `rise` are
 * NULL where the peripheral has no interrupt line. */
struct peripheral {
    void (*reset)(void *self);
    uint32_t (*read)(struct bench_board *b, void *self, uint32_t reg, uint64_t t);
    void (*write)(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t);
    uint64_t (*next)(const struct bench_board *b, const void *self); /* its next event's cycle, or NEVER */
    void (*fire)(struct bench_board *b, void *self);                 /* that event */
    uint32_t (*lines)(const void *self);                             /* its lines' levels, from bit 0 */
    /* past b->now, and no later than the cycle at which a low line of it can rise; NEVER while only an access can
     * raise one */
    uint64_t (*rise)(const struct bench_board *b, const void *self);
};

extern const struct peripheral bench_board_flag, bench_board_counter, bench_board_fifo, bench_board_port,
    bench_board_timer, bench_board_converter, bench_board_clock_block, bench_board_dma,
    bench_board_uart, bench_board_gpio;

/* ------------------------------------------------------------------------------------------ the peripherals' states */

struct flag { /* flag.c */
    uint32_t ctrl, delay, data;
    uint32_t status; /* STATUS's bits set now */
    int armed;       /* while armed, all nine flags are set for every access at set_at or later */
    uint64_t set_at;
};

enum { COUNTERS = 3, FIFOS = 2, FIFO_ITEMS = 8 };

struct counter { /* counter.c */
    uint32_t ctrl, reload;
    uint32_t held;                /* VALUE while EN is clear */
    uint64_t restart, wrap_since; /* the restart; the reloads after wrap_since aren't yet read */
    int wrap;                     /* a reload not yet read, from before EN cleared */
    uint64_t requested;           /* the cycle up to which its reloads were requests, or nobody waited for them */
};

struct fifo { /* fifo.c */
    uint32_t ctrl, period;
    uint32_t item; /* the next item of READY's counting sequence */
    /* the timed side, at reset while READY is set */
    uint32_t flags;                                 /* STATUS's OVR, IDLE, and TXOVR */
    uint32_t held[FIFO_ITEMS], held_head, items;    /* the items to read */
    uint32_t sent[FIFO_ITEMS], sent_head, on_way;   /* the items on their way to the other BenchFifo, */
    uint64_t arrival[FIFO_ITEMS];                   /* and the cycle at which each arrives there */
    uint64_t source_at, idle_at;                    /* the source's next item, and IDLE; NEVER */
    uint32_t source_item;
};

struct port { /* port.c */
    uint32_t out, cfg[6];
    uint32_t burst; /* the register that BURST writes next */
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

enum { CHANNELS = 8 };

struct channel { /* dma.c */
    uint32_t ctrl, src, dst, count, status, next, mark;
    uint32_t block, block_src, block_dst; /* COUNT, SRC, and DST at the block's start */
    uint32_t good;                        /* the block's beats before the one that fails; `block` when none does */
    uint64_t at;                          /* the next beat's cycle, NEVER without a request */
    uint32_t left;                        /* the beats of the request from the next one on */
    int held;                             /* a further wrap */
    int waiting;                          /* at a descriptor that isn't the channel's */
    uint32_t descriptor, number;          /* the block's, and the blocks ended since the start */
};

struct dma_2d { /* dma_2d.c */
    uint32_t ctrl, status, area, color, alpha;
    uint32_t base[3], skip[3]; /* of the foreground, the background, and the output */
    uint32_t pixel, good;      /* the next pixel, and the operation's pixels before the one that fails */
    uint64_t at;               /* the next pixel's cycle, NEVER while START is 0 */
};

struct dma { /* dma.c */
    struct channel channel[CHANNELS];
    uint32_t enabled, scheduled, level; /* a bit per channel: EN; `at` set; waiting for a BenchFifo's level */
    struct dma_2d unit;
};

enum { UARTS = 2, UART_FIFO = 16 };

struct uart { /* uart.c */
    uint32_t cr, brr, sr; /* sr: IDLE and OVR; TXE and TC are states */
    /* the transmitter: the FIFO, and the frame on the line, its bit `bit` from `start`, `bits` of `width` cycles */
    uint8_t txq[UART_FIFO];
    uint32_t tx_head, txn;
    int busy, bit, bits;
    uint64_t start;
    uint32_t width, pattern;
    /* the receiver of the other UART's transmit line, `line`: it waits for a fall (`hunting`), or takes the frame from
     * `edge` on (`framing`), whose format, r_bits of r_width cycles, stays the last frame's until the next one */
    int line, hunting, framing, idle_armed;
    uint64_t high_since, received_at, edge;
    uint32_t r_width, r_bits, r_bit, r_data, r_pe;
    uint16_t rxq[UART_FIFO];
    uint32_t rx_head, rxn;
};

struct gpio { /* gpio.c */
    uint32_t mode;
    uint32_t driven; /* the rows' and play's pins that SETCLR left high */
    uint64_t start;  /* play's rise, while it is high */
};

struct bench_board {
    uint64_t rate_cycles, rate_instructions; /* bench_board_rate's */
    uint64_t now;                            /* the cycle of the last access, advance, or event */
    uint64_t next;                           /* the earliest event's cycle, NEVER when none, */
    int next_slot;                           /* and the slot whose event it is */
    int changed;                             /* an event or a write since `lines` and `rise` were found: */
    uint32_t lines;                          /* the lines' levels, */
    uint64_t rise;                           /* and the cycle up to which no low one rises */
    bench_board_bus bus;                     /* bench_board_connect's */
    bench_board_reach reach;
    void *host;
    uint64_t events[BENCH_BOARD_KINDS];      /* a peripheral counts its own events here; but BENCH_BOARD_BEATS, */
                                             /* which bench_board_events adds up from the channels' */
    struct flag flag;
    struct counter counter[COUNTERS];
    struct fifo fifo[FIFOS];
    struct port port[2];
    struct timer timer[TIMERS];
    struct converter converter;
    struct clock_block clock_block;
    struct dma dma;
    struct uart uart[UARTS];
    struct gpio gpio;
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

/* The line that UART N receives is at LEVEL from t on. */
void bench_board_uart_line(struct bench_board *b, int n, int level, uint64_t t);

/* BenchCounter N's reload: a request to every channel that waits for its wraps. */
void bench_board_dma_wrap(struct bench_board *b, int n);
/* Whether a channel waits for BenchCounter N's wraps. */
int bench_board_dma_counts(const struct bench_board *b, int n);
/* The levels of the BenchFifos at the end of the cycle b->now as requests: whether a channel took one. */
int bench_board_dma_judge(struct bench_board *b);
/* Whether a beat of a channel, as the channels are, can write the register at OFFSET of the window. */
int bench_board_dma_writes(const struct bench_board *b, uint32_t offset);
/* A channel waits for BenchCounter N's wraps from now on. */
void bench_board_counter_listen(struct bench_board *b, int n);
/* The cycle of the J-th wrap still to come, J from 1, of BenchCounter N, which a channel waits for; NEVER while the
 * counter is off. */
uint64_t bench_board_counter_wrap(const struct bench_board *b, int n, uint64_t j);
/* The items BenchFifo N holds, and the free places of its TX. */
static inline uint32_t bench_board_fifo_items(const struct bench_board *b, int n) { return b->fifo[n].items; }
static inline uint32_t bench_board_fifo_places(const struct bench_board *b, int n) {
    return FIFO_ITEMS - b->fifo[n].on_way;
}
/* Whether BenchFifo N makes requests: DMAEN, and READY clear. */
int bench_board_fifo_requests(const struct bench_board *b, int n);
/* No later than the M-th arrival after b->now, M from 1, at BenchFifo N; NEVER while only an access can bring it. */
uint64_t bench_board_fifo_arrival(const struct bench_board *b, int n, uint64_t m);
/* No later than the M-th place that comes free after b->now in BenchFifo N's TX, where a beat sends from FIRST on. */
uint64_t bench_board_fifo_departure(const struct bench_board *b, int n, uint64_t m, uint64_t first);

/* The 2D unit, part of BenchDma's slot. */
void bench_board_2d_reset(struct dma_2d *u);
uint32_t bench_board_2d_read(const struct dma_2d *u, uint32_t reg);
void bench_board_2d_write(struct bench_board *b, struct dma_2d *u, uint32_t reg, uint32_t value);
void bench_board_2d_pixel(struct bench_board *b, struct dma_2d *u); /* its event, at b->now */
int bench_board_2d_line(const struct dma_2d *u);
uint64_t bench_board_2d_rise(const struct dma_2d *u);

/* ------------------------------------------------------------------------------- the accesses of a master, at b->now
 * */

/* A unit of SIZE bytes, 1, 2, or 4, at ADDRESS, a multiple of SIZE: into *VALUE, extended with zeros, or from VALUE. An
 * address in the window is a register, accessed as a word, where a multiple of 4. 0, or 1 where it is refused. */
int bench_board_master_read(struct bench_board *b, uint32_t address, uint32_t size, uint32_t *value);
int bench_board_master_write(struct bench_board *b, uint32_t address, uint32_t size, uint32_t value);
/* A run of COUNT units of SIZE bytes from ADDRESS, one after the other, or all at ADDRESS where STAYS is set. */
struct run {
    uint32_t address, size, count;
    int stays, write;
    int memory; /* an address in the window is refused */
};
/* How many of the run's units come before the first that isn't aligned or routed, asked without an access. */
uint32_t bench_board_master_reach(const struct bench_board *b, const struct run *run);

#endif
