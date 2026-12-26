/* K4 `sampling` (sigbench): `sampling-ring` and `sampling-poll` (specs/planned/connections/signal-report.md at
 * caefe55d3, "Benchmarks and kernels"). Firmware's polled forms: `HAL_ADC_PollForConversion` (H9),
 * `HAL_DMA_PollForTransfer` (H10), Embassy's `blocking_read` (R14), the ring's count (R15).
 *
 * The table's items and their code:
 * - a timer's update triggers a converter at 1 000 /s and 20 000 /s: TIM0 on the bench clock with a period of 160 000
 *   and of 8 000 cycles, the converter in MODE 1;
 * - it samples an analog input, a piecewise-linear ramp of a 64-entry table in uV, and pushes each code into a 32-entry
 *   ring with a count and half and full flags: the converter's ring, COUNT, and SR;
 * - firmware polls the count and folds the new codes, a half of the ring at a time: `read_ring` waits for COUNT to
 *   reach 16, checks HALF was set, and pops 16 codes;
 * - a second phase starts conversions by software and polls end of conversion: MODE 0 with START, EOC polled, on a
 *   held level (LEVEL with LVL);
 * - a third converts back to back on the converter's own clock, 43 000 results /s: MODE 2.
 * The checksum folds in every code, each fixed by its sample's instant counted from its phase's start (TIM0's start in
 * MODE 1, the EN write in MODE 2) or by the held level; `init` computes each code from the input's rule, and every code
 * read is checked against it. A phase ends with its trigger stopped, then the converter disabled; a code converted after
 * the codes a phase reads is popped and dropped, never folded in. */
#include "membench_common.h"
#include "sigbench.h"

#define SLOW_PERIOD 160000u  /* 1 000 /s */
#define FAST_PERIOD 8000u    /* 20 000 /s */
#define SLOW_CODES 16u       /* one half of the ring */
#define FAST_CODES 32u
#define CONT_CODES 64u
#define LEVELS 4u
#define HALF 16u
#define SETTLE (ADC_CONVERSION_CYCLES + 300u) /* a conversion started before a phase's end lands within it */

/* The input (specs/architecture/bench-peripherals.md, "The converter"): T[j] = 50 000 x j uV for j < 32 and
 * 50 000 x (64 - j) after, one entry per 160 000 cycles, linear between, rounded down. */
#define ENTRY_CYCLES 160000u
static int64_t entry(uint32_t j) { return j < 32u ? 50000 * (int64_t)j : 50000 * (int64_t)(64u - j); }

static uint32_t input_uv(uint64_t tau) {
    uint32_t j = (uint32_t)((tau / ENTRY_CYCLES) % 64u);
    int64_t r = (int64_t)(tau % ENTRY_CYCLES);
    int64_t a = entry(j), b = entry((j + 1u) % 64u);
    int64_t num = (b - a) * r, q = num / (int64_t)ENTRY_CYCLES;
    if (num % (int64_t)ENTRY_CYCLES != 0 && num < 0) q--; /* floor, not truncation, on the falling half */
    return (uint32_t)(a + q);
}

static uint32_t code_of(uint32_t uv) {
    uint64_t c = (uint64_t)uv * 4096u / 3300000u;
    return c > 4095u ? 4095u : (uint32_t)c;
}

static const uint32_t levels[LEVELS] = {1650000u, 0u, 805663u, 3400000u}; /* codes 2048, 0, 999, 4095 */

static uint16_t slow_codes[SLOW_CODES], fast_codes[FAST_CODES], cont_codes[CONT_CODES], level_codes[LEVELS];
static uint32_t fails, failures, calls;

static inline void poll_trigger(void) {
    if (TIM0->SR & TIM_SR_OVR) fails++;
}

/* Reads N codes a half ring at a time, checks each against EXPECT, folds it in. TRIGGERED: TIM0's flags are read too,
 * since its update recurs each period. */
static uint32_t read_ring(uint32_t h, const uint16_t *expect, uint32_t n, int triggered) {
    uint32_t got = 0u, half = 0u, k = SIG_TIMEOUT;
    while (got < n) {
        if (triggered) poll_trigger();
        uint32_t count = ADC->COUNT;
        uint32_t s = ADC->SR;
        if (s & (ADC_SR_OVR | ADC_SR_FULL)) fails++;
        half |= s & ADC_SR_HALF;
        if (count >= HALF) {
            if (!half) fails++;
            half = 0u;
            for (uint32_t i = 0u; i < HALF; i++, got++) {
                uint32_t c = ADC->DR;
                if (got >= n || c != expect[got]) fails++;
                h = mb_mix(h, c);
            }
        }
        if (--k == 0u) {
            fails++;
            break;
        }
    }
    return h;
}

