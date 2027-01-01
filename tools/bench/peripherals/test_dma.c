/* BenchDma's channels: their hand-worked cases (specs/architecture/bench-dma.md, "The channels"), then what those
 * leave out. */
#include "test_cases.h"

enum {
    CTRL = 0x00, SRC = 0x04, DST = 0x08, COUNT = 0x0C, STATUS = 0x10, NEXT = 0x14, MARK = 0x18, /* a channel's */
    D = DMA, D1 = DMA + 0x20,
    PERIOD = 0x04, RX = 0x08, FSTATUS = 0x0C, TX = 0x10, /* a BenchFifo's; CTRL a BenchCounter's too */
    RELOAD = 0x04,
    CFG0 = 0x08, CFG3 = 0x14, BURST = 0x40, /* a BenchPort's */
    OWN = 0x80000000u,
};

/* The writes that start a channel, and RAM's words 1 to 4 at 0 and 1 to 8. */
#define START_ON(t, c, ctrl, src, dst, n)                                                                              \
    W(t, (c) + SRC, src), W(t, (c) + DST, dst), W(t, (c) + COUNT, n), W(t, (c) + CTRL, ctrl)
#define START(ctrl, src, dst, n) START_ON(0, D, ctrl, src, dst, n)
#define RAM4 S(0, 0, 1), S(0, 4, 2), S(0, 8, 3), S(0, 12, 4)
#define RAM8 RAM4, S(0, 16, 5), S(0, 20, 6), S(0, 24, 7), S(0, 28, 8)
#define DESCRIPTOR(a, src, dst, n, next, status)                                                                       \
    S(0, a, src), S(0, (a) + 4, dst), S(0, (a) + 8, n), S(0, (a) + 12, next), S(0, (a) + 16, status)

static void blocks(void) {
    check("a block", CASE(
        RAM4, START(0x583, 0, 0x100, 4), RE(7, D + STATUS, 0), RE(8, D + STATUS, 2), RE(15, D + COUNT, 1),
        M(15, 0x10C, 0), L(15, 0), RE(16, D + COUNT, 0), RE(16, D + STATUS, 3), M(16, 0x10C, 4), L(16, 1),
        RE(16, D + CTRL, 0x582)));
    check("a clear lowers the line", CASE(
        RAM4, START(0x583, 0, 0x100, 4), L(16, 1), W(16, D + STATUS, 1), L(16, 0), RE(16, D + STATUS, 2)));
    check("the half of 5", CASE(START(0x581, 0, 0x100, 5), RE(11, D + STATUS, 0), RE(12, D + STATUS, 2)));
    check("bytes", CASE(S(0, 0, 0x44332211), START(0x181, 1, 0x102, 2), M(8, 0x100, 0x33220000)));
    check("a stop, then on", CASE(
        RAM4, START(0x583, 0, 0x100, 4), W(9, D + CTRL, 0x582), RE(20, D + COUNT, 2), RE(20, D + SRC, 8),
        RE(20, D + DST, 0x108), W(20, D + CTRL, 0x583), M(23, 0x108, 0), M(24, 0x108, 3), RE(28, D + STATUS, 3)));
    check("a halfword", CASE(
        S(0, 0, 0x44332211), START(0x381, 2, 0x102, 1), M(4, 0x100, 0x44330000), RE(4, D + SRC, 4),
        RE(4, D + DST, 0x104), RE(4, D + STATUS, 3), START_ON(4, D, 0x381, 1, 0x102, 1), RE(8, D + STATUS, 7)));
    check("MARK", CASE(
        W(0, D + MARK, 1), START(0x591, 0, 0x100, 3), RE(3, D + STATUS, 0), RE(4, D + STATUS, 8), L(4, 1)));
    check("two channels at one instant", CASE(
        RAM4, START(0x401, 0, 0x100, 1), START_ON(0, D1, 0x401, 4, 0x100, 1), M(4, 0x100, 2)));
}

