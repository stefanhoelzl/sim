/* R2 `timebase` (membench-registers): facts B, the progress counter, with the 64-bit keys of the report's R4.
 *
 * The table's items and their code:
 * - a wrap-safe read (value, status, value): `counter_now` reads `BenchCounter.VALUE`, `STATUS` (read-clear `WRAP`),
 *   and `VALUE` again, and takes the second value when the status saw the reload, else the first;
 * - a 64-bit composition: `counter_now` counts the reloads in `wraps` (RAM) and composes the elapsed bench cycles as
 *   `wraps` x (`RELOAD` + 1) + (`RELOAD` - value), a 64-bit key kept in `last_time`;
 * - a busy wait until the up-counter passes a target: `busy_wait` reads `BenchCounter.UP` until it passes the value
 *   read at its start plus `WAIT_CYCLES`, with a timeout counted in iterations;
 * - the checksum covers that time never goes backwards and that no reload is lost: every composed time is compared with
 *   the one before it, every `UP` read with the read before it, and each round the composed time since the call's start
 *   with `UP`'s, which counts on through every reload, so a reload between two reads that the composition missed leaves
 *   it a period behind. The call folds in the counts of steps backwards, of rounds apart, and of timeouts, which are 0
 *   on a correct simulator, never a value of the time itself, which follows the firmware's timing.
 * Each call restarts the counter with a `RELOAD` write and takes its composition anew, so it runs with its own in a
 * mix. */
#include "bench.h"
#include "membench.h"
#include "membench_common.h"
#include "bench_regs.h"

#define ROUNDS 16u
#define RELOAD_VALUE 2047u  /* a reload every 2048 bench cycles: above the about 1160 between two counter_now reads, so
                                 no read misses one, and below the about 5520 of a call, so every call reloads */
#define APART (RELOAD_VALUE / 2u) /* the composed time and UP at most this far apart: more than the cycles between the
                                 two reads of a round differ by, less than a lost reload */
#define WAIT_EVERY 4u       /* a busy wait every 4th round */
#define WAIT_CYCLES 1024u   /* bench cycles: 65 reads of the wait on sim */
#define TIMEOUT 0x100000u   /* busy-wait iterations before it gives up */

static uint32_t wraps;      /* reloads seen: the composition's high part */
static uint64_t last_time;  /* the last composed time, in bench cycles */
static uint32_t last_up;    /* the last UP read */
static uint32_t backwards, apart, timeouts, waits; /* the last call's */
static uint32_t calls;

/* The wrap-safe read and the 64-bit composition. */
static MB_NOINLINE uint64_t counter_now(void) {
    uint32_t v1 = BCOUNTER->VALUE;
    uint32_t s = BCOUNTER->STATUS;
    uint32_t v2 = BCOUNTER->VALUE;
    uint32_t v = v1;
    if (s & COUNTER_WRAP) {
        wraps++;
        v = v2;
    }
    return (uint64_t)wraps * (RELOAD_VALUE + 1u) + (RELOAD_VALUE - v);
}

/* UP after LAST: counts a step backwards. */
static inline uint32_t up_read(uint32_t last) {
    uint32_t up = BCOUNTER->UP;
    if ((int32_t)(up - last) < 0) backwards++;
    return up;
}

/* Waits until UP passes its value now plus WAIT_CYCLES. */
static MB_NOINLINE void busy_wait(void) {
    uint32_t up = up_read(last_up);
    uint32_t target = up + WAIT_CYCLES, n = TIMEOUT;
    while ((int32_t)(up - target) < 0 && --n) {
        up = up_read(up);
    }
    if (n == 0u) timeouts++;
    last_up = up;
    waits++;
}

void registers_timebase_init(void) {
    BCOUNTER->CTRL = 0u;
    BCOUNTER->RELOAD = RELOAD_VALUE;
    BCOUNTER->CTRL = COUNTER_EN;
}

uint32_t registers_timebase_call(void) {
    BCOUNTER->RELOAD = RELOAD_VALUE; /* restarts the counter */
    wraps = 0u;
    last_time = counter_now();
    last_up = BCOUNTER->UP;
    calls++;
    backwards = apart = timeouts = waits = 0u;
    uint32_t start = last_up - (uint32_t)last_time; /* UP at the composed time 0, but for the cycles between reads */
    for (uint32_t r = 0; r < ROUNDS; r++) {
        uint64_t now = counter_now();
        if (now < last_time) backwards++;
        last_time = now;
        last_up = up_read(last_up);
        if (last_up - (uint32_t)now - start + APART > 2u * APART) apart++;
        if (r % WAIT_EVERY == WAIT_EVERY - 1u) busy_wait();
    }
    uint32_t h = mb_mix(MB_SEED, backwards);
    h = mb_mix(h, apart);
    h = mb_mix(h, timeouts);
    return mb_mix(h, waits);
}

int registers_timebase_verify(void) {
    return calls && backwards == 0u && apart == 0u && timeouts == 0u && waits == ROUNDS / WAIT_EVERY &&
           (BCOUNTER->CTRL & COUNTER_EN) && BCOUNTER->RELOAD == RELOAD_VALUE;
}
