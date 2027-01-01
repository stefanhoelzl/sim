/* The UARTs' hand-worked cases (specs/architecture/bench-peripherals.md, "The UARTs"), and their counts of bytes. */
#include "test_cases.h"

enum { CR = 0x00, BRR = 0x04, TDR = 0x08, RDR = 0x0C, SR = 0x10, RXCNT = 0x14, TXCNT = 0x18, MODE = 0x00 };

/* The UARTs' cases. Each joins the pins as firmware does, by PORTA.MODE. With BRR 16, the frame that starts at e has
 * its samples at e + 8, e + 24, .., its stop sample at e + 152, or e + 168 with parity, and ends at e + 160 or
 * e + 176; the line is idle at e + 312 or e + 344. */
#define JOINED W(0, PORTA + MODE, 0xAA)
#define BOTH(brr, cr0, cr1) \
    JOINED, W(0, UART0 + BRR, (brr)), W(0, UART1 + BRR, (brr)), W(0, UART0 + CR, (cr0)), W(0, UART1 + CR, (cr1))
#define ZERO W(0, UART0 + TDR, 0)
#define SIXTEEN_ZEROS ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, ZERO

static void frames(void) {
    /* the stop sample at 1000 + floor(1389 x 19 / 2), the idle line a frame, 13 890, after it */
    struct bench_board *b = run("a byte at a matching baud", CASE(
        BOTH(1389, 1, 1), W(1000, UART0 + TDR, 0x55), RE(14194, UART1 + RXCNT, 0), RE(14195, UART1 + RXCNT, 1),
        RE(14195, UART1 + RDR, 0x55), RE(28084, UART1 + SR, 3), RE(28085, UART1 + SR, 7)));
    counted("a byte at a matching baud", b, "UART1's bytes", BENCH_BOARD_BYTE(1), 1);
    counted("a byte at a matching baud", b, "UART0's bytes", BENCH_BOARD_BYTE(0), 0);
    free(b);
    /* the line rises at 1000 + 9 x 1389 = 13 501, after the stop sample, and is idle 3 200 later */
    check("a byte at a faster receiver", CASE(
        JOINED, W(0, UART0 + BRR, 1389), W(0, UART1 + BRR, 320), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(1000, UART0 + TDR, 0x00), RE(4039, UART1 + RXCNT, 0), RE(4040, UART1 + RXCNT, 1),
        RE(4040, UART1 + RDR, 0x100), RE(16700, UART1 + SR, 3), RE(16701, UART1 + SR, 7)));
    /* the seventeenth stop sample at 16 x 160 + 152 */
    b = run("a full receive FIFO", CASE(
        BOTH(16, 1, 1), SIXTEEN_ZEROS, ZERO, RE(2712, UART1 + SR, 0x103), RE(2712, UART1 + RXCNT, 16)));
    counted("a full receive FIFO", b, "UART1's bytes", BENCH_BOARD_BYTE(1), 16);
    free(b);
    /* 0x00 without parity into a receiver with it, whose parity sample, 1 of the stop bit, differs; the stop sample at
     * 1000 + floor(1389 x 21 / 2) is the idle line's 1 */
    check("a parity error", CASE(
        BOTH(1389, 1, 3), W(1000, UART0 + TDR, 0x00), RE(15583, UART1 + RXCNT, 0), RE(15584, UART1 + RXCNT, 1),
        RE(15584, UART1 + RDR, 0x200)));
    check("a full transmit FIFO", CASE(
        JOINED, W(0, UART0 + BRR, 16), W(0, UART0 + CR, 1), SIXTEEN_ZEROS, ZERO, RE(0, UART0 + SR, 0), ZERO,
        RE(0, UART0 + SR, 0x100), RE(0, UART0 + TXCNT, 16)));
    /* the start sample at 1 050 sees the line high again */
    check("a start sample of 1", CASE(
        JOINED, W(0, UART0 + BRR, 16), W(0, UART1 + BRR, 100), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(1000, UART0 + TDR, 0xFF), RE(3000, UART1 + RXCNT, 0)));
    check("BRR below 16", CASE(
        BOTH(1, 1, 1), W(0, UART0 + TDR, 0x55), RE(151, UART1 + RXCNT, 0), RE(152, UART1 + RXCNT, 1),
        RE(152, UART1 + RDR, 0x55)));
    check("writes during a frame", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x00), W(10, UART0 + BRR, 1000), W(10, UART0 + CR, 3),
        W(10, UART1 + BRR, 1000), RE(152, UART1 + RXCNT, 1), RE(152, UART1 + RDR, 0), RE(160, UART0 + SR, 3),
        RE(5000, UART1 + RXCNT, 0)));
    /* 0x01 has an odd count of ones, so its parity bit is 1, and 0x03 an even one */
    check("even parity", CASE(
        BOTH(16, 3, 3), W(0, UART0 + TDR, 0x01), W(0, UART0 + TDR, 0x03), RE(167, UART1 + RXCNT, 0),
        RE(168, UART1 + RXCNT, 1), RE(351, UART0 + SR, 1), RE(352, UART0 + SR, 3), RE(352, UART1 + RDR, 0x01),
        RE(352, UART1 + RDR, 0x03), RE(352, UART1 + RDR, 0), RE(519, UART1 + SR, 3), RE(520, UART1 + SR, 7)));
    /* two frames of 0x00 without parity: the parity sample is the first's stop bit, the stop sample the second's start
     * bit, which ends at 304: the rise from which the idle line counts, 11 bits */
    check("both errors", CASE(
        BOTH(16, 1, 3), ZERO, ZERO, RE(168, UART1 + RDR, 0x300), RE(479, UART1 + SR, 3), RE(480, UART1 + SR, 7)));
    b = run("the other way", CASE(
        BOTH(16, 1, 1), W(0, UART1 + TDR, 0xA5), RE(151, UART0 + RXCNT, 0), RE(152, UART0 + RXCNT, 1),
        RE(152, UART0 + RDR, 0xA5), RE(152, UART1 + RXCNT, 0)));
    counted("the other way", b, "UART0's bytes", BENCH_BOARD_BYTE(0), 1);
    counted("the other way", b, "UART1's bytes", BENCH_BOARD_BYTE(1), 0);
    free(b);
}