static void errors(void) {
    check("a refused beat", CASE(
        START(0x589, 0, 0x20000000, 2), RE(4, D + STATUS, 4), RE(4, D + COUNT, 2), RE(4, D + CTRL, 0x588), L(4, 1)));
    check("a write refused by state", CASE(
        START(0x589, 0, 0xE000, 2), RE(4, D + STATUS, 4), RE(4, D + COUNT, 1), RE(4, D + SRC, 4),
        RE(4, D + DST, 0xE000), RE(8, D + COUNT, 1)));
    check("the same from a BenchFifo", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 5), START(0x1509, AT(FIFO + RX), 0xE000, 2),
        RE(103, FIFO + FSTATUS, 0x101), RE(104, FIFO + FSTATUS, 0), RE(104, D + STATUS, 4), RE(104, D + COUNT, 1),
        RE(104, D + DST, 0xE000), RE(104, D + CTRL, 0x1508), L(104, 1), RE(204, FIFO + FSTATUS, 0x101)));
    check("a source and a destination that can't be written", CASE(
        S(0, READ_ONLY, 7), START(0x589, READ_ONLY, 0xBFFC, 2), RE(4, D + COUNT, 1), M(4, 0xBFFC, 7),
        RE(7, D + STATUS, 2), RE(8, D + STATUS, 6), RE(8, D + COUNT, 1), RE(8, D + SRC, READ_ONLY + 4)));
    check("a refused start", CASE(START(0x583, 0, 0x100, 0), RE(0, D + STATUS, 4), RE(0, D + CTRL, 0x582)));
    check("a source that isn't aligned", CASE(
        START(0x589, 2, 0x100, 1), RE(3, D + STATUS, 0), RE(4, D + STATUS, 4), RE(4, D + COUNT, 1)));
    check("a byte address that advances in the window", CASE(
        S(0, 0, 0x2211), START(0x189, 0, AT(PORT + CFG0), 2), RE(4, PORT + CFG0, 0x11), RE(4, D + STATUS, 2),
        RE(8, D + STATUS, 6), RE(8, D + COUNT, 1), L(8, 1)));
}

static void requests(void) {
    check("a circle from the source", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 5), START(0x1527, AT(FIFO + RX), 0x100, 4), RE(103, D + COUNT, 4),
        RE(104, D + COUNT, 3), L(204, 1), RE(404, D + COUNT, 4), RE(404, D + STATUS, 3), M(404, 0x10C, 3),
        M(504, 0x100, 4)));
    check("a burst per wrap", CASE(
        RAM8, W(0, CTR + RELOAD, 99), W(0, CTR + CTRL, 1), START(0x35483, 0, AT(PORT + BURST), 8),
        RE(115, PORT + CFG3, 0), RE(116, PORT + CFG3, 4), RE(203, PORT + CFG0, 1), RE(204, PORT + CFG0, 5),
        L(216, 1)));
    /* the wraps before the start and that of its cycle aren't its requests: the first one is at 80 */
    check("a start beside a counter that runs", CASE(
        W(0, CTR + RELOAD, 19), W(0, CTR + CTRL, 1), START_ON(60, D, 0x5581, 0, 0x100, 2), RE(83, D + COUNT, 2),
        RE(84, D + COUNT, 1), RE(103, D + COUNT, 1), RE(104, D + COUNT, 0), RE(104, D + STATUS, 3)));
    /* while READY is 1 neither side of the BenchFifo asks, though STATUS shows an item */
    check("READY makes no request", CASE(
        W(0, FIFO + CTRL, 0x14), START(0x3083, 0, AT(FIFO + TX), 2), START_ON(0, D1, 0x1501, AT(FIFO + RX), 0x100, 2),
        RE(30, FIFO + FSTATUS, 0x101), RE(30, D + COUNT, 2), RE(30, D1 + COUNT, 2), W(30, FIFO + CTRL, 4),
        RE(33, D + COUNT, 2), RE(34, D + COUNT, 1), RE(34, D1 + COUNT, 2)));
    /* the wrap at 40 is held, that at 60 lost */
    check("a lost request", CASE(
        W(0, CTR + RELOAD, 19), W(0, CTR + CTRL, 1), START(0xF5581, 0, 0x100, 64), RE(59, D + STATUS, 0),
        RE(60, D + STATUS, 0x10), RE(84, D + COUNT, 48), RE(88, D + COUNT, 47)));
    /* the wrap at 60 is held, that at 90 lost */
    check("a wrap held over a wait", CASE(
        RAM4, DESCRIPTOR(0x200, 0, 0x100, 1, 0x220, OWN), DESCRIPTOR(0x220, 8, 0x108, 1, 0x200, 0),
        W(0, CTR + RELOAD, 29), W(0, CTR + CTRL, 1), W(0, D + NEXT, 0x200), W(0, D + CTRL, 0x55C1), M(34, 0x210, 1),
        RE(89, D + STATUS, 3), RE(90, D + STATUS, 0x13), S(100, 0x230, OWN), W(100, D + CTRL, 0x55C1),
        M(104, 0x108, 3)));
    /* the item 8 is dropped at the edge of 90, then the beat takes the item 0 */
    check("an arrival at a beat's instant, full", CASE(
        W(0, FIFO + PERIOD, 10), W(0, FIFO + CTRL, 5), START_ON(86, D, 0x1501, AT(FIFO + RX), 0x100, 2),
        RE(89, FIFO + FSTATUS, 0x801), RE(90, FIFO + FSTATUS, 0x703), M(90, 0x100, 0), M(94, 0x104, 1)));
    /* the item 1 goes to channel 0 */
    check("two channels on one item", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 5), START(0x1501, AT(FIFO + RX), 0x100, 2),
        START_ON(0, D1, 0x1501, AT(FIFO + RX), 0x200, 2), RE(104, D + COUNT, 1), RE(104, D1 + COUNT, 1),
        M(204, 0x104, 1), M(204, 0x204, 0)));
    /* 8 places full at 32, the first free at 104 */
    check("a channel that sends", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 4), W(0, FIFO2 + CTRL, 8), START(0x3083, 0, AT(FIFO + TX), 12),
        RE(32, D + COUNT, 4), RE(32, FIFO + FSTATUS, 0x8000), RE(107, D + COUNT, 4), RE(108, D + COUNT, 3),
        RE(408, D + STATUS, 3)));
}

