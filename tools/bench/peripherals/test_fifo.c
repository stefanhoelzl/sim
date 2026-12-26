/* BenchFifo's hand-worked cases (specs/architecture/bench-peripherals.md, "BenchFifo"). */
#include "test_cases.h"

enum { CTRL = FIFO, PERIOD = FIFO + 0x04, RX = FIFO + 0x08, STATUS = FIFO + 0x0C, TX = FIFO + 0x10 };

int main(void) {
    check("reset", CASE(RE(10, CTRL, 0), RE(11, PERIOD, 0), RE(12, RX, 0), RE(13, STATUS, 0), RE(14, TX, 0)));
    check("READY and the sequence", CASE(
        RE(0, RX, 0), RE(1, STATUS, 0), W(2, CTRL, 0x10), RE(3, STATUS, 0x101), RE(4, RX, 0), RE(5, RX, 1),
        W(6, CTRL, 0x10), RE(7, RX, 2), W(8, CTRL, 0), RE(9, RX, 0), RE(10, STATUS, 0), W(11, CTRL, 0x10),
        RE(12, RX, 3)));
    check("BenchFifo's bits", CASE(
        W(0, CTRL, 0xFFFFFFFFu), RE(1, CTRL, 0x1F), W(2, PERIOD, 0xFFFFFFFFu), RE(3, PERIOD, 0xFFFFFFFFu), W(4, TX, 7),
        W(5, STATUS, 0xFFFFFFFFu), RE(6, STATUS, 0x101), RE(7, RX, 0)));
    return verdict();
}
