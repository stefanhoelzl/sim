/* BenchCounter's hand-worked cases (specs/architecture/bench-peripherals.md, "BenchCounter"). */
#include "test_cases.h"

enum { CTRL = CTR, RELOAD = CTR + 0x04, VALUE = CTR + 0x08, STATUS = CTR + 0x0C, UP = CTR + 0x10 };

int main(void) {
    /* every register reads 0 but UP, which reads its t */
    check("reset", CASE(RE(5, CTRL, 0), RE(6, RELOAD, 0), RE(7, VALUE, 0), RE(8, STATUS, 0), RE(9, UP, 9)));
    check("a reload, WRAP read once", CASE(
        W(0, RELOAD, 2), W(1, CTRL, 1), RE(2, VALUE, 1), RE(3, VALUE, 0), RE(4, VALUE, 2), RE(5, STATUS, 1),
        RE(6, STATUS, 0)));
    check("two reloads, one WRAP read", CASE(
        W(0, RELOAD, 1), W(1, CTRL, 1), RE(2, VALUE, 0), RE(3, VALUE, 1), RE(4, VALUE, 0), RE(5, STATUS, 1),
        RE(6, STATUS, 0)));
    check("a RELOAD write restarts and clears WRAP", CASE(
        W(0, RELOAD, 1), W(1, CTRL, 1), RE(2, VALUE, 0), RE(3, VALUE, 1), W(4, RELOAD, 5), RE(5, STATUS, 0),
        RE(6, VALUE, 3)));
    check("EN held, set, and other CTRL writes", CASE(
        W(0, RELOAD, 5), W(1, CTRL, 1), RE(2, VALUE, 4), W(3, CTRL, 3), RE(4, VALUE, 2), W(5, CTRL, 0),
        RE(6, VALUE, 1), RE(7, VALUE, 1), W(8, CTRL, 1), RE(9, VALUE, 4), RE(10, CTRL, 1)));
    check("UP modulo 2^32", CASE(RE(0xFFFFFFFFull, UP, 0xFFFFFFFFu), RE(0x100000000ull, UP, 0)));
    /* the second and the third are the same, apart */
    check("three counters", CASE(
        W(0, CTR2 + 0x04, 9), W(0, CTR2, 1), W(5, CTR3 + 0x04, 3), W(5, CTR3, 1), RE(8, CTR2 + 0x08, 1),
        RE(8, CTR3 + 0x08, 0), RE(9, CTR3 + 0x0C, 1), RE(10, CTR2 + 0x0C, 1), RE(10, VALUE, 0), RE(10, STATUS, 0),
        RE(10, CTR2 + 0x10, 10)));
    return verdict();
}
