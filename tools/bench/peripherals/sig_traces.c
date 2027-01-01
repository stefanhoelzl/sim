/* The bench board's seeded traces (specs/architecture/bench-board.md, "Tests"): accesses at bench instants to the
 * timers, the converter, the clock block, and the UARTs over the configurations of sigbench's kernels, each read's value from the
 * C model, and the event counts at the end, printed as text; sim's Rust models replay them
 * (crates/sim-model-bench/src/board/tests.rs), and tools/bench/test_sig_traces.py checks that the committed file is
 * this program's output.
 *
 * It includes the board's files, so that it steps the board's events itself, one at a time up to each access's instant,
 * and leaves out the rules the docs keep open:
 * - a CTRL write that changes CKSEL or TRGEN while EN is set: the scripts never make one;
 * - a trigger that restarts a timer at the instant of that timer's own event: a trace that reaches one is dropped, and
 *   the next seed is tried.
 *
 * Output: per trace, `trace <scenario> <seed>`, then `W <cycle> <offset> <value>` and `R <cycle> <offset> <value>` in
 * order (offsets and values in hex, from TIM0's slot, SLOT5), then `E` and the first 16 counts of bench_board_events,
 * up to the UARTs' bytes. */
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

#define SLOT5 0x5000u /* TIM0's slot, from which the traces count their offsets */

enum {
    TIM0 = 0x0000, TIM1 = 0x1000, TIM2 = 0x2000, TIM3 = 0x3000, ADC = 0x4000, CLK = 0x5000, UART0 = 0xA000,
    UART1 = 0xB000, PORTA = 0xC000,
    CTRL = 0x00, PSC = 0x04, ARR = 0x08, CNT = 0x0C, SR = 0x10, EGR = 0x14, CCR = 0x18, CAPT = 0x1C, CAPN = 0x20,
    BURST = 0x24, TABLE = 0x40,
    CR = 0x00, BRR = 0x04, TDR = 0x08, RDR = 0x0C, RXCNT = 0x14, MODE = 0x00, SETCLR = 0x10, IDR = 0x14,
    START = 0x04, DR = 0x08, COUNT = 0x0C, LVL = 0x14,
    SRC = 0x00, DIV = 0x04, CSR = 0x08, ENR = 0x0C,
};

enum { SCENARIOS = 9, TRACES = 8, ACCESSES = 160, LINES = 512, LINE = 64 };
/* A seed holds its scenario's number, so a new scenario comes last. */
static const char *const NAMES[SCENARIOS] = {"periodic", "deadline", "sampling", "chain", "chain-trgen", "clocks",
                                             "registers", "serial", "keys"};

/* A trace in the making: its lines, and whether it reached an open rule. */
static char lines[LINES][LINE];
static int nlines, dropped;
static uint64_t now;
static struct bench_board *board;
static uint64_t rng;

static uint64_t next_random(void) {
    rng ^= rng >> 12;
    rng ^= rng << 25;
    rng ^= rng >> 27;
    return rng * 2685821657736338717ull;
}

static uint32_t below(uint32_t n) { return (uint32_t)(next_random() % n); }

/* Whether the kept event is a timer's update that triggers the next timer at the instant of that timer's own event. */
static int restarts_at_its_event(void) {
    int n = board->next_slot - (int)(SLOT5 / SLOT_SIZE), update;
    if (n < 0 || n >= TIMERS - 1) return 0;
    const struct timer *triggered = &board->timer[n + 1];
    timer_event(board, n, &update);
    return update && (triggered->ctrl & (TIM_EN | TIM_TRGEN)) == (TIM_EN | TIM_TRGEN) && triggered->running &&
           timer_next(board, triggered) == board->next;
}

/* Steps the board's events up to T one at a time; marks the trace dropped where one reaches the second open rule. */
static void step_to(uint64_t t) {
    while (is_due(board->next, t)) {
        if (restarts_at_its_event()) dropped = 1;
        fire_next(board);
    }
}

