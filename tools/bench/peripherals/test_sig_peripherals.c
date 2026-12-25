/* The sig C model's test (specs/architecture/bench-board.md, "Tests"): the hand-worked cases, each from reset, against
 * sp_create, sp_read, and sp_write, and sp_events after the wrap and the chain. A wrong rule in the C model would pass
 * both competitors alike, since QEMU and Renode both call it.
 *
 * The register offsets are the note's, written here and not taken from bench/firmware/sigbench/sig_regs.h. Each access
 * is {kind, instant, offset, value, checked, expected}: `R` reads and, where checked, expects the value; `W` writes;
 * `X` reads and `Y` writes an offset outside the six blocks, which must return SP_UNMAPPED; `T` reads at an instant
 * before the previous access's, which must return SP_TIME. Prints one line per wrong access and exits 1 when any was
 * wrong. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#include "sig_peripherals.h"

enum {
    TIM0 = 0x0000, TIM1 = 0x1000, TIM2 = 0x2000, TIM3 = 0x3000, ADC = 0x4000, CLK = 0x5000,
    /* a timer */
    CTRL = 0x00, PSC = 0x04, ARR = 0x08, CNT = 0x0C, SR = 0x10, EGR = 0x14, CCR = 0x18, CAPT = 0x1C, CAPN = 0x20,
    BURST = 0x24, TABLE = 0x40,
    /* the converter (CTRL and SR as a timer's) */
    START = 0x04, DR = 0x08, COUNT = 0x0C, LVL = 0x14,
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

/* One read of a rate's case: the word at OFFSET at the count of instructions AT must return RESULT, and WANT where
 * that is 0. */
static void reads(const char *name, struct sp *sp, uint64_t at, uint32_t offset, int result, uint32_t want) {
    uint32_t got = 0;
    int r = sp_read(sp, offset, at, &got);
    if (r != result || (r == 0 && got != want)) {
        printf("%s: +0x%04x at the count %llu returned %d and 0x%08x, not %d and 0x%08x\n", name, (unsigned)offset,
               (unsigned long long)at, r, (unsigned)got, result, (unsigned)want);
        failures++;
    }
}

/* The rate (sp_rate): the access's instant is a count of instructions, which the model turns into bench cycles. TIM0
 * on the bench clock from 0 shows the cycle in CNT. */
static void rate_cases(void) {
    struct sp *sp = sp_create();
    if (!sp || sp_rate(sp, 7, 4) || sp_write(sp, TIM0 + CTRL, 0, 1)) {
        printf("the rate: set-up failed\n");
        failures++;
        done(sp);
        return;
    }
    /* 7 cycles per 4 instructions: floor(7 n / 4) */
    reads("the rate 7 to 4", sp, 0, TIM0 + CNT, 0, 0);
    reads("the rate 7 to 4", sp, 1, TIM0 + CNT, 0, 1);
    reads("the rate 7 to 4", sp, 3, TIM0 + CNT, 0, 5);
    reads("the rate 7 to 4", sp, 4, TIM0 + CNT, 0, 7);
    reads("time backwards at a rate", sp, 3, TIM0 + CNT, SP_TIME, 0);
    /* sp_cycle: the conversion that an adapter passes to membench's model, with no access */
    if (sp_cycle(sp, 3) != 5 || sp_cycle(sp, 4) != 7 || sp_cycle(sp, UINT64_MAX) != UINT64_MAX) {
        printf("sp_cycle: not floor(7 n / 4), held at 2^64 - 1\n");
        failures++;
    }
    /* a 0 on either side is refused, and the rate stays */
    if (!sp_rate(sp, 0, 4) || !sp_rate(sp, 7, 0) || !sp_rate(sp, 0, 0)) {
        printf("a rate of 0: not refused\n");
        failures++;
    }
    reads("after a refused rate", sp, 8, TIM0 + CNT, 0, 14);
    /* a machine's reset keeps the rate */
    sp_reset(sp);
    if (sp_write(sp, TIM0 + CTRL, 0, 1)) failures++;
    reads("the rate after sp_reset", sp, 4, TIM0 + CNT, 0, 7);
    /* a write's instant takes the rate too: a start at the count 4 is at the cycle 7, so the count 8, the cycle 14,
     * shows 7 */
    sp_reset(sp);
    if (sp_write(sp, TIM0 + CTRL, 4, 1)) failures++;
    reads("a write at a rate", sp, 8, TIM0 + CNT, 0, 7);
    /* floor((2^64 - 1) x 7 / 4) passes 64 bits: held at 2^64 - 1, where a count of one tick per 2^32 cycles shows
     * 0xFFFF_FFFF, its update one cycle later. The product's low 64 bits would show another count. */
    sp_reset(sp);
    if (sp_write(sp, TIM0 + PSC, 0, 0xFFFFFFFFu) || sp_write(sp, TIM0 + CTRL, 0, 1)) failures++;
    reads("a count past 64 bits", sp, UINT64_MAX, TIM0 + CNT, 0, 0xFFFFFFFFu);
    reads("a count past 64 bits", sp, UINT64_MAX, TIM0 + SR, 0, 0);
    done(sp);
}

