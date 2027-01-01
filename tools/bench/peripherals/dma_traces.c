/* The seeded traces of BenchDma (specs/architecture/bench-board.md, "Tests"): accesses at bench cycles to its channels
 * and its 2D unit, to the BenchFifos and the BenchCounters that pace them, and to the memory they move, with every value
 * from the C model, printed as text. sim's Rust models replay them
 * (crates/sim-model-bench/src/board/tests/dma_traces.rs), and tools/bench/test_dma_traces.py checks that the committed
 * file is this program's output.
 *
 * It includes the board's files, so that it finds the cycles at which a request can rise: three steps in ten go to an
 * item's arrival, a freed place, or a wrap, with one or two accesses that can take the request with them. The board's
 * bus is RAM of its own at SRAM_BASE. The board moves the due beats only when it is told the time, so an access of
 * memory or of the lines first advances it to the access's cycle.
 *
 * A refusal by a target's state is left out: this bus refuses nothing that it routes.
 *
 * Output, per trace: `trace <scenario> <seed>`; `S <address> <word>`, a word of memory before the start, any other 0;
 * then in order, the cycle in decimal and the rest in hex, `W <cycle> <offset> <value>` and `R` of a register, its offset
 * from the window's base, `C <cycle> <address> <word>`, the core's store to memory, and `M`, its read, and
 * `L <cycle> <mask>`, the ten lines; then `E` and the counts of bench_board_events from BENCH_BOARD_BEATS on. */
#include <stdio.h>
#include <string.h>

#include "bench_board.c"
#include "bench_clocks.c"
#include "clock_block.c"
#include "converter.c"
#include "counter.c"
#include "dma.c"
#include "dma_2d.c"
#include "fifo.c"
#include "flag.c"
#include "gpio.c"
#include "port.c"
#include "timer.c"
#include "uart.c"

#define SRAM_BASE 0x20000000u
#define NOWHERE 0x30000000u
#define REGISTER(offset) (BENCH_BOARD_BASE + (offset))

enum {
    PORT_BURST = 0x3040,
    DMA = 0xB000, SRC = 0x04, DST = 0x08, COUNT = 0x0C, STATUS = 0x10, NEXT = 0x14, MARK = 0x18, /* a channel's */
    UNIT = 0xB100, /* CTRL2D */
    PERIOD = 0x04, RX = 0x08, FIFO_STATUS = 0x0C, TX = 0x10, /* a BenchFifo's; CTRL is each one's first */
    RELOAD = 0x04, COUNTER_STATUS = 0x0C,
};
static const uint32_t FIFO_AT[FIFOS] = {0x2000, 0xC000}, COUNTER_AT[COUNTERS] = {0x1000, 0xD000, 0xE000};

/* The memory of a trace: the sources, a target per channel, two descriptors per channel, and the unit's output. */
enum {
    RAM_BYTES = 0xC0000, SOURCES = 0x000, SOURCE_WORDS = 16, TARGETS = 0x400, TARGET_BYTES = 0x40,
    LISTS = 0x800, LIST_BYTES = 0x40, OUTPUT_AT = 0xC00, OUTPUT_BYTES = 0x100,
};
enum { SEEDS = 8, ACCESSES = 120 };

static uint8_t memory[RAM_BYTES];
static struct bench_board *board;
static uint64_t now, rng;
static uint32_t used; /* the channels of the trace, a bit each */

static uint64_t next_random(void) {
    rng ^= rng >> 12;
    rng ^= rng << 25;
    rng ^= rng >> 27;
    return rng * 2685821657736338717ull;
}

static uint32_t below(uint32_t n) { return (uint32_t)((next_random() >> 32) % n); }
static uint32_t word(void) { return (uint32_t)(next_random() >> 32); }
#define ONE_OF(...) ((const uint32_t[]){__VA_ARGS__}[below(sizeof((const uint32_t[]){__VA_ARGS__}) / 4)])

/* -------------------------------------------------------------------------------------------------- the machine's bus */

static uint32_t ram_reach(void *host, uint32_t address, uint32_t size, int write) {
    (void)host, (void)write;
    uint32_t at = address - SRAM_BASE;
    if (at >= RAM_BYTES) return 0;
    return size < RAM_BYTES - at ? size : RAM_BYTES - at;
}