static void w(uint32_t off, uint32_t value) {
    step_to(now);
    if (bench_board_write(board, SLOT5 + off, now, value) != 0) dropped = 1;
    if (nlines < LINES) snprintf(lines[nlines++], LINE, "W %llu %x %x", (unsigned long long)now, off, value);
}

static void r(uint32_t off) {
    uint32_t value = 0;
    step_to(now);
    if (bench_board_read(board, SLOT5 + off, now, &value) != 0) dropped = 1;
    if (nlines < LINES) snprintf(lines[nlines++], LINE, "R %llu %x %x", (unsigned long long)now, off, value);
}

/* The time to the next access: often 0 or a few cycles, so that accesses meet events at their instants, sometimes
 * long. */
static void later(void) {
    switch (below(8)) {
    case 0: break;
    case 1: case 2: now += below(4); break;
    case 3: case 4: now += below(64); break;
    case 5: case 6: now += below(1000); break;
    default: now += below(20000); break;
    }
}

/* A timer's register, any of them; the CTRL of the scripts' own value or 0, never a change of CKSEL or TRGEN while
 * EN is set. */
static void any_timer_read(uint32_t base) {
    static const uint32_t REGS[] = {CTRL, PSC, ARR, CNT, SR, CCR, CAPT, CAPN, BURST, TABLE, EGR, 0x28};
    r(base + REGS[below(sizeof REGS / sizeof REGS[0])]);
}

static void periodic(void) {
    w(TIM1 + CTRL, 7);
    w(TIM0 + ARR, 20 + below(400));
    w(TIM0 + CCR, 0xFFFFFFFFu);
    w(TIM0 + CTRL, 7);
    for (int k = 0; k < ACCESSES; k++) {
        later();
        switch (below(8)) {
        case 0: w(TIM0 + ARR, 10 + below(600)); break;
        case 1: w(TIM0 + EGR, 1); break;
        case 2: r(TIM1 + CNT); break;
        case 3: r(TIM0 + SR); break;
        case 4: r(CLK + CSR); break;
        default: r(TIM0 + CNT); break;
        }
    }
}

static void deadline(void) {
    w(TIM0 + PSC, 7);
    w(TIM0 + ARR, 50000 + below(10000));
    w(TIM0 + CTRL, 0x11);
    w(TIM3 + CTRL, 0x13);
    for (int k = 0; k < ACCESSES; k++) {
        later();
        uint32_t base = below(2) ? TIM0 : TIM3;
        switch (below(8)) {
        case 0: case 1: {
            uint32_t cnt = 0;
            step_to(now);
            /* the script's own peek, not a line: a read only of the C model */
            bench_board_read(board, SLOT5 + base + CNT, now, &cnt);
            w(base + CCR, below(4) ? cnt + 1 + below(base == TIM0 ? 400 : 4) : cnt - below(3));
            break;
        }
        case 2: r(base + CAPN); break;
        case 3: r(base + CAPT); break;
        case 4: any_timer_read(base); break;
        default: r(base + SR); break;
        }
    }
}

static void sampling(void) {
    uint32_t modes[] = {1, 3, 5, 9, 0xB, 0xD};
    w(ADC + LVL, below(3400000));
    w(TIM0 + ARR, 3000 + below(9000));
    w(TIM0 + CCR, 0xFFFFFFFFu);
    w(TIM0 + CTRL, 1);
    w(ADC + CTRL, modes[below(6)]);
    for (int k = 0; k < ACCESSES; k++) {
        later();
        switch (below(10)) {
        case 0: w(ADC + CTRL, below(3) ? modes[below(6)] : 0); break;
        case 1: w(ADC + START, 1); break;
        case 2: w(ADC + LVL, below(3400000)); break;
        case 3: r(ADC + SR); break;
        case 4: r(ADC + COUNT); break;
        case 5: r(ADC + CTRL + 4 * below(6)); break;
        case 6: w(TIM0 + CTRL, 0); w(TIM0 + CTRL, 1); break;
        default: r(ADC + DR); break;
        }
    }
}

