/* R1 `poll` (membench-registers): facts A, the flag poll, the body of its two kernel ELFs: registers_poll_short.c
 * and registers_poll_long.c each define POLL_KERNEL(entry), the kernel's entry point names, and DELAY_CYCLES, then
 * include this file. `poll-short` is R1 in the mix; `poll-long` waits about one UART byte at hardware speed and stays
 * out of it (specs/architecture/benchmarks.md, "Decisions").
 *
 * The table's items and their code:
 * - start, then poll a status bit until set, then a data write: `timed_poll` writes `BenchFlag.START`, reads
 *   `BenchFlag.STATUS` at its constant address until `F` is set, then writes `BenchFlag.DATA`;
 * - a timeout counted in iterations: `timed_poll`'s loop counts down from `TIMEOUT` and counts a timeout instead of
 *   hanging (the facts' timeout polls);
 * - with time, the iterations: `START` sets `F` `DELAY` `PCLK` cycles later, cycles of the bench peripherals' count
 *   of accesses, so each poll reads `STATUS` `DELAY` times;
 * - without time, one read: `ready_poll` polls `BenchFifo.STATUS.NE`, which `READY` keeps set, with no timeout (the
 *   facts' plain poll loops), then writes `BenchFlag.DATA`.
 * Each round runs both forms. The checksum folds in the status value each poll ended on, the timeouts, and the data
 * written, never the number of reads. `polls` counts the timed polls' reads over all calls, and verify prints them
 * per call as the line `polls: <n>`. Each call sets the `DELAY` and the `READY` it depends on, so it runs with its
 * own in a mix. */
#include "bench.h"
#include "membench.h"
#include "membench_common.h"
#include "bench_regs.h"

#define ROUNDS 16u
#define TIMEOUT 0x100000u   /* poll iterations before a timed poll gives up */

static const uint32_t data_out[ROUNDS] = {
    MB_HASH(0),  MB_HASH(1),  MB_HASH(2),  MB_HASH(3),  MB_HASH(4),  MB_HASH(5),  MB_HASH(6),  MB_HASH(7),
    MB_HASH(8),  MB_HASH(9),  MB_HASH(10), MB_HASH(11), MB_HASH(12), MB_HASH(13), MB_HASH(14), MB_HASH(15),
};

static uint32_t timeouts; /* the last call's */
static uint32_t polls;    /* the timed polls' reads, all calls */
static uint32_t calls;

/* Start, poll F with a timeout, write the data; returns the status the poll ended on. */
static inline uint32_t timed_poll(uint32_t data) {
    BFLAG->START = 1u;
    uint32_t n = TIMEOUT, s;
    do {
        s = BFLAG->STATUS;
    } while (!(s & FLAG_F) && --n);
    polls += TIMEOUT - n + (n != 0u);
    if (n == 0u) timeouts++;
    BFLAG->DATA = data;
    return s;
}

/* Poll NE without a timeout, write the data; returns the status the poll ended on, without the level. */
static inline uint32_t ready_poll(uint32_t data) {
    uint32_t s;
    do {
        s = BFIFO->STATUS;
    } while (!(s & FIFO_NE));
    BFLAG->DATA = data;
    return s & FIFO_FLAGS;
}

void POLL_KERNEL(init)(void) {
    BFLAG->CTRL = 0u;
    BFLAG->DELAY = DELAY_CYCLES;
    BFIFO->CTRL = FIFO_READY;
}

uint32_t POLL_KERNEL(call)(void) {
    uint32_t h = MB_SEED;
    BFLAG->DELAY = DELAY_CYCLES;
    BFIFO->CTRL = FIFO_READY;
    calls++;
    timeouts = 0u;
    for (uint32_t r = 0; r < ROUNDS; r++) {
        uint32_t d = data_out[r];
        h = mb_mix(h, timed_poll(d));
        h = mb_mix(h, ready_poll(~d));
        h = mb_mix(h, d);
    }
    return mb_mix(h, timeouts);
}

int POLL_KERNEL(verify)(void) {
    bench_printf("polls: %u\n", calls ? (unsigned)(polls / calls) : 0u);
    return calls && polls % calls == 0u && timeouts == 0u && (BFLAG->STATUS & FLAG_F) && BFLAG->DATA == ~data_out[ROUNDS - 1u];
}