static int ram_bus(void *host, uint32_t address, void *data, uint32_t size, int write) {
    if (ram_reach(host, address, size, write) < size) return 1;
    if (write) memcpy(memory + (address - SRAM_BASE), data, size);
    else memcpy(data, memory + (address - SRAM_BASE), size);
    return 0;
}

/* ------------------------------------------------------------------------------------------ the accesses, a line each */

static void check(int refused) {
    if (!refused) return;
    fprintf(stderr, "dma_traces: the board refused an access at %llu\n", (unsigned long long)now);
    exit(1);
}

static void w(uint32_t offset, uint32_t value) {
    check(bench_board_write(board, offset, now, value));
    printf("W %llu %x %x\n", (unsigned long long)now, (unsigned)offset, (unsigned)value);
}

static void r(uint32_t offset) {
    uint32_t value;
    check(bench_board_read(board, offset, now, &value));
    printf("R %llu %x %x\n", (unsigned long long)now, (unsigned)offset, (unsigned)value);
}

static void m(uint32_t at) {
    uint32_t value;
    check(bench_board_advance(board, now));
    memcpy(&value, memory + at, 4);
    printf("M %llu %x %x\n", (unsigned long long)now, (unsigned)(SRAM_BASE + at), (unsigned)value);
}

static void c(uint32_t at, uint32_t value) {
    check(bench_board_advance(board, now));
    memcpy(memory + at, &value, 4);
    printf("C %llu %x %x\n", (unsigned long long)now, (unsigned)(SRAM_BASE + at), (unsigned)value);
}

static void l(void) {
    check(bench_board_advance(board, now));
    printf("L %llu %x\n", (unsigned long long)now, (unsigned)bench_board_lines(board));
}

/* A word of memory before the start. */
static void s(uint32_t at, uint32_t value) {
    memcpy(memory + at, &value, 4);
    if (value) printf("S %x %x\n", (unsigned)(SRAM_BASE + at), (unsigned)value);
}

/* ------------------------------------------------------------------------------------------- the channels of a trace */

struct setup {
    uint32_t n, request, burst;
    int circle, list;
    uint32_t source, target; /* in place of memory, where not 0 */
    int odd;                 /* any SIZE, each address fixed or advancing whatever it reaches */
};

static uint32_t channel_at(uint32_t n) { return DMA + 0x20u * n; }

/* The two descriptors of a ring, or of a list that ends; the second may wait for the core. */
static void make_list(const struct setup *a, uint32_t from, uint32_t to) {
    uint32_t at = LISTS + LIST_BYTES * a->n;
    for (uint32_t k = 0; k < 2; k++) {
        uint32_t d = at + 0x20u * k, next = below(8) ? SRAM_BASE + at + 0x20u * !k : 0;
        s(d, from);
        s(d + 4, to);
        s(d + 8, 1 + below(5));
        s(d + 12, next);
        s(d + 16, k && below(2) ? 0 : DMA_OWN);
    }
}

/* The CTRL of A, its enables and its size random, and the writes before it; a list's descriptors, too. */
static uint32_t program_ctrl(const struct setup *a, uint32_t *from, uint32_t *to) {
    uint32_t size = below(3), fifo = (a->request - 1) % 2, sinc = DMA_SINC, dinc = DMA_DINC;
    *from = SRAM_BASE + SOURCES + (below(8) << size);
    *to = SRAM_BASE + TARGETS + TARGET_BYTES * a->n;
    if (a->request == 1 || a->request == 2) *from = REGISTER(FIFO_AT[fifo] + RX), sinc = 0;
    if (a->request == 3 || a->request == 4) *to = REGISTER(FIFO_AT[fifo] + TX), dinc = 0;
    if (a->request >= 5 && !below(3)) *to = REGISTER(PORT_BURST), dinc = 0;
    if (a->source) *from = a->source;
    if (a->target) *to = a->target;
    if (a->odd) {
        sinc = below(2) ? DMA_SINC : 0;
        dinc = below(2) ? DMA_DINC : 0;
        if (!below(6)) size = 3;
    }
    return DMA_EN | below(16) << 1 | (a->circle ? DMA_CIRC : 0) | (a->list ? DMA_LIST : 0) | sinc | dinc | size << 9 |
           a->request << 12 | a->burst << 16;
}