int main(void) {
    struct sp *sp;
    /* reset: every register 0, but each timer's ARR 0xFFFF_FFFF and CLK.ENR 0xF */
    done(run("reset", (const struct access[]){
        RE(0, TIM0 + CTRL, 0), RE(0, TIM0 + PSC, 0), RE(0, TIM0 + ARR, 0xFFFFFFFFu), RE(0, TIM0 + CNT, 0),
        RE(0, TIM0 + SR, 0), RE(0, TIM0 + EGR, 0), RE(0, TIM0 + CCR, 0), RE(0, TIM0 + CAPT, 0), RE(0, TIM0 + CAPN, 0),
        RE(0, TIM0 + BURST, 0), RE(0, TIM0 + TABLE, 0), RE(0, TIM0 + TABLE + 0x3C, 0),
        RE(0, TIM1 + ARR, 0xFFFFFFFFu), RE(0, TIM1 + CNT, 0), RE(0, TIM1 + SR, 0),
        RE(0, TIM2 + ARR, 0xFFFFFFFFu), RE(0, TIM2 + CTRL, 0), RE(0, TIM2 + CAPN, 0),
        RE(0, TIM3 + ARR, 0xFFFFFFFFu), RE(0, TIM3 + CCR, 0), RE(0, TIM3 + TABLE + 0x20, 0),
        RE(0, ADC + CTRL, 0), RE(0, ADC + START, 0), RE(0, ADC + DR, 0), RE(0, ADC + COUNT, 0), RE(0, ADC + SR, 0),
        RE(0, ADC + LVL, 0),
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
    /* an edge of TIM0's output every 5 cycles from 0 into TIM1's FIFO: the 33rd, at 160, finds it full */
    done(run("a full capture FIFO", (const struct access[]){
        W(0, TIM1 + CTRL, 0x21), W(0, TIM0 + ARR, 9), W(0, TIM0 + CCR, 5), W(0, TIM0 + CTRL, 1),
        RE(155, TIM1 + SR, 0), RE(155, TIM1 + CAPN, 32), RE(160, TIM1 + SR, 0x100), RE(160, TIM1 + CAPN, 32), END}));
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
    /* a stop that also changes CKSEL holds the count of the source the timer ran on: 30 ticks of 48 MHz to 100 */
    done(run("a stop on another source", (const struct access[]){
        W(0, TIM0 + CTRL, 5), W(100, TIM0 + CTRL, 0), RE(200, TIM0 + CNT, 30), W(300, TIM0 + CTRL, 3),
        W(14649, TIM0 + CTRL, 0), RE(20000, TIM0 + CNT, 3), END}));
    done(run("no trigger at a forced update", (const struct access[]){
        W(0, TIM1 + CTRL, 9), W(0, TIM0 + CTRL, 1), W(50, TIM0 + EGR, 1), RE(60, TIM1 + CNT, 0), END}));
    /* the window's end, an unaligned offset, and offsets naming no register, none refused but outside the blocks */
    done(run("faults and offsets with no register", (const struct access[]){
        X(0, 0x9000), Y(0, 0x9000, 1), X(0, TIM0 + CNT + 2), Y(0, TIM0 + CCR + 1, 1), X(0, 0xFFFFFFFCu),
        RE(0, TIM0 + 0x28, 0), W(0, TIM0 + 0x28, 5), RE(0, TIM0 + 0x28, 0), RE(0, CLK + 0xFFC, 0),
        W(0, CLK + 0xFFC, 1), END}));
    /* the window's empty slots 15, 16, 18, and 31, the last: outside the blocks, as the model's end */
    done(run("the removed blocks", (const struct access[]){
        X(0, 0xA000), Y(0, 0xA008, 0x55), X(0, 0xB010), Y(0, 0xB000, 1), X(0, 0xD008), Y(0, 0xD000, 1),
        X(0, 0x1AFFC), END}));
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
    rate_cases();
    if (failures) printf("%d wrong accesses\n", failures);
    return failures ? 1 : 0;
}
