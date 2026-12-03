/* R3 `status` (membench-registers): facts C, the status re-read in a handler, and `event-scan` (counted as C).
 *
 * The table's items and their code:
 * - reads status once: `handler_once` reads `BenchFlag.STATUS` once, branches on each of `AUX` flags 0-3 that is set
 *   and enabled, and clears what it handled with one W1C write;
 * - and eight times: `handler_eight` reads `BenchFlag.STATUS` once per `AUX` flag, eight reads (the F1/F4 HAL's timer
 *   handler, one event register per event in `event-scan`), and per flag set and enabled clears it with its own W1C
 *   write;
 * - branches per set flag: the enable mask of a round comes from the table `enabled`, so flags are set and handled,
 *   set and left, or already cleared by `handler_once`;
 * - called as a function: both handlers are calls (noipa), as an interrupt's handler is, at a constant address;
 * - no time, read after R1 saw the flag: each round first waits for `STATUS.F` (the `START` that sets it was written at
 *   the end of the round before, or at the call's start for the first round; its reads follow the bench peripherals'
 *   count of accesses), then the handlers run, then one W1C write clears every flag left, then `START` arms the next
 *   round. The checksum folds in the status each wait ended on and every value the handlers read, never the number of
 *   reads of the wait; `polls` counts those reads over all calls, and verify prints them per call as the line
 *   `polls: <n>`. Each call sets the `DELAY` it depends on, so it runs with its own in a mix. */
#include "bench.h"
#include "membench.h"
#include "membench_common.h"
#include "bench_regs.h"

#define ROUNDS 16u
#define DELAY_CYCLES 16u   /* PCLK cycles from START to F */
#define TIMEOUT 0x100000u  /* wait iterations before it gives up */
#define AUX(i) (1u << (FLAG_AUX_SHIFT + (i)))

#define EN(i) ((MB_HASH(i) & 0xFFu) << FLAG_AUX_SHIFT)
static const uint32_t enabled[ROUNDS] = {
    EN(0), EN(1), EN(2),  EN(3),  EN(4),  EN(5),  EN(6),  EN(7),
    EN(8), EN(9), EN(10), EN(11), EN(12), EN(13), EN(14), EN(15),
};

static uint32_t handled[8];  /* per AUX flag, the last call's */
static uint32_t timeouts;    /* the last call's */
static uint32_t polls;       /* the waits' reads, all calls */
static uint32_t calls;

/* One read; flags 0-3 handled per flag, one W1C write of what was handled. */
static MB_NOIPA uint32_t handler_once(uint32_t en) {
    uint32_t s = BFLAG->STATUS, clear = 0u;
    if ((s & AUX(0)) && (en & AUX(0))) { handled[0]++; clear |= AUX(0); }
    if ((s & AUX(1)) && (en & AUX(1))) { handled[1]++; clear |= AUX(1); }
    if ((s & AUX(2)) && (en & AUX(2))) { handled[2]++; clear |= AUX(2); }
    if ((s & AUX(3)) && (en & AUX(3))) { handled[3]++; clear |= AUX(3); }
    if (clear) BFLAG->STATUS = clear;
    return s;
}

/* Eight reads, one per flag; a W1C write per flag handled. */
static MB_NOIPA uint32_t handler_eight(uint32_t en) {
    uint32_t h = 0u;
    for (uint32_t i = 0; i < 8u; i++) {
        uint32_t s = BFLAG->STATUS;
        h = mb_mix(h, s);
        if ((s & AUX(i)) && (en & AUX(i))) {
            BFLAG->STATUS = AUX(i);
            handled[i]++;
        }
    }
    return h;
}

void registers_status_init(void) {
    BFLAG->CTRL = 0u;
    BFLAG->DELAY = DELAY_CYCLES;
}

uint32_t registers_status_call(void) {
    uint32_t h = MB_SEED;
    BFLAG->DELAY = DELAY_CYCLES;
    BFLAG->START = 1u; /* arms the first round */
    calls++;
    timeouts = 0u;
    for (uint32_t i = 0; i < 8u; i++) handled[i] = 0u;
    for (uint32_t r = 0; r < ROUNDS; r++) {
        uint32_t n = TIMEOUT, s;
        do {
            s = BFLAG->STATUS;
        } while (!(s & FLAG_F) && --n);
        polls += TIMEOUT - n + (n != 0u);
        if (n == 0u) timeouts++;
        h = mb_mix(h, s);
        h = mb_mix(h, handler_once(enabled[r]));
        h = mb_mix(h, handler_eight(enabled[r]));
        BFLAG->STATUS = FLAG_F | FLAG_AUX;
        BFLAG->START = 1u; /* arms the next round */
    }
    for (uint32_t i = 0; i < 8u; i++) h = mb_mix(h, handled[i]);
    return mb_mix(h, timeouts);
}

int registers_status_verify(void) {
    bench_printf("polls: %u\n", calls ? (unsigned)(polls / calls) : 0u);
    if (!calls || polls % calls != 0u || timeouts != 0u) return 0;
    for (uint32_t i = 0; i < 8u; i++) {
        uint32_t want = 0u;
        for (uint32_t r = 0; r < ROUNDS; r++) want += (enabled[r] & AUX(i)) != 0u;
        if (handled[i] != want) return 0;
    }
    return 1;
}