static struct { uint32_t offset, value; } starts[CHANNELS][5];

/* A's registers, written by start(); its descriptors are memory before the trace. */
static void prepare(const struct setup *a) {
    uint32_t from, to, q = channel_at(a->n), ctrl = program_ctrl(a, &from, &to);
    used |= 1u << a->n;
    if (a->list) make_list(a, from, to);
    starts[a->n][0].offset = q + SRC, starts[a->n][0].value = from;
    starts[a->n][1].offset = q + DST, starts[a->n][1].value = to;
    starts[a->n][2].offset = q + (a->list ? NEXT : COUNT);
    starts[a->n][2].value = a->list ? SRAM_BASE + LISTS + LIST_BYTES * a->n : 1 + below(12);
    starts[a->n][3].offset = q + MARK, starts[a->n][3].value = below(5);
    starts[a->n][4].offset = q, starts[a->n][4].value = ctrl;
}

static void start_channel(uint32_t n) {
    for (int k = 0; k < 5; k++) w(starts[n][k].offset, starts[n][k].value);
}

static void start(void) {
    for (uint32_t n = 0; n < CHANNELS; n++) {
        if (!(used >> n & 1u)) continue;
        start_channel(n);
        if (below(2)) now += below(30);
    }
}

/* A channel that ended begins again as it began, its list given back to it. */
static void start_again(uint32_t n) {
    if (starts[n][4].value & DMA_LIST)
        for (uint32_t k = 0; k < 2; k++) c(LISTS + LIST_BYTES * n + 0x20 * k + 16, k && below(3) == 0 ? 0 : DMA_OWN);
    start_channel(n);
}

/* A channel of the trace. */
static uint32_t any_channel(void) {
    uint32_t n;
    do n = below(CHANNELS);
    while (!(used >> n & 1u));
    return n;
}

static void stop_or_start(void) {
    uint32_t n = any_channel(), ctrl = board->dma.channel[n].ctrl;
    w(channel_at(n), below(2) ? ctrl & ~DMA_EN : ctrl | DMA_EN);
}

/* ------------------------------------------------------------------------------------- the core in a request's cycle */

static uint32_t any_fifo(void) { return FIFO_AT[below(FIFOS)]; }

/* An access that can take a level's request, or give one. */
static void at_a_fifo(int n) {
    uint32_t f = FIFO_AT[n], ctrl = board->fifo[n].ctrl;
    switch (below(10)) {
    case 0: w(f, ctrl & ~FIFO_DMAEN); break;
    case 1: w(f, ctrl | FIFO_DMAEN); break;
    case 2: w(f, ctrl ^ FIFO_READY); break;
    case 3: r(f + FIFO_STATUS); break;
    case 4: case 5: case 6: r(f + RX); break;
    case 7: case 8: w(f + TX, below(256)); break;
    default: stop_or_start(); break;
    }
}

static void at_a_counter(int n) {
    uint32_t k = COUNTER_AT[n];
    switch (below(6)) {
    case 0: r(k + COUNTER_STATUS); break;
    case 1: w(k, 0); break;
    case 2: w(k, 1); break;
    case 3: w(k + RELOAD, 5 + below(40)); break;
    default: stop_or_start(); break;
    }
}

/* The next cycle after now at which an item comes to the BenchFifo N or a place of it frees, or NEVER. */
static uint64_t fifo_due(int n) {
    const struct fifo *f = &board->fifo[n], *other = &board->fifo[!n];
    uint64_t due[] = {f->source_at, fifo_wire_at(f), fifo_wire_at(other)}, at = NEVER;
    for (int k = 0; k < 3; k++)
        if (due[k] > now && due[k] < at) at = due[k];
    return at;
}

/* The next wrap of the BenchCounter N after now, or NEVER. */
static uint64_t counter_due(int n) {
    const struct counter *k = &board->counter[n];
    if (!counter_en(k)) return NEVER;
    return k->restart + (counter_reloads(k, now) + 1u) * ((uint64_t)k->reload + 1u);
}