/* The core's access in the cycle in which a request rises comes first: the request is judged by what it leaves. */
static void the_core_at_a_request(void) {
    /* the core gets the item 0, the channel no request; the item 1 moves */
    check("the core takes the item of a request", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 5), START(0x1501, AT(FIFO + RX), 0x100, 2),
        RE(100, FIFO + FSTATUS, 0x101), RE(100, FIFO + RX, 0), RE(100, FIFO + FSTATUS, 0), RE(104, D + COUNT, 2),
        RE(203, D + COUNT, 2), RE(204, D + COUNT, 1), M(204, 0x100, 1)));
    /* the place free at 104 is the core's, the one free at 204 the channel's */
    check("the core takes the place of a request", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 4), W(0, FIFO2 + PERIOD, 1000), W(0, FIFO2 + CTRL, 8),
        START(0x3083, 0, AT(FIFO + TX), 12), RE(104, FIFO + FSTATUS, 0x7000), W(104, FIFO + TX, 0x55),
        RE(104, FIFO + FSTATUS, 0x8000), RE(108, D + COUNT, 4), RE(207, D + COUNT, 4), RE(208, D + COUNT, 3),
        RE(208, FIFO + FSTATUS, 0x8000)));
    check("DMAEN cleared as a request rises", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 5), START(0x1501, AT(FIFO + RX), 0x100, 2), W(100, FIFO + CTRL, 1),
        RE(104, D + COUNT, 2), W(150, FIFO + CTRL, 5), RE(153, D + COUNT, 2), RE(154, D + COUNT, 1)));
    /* the wrap's request stays on channel 0; the stop drops it on channel 1 */
    check("the core at a wrap", CASE(
        RAM4, W(0, CTR + RELOAD, 19), W(0, CTR + CTRL, 1), START(0x5581, 0, 0x100, 2),
        START_ON(0, D1, 0x5581, 0, 0x200, 2), RE(20, CTR + FSTATUS, 1), RE(20, CTR + FSTATUS, 0), W(20, CTR + CTRL, 0),
        W(20, D1 + CTRL, 0x5580), RE(23, D + COUNT, 2), RE(24, D + COUNT, 1), RE(24, D1 + COUNT, 2)));
    /* beyond the table: an advance to the cycle, as a host's timer makes it, judges nothing either: `L` advances */
    check("the core after an advance to its cycle", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 5), START(0x1503, AT(FIFO + RX), 0x100, 1), L(100, 0), L(100, 0),
        RE(100, FIFO + RX, 0), L(104, 0), L(203, 0), L(204, 1), M(204, 0x100, 1)));
}

