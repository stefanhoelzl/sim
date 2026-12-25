/* The C model's test (specs/architecture/bench-board.md, "Tests"): the hand-worked cases
 * (specs/architecture/bench-board.md, "The bench peripherals' hand-worked cases"), each from reset, against bp_create,
 * bp_read, and bp_write. A wrong rule in the C model would pass both competitors alike, since QEMU and Renode both call
 * it.
 *
 * The register offsets are specs/architecture/bench-board.md's, written here and not taken from the model's
 * header. Each access is {kind, offset, value, checked, expected}: `R` reads and, where checked, expects the value; `W`
 * writes; `X` reads and `Y` writes an offset outside the five blocks, which must return BP_UNMAPPED; `T` reads at a cycle
 * before the last access's, which must return BP_TIME; `@` moves the time to its value and accesses nothing. The k-th
 * access that the model takes is one cycle after the one before it, from the case's first cycle on, but where a `@`
 * says another.
 * No case reads a halfword: bp_read has no width, and each adapter refuses a narrower access. Prints one line per wrong
 * access and exits 1 when any was wrong. */
#include <stdint.h>
#include <stdio.h>

#include "bench_peripherals.h"

enum {
    FLAG = 0x0000, CTR = 0x1000, FIFO = 0x2000, PORT = 0x3000, PORT2 = 0x4000,
    CTRL = 0x00, START = 0x04, DELAY = 0x08, STATUS = 0x0C, DATA = 0x10,     /* BenchFlag */
    RELOAD = 0x04, VALUE = 0x08, UP = 0x10,                                   /* BenchCounter, CTRL and STATUS too */
    PERIOD = 0x04, RX = 0x08, TX = 0x10,                                      /* BenchFifo, CTRL and STATUS too */
    OUT = 0x00, SETCLR = 0x04, CFG0 = 0x08, CFG5 = 0x1C,                      /* BenchPort */
};

struct access {
    char kind;
    uint32_t offset, value;
    int checked;
    uint32_t expected;
};

#define W(off, v) {'W', (off), (v), 0, 0}
#define R(off) {'R', (off), 0, 0, 0}
#define RE(off, want) {'R', (off), 0, 1, (want)}
#define X(off) {'X', (off), 0, 0, 0}
#define Y(off, v) {'Y', (off), (v), 0, 0}
#define T(off) {'T', (off), 0, 0, 0}
#define AT(cycle) {'@', 0, (cycle), 0, 0}
#define END {0, 0, 0, 0, 0}

static int failures;

/* Runs the accesses A on a new state, the first at the cycle T. */
static void run(const char *name, uint64_t t, const struct access *a) {
    struct bp *bp = bp_create();
    if (!bp) {
        printf("%s: no state\n", name);
        failures++;
        return;
    }
    for (int k = 0; a[k].kind; k++) {
        if (a[k].kind == '@') {
            t = a[k].value;
            continue;
        }
        uint32_t got = 0xDEADBEEFu;
        int read = a[k].kind == 'R' || a[k].kind == 'X' || a[k].kind == 'T';
        int r = read ? bp_read(bp, a[k].offset, t, &got) : bp_write(bp, a[k].offset, t, a[k].value);
        int want = a[k].kind == 'X' || a[k].kind == 'Y' ? BP_UNMAPPED : a[k].kind == 'T' ? BP_TIME : 0;
        if (want == 0) t++;
        if (r != want) {
            printf("%s: access %d at +0x%04x returned %d, not %d\n", name, k + 1, (unsigned)a[k].offset, r, want);
            failures++;
        } else if (a[k].checked && got != a[k].expected) {
            printf("%s: access %d reads +0x%04x as 0x%08x, not 0x%08x\n", name, k + 1, (unsigned)a[k].offset,
                   (unsigned)got, (unsigned)a[k].expected);
            failures++;
        }
    }
}