static void in_a_request_s_cycle(void) {
    int counter = below(3) == 0, n = (int)below(counter ? COUNTERS : FIFOS);
    check(bench_board_advance(board, now));
    uint64_t at = counter ? counter_due(n) : fifo_due(n);
    if (at != NEVER && at < now + 2000) now = at;
    for (uint32_t k = 1 + below(2); k; k--) {
        if (counter) at_a_counter(n);
        else at_a_fifo(n);
    }
}

/* ------------------------------------------------------------------------------------------------------ the scenarios */

static void later(void) {
    switch (below(6)) {
    case 0: break;
    case 1: case 2: case 3: now += below(5); break;
    case 4: now += below(40); break;
    default: now += below(300); break;
    }
}

/* The next accesses of a trace whose channels run. */
static void act(void) {
    uint32_t n = any_channel(), q = channel_at(n);
    if (below(10) < 3) {
        in_a_request_s_cycle();
        return;
    }
    later();
    check(bench_board_advance(board, now));
    if (!(board->dma.channel[n].ctrl & DMA_EN) && below(3)) {
        r(q + STATUS);
        start_again(n);
        return;
    }
    switch (below(20)) {
    case 0: case 1: case 2: r(q + ONE_OF(0, SRC, DST, COUNT, STATUS, NEXT)); break;
    case 3: case 4: r(q + COUNT); break;
    case 5: case 6: r(q + STATUS); break;
    case 7: case 8: m(TARGETS + TARGET_BYTES * n + 4 * below(8)); break;
    case 9: case 10: l(); break;
    case 11: case 12: w(q + STATUS, below(32)); break;
    case 13: stop_or_start(); break;
    case 14: c(LISTS + LIST_BYTES * n + 0x20 * below(2) + 16, DMA_OWN); w(q, board->dma.channel[n].ctrl | 1); break;
    case 15: w(any_fifo() + TX, below(256)); break;
    case 16: r(any_fifo() + ONE_OF(RX, FIFO_STATUS, FIFO_STATUS)); break;
    case 17: w(any_fifo() + FIFO_STATUS, below(16)); break;
    case 18: w(any_fifo() + PERIOD, ONE_OF(2, 9, 40)); break;
    default: w(q + ONE_OF(SRC, DST, COUNT, MARK), ONE_OF(SRAM_BASE + TARGETS, 1, 3, 7)); break;
    }
}

/* The BenchFifos with their requests, at a pace each, on sources of their own or on the wire, and the counters. */
static void pace(int wire) {
    for (int n = 0; n < FIFOS; n++) {
        w(FIFO_AT[n] + PERIOD, ONE_OF(1, 3, 7, 20, 64));
        w(FIFO_AT[n], FIFO_DMAEN | (wire ? FIFO_WIRE : FIFO_SRC) | (below(2) ? FIFO_IE : 0));
    }
    for (int n = 0; n < COUNTERS; n++) {
        w(COUNTER_AT[n] + RELOAD, ONE_OF(3, 10, 29, 60, 99));
        w(COUNTER_AT[n], 1);
    }
}

static uint32_t burst(void) { return ONE_OF(0, 0, 0, 3, 7); }

static void one(struct setup a) { prepare(&a); }

static void software(void) { one((struct setup){.n = below(8), .circle = !below(3)}); }
static void receives(void) { one((struct setup){.n = below(8), .request = 1 + below(2), .burst = burst()}); }
static void sends(void) { one((struct setup){.n = below(8), .request = 3 + below(2), .burst = burst()}); }
static void wraps(void) { one((struct setup){.n = below(8), .request = 5 + below(3), .burst = ONE_OF(0, 3, 7, 15)}); }

static void circles(void) {
    for (uint32_t n = below(3); n < 8; n += 3)
        one((struct setup){.n = n, .request = below(8), .burst = burst(), .circle = 1});
}

static void lists(void) {
    for (uint32_t n = below(4); n < 8; n += 4)
        one((struct setup){.n = n, .request = below(8), .burst = burst(), .list = 1, .circle = !below(4)});
}

/* Two channels on one request. */
static void shared(void) {
    uint32_t request = 1 + below(7);
    one((struct setup){.n = below(4), .request = request, .burst = burst(), .circle = below(2)});
    one((struct setup){.n = 4 + below(4), .request = request, .burst = burst(), .circle = below(2)});
}

