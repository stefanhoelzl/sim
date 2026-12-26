/* BenchFlag's hand-worked cases (specs/architecture/bench-peripherals.md, "BenchFlag"). */
#include "test_cases.h"

enum { CTRL = FLAG, START = FLAG + 0x04, DELAY = FLAG + 0x08, STATUS = FLAG + 0x0C, DATA = FLAG + 0x10 };

int main(void) {
    check("reset", CASE(RE(0, CTRL, 0), RE(1, START, 0), RE(2, DELAY, 0), RE(3, STATUS, 0), RE(4, DATA, 0)));
    check("F at START plus DELAY", CASE(
        W(0, DELAY, 3), W(1, START, 0), RE(2, STATUS, 0), RE(3, STATUS, 0), RE(4, STATUS, 0xFF01)));
    check("DELAY 0", CASE(W(0, START, 0), RE(1, STATUS, 0xFF01)));
    check("a W1C before F sets", CASE(
        W(0, DELAY, 3), W(1, START, 0), W(2, STATUS, 1), RE(3, STATUS, 0), RE(4, STATUS, 0xFF01)));
    check("a W1C after F sets", CASE(W(0, START, 0), W(1, STATUS, 0x101), RE(2, STATUS, 0xFE00)));
    check("a START while pending", CASE(
        W(0, DELAY, 2), W(1, START, 0), W(2, START, 0), RE(3, STATUS, 0), RE(4, STATUS, 0xFF01)));
    check("BenchFlag's bits", CASE(
        W(0, CTRL, 0xFFFFFFFFu), RE(1, CTRL, 1), W(2, DELAY, 0xFFFFFFFFu), RE(3, DELAY, 0x01FFFFFFu),
        W(4, DATA, 0x12345678u), RE(5, DATA, 0x12345678u), RE(6, START, 0)));
    return verdict();
}
