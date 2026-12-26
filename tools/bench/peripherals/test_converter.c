/* The converter's hand-worked cases (specs/architecture/bench-peripherals.md, "The converter"), and its count of
 * codes. */
#include "test_cases.h"

enum {
    CTRL = 0x00, START = 0x04, DR = 0x08, COUNT = 0x0C, SR = 0x10, LVL = 0x14,
    ARR = 0x08, /* a timer's, CTRL its too */
};

int main(void) {
    check("reset", CASE(
        RE(0, ADC + CTRL, 0), RE(0, ADC + START, 0), RE(0, ADC + DR, 0), RE(0, ADC + COUNT, 0), RE(0, ADC + SR, 0),
        RE(0, ADC + LVL, 0)));
    check("triggered codes", CASE(
        W(0, ADC + CTRL, 3), W(0, TIM0 + ARR, 7999), W(0, TIM0 + CTRL, 1), RE(11720, ADC + COUNT, 0),
        RE(19721, ADC + COUNT, 2), RE(19721, ADC + DR, 3), RE(19721, ADC + DR, 6)));
    struct bench_board *b = run("back to back", CASE(
        W(0, ADC + CTRL, 5), RE(11162, ADC + COUNT, 2), RE(11163, ADC + COUNT, 3), RE(11163, ADC + DR, 0),
        RE(11163, ADC + DR, 1), RE(11163, ADC + DR, 2)));
    counted("back to back", b, "codes", BENCH_BOARD_CODE, 3);
    free(b);
    check("a held level", CASE(
        W(0, ADC + LVL, 1650000), W(0, ADC + CTRL, 9), W(0, ADC + START, 1), RE(3721, ADC + DR, 2048)));
    check("a start during a conversion", CASE(
        W(0, ADC + CTRL, 1), W(0, ADC + START, 1), W(100, ADC + START, 1), RE(100, ADC + SR, 0x100),
        RE(3721, ADC + SR, 1), RE(3721, ADC + COUNT, 1)));
    /* codes at 3 721 k: the 16th at 59 536, the 32nd at 119 072, the 33rd dropped */
    check("a full ring", CASE(
        W(0, ADC + CTRL, 5), RE(59535, ADC + SR, 1), RE(59536, ADC + SR, 3), RE(119071, ADC + SR, 1),
        RE(119072, ADC + SR, 5), RE(122793, ADC + SR, 0x100), RE(122793, ADC + COUNT, 32)));
    check("EN falling", CASE(
        W(0, ADC + CTRL, 5), W(100, ADC + CTRL, 0), RE(3720, ADC + COUNT, 0), RE(3721, ADC + COUNT, 1),
        RE(7442, ADC + COUNT, 1)));
    check("the clamp", CASE(
        W(0, ADC + LVL, 3400000), W(0, ADC + CTRL, 9), W(0, ADC + START, 1), RE(3721, ADC + DR, 4095)));
    /* tau 32 x 160 000 + 2 420: 1 600 000 + floor(-50 000 x 2 420 / 160 000) = 1 599 243 uV, code 1 984 */
    check("the falling half", CASE(
        W(0, ADC + CTRL, 1), W(5122420, ADC + START, 1), RE(5126141, ADC + DR, 1984)));
    return verdict();
}