static void idle_lines(void) {
    check("idle once per byte", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), RE(311, UART1 + SR, 3), RE(312, UART1 + SR, 7), RE(312, UART1 + SR, 3),
        RE(9000, UART1 + SR, 3)));
    /* the next frame starts at the idle line's instant, which is due first, or a cycle before it */
    check("a frame at the idle line", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), W(312, UART0 + TDR, 0x55), RE(312, UART1 + SR, 7)));
    check("a frame before the idle line", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), W(311, UART0 + TDR, 0x55), RE(622, UART1 + SR, 3),
        RE(623, UART1 + SR, 7)));
    /* a low of 16 cycles at 1200, which the start sample at 1250 finds high: the idle line counts from the rise at
     * 1216 on, not from the stop sample at 950 */
    check("a false start before the idle line", CASE(
        BOTH(100, 1, 1), W(0, UART0 + TDR, 0xFF), W(1000, UART0 + BRR, 16), W(1200, UART0 + TDR, 0xFF),
        RE(2215, UART1 + RXCNT, 1), RE(2215, UART1 + SR, 3), RE(2216, UART1 + SR, 7)));
    /* 0xFA at a bit of 100: low up to 200, high up to 300, low up to 400, then high; the byte is in at 152. The fall at
     * 300 takes BRR 1000, its start sample at 800 finds 1, and the line is idle 10 000 after the rise at 400; by the
     * byte's length, 160, it would be at 560 */
    check("a read inside a false start", CASE(
        JOINED, W(0, UART0 + BRR, 100), W(0, UART1 + BRR, 16), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(0, UART0 + TDR, 0xFA), W(250, UART1 + BRR, 1000), RE(600, UART1 + SR, 3), RE(10399, UART1 + SR, 3),
        RE(10400, UART1 + SR, 7)));
    /* the length is the last frame's: BRR 100 acts on the next one, here a false start, whose rise is at 216 */
    check("the idle line of the last frame", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), W(200, UART1 + BRR, 100), W(200, UART1 + CR, 3),
        RE(311, UART1 + SR, 3), RE(312, UART1 + SR, 7)));
    check("the idle line of a false start", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), W(160, UART1 + BRR, 100), W(200, UART0 + TDR, 0xFF),
        RE(1215, UART1 + SR, 3), RE(1216, UART1 + SR, 7), RE(1216, UART1 + RXCNT, 1)));
}

