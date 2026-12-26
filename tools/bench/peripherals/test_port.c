/* BenchPort's hand-worked cases (specs/architecture/bench-peripherals.md, "BenchPort"). */
#include "test_cases.h"

enum { OUT = 0x00, SETCLR = 0x04, CFG0 = 0x08, CFG5 = 0x1C };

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
    return verdict();
}
