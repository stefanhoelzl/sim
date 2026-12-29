/* fpbench-control: steps of a motor's field-oriented current control, the pattern of CMSIS-DSP's motor functions
 * (Include/dsp/controller_functions.h at 4b6f26593): arm_clarke_f32 (:649-660), arm_park_f32 (:453-466), arm_pid_f32
 * (:287-305) for the d and the q current, and arm_inv_park_f32 (:550-563). Around them is what a drive does with the
 * peripherals: two currents converted from the ADC's 12-bit counts, each controller's output limited by compares, and
 * the two voltages converted to a timer's compare values.
 *
 * A call resets the controllers and makes STEPS steps, one electrical turn. The ADC's counts are of two phase currents
 * a third of a turn apart, on the q axis, with noise: 3 A, below the wanted 5 A, and for the middle half of the turn
 * 7 A, so the q voltage reaches and leaves both limits in a call. A limited output is the controller's next y[n-1], so
 * its integral doesn't wind up. The checksum is of the compare values and the controllers' states.
 * Verify makes the same steps on plain variables, the controllers in arrays, the limits as a choice of a value. */
#include "fpbench.h"
#include "membench_common.h"

#define STEPS 48u
#define ADC_MID 2048
#define AMPERES_PER_COUNT 0.01f
#define VOLTS_MAX 12.0f
#define TIMER_MID 2000.0f
#define COUNTS_PER_VOLT 110.0f /* |a voltage| is at most sqrt(2) * VOLTS_MAX: the counts stay in 0 to 4 000 */
#define D_AMPERES 0.0f
#define Q_AMPERES 5.0f

/* The sine of each step's angle, a turn and a quarter more, so that the cosine is a quarter further on. GCC computes
 * the constants, each rounded correctly. */
#define SINE(k) __builtin_sinf((float)(k) * (6.28318531f / (float)STEPS))
#define SINE_6(k) SINE(k), SINE(k + 1), SINE(k + 2), SINE(k + 3), SINE(k + 4), SINE(k + 5)
static const float sine[STEPS + STEPS / 4u] = {SINE_6(0),  SINE_6(6),  SINE_6(12), SINE_6(18), SINE_6(24),
                                               SINE_6(30), SINE_6(36), SINE_6(42), SINE_6(48), SINE_6(54)};

/* arm_pid_instance_f32 without its gains Kp, Ki, and Kd, which its init derives A0 to A2 from. */
struct pid {
    float a0, a1, a2;
    float state[3]; /* x[n-1], x[n-2], y[n-1] */
};

/* A0 = Kp + Ki + Kd, A1 = -Kp - 2 Kd, A2 = Kd, of Kp 1.5, Ki 0.5, and Kd 0.125 */
#define A0 2.125f
#define A1 (-1.75f)
#define A2 0.125f

static uint16_t adc[STEPS][2];
static uint16_t timer[STEPS][2] __attribute__((aligned(4)));
static struct pid pid_d, pid_q;
static uint32_t checksum;

static inline float pid_step(struct pid *s, float in) {
    float out = FP_FMA(s->a0, in, s->a1 * s->state[0]);
    out = FP_FMA(s->a2, s->state[1], out) + s->state[2];
    if (out > VOLTS_MAX) out = VOLTS_MAX;
    if (out < -VOLTS_MAX) out = -VOLTS_MAX;
    s->state[1] = s->state[0];
    s->state[0] = in;
    s->state[2] = out;
    return out;
}

static MB_NOINLINE void control_step(const uint16_t *counts, uint16_t *compare, float sin, float cos) {
    float ia = (float)((int32_t)counts[0] - ADC_MID) * AMPERES_PER_COUNT;
    float ib = (float)((int32_t)counts[1] - ADC_MID) * AMPERES_PER_COUNT;
    float alpha = ia, beta = FP_FMA(0.57735026919f, ia, 1.15470053838f * ib);   /* Clarke */
    float d = FP_FMA(alpha, cos, beta * sin), q = FP_FMA(-alpha, sin, beta * cos); /* Park */
    float vd = pid_step(&pid_d, D_AMPERES - d), vq = pid_step(&pid_q, Q_AMPERES - q);
    float valpha = FP_FMA(vd, cos, -(vq * sin)), vbeta = FP_FMA(vd, sin, vq * cos); /* inverse Park */
    compare[0] = (uint16_t)(uint32_t)FP_FMA(valpha, COUNTS_PER_VOLT, TIMER_MID);
    compare[1] = (uint16_t)(uint32_t)FP_FMA(vbeta, COUNTS_PER_VOLT, TIMER_MID);
}