/* The two descriptors of the lists of 2 blocks, the second's status word SECOND. */
#define TWO_BLOCKS(second)                                                                                             \
    RAM4, DESCRIPTOR(0x200, 0, 0x100, 2, 0x220, OWN), DESCRIPTOR(0x220, 8, 0x108, 2, 0x200, second)

static void lists(void) {
    /* the second block isn't moved, then it is */
    check("a list that waits, and goes on", CASE(
        TWO_BLOCKS(0), W(0, D + NEXT, 0x200), W(0, D + CTRL, 0x5C3), M(7, 0x210, OWN), M(8, 0x210, 1),
        RE(8, D + STATUS, 3), L(8, 1), M(99, 0x108, 0), RE(99, D + NEXT, 0x220), RE(99, D + CTRL, 0x5C3),
        W(100, D + STATUS, 3), S(100, 0x230, OWN), W(100, D + CTRL, 0x5C3), RE(100, D + STATUS, 0),
        M(108, 0x230, 0x101), M(108, 0x10C, 4), RE(108, D + STATUS, 3)));
    check("a list that ends", CASE(
        RAM4, DESCRIPTOR(0x200, 0, 0x100, 1, 0, OWN), W(0, D + NEXT, 0x200), W(0, D + CTRL, 0x5C3), M(4, 0x210, 1),
        RE(4, D + CTRL, 0x5C2), RE(4, D + STATUS, 3)));
    /* the block's number counts from 0 again at the second start */
    check("a list started again", CASE(
        TWO_BLOCKS(OWN), W(0, D + NEXT, 0x200), W(0, D + CTRL, 0x5C1), M(16, 0x210, 1), M(16, 0x230, 0x101),
        W(20, D + CTRL, 0x5C0), S(20, 0x210, OWN), W(20, D + NEXT, 0x200), W(20, D + CTRL, 0x5C1), M(28, 0x210, 1)));
    check("a list with CIRC", CASE(
        RAM4, DESCRIPTOR(0x200, 0, 0x100, 1, 0, OWN), W(0, D + NEXT, 0x200), W(0, D + CTRL, 0x5E1),
        RE(4, D + CTRL, 0x5E0), RE(4, D + COUNT, 0), RE(4, D + SRC, 4)));
    check("a descriptor whose status can't be written", CASE(
        RAM4, DESCRIPTOR(READ_ONLY, 0, 0x100, 1, 0, OWN), W(0, D + NEXT, READ_ONLY), W(0, D + CTRL, 0x5C9),
        RE(0, D + STATUS, 4), RE(0, D + CTRL, 0x5C8), L(0, 1), M(8, 0x100, 0), M(8, READ_ONLY + 16, OWN)));
    /* the status word's target refuses it as the block ends: ERR without DONE, the word as it was, and no further
     * block; the last beat's HALF, of the first block of 1, stands */
    check("a status refused by state", CASE(
        RAM4, DESCRIPTOR(REFUSED, 0, 0x100, 2, 0x220, OWN), DESCRIPTOR(0x220, 8, 0x108, 2, 0, OWN),
        DESCRIPTOR(REFUSED + 0x20, 0, 0x100, 1, 0, OWN), W(0, D + NEXT, REFUSED), W(0, D + CTRL, 0x5CB),
        RE(7, D + STATUS, 2), L(7, 0), RE(8, D + STATUS, 6),
        RE(8, D + CTRL, 0x5CA), L(8, 1), RE(8, D + COUNT, 0), RE(8, D + NEXT, 0x220), M(8, 0x104, 2),
        M(8, REFUSED + 16, OWN), M(20, 0x108, 0), W(20, D + STATUS, 6),
        W(20, D + NEXT, REFUSED + 0x20), W(20, D + CTRL, 0x5C1), RE(24, D + STATUS, 6), RE(24, D + CTRL, 0x5C0)));
    check("a start with NEXT 0", CASE(W(0, D + CTRL, 0x5C1), RE(0, D + STATUS, 4), RE(0, D + CTRL, 0x5C0)));
    check("a list stopped in mid-block", CASE(
        TWO_BLOCKS(OWN), W(0, D + NEXT, 0x200), W(0, D + CTRL, 0x5C1), W(5, D + CTRL, 0x5C0), RE(5, D + COUNT, 1),
        RE(5, D + NEXT, 0x220), W(6, D + CTRL, 0x5C1), RE(10, D + SRC, 0xC), M(10, 0x210, OWN)));
    /* the level is high already at the load */
    check("a paced list that waits", CASE(
        DESCRIPTOR(0x200, AT(FIFO + RX), 0x100, 2, 0x220, OWN), DESCRIPTOR(0x220, AT(FIFO + RX), 0x108, 2, 0x200, 0),
        W(0, FIFO + PERIOD, 10), W(0, FIFO + CTRL, 5), W(0, D + NEXT, 0x200), W(0, D + CTRL, 0x1541), M(24, 0x210, 1),
        RE(60, FIFO + FSTATUS, 0x401), S(60, 0x230, OWN), W(60, D + CTRL, 0x1541), RE(63, D + COUNT, 2),
        RE(64, D + COUNT, 1), M(68, 0x230, 0x101), M(68, 0x10C, 3)));
}

