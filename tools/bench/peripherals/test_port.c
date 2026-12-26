/* BenchPort's hand-worked cases (specs/architecture/bench-peripherals.md, "BenchPort"). */
#include "test_cases.h"

enum { OUT = 0x00, SETCLR = 0x04, CFG0 = 0x08, CFG5 = 0x1C, BURST = 0x40, BINDEX = 0x44 };

int main(void) {
    check("reset", CASE(
        RE(15, PORT + OUT, 0), RE(16, PORT + SETCLR, 0), RE(17, PORT + CFG0, 0), RE(18, PORT + 0x0C, 0),
        RE(19, PORT + 0x10, 0), RE(20, PORT + 0x14, 0), RE(21, PORT + 0x18, 0), RE(22, PORT + CFG5, 0),
        RE(23, PORT2 + OUT, 0), RE(24, PORT2 + SETCLR, 0), RE(25, PORT2 + CFG0, 0), RE(26, PORT2 + 0x0C, 0),
        RE(27, PORT2 + 0x10, 0), RE(28, PORT2 + 0x14, 0), RE(29, PORT2 + 0x18, 0), RE(30, PORT2 + CFG5, 0)));
    check("BenchPort", CASE(
        W(0, PORT + OUT, 0xFFFF00F0u), RE(1, PORT + OUT, 0xF0), W(2, PORT + SETCLR, 0x00010003u),
        RE(3, PORT + OUT, 0xF2), RE(4, PORT + SETCLR, 0), W(5, PORT + CFG5, 0xFFFFFFFFu),
        RE(6, PORT + CFG5, 0xFFFFFFFFu), RE(7, PORT2 + OUT, 0)));
    check("the burst's index", CASE(
        W(0, PORT + BURST, 1), W(0, PORT + BURST, 2), RE(0, PORT + BINDEX, 2), W(0, PORT + BINDEX, 0),
        W(0, PORT + BURST, 3), RE(0, PORT + CFG0, 3), RE(0, PORT + CFG0 + 4, 2), RE(0, PORT + BURST, 0)));
    /* beyond the table: the index wraps past CFG3, keeps bits 1:0, and is each port's own */
    check("the burst's wrap", CASE(
        W(0, PORT + BINDEX, 7), RE(0, PORT + BINDEX, 3), W(0, PORT + BURST, 5), W(0, PORT + BURST, 6),
        RE(0, PORT + 0x14, 5), RE(0, PORT + CFG0, 6), RE(0, PORT + 0x18, 0), RE(0, PORT2 + BINDEX, 0),
        RE(0, PORT2 + CFG0, 0)));
    return verdict();
}
