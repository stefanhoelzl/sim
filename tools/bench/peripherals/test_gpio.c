/* The GPIO port's hand-worked cases (specs/architecture/bench-peripherals.md, "The GPIO port"). */
#include "test_cases.h"

enum { MODE = 0x00 };
enum { D = DMA, CTRL = 0x00, SRC = 0x04, DST = 0x08, COUNT = 0x0C, STATUS = 0x10 }; /* BenchDma's channel 0 */

int main(void) {
    /* of the port, the C model has MODE alone */
    check("the port", CASE(
        RE(0, PORTA + MODE, 0), W(0, PORTA + MODE, 0xAA), RE(0, PORTA + MODE, 0xAA), X(0, PORTA + 4),
        Y(0, PORTA + 0x10, 1), X(0, PORTA + 0x14)));
    /* the port's slot past its registers, as an empty one; to a beat too */
    check("past the port's registers", CASE(
        X(0, PORTA + 0x18), X(0, PORTA + 0x80), Y(0, PORTA + 0xFFC, 1), W(0, PORTA + MODE, 5),
        W(0, D + SRC, AT(PORTA + MODE)), W(0, D + DST, 0x100), W(0, D + COUNT, 1), W(0, D + CTRL, 0x401),
        RE(4, D + STATUS, 3), M(4, 0x100, 5), W(4, D + STATUS, 3), W(4, D + SRC, AT(PORTA + 0x18)),
        W(4, D + COUNT, 1), W(4, D + CTRL, 0x401), RE(8, D + STATUS, 4)));
    return verdict();
}