/* A channel sends at one end of the wire and another receives at the other. */
static void over_the_wire(void) {
    uint32_t way = below(2);
    one((struct setup){.n = below(4), .request = 3 + way, .circle = 1});
    one((struct setup){.n = 4 + below(4), .request = 1 + !way, .burst = below(2), .circle = 1});
}

/* A source, or a target, that no beat reaches, or that the block leaves. */
static void errors(void) {
    static const uint32_t OUT[] = {NOWHERE, SRAM_BASE + RAM_BYTES - 8, SRAM_BASE + 1, REGISTER(0xB004),
                                   REGISTER(0xAFFC), REGISTER(0x12000), REGISTER(0x3008), SRAM_BASE - 4};
    struct setup a = {.n = below(4), .request = ONE_OF(0, 1, 5), .list = !below(3), .source = OUT[below(8)]};
    struct setup b = {.n = 4 + below(4), .request = ONE_OF(0, 3, 6), .list = !below(3), .target = OUT[below(8)]};
    one(a);
    one(b);
}

static void all_channels(void) {
    for (uint32_t n = 0; n < 8; n++)
        one((struct setup){.n = n, .request = below(8), .burst = burst(), .circle = below(2), .list = !below(3)});
}

/* Channels between any two registers and memory, fixed or advancing, of any SIZE and any REQ: beats that write the
 * BenchFifos and the counters, too. */
static void odd(void) {
    static const uint32_t FROM[] = {0, 0, 0x3018, 0x300C, 0x2008, 0xC008, 0x200C, 0x1008, 0x1010, 0xD00C};
    static const uint32_t TO[] = {0, 0, 0x3008, 0x3018, 0x3000, 0x3004, 0x3040, 0x2010, 0xC010, 0x2000,
                                  0xC004, 0x1004, 0xE000};
    w(0x3018, word());
    w(0x300C, word());
    for (uint32_t n = below(2); n < 8; n += 2) {
        uint32_t from = FROM[below(10)], to = TO[below(13)];
        one((struct setup){.n = n, .request = below(4) ? below(8) : 8 + below(8), .burst = burst(), .odd = 1,
                           .circle = below(2), .list = !below(3), .source = from ? REGISTER(from) : 0,
                           .target = to ? REGISTER(to) : 0});
    }
}

/* A start at a NEXT where no descriptor can lie, one of the unit with an AREA of 0, a register that a beat may have
 * written; else an access as in the other scenarios. */
static void act_odd(void) {
    uint32_t q = channel_at(any_channel());
    switch (below(8)) {
    case 0:
        w(q, 0);
        w(q + NEXT, ONE_OF(0, SRAM_BASE + LISTS + 2, SRAM_BASE - 16, SRAM_BASE + RAM_BYTES - 8, REGISTER(0x3008)));
        w(q, DMA_LIST | DMA_EN | 1u << 3);
        r(q + STATUS);
        break;
    case 1:
        w(UNIT + 0x08, ONE_OF(0, 3, 3u << 16));
        w(UNIT, 1 | below(4) << 1);
        r(UNIT + 4);
        w(UNIT + 4, below(4));
        break;
    case 2: case 3:
        later();
        r(ONE_OF(0x3000, 0x3008, 0x3018, 0x301C, 0x3044, 0x1008, 0x1010, 0xD008, 0xE00C, 0x2004, 0xC000));
        break;
    default: act(); break;
    }
}

/* The 2D unit's operation, its lines forwards or backwards, beside a channel by software. */
static void unit_operation(void) {
    uint32_t mode = below(4), formats = below(8), pixels = 1 + below(5), lines = 1 + below(4);
    if (below(4)) formats |= 4; /* RGB565 out takes every input */
    uint32_t out = SRAM_BASE + OUTPUT_AT + ONE_OF(0x40, 0x40, 0x40, 0x41);
    if (!below(8)) out = SRAM_BASE + RAM_BYTES - 12;
    w(UNIT + 0x08, pixels << 16 | lines);
    w(UNIT + 0x0C, SRAM_BASE + SOURCES + 4 * below(8));
    w(UNIT + 0x10, below(5) - 2u);
    w(UNIT + 0x14, below(2) ? out : SRAM_BASE + SOURCES + 4 * below(8));
    w(UNIT + 0x18, below(5) - 2u);
    w(UNIT + 0x1C, out);
    w(UNIT + 0x20, below(5) - 2u);
    w(UNIT + 0x24, word());
    w(UNIT + 0x28, ONE_OF(0xFF, 0x80, word()));
    w(UNIT, 1 | below(4) << 1 | mode << 4 | formats << 8);
}