/* Beyond the table. */
static void more(void) {
    check("reset", CASE(
        RE(0, D + CTRL, 0), RE(0, D + SRC, 0), RE(0, D + DST, 0), RE(0, D + COUNT, 0), RE(0, D + STATUS, 0),
        RE(0, D + NEXT, 0), RE(0, D + MARK, 0), W(0, D + 0x1C, 5), RE(0, D + 0x1C, 0), W(0, DMA + 0x200, 5),
        RE(0, DMA + 0x200, 0), L(0, 0)));
    check("CTRL's bits", CASE(W(0, D + CTRL, 0xFFFFFFFEu), RE(0, D + CTRL, 0xFF7FE)));
    /* SIZE 3, REQ 8, and a descriptor's COUNT of 0 */
    check("starts that no beat shows wrong", CASE(
        START(0x609, 0, 0x100, 1), RE(0, D + STATUS, 4), START_ON(0, D1, 0x8409, 0, 0x100, 1), RE(0, D1 + STATUS, 4),
        L(0, 3), DESCRIPTOR(0x200, 0, 0x100, 0, 0x220, OWN), W(0, D + STATUS, 4), W(0, D + NEXT, 0x200),
        W(0, D + CTRL, 0x5C1), RE(0, D + STATUS, 4), M(0, 0x210, OWN)));
    /* a write while EN is 1 changes the enables alone, and the flag set before raises the line with its enable */
    check("writes while EN is 1", CASE(
        RAM4, START(0x581, 0, 0x100, 4), W(5, D + SRC, 0x40), W(5, D + DST, 0x40), W(5, D + COUNT, 9),
        W(5, D + MARK, 2), W(5, D + NEXT, 4), RE(5, D + SRC, 4), RE(5, D + DST, 0x104), RE(5, D + COUNT, 3),
        RE(5, D + MARK, 0), RE(5, D + NEXT, 0), L(8, 0), W(9, D + CTRL, 0xF5005), RE(9, D + CTRL, 0x585), L(9, 1),
        W(10, D + CTRL, 0x581), L(10, 0), RE(16, D + STATUS, 3)));
    check("a descriptor that isn't aligned, in the window, or not routed", CASE(
        W(0, D + NEXT, 0x202), W(0, D + CTRL, 0x5C1), RE(0, D + STATUS, 4), W(0, D + STATUS, 4),
        W(0, D + NEXT, AT(0) - 8), W(0, D + CTRL, 0x5C1), RE(0, D + STATUS, 4), W(0, D + STATUS, 4),
        W(0, D + NEXT, 0xFFF0), W(0, D + CTRL, 0x5C1), RE(0, D + STATUS, 4)));
    /* the next descriptor's error comes beside DONE, and the finished block's status word stands */
    check("an error of the next descriptor", CASE(
        RAM4, DESCRIPTOR(0x200, 0, 0x100, 1, 0x222, OWN), W(0, D + NEXT, 0x200), W(0, D + CTRL, 0x5C9),
        RE(4, D + STATUS, 7), RE(4, D + CTRL, 0x5C8), M(4, 0x210, 1), L(4, 1)));
    /* BenchDma's own slot, as the first beat and as the one that follows CLK's last word; an empty slot */
    check("the window's end for a beat", CASE(
        START(0x509, 0, AT(DMA + SRC), 1), RE(4, D + STATUS, 4), W(4, D + STATUS, 4),
        START_ON(4, D, 0x509, 0, AT(CLK + 0xFFC), 2), RE(8, D + COUNT, 1), RE(8, D + STATUS, 2),
        RE(12, D + STATUS, 6), RE(12, D + COUNT, 1), RE(12, D + CTRL, 0x508),
        START_ON(12, D1, 0x409, 0, AT(0x12000), 1), RE(16, D1 + STATUS, 4)));
    /* a block that runs out of memory: 0xFFFC is the last word */
    check("a block that leaves the bus", CASE(
        START(0x58B, 0, 0xFFF8, 4), RE(8, D + COUNT, 2), RE(11, D + STATUS, 2), RE(12, D + STATUS, 6),
        RE(12, D + COUNT, 2), L(12, 1)));
    /* DMAEN falls after the request is taken: its beat comes, and no further one */
    check("a request once taken stays", CASE(
        W(0, FIFO + PERIOD, 100), W(0, FIFO + CTRL, 5), START(0x1501, AT(FIFO + RX), 0x100, 3), W(101, FIFO + CTRL, 1),
        RE(104, D + COUNT, 2), RE(204, D + COUNT, 2), W(210, FIFO + CTRL, 5), RE(213, D + COUNT, 2),
        RE(214, D + COUNT, 1)));
    check("the second BenchFifo and the other counters", CASE(
        W(0, FIFO2 + PERIOD, 10), W(0, FIFO2 + CTRL, 5), START(0x2401, AT(FIFO2 + RX), 0x100, 1), RE(14, D + STATUS, 3),
        W(20, CTR2 + RELOAD, 9), W(20, CTR2 + CTRL, 1), START_ON(20, D, 0x6401, 0, 0x100, 2), RE(33, D + COUNT, 2),
        RE(34, D + COUNT, 1), RE(44, D + COUNT, 0), W(50, CTR3 + RELOAD, 9), W(50, CTR3 + CTRL, 1),
        START_ON(50, D1, 0x7401, 0, 0x100, 1), RE(63, D1 + COUNT, 1), RE(64, D1 + COUNT, 0)));
    /* the same order at the second BenchFifo, whose slot lies after BenchDma's: the item 8 is dropped, then the beat */
    check("an arrival at a beat's instant at the second BenchFifo", CASE(
        W(0, FIFO2 + PERIOD, 10), W(0, FIFO2 + CTRL, 5), START_ON(86, D, 0x2501, AT(FIFO2 + RX), 0x100, 2),
        RE(90, FIFO2 + FSTATUS, 0x703), M(94, 0x104, 1)));
    /* and at each counter: 5 beats from the wrap at 10, the wrap at 20 held, and that at 30 lost, though the last beat
     * at 30 gives the held one its turn */
    check("a wrap at a request's last beat", CASE(
        W(0, CTR + RELOAD, 9), W(0, CTR + CTRL, 1), START(0x45581, 0, 0x100, 64), RE(29, D + STATUS, 0),
        RE(30, D + STATUS, 0x10)));
    check("a wrap at a request's last beat, counter 1", CASE(
        W(0, CTR2 + RELOAD, 9), W(0, CTR2 + CTRL, 1), START(0x46581, 0, 0x100, 64), RE(29, D + STATUS, 0),
        RE(30, D + STATUS, 0x10)));
    check("a wrap at a request's last beat, counter 2", CASE(
        W(0, CTR3 + RELOAD, 9), W(0, CTR3 + CTRL, 1), START(0x47581, 0, 0x100, 64), RE(29, D + STATUS, 0),
        RE(30, D + STATUS, 0x10)));
    /* the reload at 20 comes before the beat of that instant */
    check("a beat reads a register at its instant", CASE(
        W(0, CTR + RELOAD, 19), W(0, CTR + CTRL, 1), START(0x401, AT(CTR + 0x08), 0x100, 5), M(16, 0x100, 3),
        M(20, 0x100, 19)));
    /* a stop drops a held wrap: the start at 45 has none, and its first beat follows the wrap at 60 */
    check("a stop drops the held wrap", CASE(
        W(0, CTR + RELOAD, 19), W(0, CTR + CTRL, 1), START(0xF5581, 0, 0x100, 64), W(41, D + CTRL, 0xF5580),
        W(45, D + CTRL, 0xF5581), RE(63, D + COUNT, 59), RE(64, D + COUNT, 58)));
}

