/* K6 `clocks` (sigbench): `clock-switch` (specs/planned/connections/signal-report.md at 7363a2d4d, "Benchmarks and
 * kernels"). Firmware's polled form: the switch's status polls of every `clock-switch` site (H2, R8); firmware
 * recomputes only the tick, as the HALs do.
 *
 * The table's items and their code:
 * - a clock model with two sources and a divider feeds the core and the bus: the clock block, 48 MHz and 120 MHz, DIV;
 * - timer A runs on the bus clock, timer B on a kernel clock of its own: A is TIM0 on the bus clock, the tick of 1 ms;
 *   B is TIM1 on the 48 MHz, which no switch reaches;
 * - firmware switches the source, polls the switch's status, recomputes A's reload, and leaves B: `switches`, one write
 *   of SRC or DIV each, 48 MHz to 120 MHz, to 60 MHz (DIV 1), to 120 MHz, and back to 48 MHz, at up to 200 /s; each
 *   takes effect at TIM3's next update, every 5 ms, so firmware polls TIM3's update, writes A's new ARR, then reads
 *   SWF, so that a late write shows as CLK's OVR (A's update while SWF is set);
 * - after switching back it checks A's phase: the B ticks from A's last update before the first switch to its first
 *   after the last are the whole periods between, 16 of 48 000, since the bus clock's ticks keep their grid.
 * At each of A's updates firmware reads B's count: every period without a switch is 48 000 B ticks, so A's period
 * stays 1 ms whatever the bus clock (A follows the switch) and B's rate stays; a period with a switch has the length
 * the switch's instant gives. Those reads are at the firmware's instants, so they are checked within REF_SLACK, never
 * folded in. A starts half a period before TIM3, so its updates stay at least 32 000 cycles from TIM3's: each interval
 * between TIM3's updates holds the same wraps on every platform. The checksum folds in A's wraps per interval between
 * TIM3's updates and each switch's status, which the models fix at their instants. */
#include "membench_common.h"
#include "sigbench.h"

#define A_TICKS_48 48000u    /* 1 ms of the bus clock at 48 MHz */
#define B_PERIOD 48000u      /* 1 ms of B's 48 MHz */
#define SWITCH_PERIOD 800000u /* TIM3's period: 5 ms of the bench clock, 5 of A's periods */
#define REF_SLACK 256u       /* B ticks: the reads' latency after A's update, and the start's offset */
#define SWITCHES 4u

enum { WRITE_SRC, WRITE_DIV };

struct clock_switch {
    uint8_t reg;          /* the register the switch writes */
    uint8_t value;
    uint32_t a_ticks;     /* A's period in ticks of the new bus clock */
    uint32_t status;      /* CLK.SR at the switch: SWF and the source */
    uint32_t mixed;       /* B ticks of A's period across the switch */
};

/* A's period across a switch: x cycles at the old rate f, then the rest of its ticks at the new rate f'. With A's
 * update 80 000 cycles before the first switch, the time from the switch to A's next update is 80 000 x 48 / 120 =
 * 32 000, then 64 000 at 60 MHz, 32 000, and 80 000 back at 48 MHz; each mixed period is the old period's elapsed part
 * plus that, in B's ticks 0.3 per cycle. */
static const struct clock_switch switches[SWITCHES] = {
    {WRITE_SRC, CLK_SRC_120M, 120000u, CLK_SR_SWF | CLK_SR_SRC, 33600u}, /*  80 000 +  32 000 cycles */
    {WRITE_DIV, 1u, 60000u, CLK_SR_SWF | CLK_SR_SRC, 57600u},           /* 128 000 +  64 000 */
    {WRITE_DIV, 0u, 120000u, CLK_SR_SWF | CLK_SR_SRC, 38400u},          /*  96 000 +  32 000 */
    {WRITE_SRC, CLK_SRC_48M, 48000u, CLK_SR_SWF, 62400u},               /* 128 000 +  80 000 */
};
#define EXCURSION (16u * B_PERIOD) /* from A's update before the first switch to its first after the last */