static void act_2d(void) {
    now += below(8);
    switch (below(9)) {
    case 0: r(UNIT); break;
    case 1: r(UNIT + 4); break;
    case 2: l(); break;
    case 3: w(UNIT + 4 * below(11), word() & ~1u); break; /* ignored while an operation runs, but STATUS2D */
    case 4:
        if (board->dma.unit.at != NEVER) r(UNIT + 4 * below(11));
        else unit_operation();
        break;
    default: m(OUTPUT_AT + 4 * below(OUTPUT_BYTES / 4)); break;
    }
}

/* ---------------------------------------------------------------------------------------------------- a trace's parts */

struct scenario {
    const char *name;
    void (*channels)(void);
    int wire;
    void (*act)(void); /* act, or act_2d with the unit's operation before it, or act_odd */
};
static const struct scenario SCENARIOS[] = {
    {"software", software, 0, act},
    {"receives", receives, 0, act},
    {"receives-wired", receives, 1, act},
    {"sends", sends, 1, act},
    {"wraps", wraps, 0, act},
    {"circles", circles, 0, act},
    {"circles-wired", circles, 1, act},
    {"lists", lists, 0, act},
    {"lists-wired", lists, 1, act},
    {"shared", shared, 0, act},
    {"wire", over_the_wire, 1, act},
    {"errors", errors, 0, act},
    {"all", all_channels, 0, act},
    {"all-wired", all_channels, 1, act},
    {"unit", software, 0, act_2d},
    {"odd", odd, 0, act_odd},
};

/* Every word that the trace's channels, or its unit, may have written, and their registers. */
static void read_all(int unit) {
    now += 500;
    for (uint32_t n = 0; n < CHANNELS; n++) {
        if (!(used >> n & 1u)) continue;
        for (uint32_t k = 0; k < TARGET_BYTES; k += 4) m(TARGETS + TARGET_BYTES * n + k);
        for (uint32_t k = 0; k < 2; k++) m(LISTS + LIST_BYTES * n + 0x20 * k + 16);
        for (uint32_t k = 0; k <= NEXT; k += 4) r(channel_at(n) + k);
    }
    for (uint32_t k = 0; unit && k < OUTPUT_BYTES; k += 4) m(OUTPUT_AT + k);
    for (uint32_t k = 8; k; k -= 4) m(RAM_BYTES - k);
    l();
}

static void trace(const struct scenario *a, uint32_t index, uint32_t seed) {
    bench_board_reset(board);
    memset(memory, 0, sizeof memory);
    rng = (seed + 1000ull * index) * 0x9E3779B97F4A7C15ull;
    now = 0;
    used = 0;
    printf("trace %s %u\n", a->name, (unsigned)seed);
    for (uint32_t k = 0; k < SOURCE_WORDS; k++) s(SOURCES + 4 * k, word());
    a->channels();
    pace(a->wire);
    start();
    int unit = a->act == act_2d;
    if (unit) unit_operation();
    for (int k = 0; k < ACCESSES; k++) a->act();
    read_all(unit);
    printf("E");
    for (int k = BENCH_BOARD_BEATS; k < BENCH_BOARD_KINDS; k++)
        printf(" %llu", (unsigned long long)bench_board_events(board, k));
    printf("\n");
}

int main(void) {
    board = bench_board_create();
    if (!board) return 1;
    bench_board_connect(board, ram_bus, ram_reach, NULL);
    for (uint32_t k = 0; k < sizeof SCENARIOS / sizeof SCENARIOS[0]; k++)
        for (uint32_t seed = 1; seed <= SEEDS; seed++) trace(&SCENARIOS[k], k, seed);
    free(board);
    return 0;
}
