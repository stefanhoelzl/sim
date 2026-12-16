/* K1 `periodic` (sigbench): `time-read` and the polled form of `periodic-tick`
 * (specs/planned/connections/signal-report.md at 7363a2d4d, "Benchmarks and kernels"). Firmware's polled forms: Cube
 * LL's `LL_mDelay`, which polls SysTick's COUNTFLAG; `LL_TIM_IsActiveFlag_UPDATE`; Zephyr's and Embassy's busy waits on
 * a free-running counter (R18).
 *
 * The table's items and their code:
 * - a timer on the bus clock reloads at its period: TIM0 on the clock block's bus clock, 48 MHz, with a period of 1 ms
 *   (the 1 000 /s tick), then of 10 ms (the 100 /s tick);
 * - firmware counts periods by polling the wrap flag, which the read clears: `poll_wrap` reads TIM0.SR and counts UIF;
 * - it reads the counter wrap-safe (value, flag, value) into a 64-bit time every few periods: `time_read`; every
 *   READ_EVERY periods a busy wait of half a period spins on it, as a delay until a time does;
 * - every N periods it changes the period with a forced update: after SHORT_WRAPS periods an ARR write, then EGR;
 * - it checks that the periods counted equal the counter's elapsed time, exactly: TIM1 runs free on the same bus clock
 *   from before TIM0's start, so at each 64-bit read TIM1's count minus the 64-bit time is the same offset up to the
 *   few ticks between the two reads; a wrap missed or counted twice moves it by a whole period. The forced update
 *   ends a period at an instant the firmware picks, so it starts a new epoch of the 64-bit time and of the offset.
 * The checksum folds in the wraps and the sum of their periods in ticks, which the model fixes; never a counter read,
 * never the busy waits' reads. TIM1's count is the "counter's elapsed time" of the report's check. */
#include "membench_common.h"
#include "sigbench.h"

#define SHORT_TICKS 48000u  /* 1 ms of the 48 MHz bus clock */
#define LONG_TICKS 480000u  /* 10 ms */
#define SHORT_WRAPS 8u      /* periods of 1 ms before the forced update */
#define LONG_WRAPS 1u       /* periods of 10 ms after it */
#define READ_EVERY 2u       /* a busy wait on the 64-bit time after every second wrap */
#define REF_SLACK 64u       /* bus ticks between a 64-bit read's value and TIM1's read: a few instructions apart */

static uint32_t period;     /* TIM0's period in ticks */
static uint32_t wraps;      /* natural updates counted, the call's */
static uint64_t sum;        /* the sum of their periods in ticks */
static uint64_t base;       /* the epoch's periods counted: the 64-bit time's high part */
static uint64_t last;       /* the last 64-bit time read */
static uint32_t offset;     /* TIM1's count minus the 64-bit time, the epoch's first */
static int have_offset;
static uint32_t fails;      /* the call's */
static uint32_t failures;   /* all calls' */
static uint32_t calls;

static inline void count_wrap(void) {
    wraps++;
    sum += period;
    base += period;
}

/* One poll of the wrap flag; counts a wrap it sees. */
static inline uint32_t poll_wrap(void) {
    uint32_t s = TIM0->SR;
    if (s & TIM_SR_OVR) fails++;
    if (s & TIM_SR_UIF) count_wrap();
    return s;
}

/* The wrap-safe read: value, flag, value. A flag set in it counts its wrap, and the second value is after it. Then
 * TIM1's count, checked against the 64-bit time. */
static MB_NOINLINE uint64_t time_read(void) {
    uint32_t v1 = TIM0->CNT;
    uint32_t s = TIM0->SR;
    uint32_t v2 = TIM0->CNT;
    uint32_t r = TIM1->CNT;
    uint32_t v = v1;
    if (s & TIM_SR_OVR) fails++;
    if (s & TIM_SR_UIF) {
        count_wrap();
        v = v2;
    }
    if (v >= period) fails++;
    uint64_t t = base + v;
    if (t < last) fails++;
    last = t;
    uint32_t d = r - (uint32_t)t;
    if (!have_offset) {
        offset = d;
        have_offset = 1;
    } else if (d - offset + REF_SLACK > 2u * REF_SLACK) {
        fails++;
    }
    return t;
}

/* Spins on the 64-bit time until it passes its value now plus TICKS. */
static MB_NOINLINE void busy_wait(uint32_t ticks) {
    uint64_t target = time_read() + ticks;
    uint32_t n = SIG_TIMEOUT;
    while (time_read() < target)
        if (--n == 0u) {
            fails++;
            return;
        }
}

/* Polls the wrap flag until WRAPS_END wraps are counted, with a busy wait after every READ_EVERY-th. */
static void count_until(uint32_t wraps_end) {
    uint32_t n = SIG_TIMEOUT;
    while (wraps < wraps_end) {
        uint32_t before = wraps;
        poll_wrap();
        if (wraps != before && wraps % READ_EVERY == 0u && wraps < wraps_end) busy_wait(period / 2u);
        if (--n == 0u) {
            fails++;
            return;
        }
    }
}

/* A new epoch of the 64-bit time: from the forced update, or from the start. */
static void new_epoch(void) {
    base = 0u;
    last = 0u;
    have_offset = 0;
}

void sigbench_periodic_init(void) {
    fails = failures = calls = 0u;
}

uint32_t sigbench_periodic_call(void) {
    fails = 0u;
    wraps = 0u;
    sum = 0u;
    calls++;
    uint32_t c = CLK->SR; /* the bus clock must be the 48 MHz, undivided: the clock block's reset state */
    if ((c & (CLK_SR_SRC | CLK_SR_OVR)) != 0u) fails++;
    (void)sig_tim_stop(TIM0);
    (void)sig_tim_stop(TIM1);
    sig_tim_setup(TIM1, 0u, 0xFFFFFFFFu, SIG_NO_MATCH);
    sig_tim_setup(TIM0, 0u, SHORT_TICKS - 1u, SIG_NO_MATCH);
    (void)TIM0->SR;
    (void)TIM1->SR;
    TIM1->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BUS; /* the reference, from before TIM0's start */
    TIM0->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BUS;
    period = SHORT_TICKS;
    new_epoch();
    (void)time_read();
    count_until(SHORT_WRAPS);
    /* The forced update: the new period from now. */
    TIM0->ARR = LONG_TICKS - 1u;
    TIM0->EGR = TIM_EGR_UG;
    period = LONG_TICKS;
    new_epoch();
    busy_wait(period / 2u);
    count_until(SHORT_WRAPS + LONG_WRAPS);
    (void)time_read();
    fails += sig_tim_stop(TIM0);
    fails += sig_tim_stop(TIM1);
    failures += fails;
    uint32_t h = mb_mix(MB_SEED, wraps);
    h = mb_mix(h, (uint32_t)sum);
    h = mb_mix(h, (uint32_t)(sum >> 32));
    return mb_mix(h, fails);
}

int sigbench_periodic_verify(void) {
    return calls != 0u && failures == 0u && wraps == SHORT_WRAPS + LONG_WRAPS &&
           sum == (uint64_t)SHORT_WRAPS * SHORT_TICKS + (uint64_t)LONG_WRAPS * LONG_TICKS;
}