/* Waits CYCLES of the bench clock on TIM1. */
static void wait_cycles(uint32_t cycles) {
    uint32_t until = TIM1->CNT + cycles, n = SIG_TIMEOUT;
    while (sig_since(TIM1->CNT, until) < 0)
        if (--n == 0u) {
            fails++;
            return;
        }
}

/* Ends a phase: the converter off, a conversion in flight landed, the ring emptied, the flags read. */
static void end_phase(void) {
    ADC->CTRL = 0u;
    wait_cycles(SETTLE);
    while (ADC->COUNT != 0u) (void)ADC->DR;
    if (ADC->SR & ADC_SR_OVR) fails++;
}

/* A phase triggered by TIM0's update every PERIOD cycles. */
static uint32_t triggered(uint32_t h, uint32_t period, const uint16_t *expect, uint32_t n) {
    sig_tim_setup(TIM0, 0u, period - 1u, SIG_NO_MATCH);
    ADC->CTRL = ADC_CTRL_EN | ADC_CTRL_MODE_TRIGGER;
    TIM0->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BENCH; /* the input's time from here */
    h = read_ring(h, expect, n, 1);
    fails += sig_tim_stop(TIM0);
    end_phase();
    return h;
}

void sigbench_sampling_init(void) {
    for (uint32_t k = 0u; k < SLOW_CODES; k++) slow_codes[k] = (uint16_t)code_of(input_uv((uint64_t)SLOW_PERIOD * (k + 1u)));
    for (uint32_t k = 0u; k < FAST_CODES; k++) fast_codes[k] = (uint16_t)code_of(input_uv((uint64_t)FAST_PERIOD * (k + 1u)));
    for (uint32_t k = 0u; k < CONT_CODES; k++)
        cont_codes[k] = (uint16_t)code_of(input_uv((uint64_t)ADC_CONVERSION_CYCLES * k));
    for (uint32_t k = 0u; k < LEVELS; k++) level_codes[k] = (uint16_t)code_of(levels[k]);
    fails = failures = calls = 0u;
}

uint32_t sigbench_sampling_call(void) {
    fails = 0u;
    calls++;
    (void)sig_tim_stop(TIM0);
    (void)sig_tim_stop(TIM1);
    sig_tim_setup(TIM1, 0u, 0xFFFFFFFFu, SIG_NO_MATCH);
    TIM1->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BENCH; /* the stopwatch of end_phase */
    ADC->CTRL = 0u;
    while (ADC->COUNT != 0u) (void)ADC->DR;
    (void)ADC->SR;
    (void)TIM0->SR;
    uint32_t h = MB_SEED;
    h = triggered(h, SLOW_PERIOD, slow_codes, SLOW_CODES);
    h = triggered(h, FAST_PERIOD, fast_codes, FAST_CODES);
    ADC->CTRL = ADC_CTRL_EN | ADC_CTRL_MODE_CONT; /* back to back, the input's time from this write */
    h = read_ring(h, cont_codes, CONT_CODES, 0);
    end_phase();
    ADC->CTRL = ADC_CTRL_EN | ADC_CTRL_MODE_START | ADC_CTRL_LEVEL;
    for (uint32_t k = 0u; k < LEVELS; k++) {
        ADC->LVL = levels[k];
        ADC->START = 1u;
        uint32_t s, n = SIG_TIMEOUT;
        do {
            s = ADC->SR;
            if (s & ADC_SR_OVR) fails++;
        } while (!(s & ADC_SR_EOC) && --n);
        if (n == 0u || ADC->COUNT != 1u) fails++;
        uint32_t c = ADC->DR;
        if (c != level_codes[k]) fails++;
        h = mb_mix(h, c);
    }
    end_phase();
    fails += sig_tim_stop(TIM1);
    failures += fails;
    return mb_mix(h, fails);
}

int sigbench_sampling_verify(void) {
    return calls != 0u && failures == 0u && level_codes[0] == 2048u && cont_codes[1] == 1u && fast_codes[1] == 6u;
}