static uint32_t fails, failures, calls;

static inline void near(uint32_t got, uint32_t expect) {
    if (got - expect + REF_SLACK > 2u * REF_SLACK) fails++;
}

static void request(uint32_t k) {
    if (switches[k].reg == WRITE_SRC)
        CLK->SRC = switches[k].value;
    else
        CLK->DIV = switches[k].value;
}

void sigbench_clocks_init(void) {
    fails = failures = calls = 0u;
}

uint32_t sigbench_clocks_call(void) {
    fails = 0u;
    calls++;
    uint32_t c = CLK->SR; /* the bus clock must be the 48 MHz, undivided: the clock block's reset state */
    if ((c & (CLK_SR_SRC | CLK_SR_OVR)) != 0u) fails++;
    (void)sig_tim_stop(TIM0);
    (void)sig_tim_stop(TIM1);
    (void)sig_tim_stop(TIM3);
    sig_tim_setup(TIM1, 0u, 0xFFFFFFFFu, SIG_NO_MATCH);
    sig_tim_setup(TIM0, 0u, A_TICKS_48 - 1u, SIG_NO_MATCH);
    sig_tim_setup(TIM3, 0u, SWITCH_PERIOD - 1u, SIG_NO_MATCH);
    (void)TIM0->SR;
    (void)TIM1->SR;
    (void)TIM3->SR;
    TIM1->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_48M;
    TIM0->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BUS;
    /* TIM3 half of A's period later: A's updates 80 000 cycles before each of TIM3's. */
    uint32_t n = SIG_TIMEOUT;
    while (TIM0->CNT < A_TICKS_48 / 2u)
        if (--n == 0u) {
            fails++;
            break;
        }
    TIM3->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BENCH;
    request(0u);

    uint32_t h = MB_SEED, done = 0u, wraps = 0u, b_prev = 0u, b_before = 0u, have_prev = 0u, mixed = 0u;
    uint32_t finished = 0u;
    n = SIG_TIMEOUT;
    while (!finished) {
        uint32_t s = TIM0->SR;
        if (s & TIM_SR_OVR) fails++;
        if (s & TIM_SR_UIF) {
            uint32_t b = TIM1->CNT;
            wraps++;
            if (have_prev) near(b - b_prev, mixed ? switches[done - 1u].mixed : B_PERIOD);
            if (done == 0u) b_before = b;
            if (mixed && done == SWITCHES) {
                near(b - b_before, EXCURSION);
                finished = 1u;
            }
            b_prev = b;
            have_prev = 1u;
            mixed = 0u;
        }
        s = TIM3->SR;
        if (s & TIM_SR_OVR) fails++;
        if (s & TIM_SR_UIF) {
            h = mb_mix(h, wraps);
            wraps = 0u;
            if (done < SWITCHES) {
                TIM0->ARR = switches[done].a_ticks - 1u; /* at A's next update, before SWF's read */
                uint32_t sr = CLK->SR;
                if ((sr & (CLK_SR_SWF | CLK_SR_SRC | CLK_SR_OVR)) != switches[done].status) fails++;
                h = mb_mix(h, sr & (CLK_SR_SWF | CLK_SR_SRC));
                done++;
                mixed = 1u;
                if (done < SWITCHES) request(done);
            } else {
                fails++; /* an update after the last switch before A's next: A's phase is lost */
            }
        }
        if (--n == 0u) {
            fails++;
            break;
        }
    }
    h = mb_mix(h, wraps);
    fails += sig_tim_stop(TIM0);
    fails += sig_tim_stop(TIM1);
    fails += sig_tim_stop(TIM3);
    c = CLK->SR;
    if ((c & (CLK_SR_SRC | CLK_SR_OVR)) != 0u) fails++;
    failures += fails;
    return mb_mix(h, fails);
}

int sigbench_clocks_verify(void) {
    return calls != 0u && failures == 0u;
}
