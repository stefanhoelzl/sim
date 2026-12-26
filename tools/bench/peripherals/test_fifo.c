/* BenchFifo's hand-worked cases (specs/architecture/bench-peripherals.md, "BenchFifo"). */
#include "test_cases.h"

enum { CTRL = FIFO, PERIOD = FIFO + 0x04, RX = FIFO + 0x08, STATUS = FIFO + 0x0C, TX = FIFO + 0x10 };

/* BenchFifo 1's registers, F0 and F1 at the wire's two ends. */
enum { CTRL1 = FIFO2, PERIOD1 = FIFO2 + 0x04, RX1 = FIFO2 + 0x08, STATUS1 = FIFO2 + 0x0C, TX1 = FIFO2 + 0x10 };

static void source(void) {
    check("the source", CASE(
        W(0, PERIOD, 100), W(0, CTRL, 1), RE(99, STATUS, 0), RE(100, STATUS, 0x101), RE(200, STATUS, 0x201),
        RE(200, RX, 0), RE(200, RX, 1), RE(200, RX, 0), RE(200, STATUS, 0)));
    check("an overrun", CASE(
        W(0, PERIOD, 10), W(0, CTRL, 1), RE(89, STATUS, 0x801), RE(90, STATUS, 0x803), W(90, STATUS, 2),
        RE(90, STATUS, 0x801)));
    check("the source, rewritten and stopped", CASE(
        W(0, PERIOD, 100), W(0, CTRL, 1), W(50, CTRL, 5), RE(100, STATUS, 0x101), W(150, CTRL, 0),
        RE(250, STATUS, 0x101), W(250, CTRL, 1), RE(250, RX, 0), RE(349, STATUS, 4), RE(350, STATUS, 0x105),
        RE(350, RX, 0)));
    check("READY stands apart", CASE(
        W(0, CTRL, 0x10), W(0, TX, 7), RE(0, STATUS, 0x101), RE(0, RX, 0), RE(0, RX, 1), W(0, CTRL, 0),
        RE(0, STATUS, 0)));
    /* beyond the table: PERIOD 0 acts as 1, WIRE leaves SRC out, and the write that clears WIRE starts the source */
    check("PERIOD 0, and SRC under WIRE", CASE(
        W(0, CTRL, 9), RE(5, STATUS, 0), W(5, CTRL, 1), RE(6, STATUS, 0x101), RE(8, STATUS, 0x301), RE(8, RX, 0),
        RE(8, RX, 1), RE(8, RX, 2)));
    /* a write that sets READY drops the items and the flags, and the source starts from its clear */
    check("READY puts the timed side at reset", CASE(
        W(0, PERIOD, 10), W(0, CTRL, 1), RE(90, STATUS, 0x803), W(95, CTRL, 0x11), RE(95, STATUS, 0x101),
        W(95, CTRL, 1), RE(95, STATUS, 0), RE(104, STATUS, 0), RE(105, STATUS, 0x101), RE(105, RX, 0)));
}

