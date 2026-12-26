/* The clock block's hand-worked cases (specs/architecture/bench-peripherals.md, "The clock block"), and its count of
 * switches. */
#include "test_cases.h"

enum {
    SRC = 0x00, DIV = 0x04, CSR = 0x08, ENR = 0x0C,
    CTRL = 0x00, ARR = 0x08, CNT = 0x0C, /* a timer's */
};

int main(void) {
    check("reset", CASE(RE(0, CLK + SRC, 0), RE(0, CLK + DIV, 0), RE(0, CLK + CSR, 0), RE(0, CLK + ENR, 0xF)));
    /* 30 ticks at 48 MHz up to the switch at 100, 75 at 120 MHz after */
    struct bench_board *b = run("a switch", CASE(
        W(0, TIM0 + CTRL, 7), W(0, TIM3 + ARR, 99), W(0, TIM3 + CTRL, 1), W(50, CLK + SRC, 1), RE(99, CLK + CSR, 0),
        RE(100, CLK + CSR, 3), RE(200, TIM0 + CNT, 105)));
    counted("a switch", b, "switches", BENCH_BOARD_SWITCH, 1);
    free(b);
    /* 30 ticks at 48 MHz up to the switch at 100, then every second one, 15 of the 30 after */
    check("a divider", CASE(
        W(0, TIM0 + CTRL, 7), W(0, TIM3 + ARR, 99), W(0, TIM3 + CTRL, 1), W(0, CLK + DIV, 1), RE(100, CLK + CSR, 1),
        RE(200, TIM0 + CNT, 45)));
    /* switches at 100 and 200 */
    check("SWF again", CASE(
        W(0, TIM3 + ARR, 99), W(0, TIM3 + CTRL, 1), W(0, CLK + SRC, 1), W(150, CLK + SRC, 0),
        RE(200, CLK + CSR, 0x101)));
    /* the switch at 50, TIM0's update on the bus clock at 100 */
    check("a bus timer's update under SWF", CASE(
        W(0, TIM0 + ARR, 29), W(0, TIM0 + CTRL, 7), W(0, TIM3 + ARR, 49), W(0, TIM3 + CTRL, 1), W(0, CLK + DIV, 0),
        RE(100, CLK + CSR, 0x101)));
    return verdict();
}