/* Two channels on a counter each, whose counts differ: the first ends after its block, the second runs on. */
static void events_of_a_channel(void) {
    const char *name = "the beats of each channel";
    struct bench_board *b = run(name, CASE(
        W(0, CTR + RELOAD, 9), W(0, CTR + CTRL, 1), W(0, CTR2 + RELOAD, 4), W(0, CTR2 + CTRL, 1),
        START_ON(0, D, 0x5581, 0, 0x100, 3), START_ON(0, DMA + 0xE0, 0x6021, 0x20, 0x200, 2), RE(60, D + STATUS, 3)));
    counted(name, b, "beats of channel 0", BENCH_BOARD_CHANNEL_BEATS(0), 3);
    counted(name, b, "beats of channel 1", BENCH_BOARD_CHANNEL_BEATS(1), 0);
    counted(name, b, "beats of channel 7", BENCH_BOARD_CHANNEL_BEATS(7), 11);
    counted(name, b, "beats", BENCH_BOARD_BEATS, 14);
    counted(name, b, "beats' bytes", BENCH_BOARD_BEAT_BYTES, 3 * 4 + 11);
    counted(name, b, "a kind past the last", BENCH_BOARD_KINDS, 0);
    free(b);
    /* a refused beat, and a block whose status word is refused, count as neither a beat nor a block */
    name = "the counts of refusals";
    b = run(name, CASE(
        START(0x589, 0, REFUSED, 2), DESCRIPTOR(REFUSED, 0, 0x100, 2, 0, OWN), W(0, D1 + NEXT, REFUSED),
        W(0, D1 + CTRL, 0x5C1), RE(20, D1 + STATUS, 6)));
    counted(name, b, "beats of channel 0", BENCH_BOARD_CHANNEL_BEATS(0), 0);
    counted(name, b, "beats of channel 1", BENCH_BOARD_CHANNEL_BEATS(1), 2);
    counted(name, b, "blocks", BENCH_BOARD_BLOCKS, 0);
    free(b);
}