static void chain(int trgen) {
    uint32_t burst = 1 + below(4);
    w(TIM2 + CTRL, trgen ? 0x2D : 0x25);
    w(TIM1 + ARR, 40 + below(80));
    for (uint32_t k = 0; k < 16; k++) w(TIM1 + TABLE + 4 * k, 5 + below(30));
    w(TIM1 + BURST, burst);
    w(TIM1 + CTRL, 0xD);
    w(TIM0 + ARR, 600 + below(1400));
    w(TIM0 + CCR, 0xFFFFFFFFu);
    w(TIM0 + CTRL, 1);
    for (int k = 0; k < ACCESSES; k++) {
        later();
        switch (below(10)) {
        case 0: r(TIM2 + SR); break;
        case 1: case 2: r(TIM2 + CAPN); break;
        case 3: r(TIM1 + SR); break;
        case 4: any_timer_read(TIM1); break;
        case 5: any_timer_read(TIM2); break;
        case 6: r(TIM0 + SR); break;
        default: r(TIM2 + CAPT); break;
        }
    }
}

static void clocks(void) {
    w(TIM0 + ARR, 20 + below(200));
    w(TIM0 + CCR, 0xFFFFFFFFu);
    w(TIM0 + CTRL, 7);
    w(TIM3 + ARR, 200 + below(2000));
    w(TIM3 + CCR, 0xFFFFFFFFu);
    w(TIM3 + CTRL, below(2) ? 7 : 1);
    for (int k = 0; k < ACCESSES; k++) {
        later();
        switch (below(12)) {
        case 0: w(CLK + SRC, below(2)); break;
        case 1: w(CLK + DIV, below(4)); break;
        case 2: case 3: r(CLK + CSR); break;
        case 4: r(TIM0 + SR); break;
        case 5: w(TIM0 + ARR, 20 + below(200)); break;
        case 6: w(CLK + ENR, below(16)); break;
        case 7: r(CLK + 4 * below(4)); break;
        case 8: w(TIM0 + CCR, 1 + below(100)); break;
        case 9: r(TIM3 + SR); break;
        default: r(TIM0 + CNT); break;
        }
    }
}

/* A timer's CTRL that the open rule allows: any while EN is clear; while it is set, EN with the same CKSEL and TRGEN
 * and any CAPSEL, or EN clear with any CKSEL. */
static uint32_t timer_ctrl(int n) {
    uint32_t ctrl = board->timer[n].ctrl;
    if (!(ctrl & TIM_EN)) return below(0x40);
    return below(4) ? below(0x40) & ~TIM_EN : (ctrl & 0xFu) | below(4) << 4;
}

/* Every register of every block, read and written at random, with small values: the rules no kernel's script tries. */
static void registers(void) {
    static const uint32_t TIMERS_[] = {TIM0, TIM1, TIM2, TIM3};
    for (int k = 0; k < ACCESSES; k++) {
        later();
        int n = (int)below(4);
        uint32_t base = TIMERS_[n];
        switch (below(16)) {
        case 0: case 1: w(base + CTRL, timer_ctrl(n)); break;
        case 2: w(base + PSC, below(4)); break;
        case 3: w(base + ARR, 3 + below(300)); break;
        case 4: w(base + CCR, below(320)); break;
        case 5: w(base + EGR, below(2)); break;
        case 6: w(base + BURST, below(4)); break;
        case 7: w(base + TABLE + 4 * below(16), 1 + below(200)); break;
        case 8: w(ADC + 4 * below(6), below(4) ? below(16) : below(3400000)); break;
        case 9: w(CLK + 4 * below(4), below(4)); break;
        case 10: w(CLK + ENR, below(4) ? 0xF : below(16)); break;
        case 11: r(ADC + 4 * below(6)); break;
        case 12: r(CLK + 4 * below(4)); break;
        default: any_timer_read(base); break;
        }
    }
}

/* Both UARTs, joined, at bits of 16 to 100 cycles, some equal: bytes from either, a change of a format or a UART off and
 * on at any instant, and each register read. */