int main(void) {
    /* reset: every register of the five blocks reads 0 but UP, which reads its t (the tenth access, t9) */
    run("reset", 0, (const struct access[]){
        RE(FLAG + CTRL, 0), RE(FLAG + START, 0), RE(FLAG + DELAY, 0), RE(FLAG + STATUS, 0), RE(FLAG + DATA, 0),
        RE(CTR + CTRL, 0), RE(CTR + RELOAD, 0), RE(CTR + VALUE, 0), RE(CTR + STATUS, 0), RE(CTR + UP, 9),
        RE(FIFO + CTRL, 0), RE(FIFO + PERIOD, 0), RE(FIFO + RX, 0), RE(FIFO + STATUS, 0), RE(FIFO + TX, 0),
        RE(PORT + OUT, 0), RE(PORT + SETCLR, 0), RE(PORT + CFG0, 0), RE(PORT + 0x0C, 0), RE(PORT + 0x10, 0),
        RE(PORT + 0x14, 0), RE(PORT + 0x18, 0), RE(PORT + CFG5, 0),
        RE(PORT2 + OUT, 0), RE(PORT2 + SETCLR, 0), RE(PORT2 + CFG0, 0), RE(PORT2 + 0x0C, 0), RE(PORT2 + 0x10, 0),
        RE(PORT2 + 0x14, 0), RE(PORT2 + 0x18, 0), RE(PORT2 + CFG5, 0), END});
    run("F at START plus DELAY", 0, (const struct access[]){
        W(FLAG + DELAY, 3), W(FLAG + START, 0), RE(FLAG + STATUS, 0), RE(FLAG + STATUS, 0),
        RE(FLAG + STATUS, 0xFF01), END});
    run("DELAY 0", 0, (const struct access[]){W(FLAG + START, 0), RE(FLAG + STATUS, 0xFF01), END});
    run("a W1C before F sets", 0, (const struct access[]){
        W(FLAG + DELAY, 3), W(FLAG + START, 0), W(FLAG + STATUS, 1), RE(FLAG + STATUS, 0), RE(FLAG + STATUS, 0xFF01),
        END});
    run("a W1C after F sets", 0, (const struct access[]){
        W(FLAG + START, 0), W(FLAG + STATUS, 0x101), RE(FLAG + STATUS, 0xFE00), END});
    run("a START while pending", 0, (const struct access[]){
        W(FLAG + DELAY, 2), W(FLAG + START, 0), W(FLAG + START, 0), RE(FLAG + STATUS, 0), RE(FLAG + STATUS, 0xFF01),
        END});
    run("BenchFlag's bits", 0, (const struct access[]){
        W(FLAG + CTRL, 0xFFFFFFFFu), RE(FLAG + CTRL, 1), W(FLAG + DELAY, 0xFFFFFFFFu), RE(FLAG + DELAY, 0x01FFFFFFu),
        W(FLAG + DATA, 0x12345678u), RE(FLAG + DATA, 0x12345678u), RE(FLAG + START, 0), END});
    run("a reload, WRAP read once", 0, (const struct access[]){
        W(CTR + RELOAD, 2), W(CTR + CTRL, 1), RE(CTR + VALUE, 1), RE(CTR + VALUE, 0), RE(CTR + VALUE, 2),
        RE(CTR + STATUS, 1), RE(CTR + STATUS, 0), END});
    run("two reloads, one WRAP read", 0, (const struct access[]){
        W(CTR + RELOAD, 1), W(CTR + CTRL, 1), RE(CTR + VALUE, 0), RE(CTR + VALUE, 1), RE(CTR + VALUE, 0),
        RE(CTR + STATUS, 1), RE(CTR + STATUS, 0), END});
    run("a RELOAD write restarts and clears WRAP", 0, (const struct access[]){
        W(CTR + RELOAD, 1), W(CTR + CTRL, 1), RE(CTR + VALUE, 0), RE(CTR + VALUE, 1), W(CTR + RELOAD, 5),
        RE(CTR + STATUS, 0), RE(CTR + VALUE, 3), END});
    run("EN held, set, and other CTRL writes", 0, (const struct access[]){
        W(CTR + RELOAD, 5), W(CTR + CTRL, 1), RE(CTR + VALUE, 4), W(CTR + CTRL, 3), RE(CTR + VALUE, 2),
        W(CTR + CTRL, 0), RE(CTR + VALUE, 1), RE(CTR + VALUE, 1), W(CTR + CTRL, 1), RE(CTR + VALUE, 4),
        RE(CTR + CTRL, 1), END});
    run("UP modulo 2^32", 0xFFFFFFFFull, (const struct access[]){
        RE(CTR + UP, 0xFFFFFFFFu), RE(CTR + UP, 0), END});
    run("READY and the sequence", 0, (const struct access[]){
        RE(FIFO + RX, 0), RE(FIFO + STATUS, 0), W(FIFO + CTRL, 0x10), RE(FIFO + STATUS, 0x101), RE(FIFO + RX, 0),
        RE(FIFO + RX, 1), W(FIFO + CTRL, 0x10), RE(FIFO + RX, 2), W(FIFO + CTRL, 0), RE(FIFO + RX, 0),
        RE(FIFO + STATUS, 0), W(FIFO + CTRL, 0x10), RE(FIFO + RX, 3), END});
    run("BenchFifo's bits", 0, (const struct access[]){
        W(FIFO + CTRL, 0xFFFFFFFFu), RE(FIFO + CTRL, 0x1F), W(FIFO + PERIOD, 0xFFFFFFFFu),
        RE(FIFO + PERIOD, 0xFFFFFFFFu), W(FIFO + TX, 7), W(FIFO + STATUS, 0xFFFFFFFFu), RE(FIFO + STATUS, 0x101),
        RE(FIFO + RX, 0), END});
    run("BenchPort", 0, (const struct access[]){
        W(PORT + OUT, 0xFFFF00F0u), RE(PORT + OUT, 0xF0), W(PORT + SETCLR, 0x00010003u), RE(PORT + OUT, 0xF2),
        RE(PORT + SETCLR, 0), W(PORT + CFG5, 0xFFFFFFFFu), RE(PORT + CFG5, 0xFFFFFFFFu), RE(PORT2 + OUT, 0), END});
    run("faults and offsets with no register", 0, (const struct access[]){
        X(0xF000), X(0x1F000), RE(FLAG + 0x14, 0), W(FLAG + 0xFFC, 5), RE(CTR + UP, 2), END});
    /* beyond the note's table: the window's end, an unaligned offset, and an empty slot's write, none at a cycle of its own */
    run("the window's end and unaligned offsets", 0, (const struct access[]){
        X(0x5000), Y(0xF000, 1), Y(0x1F004, 1), X(0xFFFFFFFCu), X(CTR + UP + 2), RE(CTR + UP, 0), END});
    run("one clock for the five", 0, (const struct access[]){
        W(FLAG + DELAY, 2), W(FLAG + START, 0), RE(PORT + OUT, 0), RE(PORT2 + OUT, 0), RE(FLAG + STATUS, 0xFF01),
        END});
    /* F sets 100 cycles after the START at 10; the counter's 1 005 steps since 200 are 100 reloads and 5 steps */
    run("time that passes without an access", 0, (const struct access[]){
        W(FLAG + DELAY, 100), AT(10), W(FLAG + START, 0), AT(109), RE(FLAG + STATUS, 0), RE(FLAG + STATUS, 0xFF01),
        AT(199), W(CTR + RELOAD, 9), W(CTR + CTRL, 1), AT(1205), RE(CTR + VALUE, 4), AT(1205), RE(CTR + STATUS, 1),
        AT(1209), RE(CTR + STATUS, 0), RE(CTR + STATUS, 1), AT(5000), RE(CTR + UP, 5000), END});
    /* in their order: DELAY 0's F, the restart, WRAP read once, and the sequence */
    run("two accesses at one instant", 0, (const struct access[]){
        AT(5), W(FLAG + START, 0), AT(5), RE(FLAG + STATUS, 0xFF01), AT(5), W(CTR + RELOAD, 2), AT(5),
        W(CTR + CTRL, 1), AT(5), RE(CTR + VALUE, 2), AT(8), RE(CTR + VALUE, 2), AT(8), RE(CTR + STATUS, 1), AT(8),
        RE(CTR + STATUS, 0), AT(8), RE(CTR + UP, 8), AT(8), RE(CTR + UP, 8), AT(8), W(FIFO + CTRL, 0x10), AT(8),
        RE(FIFO + RX, 0), AT(8), RE(FIFO + RX, 1), END});
    /* refused at every block, and nothing changes: the next access is at the last one's cycle */
    run("time backwards", 0, (const struct access[]){
        AT(10), RE(CTR + UP, 10), AT(9), T(CTR + UP), T(FLAG + STATUS), T(FIFO + RX), T(PORT + OUT), X(0xF000), AT(10),
        RE(CTR + UP, 10), END});
    /* bp_reset: the state back at reset in place, its time 0 again */
    struct bp *bp = bp_create();
    uint32_t v = 0;
    if (!bp || bp_write(bp, FLAG + START, 0, 0) || bp_write(bp, PORT + OUT, 1, 5) ||
        bp_write(bp, FIFO + CTRL, 2, 0x10)) {
        printf("bp_reset: set-up failed\n");
        failures++;
    } else {
        bp_reset(bp);
        uint32_t offsets[] = {FLAG + STATUS, PORT + OUT, FIFO + CTRL, CTR + UP};
        for (int k = 0; k < 4; k++)
            if (bp_read(bp, offsets[k], (uint64_t)k, &v) || v != (offsets[k] == CTR + UP ? 3u : 0u)) {
                printf("bp_reset: +0x%04x reads 0x%08x after it\n", (unsigned)offsets[k], (unsigned)v);
                failures++;
            }
    }
    if (failures) printf("%d wrong accesses\n", failures);
    return failures ? 1 : 0;
}