static void events(void) {
    struct bench_board *b = run("the counts of a block", CASE(
        W(0, D + MARK, 1), START(0x583, 0, 0x100, 4), START_ON(0, D1, 0x1A1, 0, 0x200, 3), RE(24, D + STATUS, 0xB)));
    counted("the counts", b, "beats", BENCH_BOARD_BEATS, 10);
    counted("the counts", b, "beats' bytes", BENCH_BOARD_BEAT_BYTES, 22);
    counted("the counts", b, "blocks", BENCH_BOARD_BLOCKS, 3);
    counted("the counts", b, "halves", BENCH_BOARD_HALVES, 3);
    counted("the counts", b, "marks", BENCH_BOARD_MARKS, 1);
    /* a machine's reset: every channel at reset, and the bus still connected */
    if (!b) return;
    bench_board_reset(b);
    uint32_t v = 1;
    if (bench_board_read(b, D + CTRL, 0, &v) || v || bench_board_lines(b) ||
        bench_board_next(b) != UINT64_MAX || bench_board_events(b, BENCH_BOARD_BEATS)) {
        printf("bench_board_reset: BenchDma isn't at reset after it\n");
        failures++;
    }
    bench_board_write(b, D + COUNT, 0, 1);
    bench_board_write(b, D + CTRL, 0, 0x401);
    if (bench_board_read(b, D + STATUS, 4, &v) || v != 3) {
        printf("bench_board_reset: no block after it\n");
        failures++;
    }
    free(b);
}

int main(void) {
    blocks();
    errors();
    requests();
    the_core_at_a_request();
    lists();
    more();
    events();
    events_of_a_channel();
    return verdict();
}
