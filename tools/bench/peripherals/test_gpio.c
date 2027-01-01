/* The GPIO port's hand-worked cases (specs/architecture/bench-peripherals.md, "The GPIO port"). */
#include "test_cases.h"

enum { MODE = 0x00, SETCLR = 0x10, IDR = 0x14 };
enum { D = DMA, CTRL = 0x00, SRC = 0x04, DST = 0x08, COUNT = 0x0C, STATUS = 0x10 }; /* BenchDma's channel 0 */

/* The keyboard behind the port: PA4 to PA7 its rows, PA14 its play line, PA8 to PA13 its columns. In bench cycles from
 * play's rise, an entry for scan n of K5's list is at (2 n - 1) x 80 000. */
static void key_cases(void) {
    check("the port's SETCLR and IDR", CASE(
        RE(0, PORTA + SETCLR, 0), RE(0, PORTA + IDR, 0), W(0, PORTA + SETCLR, 0x40F0), RE(0, PORTA + SETCLR, 0),
        RE(0, PORTA + IDR, 0x40F0), W(0, PORTA + IDR, 0), RE(0, PORTA + IDR, 0x40F0),
        /* the upper half clears, and wins over the lower one */
        W(1, PORTA + SETCLR, 0x00300010), RE(1, PORTA + IDR, 0x40C0), W(2, PORTA + SETCLR, 0x40C00000),
        RE(2, PORTA + IDR, 0),
        /* the pins of no row and no play read 0 */
        W(3, PORTA + SETCLR, 0xBF0F), RE(3, PORTA + IDR, 0), RE(3, PORTA + MODE, 0)));
    check("the keys of each row", CASE(
        W(0, PORTA + MODE, 0x10005500), W(1, PORTA + SETCLR, 0x4020), RE(2, PORTA + IDR, 0x4020),
        /* play high again: no rise */
        W(100000, PORTA + SETCLR, 0x4000),
        /* scan 2, at 240 001: row 1, column 3 down; a read at its instant comes before it */
        RE(240001, PORTA + IDR, 0x4020), RE(240002, PORTA + IDR, 0x4820),
        /* scan 4, at 560 001: up */
        RE(560001, PORTA + IDR, 0x4820), RE(560002, PORTA + IDR, 0x4020),
        /* scan 5, at 720 001: row 0, column 5 down */
        W(720002, PORTA + SETCLR, 0x00200010), RE(720002, PORTA + IDR, 0x6010),
        /* scan 6, at 880 001: row 1, columns 1 and 4, and row 2, column 0 down */
        W(880002, PORTA + SETCLR, 0x00100020), RE(880002, PORTA + IDR, 0x5220), W(880003, PORTA + SETCLR, 0x40),
        RE(880003, PORTA + IDR, 0x5360), W(880004, PORTA + SETCLR, 0x00600080), RE(880004, PORTA + IDR, 0x4080),
        /* scan 7, at 1 040 001: row 3, column 4 down; with every row high, columns 0, 1, 4, and 5 */
        RE(1040001, PORTA + IDR, 0x4080), RE(1040002, PORTA + IDR, 0x5080), W(1040003, PORTA + SETCLR, 0xF0),
        RE(1040003, PORTA + IDR, 0x73F0),
        /* scan 8, at 1 200 001: every key up */
        RE(1200001, PORTA + IDR, 0x73F0), RE(1200002, PORTA + IDR, 0x40F0)));
    check("play falls and rises", CASE(
        W(1, PORTA + SETCLR, 0x4020), RE(300000, PORTA + IDR, 0x4820), W(300000, PORTA + SETCLR, 0x40000000),
        RE(300000, PORTA + IDR, 0x0020), RE(900000, PORTA + IDR, 0x0020), W(1000000, PORTA + SETCLR, 0x4000),
        RE(1000000, PORTA + IDR, 0x4020), RE(1240000, PORTA + IDR, 0x4020), RE(1240001, PORTA + IDR, 0x4820)));
}

int main(void) {
    /* of the port, the C model has MODE, SETCLR, and IDR alone */
    check("the port", CASE(
        RE(0, PORTA + MODE, 0), W(0, PORTA + MODE, 0xAA), RE(0, PORTA + MODE, 0xAA), X(0, PORTA + 4),
        Y(0, PORTA + 0x0C, 1), X(0, PORTA + 0x18)));
    /* the port's slot past its registers, as an empty one; to a beat too */
    check("past the port's registers", CASE(
        X(0, PORTA + 0x18), X(0, PORTA + 0x80), Y(0, PORTA + 0xFFC, 1), W(0, PORTA + MODE, 5),
        W(0, D + SRC, AT(PORTA + MODE)), W(0, D + DST, 0x100), W(0, D + COUNT, 1), W(0, D + CTRL, 0x401),
        RE(4, D + STATUS, 3), M(4, 0x100, 5), W(4, D + STATUS, 3), W(4, D + SRC, AT(PORTA + 0x18)),
        W(4, D + COUNT, 1), W(4, D + CTRL, 0x401), RE(8, D + STATUS, 4)));
    key_cases();
    return verdict();
}
