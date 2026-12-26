/* The bound on the next rise of a line (specs/architecture/bench-competitors.md, "The bound on a line's rise"), over
 * seeded configurations of up to five channels, lists, the source, the wire, the counters, errors, and the 2D unit,
 * but no refusal by a target's state, which has no planned instant ("Limits"): one board steps every cycle, and a
 * second one goes from bound to bound, as a host's timer does. Every line must rise at the same cycle on both, and
 * every bound must lie past its own cycle. Between them the core clears the flags, writes a PERIOD or a RELOAD, and
 * accesses the BenchFifos and a counter, often in the cycle of a request, on both boards at one cycle; the bound is
 * asked again after each. */
#include "test_cases.h"

enum {
    CYCLES = 1500, CONFIGURATIONS = 6000,
    CTRL = 0x00, SRC = 0x04, DST = 0x08, COUNT = 0x0C, STATUS = 0x10, NEXT = 0x14, MARK = 0x18,
    PERIOD = 0x04, RX = 0x08, FSTATUS = 0x0C, TX = 0x10, RELOAD = 0x04, BURST = 0x40,
};

static uint64_t rng;
static uint32_t below(uint32_t n) {
    rng ^= rng >> 12, rng ^= rng << 25, rng ^= rng >> 27;
    return (uint32_t)((rng * 2685821657736338717ull >> 32) % n);
}
#define PICK(...) (((const uint32_t[]){__VA_ARGS__})[below(sizeof((const uint32_t[]){__VA_ARGS__}) / 4)])

/* The two boards, each with its own memory: [0] steps, [1] jumps. */
static struct bench_board *boards[2];
static uint8_t memories[2][RAM_SIZE];

static void both(uint32_t offset, uint64_t t, uint32_t value) {
    for (int k = 0; k < 2; k++)
        if (bench_board_write(boards[k], offset, t, value)) {
            printf("a write to +0x%x @%llu is refused\n", (unsigned)offset, (unsigned long long)t);
            failures++;
        }
}

static void store(uint32_t address, uint32_t value) {
    for (int k = 0; k < 2; k++) memcpy(memories[k] + address, &value, 4);
}

/* A channel on a request, its flags' enables, its length, and its errors drawn. */
static void channel(uint32_t ch) {
    uint32_t c = DMA + 0x20 * ch, req = PICK(0, 1, 2, 2, 3, 3, 3, 5, 6, 7), advance = 0x480; /* words, SINC */
    uint32_t n = PICK(1, 2, 3, 7, 8, 9, 16, 33, 60, 404), src = 0x400, dst = 0x2000 + 0x800 * ch;
    if (!req && n > 60) n = 20;
    if (req == 1 || req == 2) src = AT((req == 1 ? FIFO : FIFO2) + RX), advance = 0x500; /* DINC */
    if (req == 3 || req == 4) dst = AT((req == 3 ? FIFO : FIFO2) + TX);
    if (req >= 5) dst = AT(PORT + BURST);
    if (below(12) == 0) { /* a beat that sets a pace, or clears BenchFifo 1's flags */
        dst = AT(PICK(FIFO + PERIOD, FIFO2 + PERIOD, CTR + RELOAD, FIFO2 + FSTATUS));
        src = 0x7F0, advance = 0x400;
    }
    if (below(7) == 0 && (advance & 0x100)) dst = PICK(0xFFF0, 0xFFFF, 0x3002);
    uint32_t ctrl = 1 | PICK(0, 2, 4, 6, 8, 10, 16, 18, 22, 30) | advance | req << 12 | PICK(0, 0, 0, 3) << 16;
    both(c + MARK, 0, PICK(0, 1, 2, n));
    if (below(4) == 0 && n < 40) { /* four descriptors: a ring, or an end; some not the channel's */
        uint32_t first = 0x8000 + 0x100 * ch;
        for (uint32_t k = 0; k < 4; k++) {
            uint32_t a = first + 0x20 * k;
            store(a, src), store(a + 4, dst), store(a + 8, PICK(n, 1, 2));
            store(a + 12, k == 3 && below(2) ? 0 : first + 0x20 * ((k + 1) % 4));
            store(a + 16, k && below(3) == 0 ? 0 : 0x80000000u);
        }
        both(c + NEXT, 0, first);
        both(c + CTRL, 0, ctrl | 0x40);
        return;
    }
    both(c + SRC, 0, src), both(c + DST, 0, dst), both(c + COUNT, 0, n);
    both(c + CTRL, 0, ctrl | PICK(0, 0, 0x20));
}