static void wire(void) {
    check("a new PERIOD and queued items", CASE(
        W(0, PERIOD, 100), W(0, PERIOD1, 1000), W(0, CTRL1, 8), W(0, TX, 1), W(0, TX, 2), W(0, PERIOD, 10),
        W(0, TX, 3), RE(199, STATUS1, 0x101), RE(200, STATUS1, 0x201), RE(209, STATUS1, 0x201),
        RE(210, STATUS1, 0x301)));
    check("the idle event", CASE(
        W(0, PERIOD, 100), W(0, PERIOD1, 100), W(0, CTRL1, 0xA), W(0, TX, 7), RE(99, STATUS1, 0),
        RE(299, STATUS1, 0x101), RE(300, STATUS1, 0x105), L(300, 0x200), W(300, STATUS1, 4), L(300, 0),
        RE(900, STATUS1, 0x101)));
    check("an item at the idle instant", CASE(
        W(0, PERIOD, 100), W(0, PERIOD1, 100), W(0, CTRL1, 0xA), W(0, TX, 7), W(200, TX, 8), RE(300, STATUS1, 0x201),
        RE(499, STATUS1, 0x201), RE(500, STATUS1, 0x205)));
    check("nine items sent at once", CASE(
        W(0, PERIOD, 100), W(0, TX, 0), W(0, TX, 1), W(0, TX, 2), W(0, TX, 3), W(0, TX, 4), W(0, TX, 5), W(0, TX, 6),
        W(0, TX, 7), W(0, TX, 8), RE(0, STATUS, 0x8008), RE(100, STATUS, 0x7008), RE(800, STATUS, 8)));
    check("READY ends a running idle time", CASE(
        W(0, PERIOD, 100), W(0, TX, 7), W(0, PERIOD1, 100), W(0, CTRL1, 0xA), RE(100, STATUS1, 0x101),
        W(150, CTRL1, 0x1A), W(150, CTRL1, 0xA), RE(150, STATUS1, 0), RE(400, STATUS1, 0)));
    /* beyond the table: the wire back, from F1's TX into F0, whose idle event has no line; the same instant wins for
     * the item at either end */
    check("the wire back", CASE(
        W(0, PERIOD, 50), W(0, PERIOD1, 100), W(0, CTRL, 0xA), W(0, TX1, 7), W(0, TX1, 8), RE(100, STATUS, 0x101),
        RE(200, STATUS, 0x201), RE(200, RX, 7), RE(200, RX, 8), RE(300, STATUS, 4), L(300, 0)));
    /* an item whose other end has no WIRE at its arrival is lost, without an overrun or an idle event */
    check("an item nobody receives", CASE(
        W(0, PERIOD, 10), W(0, PERIOD1, 10), W(0, TX, 7), RE(9, STATUS, 0x1000), RE(10, STATUS, 0), W(10, CTRL1, 8),
        RE(100, STATUS1, 0), RE(100, RX1, 0)));
    /* READY at the other end takes no item, and leaves nothing behind */
    check("an item at an end with READY", CASE(
        W(0, PERIOD, 10), W(0, PERIOD1, 10), W(0, CTRL1, 0x18), W(0, TX, 7), RE(9, STATUS, 0x1000), RE(10, STATUS, 0),
        W(20, CTRL1, 8), RE(20, STATUS1, 0), RE(20, RX1, 0), RE(100, STATUS1, 0)));
    struct bench_board *b = run("the count of idle events", CASE(
        W(0, PERIOD, 10), W(0, CTRL, 1), W(25, CTRL, 0), RE(100, STATUS, 0x205)));
    counted("the count of idle events", b, "idle events", BENCH_BOARD_IDLES, 1);
    free(b);
}

int main(void) {
    check("reset", CASE(RE(10, CTRL, 0), RE(11, PERIOD, 0), RE(12, RX, 0), RE(13, STATUS, 0), RE(14, TX, 0)));
    check("READY and the sequence", CASE(
        RE(0, RX, 0), RE(1, STATUS, 0), W(2, CTRL, 0x10), RE(3, STATUS, 0x101), RE(4, RX, 0), RE(5, RX, 1),
        W(6, CTRL, 0x10), RE(7, RX, 2), W(8, CTRL, 0), RE(9, RX, 0), RE(10, STATUS, 0), W(11, CTRL, 0x10),
        RE(12, RX, 3)));
    check("BenchFifo's bits", CASE(
        W(0, CTRL, 0xFFFFFFFFu), RE(1, CTRL, 0x1F), W(2, PERIOD, 0xFFFFFFFFu), RE(3, PERIOD, 0xFFFFFFFFu), W(4, TX, 7),
        W(5, STATUS, 0xFFFFFFFFu), RE(6, STATUS, 0x101), RE(7, RX, 0)));
    source();
    wire();
    return verdict();
}
