/* The sig C model's test (specs/planned/connections/sigbench-competitors.md, "Tool tests"): the note's hand-worked
 * cases, each from reset, against sp_create, sp_read, and sp_write, and sp_events after the wrap, the chain, and the
 * byte. A wrong rule in the C model would pass both competitors alike, since QEMU and Renode both call it.
 *
 * The register offsets are the note's, written here and not taken from bench/firmware/sigbench/sig_regs.h. Each access
 * is {kind, instant, offset, value, checked, expected}: `R` reads and, where checked, expects the value; `W` writes;
 * `X` reads and `Y` writes an offset outside the nine blocks, which must return SP_UNMAPPED; `T` reads at an instant
 * before the previous access's, which must return SP_TIME. Prints one line per wrong access and exits 1 when any was
 * wrong. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#include "sig_peripherals.h"

enum {
    TIM0 = 0x0000, TIM1 = 0x1000, TIM2 = 0x2000, TIM3 = 0x3000, UART0 = 0x4000, UART1 = 0x5000, ADC = 0x6000,
    MX = 0x7000, CLK = 0x8000,
    /* a timer */
    CTRL = 0x00, PSC = 0x04, ARR = 0x08, CNT = 0x0C, SR = 0x10, EGR = 0x14, CCR = 0x18, CAPT = 0x1C, CAPN = 0x20,
    BURST = 0x24, TABLE = 0x40,
    /* a UART (SR as a timer's) */
    CR = 0x00, BRR = 0x04, TDR = 0x08, RDR = 0x0C, RXCNT = 0x14, TXCNT = 0x18,
    /* the converter (CTRL and SR as a timer's) */
    START = 0x04, DR = 0x08, COUNT = 0x0C, LVL = 0x14,
    /* the matrix (CTRL as a timer's) */
    ROW = 0x04, COL = 0x08, SCANS = 0x0C,
    /* the clock block */
    SRC = 0x00, DIV = 0x04, CSR = 0x08, ENR = 0x0C,
};

struct access {
    char kind;
    uint64_t at;
    uint32_t offset, value;
    int checked;
    uint32_t expected;
};

#define W(t, off, v) {'W', (t), (off), (v), 0, 0}
#define R(t, off) {'R', (t), (off), 0, 0, 0}
#define RE(t, off, want) {'R', (t), (off), 0, 1, (want)}
#define X(t, off) {'X', (t), (off), 0, 0, 0}
#define Y(t, off, v) {'Y', (t), (off), (v), 0, 0}
#define T(t, off) {'T', (t), (off), 0, 0, 0}
#define END {0, 0, 0, 0, 0, 0}

static int failures;

/* Runs the accesses A on a new state; returns the state for sp_events, or NULL. */
static struct sp *run(const char *name, const struct access *a) {
    struct sp *sp = sp_create();
    if (!sp) {
        printf("%s: no state\n", name);
        failures++;
        return NULL;
    }
    for (int k = 0; a[k].kind; k++) {
        uint32_t got = 0xDEADBEEFu;
        int read = a[k].kind == 'R' || a[k].kind == 'X' || a[k].kind == 'T';
        int r = read ? sp_read(sp, a[k].offset, a[k].at, &got) : sp_write(sp, a[k].offset, a[k].at, a[k].value);
        int want = a[k].kind == 'X' || a[k].kind == 'Y' ? SP_UNMAPPED : a[k].kind == 'T' ? SP_TIME : 0;
        if (r != want) {
            printf("%s: access %d at +0x%04x @%llu returned %d, not %d\n", name, k + 1, (unsigned)a[k].offset,
                   (unsigned long long)a[k].at, r, want);
            failures++;
        } else if (r == 0 && a[k].checked && got != a[k].expected) {
            printf("%s: access %d reads +0x%04x @%llu as 0x%08x, not 0x%08x\n", name, k + 1, (unsigned)a[k].offset,
                   (unsigned long long)a[k].at, (unsigned)got, (unsigned)a[k].expected);
            failures++;
        } else if (r != 0 && got != 0xDEADBEEFu) {
            printf("%s: access %d wrote the value of a refused read\n", name, k + 1);
            failures++;
        }
    }
    return sp;
}

