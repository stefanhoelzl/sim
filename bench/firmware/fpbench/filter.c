/* fpbench-filter: cascades of biquads in transposed direct form II over blocks of samples, the pattern of CMSIS-DSP's
 * arm_biquad_cascade_df2T_f32 (Source/FilteringFunctions/arm_biquad_cascade_df2T_f32.c:351-649 at 4b6f26593): stage
 * after stage over the whole block, the first from the source to the destination, the others in place; per stage 5
 * coefficients and 2 states, per sample 4 fused sums, a product, a load, and a store (:616-626).
 *
 * The shape and the coefficients are those of cascade_f32 of membench's biquad kernel (membench/arrays_biquad.c), which
 * runs in soft float: 3 axes of 32 samples through 6 stages. A call clears the states, filters the three blocks, and
 * folds the outputs and the states into its checksum. Verify filters sample by sample through all stages. */
#include "fpbench.h"
#include "membench_common.h"

#define AXES 3u
#define BLOCK 32u
#define STAGES 6u

/* per stage: b0, b1, b2, a1, a2 (y = b0 x + d1; d1 = b1 x + a1 y + d2; d2 = b2 x + a2 y) */
static const float coeffs[AXES][STAGES][5] = {
    {{0.20f, 0.40f, 0.20f, 0.50f, -0.25f}, {0.30f, -0.10f, 0.30f, 0.40f, -0.30f}, {0.25f, 0.50f, 0.25f, 0.20f, -0.10f},
     {0.90f, -1.60f, 0.90f, 1.50f, -0.70f}, {0.10f, 0.20f, 0.10f, 0.90f, -0.40f}, {0.50f, 0.00f, -0.50f, 0.30f, -0.20f}},
    {{0.15f, 0.30f, 0.15f, 0.60f, -0.30f}, {0.35f, -0.20f, 0.35f, 0.30f, -0.25f}, {0.20f, 0.40f, 0.20f, 0.25f, -0.15f},
     {0.85f, -1.50f, 0.85f, 1.40f, -0.65f}, {0.12f, 0.24f, 0.12f, 0.80f, -0.35f}, {0.45f, 0.00f, -0.45f, 0.35f, -0.25f}},
    {{0.25f, 0.50f, 0.25f, 0.40f, -0.20f}, {0.28f, -0.05f, 0.28f, 0.45f, -0.35f}, {0.30f, 0.60f, 0.30f, 0.15f, -0.05f},
     {0.95f, -1.70f, 0.95f, 1.55f, -0.75f}, {0.08f, 0.16f, 0.08f, 0.95f, -0.45f}, {0.55f, 0.00f, -0.55f, 0.25f, -0.15f}},
};

struct outputs {
    float data[AXES][BLOCK];
    float state[AXES][STAGES][2];
};

static float source[AXES][BLOCK];
static struct outputs filtered;
static uint32_t checksum;

static MB_NOINLINE void cascade(const float *in, float *out, const float (*c)[5], float (*d)[2]) {
    for (uint32_t s = 0; s < STAGES; s++) {
        float b0 = c[s][0], b1 = c[s][1], b2 = c[s][2], a1 = c[s][3], a2 = c[s][4];
        float d1 = d[s][0], d2 = d[s][1];
        for (uint32_t n = 0; n < BLOCK; n++) {
            float x = in[n];
            float y = FP_FMA(b0, x, d1);
            d1 = FP_FMA(b1, x, d2);
            d1 = FP_FMA(a1, y, d1);
            d2 = FP_FMA(b2, x, a2 * y);
            out[n] = y;
        }
        d[s][0] = d1;
        d[s][1] = d2;
        in = out; /* a stage's output is the next one's input */
    }
}

static uint32_t fold(const struct outputs *o) {
    uint32_t h = mb_sum_words(MB_SEED, (const uint32_t *)o->data, AXES * BLOCK);
    return mb_sum_words(h, (const uint32_t *)o->state, AXES * STAGES * 2u);
}

void fpbench_filter_init(void) {
    uint32_t s = 0xB10Du;
    for (uint32_t a = 0; a < AXES; a++)
        for (uint32_t n = 0; n < BLOCK; n++) source[a][n] = (float)((int32_t)(mb_rand(&s) >> 22) - 512) * 0.01f;
    checksum = 0;
}

uint32_t fpbench_filter_call(void) {
    for (uint32_t a = 0; a < AXES; a++) {
        for (uint32_t s = 0; s < STAGES; s++) filtered.state[a][s][0] = filtered.state[a][s][1] = 0.0f;
        cascade(source[a], filtered.data[a], coeffs[a], filtered.state[a]);
    }
    checksum = fold(&filtered);
    return checksum;
}

int fpbench_filter_verify(void) {
    static struct outputs direct;
    for (uint32_t a = 0; a < AXES; a++) {
        float(*d)[2] = direct.state[a];
        for (uint32_t s = 0; s < STAGES; s++) d[s][0] = d[s][1] = 0.0f;
        for (uint32_t n = 0; n < BLOCK; n++) {
            float v = source[a][n];
            for (uint32_t s = 0; s < STAGES; s++) {
                const float *c = coeffs[a][s];
                float y = FP_FMA(c[0], v, d[s][0]);
                d[s][0] = FP_FMA(c[3], y, FP_FMA(c[1], v, d[s][1]));
                d[s][1] = FP_FMA(c[2], v, c[4] * y);
                v = y;
            }
            direct.data[a][n] = v;
        }
    }
    return checksum == fold(&direct);
}