static uint32_t fold(const uint16_t (*compare)[2], const float *d, const float *q) {
    uint32_t h = mb_sum_words(MB_SEED, (const uint32_t *)compare, STEPS);
    h = mb_sum_words(h, (const uint32_t *)d, 3);
    return mb_sum_words(h, (const uint32_t *)q, 3);
}

void fpbench_control_init(void) {
    uint32_t s = 0xF0Cu;
    for (uint32_t n = 0; n < STEPS; n++) {
        /* a current on the q axis: phase a is the negative sine, phase b a third of a turn behind it */
        float a = sine[(n + STEPS / 2u) % STEPS], b = sine[(n + STEPS / 2u + 2u * STEPS / 3u) % STEPS];
        float counts = n >= STEPS / 4u && n < 3u * STEPS / 4u ? 700.0f : 300.0f;
        adc[n][0] = (uint16_t)(ADC_MID + (int32_t)(a * counts) + (int32_t)(mb_rand(&s) >> 26) - 32);
        adc[n][1] = (uint16_t)(ADC_MID + (int32_t)(b * counts) + (int32_t)(mb_rand(&s) >> 26) - 32);
    }
    checksum = 0;
}

uint32_t fpbench_control_call(void) {
    pid_d = pid_q = (struct pid){A0, A1, A2, {0.0f, 0.0f, 0.0f}};
    for (uint32_t n = 0; n < STEPS; n++) control_step(adc[n], timer[n], sine[n], sine[n + STEPS / 4u]);
    checksum = fold(timer, pid_d.state, pid_q.state);
    return checksum;
}

int fpbench_control_verify(void) {
    static uint16_t compare[STEPS][2] __attribute__((aligned(4)));
    static const float wanted[2] = {D_AMPERES, Q_AMPERES};
    float x1[2] = {0.0f, 0.0f}, x2[2] = {0.0f, 0.0f}, y[2] = {0.0f, 0.0f};
    for (uint32_t n = 0; n < STEPS; n++) {
        float s = sine[n], c = sine[n + STEPS / 4u], i[2], dq[2];
        for (uint32_t k = 0; k < 2u; k++) i[k] = (float)((int32_t)adc[n][k] - ADC_MID) * AMPERES_PER_COUNT;
        i[1] = FP_FMA(i[0], 0.57735026919f, i[1] * 1.15470053838f);
        dq[0] = FP_FMA(i[0], c, i[1] * s);
        dq[1] = FP_FMA(i[0], -s, i[1] * c);
        for (uint32_t k = 0; k < 2u; k++) {
            float x = wanted[k] - dq[k];
            float sum = FP_FMA(A2, x2[k], FP_FMA(A0, x, A1 * x1[k])) + y[k];
            y[k] = sum < -VOLTS_MAX ? -VOLTS_MAX : sum > VOLTS_MAX ? VOLTS_MAX : sum;
            x2[k] = x1[k];
            x1[k] = x;
        }
        compare[n][0] = (uint16_t)(int32_t)FP_FMA(COUNTS_PER_VOLT, FP_FMA(y[0], c, -(y[1] * s)), TIMER_MID);
        compare[n][1] = (uint16_t)(int32_t)FP_FMA(COUNTS_PER_VOLT, FP_FMA(y[0], s, y[1] * c), TIMER_MID);
    }
    return checksum == fold(compare, (const float[3]){x1[0], x2[0], y[0]}, (const float[3]){x1[1], x2[1], y[1]});
}