static void check(const char *name, struct sp *sp, const char *what, int kind, uint64_t want) {
    if (!sp) return;
    uint64_t got = sp_events(sp, kind);
    if (got != want) {
        printf("%s: %llu events of %s, not %llu\n", name, (unsigned long long)got, what, (unsigned long long)want);
        failures++;
    }
}

static void done(struct sp *sp) { free(sp); }

int main(void) {
    struct sp *sp;
    /* reset: every register 0, but each timer's ARR 0xFFFF_FFFF, each UART's SR 3, and CLK.ENR 0xF */
    done(run("reset", (const struct access[]){
        RE(0, TIM0 + CTRL, 0), RE(0, TIM0 + PSC, 0), RE(0, TIM0 + ARR, 0xFFFFFFFFu), RE(0, TIM0 + CNT, 0),
        RE(0, TIM0 + SR, 0), RE(0, TIM0 + EGR, 0), RE(0, TIM0 + CCR, 0), RE(0, TIM0 + CAPT, 0), RE(0, TIM0 + CAPN, 0),
        RE(0, TIM0 + BURST, 0), RE(0, TIM0 + TABLE, 0), RE(0, TIM0 + TABLE + 0x3C, 0),
        RE(0, TIM1 + ARR, 0xFFFFFFFFu), RE(0, TIM1 + CNT, 0), RE(0, TIM1 + SR, 0),
        RE(0, TIM2 + ARR, 0xFFFFFFFFu), RE(0, TIM2 + CTRL, 0), RE(0, TIM2 + CAPN, 0),
        RE(0, TIM3 + ARR, 0xFFFFFFFFu), RE(0, TIM3 + CCR, 0), RE(0, TIM3 + TABLE + 0x20, 0),
        RE(0, UART0 + CR, 0), RE(0, UART0 + BRR, 0), RE(0, UART0 + TDR, 0), RE(0, UART0 + RDR, 0), RE(0, UART0 + SR, 3),
        RE(0, UART0 + RXCNT, 0), RE(0, UART0 + TXCNT, 0),
        RE(0, UART1 + CR, 0), RE(0, UART1 + BRR, 0), RE(0, UART1 + TDR, 0), RE(0, UART1 + RDR, 0), RE(0, UART1 + SR, 3),
        RE(0, UART1 + RXCNT, 0), RE(0, UART1 + TXCNT, 0),
        RE(0, ADC + CTRL, 0), RE(0, ADC + START, 0), RE(0, ADC + DR, 0), RE(0, ADC + COUNT, 0), RE(0, ADC + SR, 0),
        RE(0, ADC + LVL, 0),
        RE(0, MX + CTRL, 0), RE(0, MX + ROW, 0), RE(0, MX + COL, 0), RE(0, MX + SCANS, 0),
        RE(0, CLK + SRC, 0), RE(0, CLK + DIV, 0), RE(0, CLK + CSR, 0), RE(0, CLK + ENR, 0xF), END}));
    sp = run("a wrap", (const struct access[]){
        W(0, TIM0 + ARR, 99), W(0, TIM0 + CTRL, 1), RE(99, TIM0 + CNT, 99), RE(100, TIM0 + CNT, 0),
        RE(100, TIM0 + SR, 1), RE(101, TIM0 + SR, 0), END});
    check("a wrap", sp, "TIM0's wraps", SP_WRAP(0), 1);
    check("a wrap", sp, "TIM0's matches", SP_MATCH(0), 0);
    done(sp);
    done(run("an overrun", (const struct access[]){
        W(0, TIM0 + ARR, 99), W(0, TIM0 + CTRL, 1), RE(99, TIM0 + CNT, 99), RE(200, TIM0 + SR, 0x101), END}));
    done(run("a forced update", (const struct access[]){
        W(0, TIM0 + ARR, 99), W(0, TIM0 + CTRL, 1), W(50, TIM0 + ARR, 9), W(50, TIM0 + EGR, 1),
        RE(59, TIM0 + CNT, 9), RE(60, TIM0 + CNT, 0), RE(60, TIM0 + SR, 1), END}));
    done(run("32.768 kHz", (const struct access[]){
        W(1000, TIM3 + CTRL, 3), RE(4882, TIM3 + CNT, 0), RE(4883, TIM3 + CNT, 1), RE(14649, TIM3 + CNT, 3), END}));
    done(run("CMPOK", (const struct access[]){
        W(1000, TIM3 + CTRL, 3), W(1000, TIM3 + CCR, 5), RE(14648, TIM3 + SR, 0), RE(14649, TIM3 + SR, 4),
        RE(24415, TIM3 + SR, 2), END}));
    done(run("48 MHz, PSC 2", (const struct access[]){
        W(0, TIM1 + PSC, 2), W(0, TIM1 + CTRL, 5), RE(9, TIM1 + CNT, 0), RE(10, TIM1 + CNT, 1), RE(30, TIM1 + CNT, 3),
        END}));
    done(run("a start between ticks", (const struct access[]){
        W(5, TIM1 + CTRL, 5), RE(6, TIM1 + CNT, 0), RE(7, TIM1 + CNT, 1), RE(10, TIM1 + CNT, 2), END}));
    done(run("a compare moved earlier", (const struct access[]){
        W(0, TIM0 + CTRL, 0x11), W(0, TIM0 + CCR, 500), W(10, TIM0 + CCR, 300), RE(300, TIM0 + SR, 6),
        RE(300, TIM0 + CAPN, 1), RE(300, TIM0 + CAPT, 300), END}));
    done(run("a compare moved later", (const struct access[]){
        W(0, TIM0 + CTRL, 1), W(0, TIM0 + CCR, 300), W(100, TIM0 + CCR, 500), RE(300, TIM0 + SR, 4),
        RE(500, TIM0 + SR, 2), END}));
    done(run("a compare behind the count", (const struct access[]){
        W(0, TIM0 + ARR, 999), W(0, TIM0 + CTRL, 1), W(310, TIM0 + CCR, 200), RE(400, TIM0 + SR, 4),
        RE(1200, TIM0 + SR, 3), END}));
    /* edges at 1000, 1100, 1267, 1467: TIM1 starts at TIM0's update, its burst of 2 ends at 1534 */
    sp = run("the chain", (const struct access[]){
        W(0, TIM2 + CTRL, 0x25), W(0, TIM1 + ARR, 79), W(0, TIM1 + TABLE, 30), W(0, TIM1 + TABLE + 4, 60),
        W(0, TIM1 + BURST, 2), W(0, TIM1 + CTRL, 0xD), W(0, TIM0 + ARR, 999), W(0, TIM0 + CTRL, 1),
        RE(1600, TIM2 + CAPN, 4), RE(1600, TIM2 + CAPT, 300), RE(1600, TIM2 + CAPT, 330), RE(1600, TIM2 + CAPT, 380),
        RE(1600, TIM2 + CAPT, 440), RE(1600, TIM2 + CAPN, 0), END});
    check("the chain", sp, "TIM0's wraps", SP_WRAP(0), 1);
    check("the chain", sp, "TIM1's wraps", SP_WRAP(1), 2);
    check("the chain", sp, "TIM1's matches", SP_MATCH(1), 2);
    check("the chain", sp, "TIM2's captures", SP_CAPTURE(2), 4);
    check("the chain", sp, "TIM2's wraps", SP_WRAP(2), 0);
    done(sp);
    sp = run("a byte at a matching baud", (const struct access[]){
        W(0, UART0 + BRR, 1389), W(0, UART1 + BRR, 1389), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(1000, UART0 + TDR, 0x55), RE(14194, UART1 + RXCNT, 0), RE(14195, UART1 + RXCNT, 1),
        RE(14195, UART1 + RDR, 0x55), RE(27390, UART1 + SR, 3), RE(27391, UART1 + SR, 7), END});
    check("a byte at a matching baud", sp, "UART1's bytes", SP_BYTE(1), 1);
    check("a byte at a matching baud", sp, "UART0's bytes", SP_BYTE(0), 0);
    done(sp);
    done(run("a byte at a faster receiver", (const struct access[]){
        W(0, UART0 + BRR, 1389), W(0, UART1 + BRR, 320), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(1000, UART0 + TDR, 0x00), RE(4039, UART1 + RXCNT, 0), RE(4040, UART1 + RXCNT, 1),
        RE(4040, UART1 + RDR, 0x100), RE(16700, UART1 + SR, 3), RE(16701, UART1 + SR, 7), END}));
    done(run("a full receive FIFO", (const struct access[]){
        W(0, UART0 + BRR, 16), W(0, UART1 + BRR, 16), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0),
        W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0),
        W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0),
        W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), RE(2712, UART1 + SR, 0x103), RE(2712, UART1 + RXCNT, 16), END}));
    done(run("triggered codes", (const struct access[]){
        W(0, ADC + CTRL, 3), W(0, TIM0 + ARR, 7999), W(0, TIM0 + CTRL, 1), RE(11720, ADC + COUNT, 0),
        RE(19721, ADC + COUNT, 2), RE(19721, ADC + DR, 3), RE(19721, ADC + DR, 6), END}));
    sp = run("back to back", (const struct access[]){
        W(0, ADC + CTRL, 5), RE(11162, ADC + COUNT, 2), RE(11163, ADC + COUNT, 3), RE(11163, ADC + DR, 0),
        RE(11163, ADC + DR, 1), RE(11163, ADC + DR, 2), END});
    check("back to back", sp, "codes", SP_CODE, 3);
    done(sp);
    done(run("a held level", (const struct access[]){
        W(0, ADC + LVL, 1650000), W(0, ADC + CTRL, 9), W(0, ADC + START, 1), RE(3721, ADC + DR, 2048), END}));
    done(run("the matrix", (const struct access[]){
        W(0, MX + CTRL, 1), W(0, TIM3 + ARR, 99), W(0, TIM3 + CTRL, 1), W(0, MX + ROW, 1), RE(199, MX + COL, 0),
        RE(200, MX + COL, 8), RE(400, MX + COL, 0), RE(400, MX + SCANS, 4), END}));
    /* 30 ticks at 48 MHz up to the switch at 100, 75 at 120 MHz after */
    sp = run("a switch", (const struct access[]){
        W(0, TIM0 + CTRL, 7), W(0, TIM3 + ARR, 99), W(0, TIM3 + CTRL, 1), W(50, CLK + SRC, 1), RE(99, CLK + CSR, 0),
        RE(100, CLK + CSR, 3), RE(200, TIM0 + CNT, 105), END});
    check("a switch", sp, "switches", SP_SWITCH, 1);
    done(sp);
    done(run("a gate", (const struct access[]){
        W(0, CLK + ENR, 7), W(0, TIM3 + ARR, 5), RE(0, TIM3 + ARR, 0), W(0, CLK + ENR, 0xF),
        RE(0, TIM3 + ARR, 0xFFFFFFFFu), END}));
    done(run("time backwards", (const struct access[]){RE(10, TIM0 + CNT, 0), T(9, TIM0 + CNT), END}));
    /* a divider: 30 ticks at 48 MHz up to the switch at 100, then every second one, 15 of the 30 after */
    done(run("a divider", (const struct access[]){
        W(0, TIM0 + CTRL, 7), W(0, TIM3 + ARR, 99), W(0, TIM3 + CTRL, 1), W(0, CLK + DIV, 1), RE(100, CLK + CSR, 1),
        RE(200, TIM0 + CNT, 45), END}));
    /* a parity error: 0x00 without parity into a receiver with it, whose parity sample, 1 of the stop bit, differs;
     * the stop sample at 1000 + floor(1389 x 21 / 2) is the idle line's 1 */
    done(run("a parity error", (const struct access[]){
        W(0, UART0 + BRR, 1389), W(0, UART1 + BRR, 1389), W(0, UART0 + CR, 1), W(0, UART1 + CR, 3),
        W(1000, UART0 + TDR, 0x00), RE(15583, UART1 + RXCNT, 0), RE(15584, UART1 + RXCNT, 1),
        RE(15584, UART1 + RDR, 0x200), END}));
    /* an edge of TIM0's output every 5 cycles from 0 into TIM1's FIFO: the 33rd, at 160, finds it full */
    done(run("a full capture FIFO", (const struct access[]){
        W(0, TIM1 + CTRL, 0x21), W(0, TIM0 + ARR, 9), W(0, TIM0 + CCR, 5), W(0, TIM0 + CTRL, 1),
        RE(155, TIM1 + SR, 0), RE(155, TIM1 + CAPN, 32), RE(160, TIM1 + SR, 0x100), RE(160, TIM1 + CAPN, 32), END}));
    done(run("a full transmit FIFO", (const struct access[]){
        W(0, UART0 + BRR, 16), W(0, UART0 + CR, 1),
        W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0),
        W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0),
        W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0),
        W(0, UART0 + TDR, 0), W(0, UART0 + TDR, 0), RE(0, UART0 + SR, 0), W(0, UART0 + TDR, 0),
        RE(0, UART0 + SR, 0x100), RE(0, UART0 + TXCNT, 16), END}));
    done(run("a start during a conversion", (const struct access[]){
        W(0, ADC + CTRL, 1), W(0, ADC + START, 1), W(100, ADC + START, 1), RE(100, ADC + SR, 0x100),
        RE(3721, ADC + SR, 1), RE(3721, ADC + COUNT, 1), END}));
    /* codes at 3 721 k: the 16th at 59 536, the 32nd at 119 072, the 33rd dropped */
    done(run("a full ring", (const struct access[]){
        W(0, ADC + CTRL, 5), RE(59535, ADC + SR, 1), RE(59536, ADC + SR, 3), RE(119071, ADC + SR, 1),
        RE(119072, ADC + SR, 5), RE(122793, ADC + SR, 0x100), RE(122793, ADC + COUNT, 32), END}));
    done(run("EN falling", (const struct access[]){
        W(0, ADC + CTRL, 5), W(100, ADC + CTRL, 0), RE(3720, ADC + COUNT, 0), RE(3721, ADC + COUNT, 1),
        RE(7442, ADC + COUNT, 1), END}));
    done(run("the clamp", (const struct access[]){
        W(0, ADC + LVL, 3400000), W(0, ADC + CTRL, 9), W(0, ADC + START, 1), RE(3721, ADC + DR, 4095), END}));
    /* tau 32 x 160 000 + 2 420: 1 600 000 + floor(-50 000 x 2 420 / 160 000) = 1 599 243 uV, code 1 984 */
    done(run("the falling half", (const struct access[]){
        W(0, ADC + CTRL, 1), W(5122420, ADC + START, 1), RE(5126141, ADC + DR, 1984), END}));
    /* switches at 100 and 200 */
    done(run("SWF again", (const struct access[]){
        W(0, TIM3 + ARR, 99), W(0, TIM3 + CTRL, 1), W(0, CLK + SRC, 1), W(150, CLK + SRC, 0),
        RE(200, CLK + CSR, 0x101), END}));
    /* the switch at 50, TIM0's update on the bus clock at 100 */
    done(run("a bus timer's update under SWF", (const struct access[]){
        W(0, TIM0 + ARR, 29), W(0, TIM0 + CTRL, 7), W(0, TIM3 + ARR, 49), W(0, TIM3 + CTRL, 1), W(0, CLK + DIV, 0),
        RE(100, CLK + CSR, 0x101), END}));
    /* the start sample at 1 050 sees the line high again */
    done(run("a start sample of 1", (const struct access[]){
        W(0, UART0 + BRR, 16), W(0, UART1 + BRR, 100), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(1000, UART0 + TDR, 0xFF), RE(3000, UART1 + RXCNT, 0), END}));
    done(run("BRR below 16", (const struct access[]){
        W(0, UART0 + BRR, 1), W(0, UART1 + BRR, 1), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(0, UART0 + TDR, 0x55), RE(151, UART1 + RXCNT, 0), RE(152, UART1 + RXCNT, 1), RE(152, UART1 + RDR, 0x55),
        END}));
    done(run("writes during a frame", (const struct access[]){
        W(0, UART0 + BRR, 16), W(0, UART1 + BRR, 16), W(0, UART0 + CR, 1), W(0, UART1 + CR, 1),
        W(0, UART0 + TDR, 0x00), W(10, UART0 + BRR, 1000), W(10, UART0 + CR, 3), W(10, UART1 + BRR, 1000),
        RE(152, UART1 + RXCNT, 1), RE(152, UART1 + RDR, 0), RE(160, UART0 + SR, 3), RE(5000, UART1 + RXCNT, 0), END}));
    done(run("no trigger at a forced update", (const struct access[]){
        W(0, TIM1 + CTRL, 9), W(0, TIM0 + CTRL, 1), W(50, TIM0 + EGR, 1), RE(60, TIM1 + CNT, 0), END}));
    /* scan 2 at 600 after the restart */
    done(run("the matrix again", (const struct access[]){
        W(0, MX + CTRL, 1), W(0, TIM3 + ARR, 99), W(0, TIM3 + CTRL, 1), W(0, MX + ROW, 1), RE(400, MX + SCANS, 4),
        W(450, MX + CTRL, 0), W(450, MX + CTRL, 1), RE(450, MX + SCANS, 0), RE(600, MX + COL, 8), END}));
    /* the window's end, an unaligned offset, and offsets naming no register, none refused but outside the blocks */
    done(run("faults and offsets with no register", (const struct access[]){
        X(0, 0x9000), Y(0, 0x9000, 1), X(0, TIM0 + CNT + 2), Y(0, UART0 + TDR + 1, 1), X(0, 0xFFFFFFFCu),
        RE(0, TIM0 + 0x28, 0), W(0, TIM0 + 0x28, 5), RE(0, TIM0 + 0x28, 0), RE(0, CLK + 0xFFC, 0),
        W(0, CLK + 0xFFC, 1), RE(0, UART0 + 0x1C, 0), END}));
    /* sp_reset: the state back at reset in place, its time 0 again */
    sp = sp_create();
    uint32_t v = 0;
    if (!sp || sp_write(sp, TIM0 + ARR, 0, 9) || sp_write(sp, TIM0 + CTRL, 0, 1) || sp_read(sp, TIM0 + SR, 50, &v)) {
        printf("sp_reset: set-up failed\n");
        failures++;
    } else {
        sp_reset(sp);
        if (sp_read(sp, TIM0 + ARR, 0, &v) || v != 0xFFFFFFFFu || sp_read(sp, TIM0 + CNT, 5, &v) || v != 0 ||
            sp_events(sp, SP_WRAP(0)) != 0) {
            printf("sp_reset: TIM0 isn't at reset after it\n");
            failures++;
        }
    }
    done(sp);
    if (failures) printf("%d wrong accesses\n", failures);
    return failures ? 1 : 0;
}