static void serial(void) {
    static const uint32_t BITS[] = {1, 16, 16, 24, 32, 40, 48, 100};
    static const uint32_t REGS[] = {CR, BRR, TDR, RDR, SR, RXCNT, 0x18, 0x1C};
    w(PORTA + MODE, 0xAA);
    for (uint32_t u = UART0; u <= UART1; u += UART1 - UART0) {
        w(u + BRR, BITS[below(8)]);
        w(u + CR, below(2) ? 1 : 3);
    }
    for (int k = 0; k < ACCESSES; k++) {
        later();
        uint32_t u = below(2) ? UART0 : UART1;
        switch (below(16)) {
        case 0: case 1: case 2: case 3: w(u + TDR, below(256)); break;
        case 4: w(u + BRR, BITS[below(8)]); break;
        case 5: w(u + CR, below(4)); break;
        case 6: w(u + CR, below(2) ? 1 : 3); break;
        case 7: case 8: case 9: r(u + SR); break;
        case 10: case 11: r(u + RXCNT); break;
        case 12: r(u + REGS[below(8)]); break;
        default: r(u + RDR); break;
        }
    }
}

/* The rows high in SET, a bit each from row 0, by one write; then IDR, 1 to 100 cycles later: in one cycle the models
 * differ, since sim's pins show a write from the next instant on, and no core makes two accesses there. */
static void scan(uint32_t set) {
    w(PORTA + SETCLR, (0xFu & ~set) << 20 | set << 4);
    now += 1 + below(100);
    r(PORTA + IDR);
}

/* K5's list, from play's rise at a random instant, three times, the second time cut by play's fall: IDR with some rows
 * high just before, at, and just after the instant of each scan's entries, then each row alone, so that every key shows
 * between every two entries. */
static void keys(void) {
    w(PORTA + MODE, 0x10005500);
    for (int run = 0; run < 3; run++) {
        uint32_t last = run == 1 ? 1 + below(8) : 8;
        now += 1 + below(1000);
        w(PORTA + SETCLR, 0x4000);
        uint64_t start = now;
        for (uint32_t n = 1; n <= last; n++) {
            uint64_t entries = start + (2 * n - 1) * 80000ull;
            uint32_t set = 1 + below(15);
            now = entries - 2 - below(60);
            w(PORTA + SETCLR, (0xFu & ~set) << 20 | set << 4);
            now = entries - 1 + below(3);
            r(PORTA + IDR);
            for (uint32_t row = 0; row < 4; row++) {
                now += 2 + below(30000);
                scan(1u << row);
            }
        }
        now += 1 + below(30000);
        w(PORTA + SETCLR, 0x40000000);
        now += 1 + below(100);
        r(PORTA + IDR);
    }
}

int main(void) {
    board = bench_board_create();
    if (!board) return 1;
    for (int s = 0; s < SCENARIOS; s++) {
        int made = 0;
        for (uint64_t seed = 1; made < TRACES; seed++) {
            bench_board_reset(board);
            rng = seed * 0x9E3779B97F4A7C15ull + (uint64_t)s;
            nlines = 0;
            dropped = 0;
            now = 0;
            switch (s) {
            case 0: periodic(); break;
            case 1: deadline(); break;
            case 2: sampling(); break;
            case 3: chain(0); break;
            case 4: chain(1); break;
            case 5: clocks(); break;
            case 6: registers(); break;
            case 7: serial(); break;
            default: keys(); break;
            }
            if (dropped || nlines >= LINES) continue;
            printf("trace %s %llu\n", NAMES[s], (unsigned long long)seed);
            for (int k = 0; k < nlines; k++) printf("%s\n", lines[k]);
            printf("E");
            for (int k = 0; k < BENCH_BOARD_BEATS; k++)
                printf(" %llu", (unsigned long long)bench_board_events(board, k));
            printf("\n");
            made++;
        }
    }
    free(board);
    return 0;
}
