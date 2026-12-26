/* The timers' hand-worked cases (specs/architecture/bench-peripherals.md, "The timers"), and the events of a wrap and
 * of the chain. */
#include "test_cases.h"

enum {
    CTRL = 0x00, PSC = 0x04, ARR = 0x08, CNT = 0x0C, SR = 0x10, EGR = 0x14, CCR = 0x18, CAPT = 0x1C, CAPN = 0x20,
    BURST = 0x24, TABLE = 0x40,
    ENR = 0x0C, /* the clock block's */
};

int main(void) {
    struct bench_board *b;
    /* reset: every register 0, but each timer's ARR 0xFFFF_FFFF */
    check("reset", CASE(
        RE(0, TIM0 + CTRL, 0), RE(0, TIM0 + PSC, 0), RE(0, TIM0 + ARR, 0xFFFFFFFFu), RE(0, TIM0 + CNT, 0),
        RE(0, TIM0 + SR, 0), RE(0, TIM0 + EGR, 0), RE(0, TIM0 + CCR, 0), RE(0, TIM0 + CAPT, 0), RE(0, TIM0 + CAPN, 0),
        RE(0, TIM0 + BURST, 0), RE(0, TIM0 + TABLE, 0), RE(0, TIM0 + TABLE + 0x3C, 0),
        RE(0, TIM1 + ARR, 0xFFFFFFFFu), RE(0, TIM1 + CNT, 0), RE(0, TIM1 + SR, 0),
        RE(0, TIM2 + ARR, 0xFFFFFFFFu), RE(0, TIM2 + CTRL, 0), RE(0, TIM2 + CAPN, 0),
        RE(0, TIM3 + ARR, 0xFFFFFFFFu), RE(0, TIM3 + CCR, 0), RE(0, TIM3 + TABLE + 0x20, 0)));
    b = run("a wrap", CASE(
        W(0, TIM0 + ARR, 99), W(0, TIM0 + CTRL, 1), RE(99, TIM0 + CNT, 99), RE(100, TIM0 + CNT, 0),
        RE(100, TIM0 + SR, 1), RE(101, TIM0 + SR, 0)));
    counted("a wrap", b, "TIM0's wraps", BENCH_BOARD_WRAP(0), 1);
    counted("a wrap", b, "TIM0's matches", BENCH_BOARD_MATCH(0), 0);
    free(b);
    check("an overrun", CASE(
        W(0, TIM0 + ARR, 99), W(0, TIM0 + CTRL, 1), RE(99, TIM0 + CNT, 99), RE(200, TIM0 + SR, 0x101)));
    check("a forced update", CASE(
        W(0, TIM0 + ARR, 99), W(0, TIM0 + CTRL, 1), W(50, TIM0 + ARR, 9), W(50, TIM0 + EGR, 1),
        RE(59, TIM0 + CNT, 9), RE(60, TIM0 + CNT, 0), RE(60, TIM0 + SR, 1)));
    check("32.768 kHz", CASE(
        W(1000, TIM3 + CTRL, 3), RE(4882, TIM3 + CNT, 0), RE(4883, TIM3 + CNT, 1), RE(14649, TIM3 + CNT, 3)));
    check("CMPOK", CASE(
        W(1000, TIM3 + CTRL, 3), W(1000, TIM3 + CCR, 5), RE(14648, TIM3 + SR, 0), RE(14649, TIM3 + SR, 4),
        RE(24415, TIM3 + SR, 2)));
    check("48 MHz, PSC 2", CASE(
        W(0, TIM1 + PSC, 2), W(0, TIM1 + CTRL, 5), RE(9, TIM1 + CNT, 0), RE(10, TIM1 + CNT, 1), RE(30, TIM1 + CNT, 3)));
    check("a start between ticks", CASE(
        W(5, TIM1 + CTRL, 5), RE(6, TIM1 + CNT, 0), RE(7, TIM1 + CNT, 1), RE(10, TIM1 + CNT, 2)));
    check("a compare moved earlier", CASE(
        W(0, TIM0 + CTRL, 0x11), W(0, TIM0 + CCR, 500), W(10, TIM0 + CCR, 300), RE(300, TIM0 + SR, 6),
        RE(300, TIM0 + CAPN, 1), RE(300, TIM0 + CAPT, 300)));
    check("a compare moved later", CASE(
        W(0, TIM0 + CTRL, 1), W(0, TIM0 + CCR, 300), W(100, TIM0 + CCR, 500), RE(300, TIM0 + SR, 4),
        RE(500, TIM0 + SR, 2)));
    check("a compare behind the count", CASE(
        W(0, TIM0 + ARR, 999), W(0, TIM0 + CTRL, 1), W(310, TIM0 + CCR, 200), RE(400, TIM0 + SR, 4),
        RE(1200, TIM0 + SR, 3)));
    /* edges at 1000, 1100, 1267, 1467: TIM1 starts at TIM0's update, its burst of 2 ends at 1534 */
    b = run("the chain", CASE(
        W(0, TIM2 + CTRL, 0x25), W(0, TIM1 + ARR, 79), W(0, TIM1 + TABLE, 30), W(0, TIM1 + TABLE + 4, 60),
        W(0, TIM1 + BURST, 2), W(0, TIM1 + CTRL, 0xD), W(0, TIM0 + ARR, 999), W(0, TIM0 + CTRL, 1),
        RE(1600, TIM2 + CAPN, 4), RE(1600, TIM2 + CAPT, 300), RE(1600, TIM2 + CAPT, 330), RE(1600, TIM2 + CAPT, 380),
        RE(1600, TIM2 + CAPT, 440), RE(1600, TIM2 + CAPN, 0)));
    counted("the chain", b, "TIM0's wraps", BENCH_BOARD_WRAP(0), 1);
    counted("the chain", b, "TIM1's wraps", BENCH_BOARD_WRAP(1), 2);
    counted("the chain", b, "TIM1's matches", BENCH_BOARD_MATCH(1), 2);
    counted("the chain", b, "TIM2's captures", BENCH_BOARD_CAPTURE(2), 4);
    counted("the chain", b, "TIM2's wraps", BENCH_BOARD_WRAP(2), 0);
    free(b);
    check("a gate", CASE(
        W(0, CLK + ENR, 7), W(0, TIM3 + ARR, 5), RE(0, TIM3 + ARR, 0), W(0, CLK + ENR, 0xF),
        RE(0, TIM3 + ARR, 0xFFFFFFFFu)));
    /* an edge of TIM0's output every 5 cycles from 0 into TIM1's FIFO: the 33rd, at 160, finds it full */
    check("a full capture FIFO", CASE(
        W(0, TIM1 + CTRL, 0x21), W(0, TIM0 + ARR, 9), W(0, TIM0 + CCR, 5), W(0, TIM0 + CTRL, 1),
        RE(155, TIM1 + SR, 0), RE(155, TIM1 + CAPN, 32), RE(160, TIM1 + SR, 0x100), RE(160, TIM1 + CAPN, 32)));
    /* a stop that also changes CKSEL holds the count of the source the timer ran on: 30 ticks of 48 MHz to 100 */
    check("a stop on another source", CASE(
        W(0, TIM0 + CTRL, 5), W(100, TIM0 + CTRL, 0), RE(200, TIM0 + CNT, 30), W(300, TIM0 + CTRL, 3),
        W(14649, TIM0 + CTRL, 0), RE(20000, TIM0 + CNT, 3)));
    check("no trigger at a forced update", CASE(
        W(0, TIM1 + CTRL, 9), W(0, TIM0 + CTRL, 1), W(50, TIM0 + EGR, 1), RE(60, TIM1 + CNT, 0)));
    return verdict();
}