static void configure(void) {
    static const uint32_t COUNTERS[3] = {CTR, CTR2, CTR3};
    for (int k = 0; k < 2; k++) bench_board_reset(boards[k]);
    memset(memories, 0, sizeof memories);
    store(0x7F0, PICK(1, 3, 10, 64));
    both(FIFO + PERIOD, 0, PICK(1, 3, 4, 5, 10, 64, 100));
    both(FIFO2 + PERIOD, 0, PICK(1, 3, 4, 5, 10, 64, 100));
    both(FIFO2 + CTRL, 0, PICK(8, 1) | PICK(0, 2, 2) | 4);
    both(FIFO + CTRL, 0, PICK(0, 0, 1) | 4);
    for (int k = 0; k < 3; k++) {
        both(COUNTERS[k] + RELOAD, 0, PICK(1, 3, 4, 5, 10, 64, 100) * PICK(1, 5) - 1);
        both(COUNTERS[k] + CTRL, 0, below(8) ? 1 : 0);
    }
    uint32_t started = 0, want = PICK(1, 2, 3, 5);
    for (uint32_t n = 0; n < want;) {
        uint32_t ch = below(8);
        if (started >> ch & 1) continue;
        started |= 1u << ch, n++;
        channel(ch);
    }
    if (below(10) < 3) {
        both(DMA + 0x11C, 0, PICK(0xA000, 0xFFFC, 0xFFF8));
        both(DMA + 0x108, 0, PICK(1, 5) << 16 | PICK(1, 4));
        both(DMA + 0x100, 0, 0x401 | PICK(2, 4, 6));
    }
}

/* The core at the cycle T: a handler that clears every flag, a pace, an item sent, or one read. */
static void core(uint64_t t) {
    switch (below(5)) {
    case 0: both(FIFO + PERIOD, t, PICK(1, 3, 10, 64)); break;
    case 1: both(CTR + RELOAD, t, PICK(3, 9, 63)); break;
    case 2: both(FIFO + TX, t, 1); break;
    case 3:
        for (int k = 0; k < 2; k++) {
            uint32_t v;
            bench_board_read(boards[k], FIFO2 + RX, t, &v);
        }
        break;
    default:
        for (uint32_t ch = 0; ch < 8; ch++) both(DMA + 0x20 * ch + STATUS, t, 0x1F);
        both(DMA + 0x104, t, 3);
        both(FIFO2 + FSTATUS, t, 0xE);
    }
}

/* The core at a BenchFifo or a counter at the cycle T, often the cycle of a request, which it can take back: a read of
 * RX or of the counter's STATUS, an item sent, or DMAEN turned over. */
static uint64_t at_requests;
static void core_at_a_peripheral(uint64_t t) {
    uint32_t fifo = PICK(FIFO, FIFO2), v[2] = {0, 0}, what = below(4);
    at_requests++;
    if (what == 0) both(fifo + TX, t, 1);
    for (int k = 0; k < 2 && what; k++)
        bench_board_read(boards[k], what == 1 ? fifo + RX : what == 2 ? CTR + FSTATUS : fifo + CTRL, t, &v[k]);
    if (what == 3) both(fifo + CTRL, t, v[0] ^ 4);
    if (v[0] != v[1]) {
        printf("the core reads 0x%x and 0x%x @%llu\n", (unsigned)v[0], (unsigned)v[1], (unsigned long long)t);
        failures++;
    }
}

/* One configuration: its rises, compared. */
static uint64_t compare(int configuration) {
    uint64_t rises = 0;
    uint32_t lines = bench_board_lines(boards[0]);
    for (uint64_t t = 1; t <= CYCLES; t++) {
        uint64_t bound = bench_board_next(boards[1]);
        if (bound < t) {
            printf("configuration %d: the bound %llu isn't past %llu\n", configuration, (unsigned long long)bound,
                   (unsigned long long)t - 1);
            failures++;
            return rises;
        }
        bench_board_advance(boards[0], t);
        if (bound == t) bench_board_advance(boards[1], t);
        uint32_t now = bench_board_lines(boards[0]), risen = now & ~lines;
        if (risen & ~bench_board_lines(boards[1])) {
            printf("configuration %d: the lines 0x%x rise at %llu, the bound was %llu\n", configuration,
                   (unsigned)risen, (unsigned long long)t, (unsigned long long)bound);
            failures++;
            return rises;
        }
        rises += risen != 0;
        if (below(50) == 0) core(t);
        if (below(20) == 0) core_at_a_peripheral(t);
        lines = bench_board_lines(boards[0]);
    }
    return rises;
}

/* The bound at the start of a block into an empty TX at PERIOD 64 is DONE's own instant, 4 cycles after each place. */
static void exact_at_the_start(void) {
    static const uint32_t CASES[][2] = {{1, 4}, {8, 32}, {9, 72}, {60, 3336}, {404, 25352}};
    for (size_t k = 0; k < sizeof CASES / sizeof CASES[0]; k++) {
        for (int n = 0; n < 2; n++) bench_board_reset(boards[n]);
        both(FIFO + PERIOD, 0, 64), both(FIFO + CTRL, 0, 4), both(FIFO2 + CTRL, 0, 8);
        both(DMA + DST, 0, AT(FIFO + TX)), both(DMA + COUNT, 0, CASES[k][0]), both(DMA + CTRL, 0, 0x3083);
        uint64_t bound = bench_board_next(boards[1]);
        bench_board_advance(boards[1], bound - 1);
        uint32_t before = bench_board_lines(boards[1]);
        bench_board_advance(boards[1], bound);
        if (bound != CASES[k][1] || before || bench_board_lines(boards[1]) != 1) {
            printf("%u beats: the first bound is %llu, not %u, or DONE isn't there\n", (unsigned)CASES[k][0],
                   (unsigned long long)bound, (unsigned)CASES[k][1]);
            failures++;
        }
    }
}

