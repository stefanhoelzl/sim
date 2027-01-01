/* The board's cases that belong to no one peripheral (specs/architecture/bench-board.md, "The window's hand-worked
 * cases"): refused accesses, offsets with no register, one clock for every peripheral, accesses at one instant, and
 * bench_board_reset. */
#include "test_cases.h"

enum {
    START = 0x04, DELAY = 0x08, STATUS = 0x0C,         /* BenchFlag's; STATUS BenchCounter's too */
    CTRL = 0x00, RELOAD = 0x04, VALUE = 0x08, UP = 0x10, /* BenchCounter's; CTRL BenchFifo's and a timer's too */
    RX = 0x08, OUT = 0x00,                             /* BenchFifo's, BenchPort's */
    ARR = 0x08, CNT = 0x0C, SR = 0x10, CCR = 0x18,     /* a timer's */
};

int main(void) {
    check("faults and offsets with no register", CASE(
        X(0, 0x12000), X(0, 0x1F000), RE(0, FLAG + 0x14, 0), W(1, FLAG + 0xFFC, 5), RE(2, CTR + UP, 2)));
    /* beyond the table: the slots' end, unaligned offsets, and an empty slot's write, none at a cycle of its own */
    check("the slots' end and unaligned offsets", CASE(
        X(0, 0x12000), Y(0, 0x12000, 1), Y(0, 0x1F004, 1), X(0, 0xFFFFFFFCu), X(0, CTR + UP + 2), RE(0, CTR + UP, 0)));
    /* none refused but outside the peripherals */
    check("offsets with no register", CASE(
        X(0, 0x12000), Y(0, 0x12000, 1), X(0, TIM0 + CNT + 2), Y(0, TIM0 + CCR + 1, 1), X(0, 0xFFFFFFFCu),
        RE(0, TIM0 + 0x28, 0), W(0, TIM0 + 0x28, 5), RE(0, TIM0 + 0x28, 0), RE(0, CLK + 0xFFC, 0),
        W(0, CLK + 0xFFC, 1)));
    /* the slots 18, 19, 21, and 31, the last */
    check("the empty slots", CASE(
        X(0, 0x12000), Y(0, 0x12008, 0x55), X(0, 0x13010), Y(0, 0x13000, 1), X(0, 0x15008), Y(0, 0x15000, 1),
        X(0, 0x1FFFC)));
    check("one clock for every peripheral", CASE(
        W(0, FLAG + DELAY, 2), W(1, FLAG + START, 0), RE(2, PORT + OUT, 0), RE(3, PORT2 + OUT, 0),
        RE(4, FLAG + STATUS, 0xFF01)));
    /* F sets 100 cycles after the START at 10; the counter's 1 005 steps since 200 are 100 reloads and 5 steps */
    check("time that passes without an access", CASE(
        W(0, FLAG + DELAY, 100), W(10, FLAG + START, 0), RE(109, FLAG + STATUS, 0), RE(110, FLAG + STATUS, 0xFF01),
        W(199, CTR + RELOAD, 9), W(200, CTR + CTRL, 1), RE(1205, CTR + VALUE, 4), RE(1205, CTR + STATUS, 1),
        RE(1209, CTR + STATUS, 0), RE(1210, CTR + STATUS, 1), RE(5000, CTR + UP, 5000)));
    /* in their order: DELAY 0's F, the restart, WRAP read once, and the sequence */
    check("two accesses at one instant", CASE(
        W(5, FLAG + START, 0), RE(5, FLAG + STATUS, 0xFF01), W(5, CTR + RELOAD, 2), W(5, CTR + CTRL, 1),
        RE(5, CTR + VALUE, 2), RE(8, CTR + VALUE, 2), RE(8, CTR + STATUS, 1), RE(8, CTR + STATUS, 0),
        RE(8, CTR + UP, 8), RE(8, CTR + UP, 8), W(8, FIFO + CTRL, 0x10), RE(8, FIFO + RX, 0), RE(8, FIFO + RX, 1)));
    /* refused at every peripheral, and nothing changes: the next access is at the last one's cycle */
    check("time backwards", CASE(
        RE(10, CTR + UP, 10), T(9, CTR + UP), T(9, FLAG + STATUS), T(9, FIFO + RX), T(9, PORT + OUT), X(9, 0x12000),
        RE(10, CTR + UP, 10)));
    check("time backwards at a timer", CASE(RE(10, TIM0 + CNT, 0), T(9, TIM0 + CNT)));
    /* the previous access's instant is the board's: refused at any other slot too */
    check("time backwards at another slot", CASE(
        RE(10, CTR + UP, 10), T(9, TIM0 + CNT), T(9, ADC + SR), T(9, CLK + SR), RE(12, TIM0 + CNT, 0), T(11, CTR + UP),
        T(11, PORT2 + OUT), RE(12, CTR + UP, 12)));
    /* bench_board_reset: the state back at reset in place, its time 0 again */
    struct bench_board *b = bench_board_create();
    uint32_t v = 0;
    if (!b || bench_board_write(b, FLAG + START, 0, 0) || bench_board_write(b, PORT + OUT, 1, 5) ||
        bench_board_write(b, FIFO + CTRL, 2, 0x10)) {
        printf("bench_board_reset: set-up failed\n");
        failures++;
    } else {
        bench_board_reset(b);
        uint32_t offsets[] = {FLAG + STATUS, PORT + OUT, FIFO + CTRL, CTR + UP};
        for (int k = 0; k < 4; k++)
            if (bench_board_read(b, offsets[k], (uint64_t)k, &v) || v != (offsets[k] == CTR + UP ? 3u : 0u)) {
                printf("bench_board_reset: +0x%04x reads 0x%08x after it\n", (unsigned)offsets[k], (unsigned)v);
                failures++;
            }
    }
    free(b);
    b = bench_board_create();
    if (!b || bench_board_write(b, TIM0 + ARR, 0, 9) || bench_board_write(b, TIM0 + CTRL, 0, 1) ||
        bench_board_read(b, TIM0 + SR, 50, &v)) {
        printf("bench_board_reset: set-up failed\n");
        failures++;
    } else {
        bench_board_reset(b);
        if (bench_board_read(b, TIM0 + ARR, 0, &v) || v != 0xFFFFFFFFu || bench_board_read(b, TIM0 + CNT, 5, &v) ||
            v != 0 || bench_board_events(b, BENCH_BOARD_WRAP(0)) != 0) {
            printf("bench_board_reset: TIM0 isn't at reset after it\n");
            failures++;
        }
    }
    free(b);
    return verdict();
}