static void instants(void) {
    /* the sender's bit of 19 cycles: bit 7 of 0x7F falls at 152, the first frame's last sample, which sees the 1 before
     * it; the second frame so starts at 152, and its stop sample is at 304 */
    check("a fall at the last sample", CASE(
        JOINED, W(0, UART0 + BRR, 19), W(0, UART1 + BRR, 16), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(0, UART0 + TDR, 0x7F), RE(152, UART1 + RXCNT, 1), RE(303, UART1 + RXCNT, 1), RE(304, UART1 + RXCNT, 2),
        RE(304, UART1 + RDR, 0xFF), RE(304, UART1 + RDR, 0xFF)));
    /* a bit of 64: the start sample at 32 sees bit 0, 1, where the line falls to bit 1; the frame from 32 has its
     * samples at 64, 128, 192, .. 640: 0, 0, and the stop bit's 1 from 144 on */
    check("a fall at a false start's sample", CASE(
        JOINED, W(0, UART0 + BRR, 16), W(0, UART1 + BRR, 64), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(0, UART0 + TDR, 0x01), RE(639, UART1 + RXCNT, 0), RE(640, UART1 + RXCNT, 1), RE(640, UART1 + RDR, 0xFE)));
    /* a bit of 32: the start sample at 16 is at the line's rise, and sees the 0 before it */
    check("a rise at the start sample", CASE(
        JOINED, W(0, UART0 + BRR, 16), W(0, UART1 + BRR, 32), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(0, UART0 + TDR, 0xFF), RE(303, UART1 + RXCNT, 0), RE(304, UART1 + RXCNT, 1), RE(304, UART1 + RDR, 0xFF)));
    /* the accesses of one instant in their order: a fall before the receiver is on doesn't count, and a format written
     * after the fall is the next frame's */
    check("a receiver on after the fall", CASE(
        JOINED, W(0, UART0 + CR, 1), W(0, UART0 + TDR, 0xFF), W(0, UART1 + CR, 1), RE(1000, UART1 + RXCNT, 0)));
    check("a format after the fall", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0xFF), W(0, UART1 + BRR, 1000), RE(151, UART1 + RXCNT, 0),
        RE(152, UART1 + RXCNT, 1)));
    check("a format before the fall", CASE( /* the stop sample at 24 x 19 / 2 */
        BOTH(16, 1, 1), W(0, UART1 + BRR, 24), W(0, UART0 + TDR, 0xFF), RE(227, UART1 + RXCNT, 0),
        RE(228, UART1 + RXCNT, 1)));
    /* a line that falls itself at 32, between bits 0 and 1 of 0x01: a receiver on at 32 is too late for it, one on at
     * 31 isn't */
    check("a receiver on at the line's fall", CASE(
        JOINED, W(0, UART0 + CR, 1), W(0, UART0 + TDR, 0x01), W(32, UART1 + CR, 1), RE(1000, UART1 + RXCNT, 0)));
    check("a receiver on before the line's fall", CASE(
        JOINED, W(0, UART0 + CR, 1), W(0, UART0 + TDR, 0x01), W(31, UART1 + CR, 1), RE(183, UART1 + RXCNT, 0),
        RE(184, UART1 + RXCNT, 1), RE(184, UART1 + RDR, 0xC0)));
}

static void off(void) {
    check("the receiver off in a frame", CASE(
        BOTH(16, 1, 1), ZERO, W(151, UART1 + CR, 0), W(151, UART1 + CR, 1), RE(1000, UART1 + RXCNT, 0),
        RE(1000, UART1 + SR, 3)));
    check("the receiver off at the stop sample", CASE(
        BOTH(16, 1, 1), ZERO, W(152, UART1 + CR, 0), RE(152, UART1 + RXCNT, 1), W(152, UART1 + CR, 1),
        RE(1000, UART1 + SR, 3)));
    check("the receiver off before the idle line", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), W(311, UART1 + CR, 0), RE(1000, UART1 + SR, 3)));
    check("the receiver off at the idle line", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), W(312, UART1 + CR, 0), RE(1000, UART1 + SR, 7)));
    /* the frame on the line goes on to 160, where the byte behind it is dropped */
    check("the transmitter off in a frame", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), W(0, UART0 + TDR, 0x55), W(50, UART0 + CR, 0), W(60, UART0 + TDR, 1),
        RE(60, UART0 + TXCNT, 1), RE(159, UART0 + SR, 1), RE(160, UART0 + SR, 3), RE(160, UART0 + TXCNT, 0),
        W(160, UART0 + CR, 1), RE(1000, UART1 + RXCNT, 1), RE(1000, UART1 + RDR, 0x55)));
    check("the transmitter on again in a frame", CASE(
        BOTH(16, 1, 1), W(0, UART0 + TDR, 0x55), W(0, UART0 + TDR, 0xAA), W(50, UART0 + CR, 0), W(159, UART0 + CR, 1),
        RE(311, UART1 + RXCNT, 1), RE(312, UART1 + RXCNT, 2), RE(312, UART1 + RDR, 0x55), RE(312, UART1 + RDR, 0xAA)));
    check("TDR of a UART that is off", CASE(
        JOINED, W(0, UART0 + TDR, 0x55), RE(0, UART0 + TXCNT, 0), RE(0, UART0 + SR, 3), W(0, UART0 + CR, 1),
        RE(0, UART0 + TXCNT, 0), RE(0, UART0 + SR, 3)));
    check("a UART's registers", CASE(
        RE(0, UART0 + CR, 0), RE(0, UART0 + BRR, 0), RE(0, UART0 + TDR, 0), RE(0, UART0 + RDR, 0), RE(0, UART0 + SR, 3),
        RE(0, UART0 + RXCNT, 0), RE(0, UART0 + TXCNT, 0), RE(0, UART1 + CR, 0), RE(0, UART1 + BRR, 0),
        RE(0, UART1 + TDR, 0), RE(0, UART1 + RDR, 0), RE(0, UART1 + SR, 3), RE(0, UART1 + RXCNT, 0),
        RE(0, UART1 + TXCNT, 0), W(0, UART1 + CR, 0xFFFFFFFCu), RE(0, UART1 + CR, 0), W(0, UART1 + BRR, 5),
        RE(0, UART1 + BRR, 5), W(0, UART1 + CR, 0xFFFFFFFFu), RE(0, UART1 + CR, 3), RE(0, UART0 + CR, 0),
        W(0, UART0 + 0x1C, 7), RE(0, UART0 + 0x1C, 0)));
}

int main(void) {
    frames();
    idle_lines();
    instants();
    off();
    return verdict();
}