/* A status word that its target refuses by its state shows only at the block's end, which the host always gets: the
 * error's line rises there, at 8, though no flag's enable but ERR's is set. */
static void a_refused_status(void) {
    static const uint32_t WORDS[5] = {0, 0x100, 2, 0, 0x80000000u};
    for (int k = 0; k < 2; k++) bench_board_reset(boards[k]);
    for (uint32_t k = 0; k < 5; k++) store(REFUSED + 4 * k, WORDS[k]);
    both(DMA + NEXT, 0, REFUSED), both(DMA + CTRL, 0, 0x5C9);
    uint64_t bound = bench_board_next(boards[1]);
    bench_board_advance(boards[1], bound);
    if (bound != 8 || bench_board_lines(boards[1]) != 1) {
        printf("a refused status word: the bound is %llu, not 8, or the line isn't there\n", (unsigned long long)bound);
        failures++;
    }
}

/* An exchange over the wire of N items: how often the host is called until both lines are up. */
static void exchange(uint32_t n) {
    for (int k = 0; k < 2; k++) bench_board_reset(boards[k]);
    both(FIFO + PERIOD, 0, 64), both(FIFO + CTRL, 0, 4), both(FIFO2 + CTRL, 0, 0xC);
    both(DMA + 0x20 + SRC, 0, AT(FIFO2 + RX)), both(DMA + 0x20 + DST, 0, 0x4000), both(DMA + 0x20 + COUNT, 0, n);
    both(DMA + 0x20 + CTRL, 0, 0x2103);
    both(DMA + DST, 0, AT(FIFO + TX)), both(DMA + COUNT, 0, n), both(DMA + CTRL, 0, 0x3083);
    int called = 0;
    while (bench_board_lines(boards[1]) != 3 && called < 100) {
        bench_board_advance(boards[1], bench_board_next(boards[1]));
        called++;
    }
    if (called != 2) {
        printf("an exchange of %u: %d calls of the host, not 2\n", (unsigned)n, called);
        failures++;
    }
}

/* At 7 cycles per 4 instructions the bound is the first instruction whose access sees its cycle: DONE at the cycle 4
 * is seen from the instruction ceil(4 x 4 / 7) = 3 on, at the cycle 5. */
static void at_a_rate(void) {
    struct bench_board *b = bench_board_create();
    if (!b || bench_board_rate(b, 7, 4)) {
        failures++;
        return;
    }
    bench_board_connect(b, test_bus, test_reach, ram);
    bench_board_write(b, DMA + COUNT, 0, 1);
    bench_board_write(b, DMA + CTRL, 0, 0x403);
    uint64_t bound = bench_board_next(b);
    int early = bench_board_advance(b, 2) || bench_board_lines(b), late = bench_board_advance(b, 3);
    if (bound != 3 || early || late || bench_board_lines(b) != 1 || bench_board_next(b) != UINT64_MAX ||
        bench_board_advance(b, 2) != BENCH_BOARD_TIME) {
        printf("a bound at a rate: %llu, not 3, or the line isn't there\n", (unsigned long long)bound);
        failures++;
    }
    free(b);
}

int main(void) {
    for (int k = 0; k < 2; k++) {
        if (!(boards[k] = bench_board_create())) return 1;
        bench_board_connect(boards[k], test_bus, test_reach, memories[k]);
    }
    uint64_t rises = 0;
    for (int k = 0; k < CONFIGURATIONS && !failures; k++) {
        rng = 0x9E3779B97F4A7C15ull * (uint64_t)(k + 1);
        configure();
        rises += compare(k);
        if (failures) break;
        /* the board that jumps moves what is due with its next advance: then both have moved the same */
        bench_board_advance(boards[1], CYCLES);
        if (memcmp(memories[0], memories[1], sizeof memories[0])) {
            printf("configuration %d: the memories differ\n", k);
            failures++;
        }
    }
    if (!failures && (rises < 20000 || at_requests < 100000)) {
        printf("%llu rises and %llu accesses, too few to check the bound\n", (unsigned long long)rises,
               (unsigned long long)at_requests);
        failures++;
    }
    exact_at_the_start();
    a_refused_status();
    exchange(60);
    exchange(404);
    at_a_rate();
    for (int k = 0; k < 2; k++) free(boards[k]);
    return verdict();
}
