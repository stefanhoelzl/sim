/* A2 `biquad` (membench-arrays): the pattern `biquad-chain`.
 *
 * The table's items and their code:
 * - 3 axes of 32 floats through 6 stages in place: `cascade_f32` runs each axis's block through six transposed
 *   direct form II stages, stage after stage over the whole block (CMSIS-DSP's order): per stage 5 coefficient loads
 *   from flash and 2 state loads, 2 state stores, and one load and one store per sample;
 * - a q15 cascade: `cascade_q15`, 4 direct form I stages over 64 q15 samples in place, per stage 5 coefficients and
 *   4 state halfwords, saturated to q15;
 * - none needed of the context: every call copies the inputs in and clears the states, so it filters the same block.
 * The floats are soft-float library calls under -mfloat-abi=soft, which touch no memory. Verify compares the
 * outputs with a plain computation made at init, sample by sample through all stages, by checksum. */
#include "membench.h"
#include "membench_common.h"

#define AXES 3u
#define BLOCK 32u
#define STAGES 6u
#define Q15_BLOCK 64u
#define Q15_STAGES 4u

/* per stage: b0, b1, b2, a1, a2 (y = b0 x + d1; d1 = b1 x + a1 y + d2; d2 = b2 x + a2 y) */
static const float coeffs[AXES][STAGES][5] = {
    {{0.20f, 0.40f, 0.20f, 0.50f, -0.25f}, {0.30f, -0.10f, 0.30f, 0.40f, -0.30f}, {0.25f, 0.50f, 0.25f, 0.20f, -0.10f},
     {0.90f, -1.60f, 0.90f, 1.50f, -0.70f}, {0.10f, 0.20f, 0.10f, 0.90f, -0.40f}, {0.50f, 0.00f, -0.50f, 0.30f, -0.20f}},
    {{0.15f, 0.30f, 0.15f, 0.60f, -0.30f}, {0.35f, -0.20f, 0.35f, 0.30f, -0.25f}, {0.20f, 0.40f, 0.20f, 0.25f, -0.15f},
     {0.85f, -1.50f, 0.85f, 1.40f, -0.65f}, {0.12f, 0.24f, 0.12f, 0.80f, -0.35f}, {0.45f, 0.00f, -0.45f, 0.35f, -0.25f}},
    {{0.25f, 0.50f, 0.25f, 0.40f, -0.20f}, {0.28f, -0.05f, 0.28f, 0.45f, -0.35f}, {0.30f, 0.60f, 0.30f, 0.15f, -0.05f},
     {0.95f, -1.70f, 0.95f, 1.55f, -0.75f}, {0.08f, 0.16f, 0.08f, 0.95f, -0.45f}, {0.55f, 0.00f, -0.55f, 0.25f, -0.15f}},
};

/* per stage: b0, b1, b2, a1, a2 in q14 (a post-shift of 1) */
static const int16_t coeffs_q15[Q15_STAGES][5] = {
    {3277, 6554, 3277, 8192, -4096},
    {4915, -1638, 4915, 6554, -4915},
    {4096, 8192, 4096, 3277, -1638},
    {2048, 4096, 2048, 12288, -6554},
};

static float source[AXES][BLOCK], data[AXES][BLOCK], state[AXES][STAGES][2];
static int16_t source_q15[Q15_BLOCK], data_q15[Q15_BLOCK], state_q15[Q15_STAGES][4];

static MB_NOINLINE void cascade_f32(float *x, const float (*c)[5], float (*d)[2]) {
    for (uint32_t s = 0; s < STAGES; s++) {
        float b0 = c[s][0], b1 = c[s][1], b2 = c[s][2], a1 = c[s][3], a2 = c[s][4];
        float d1 = d[s][0], d2 = d[s][1];
        for (uint32_t n = 0; n < BLOCK; n++) {
            float in = x[n];
            float out = b0 * in + d1;
            d1 = b1 * in + a1 * out + d2;
            d2 = b2 * in + a2 * out;
            x[n] = out;
        }
        d[s][0] = d1;
        d[s][1] = d2;
    }
}

static inline int16_t sat_q15(int32_t v) { return (int16_t)(v > 32767 ? 32767 : v < -32768 ? -32768 : v); }

static MB_NOINLINE void cascade_q15(int16_t *x) {
    for (uint32_t s = 0; s < Q15_STAGES; s++) {
        int32_t b0 = coeffs_q15[s][0], b1 = coeffs_q15[s][1], b2 = coeffs_q15[s][2];
        int32_t a1 = coeffs_q15[s][3], a2 = coeffs_q15[s][4];
        int32_t x1 = state_q15[s][0], x2 = state_q15[s][1], y1 = state_q15[s][2], y2 = state_q15[s][3];
        for (uint32_t n = 0; n < Q15_BLOCK; n++) {
            int32_t in = x[n];
            int32_t acc = b0 * in + b1 * x1 + b2 * x2 + a1 * y1 + a2 * y2;
            int16_t out = sat_q15(acc >> 14);
            x2 = x1;
            x1 = in;
            y2 = y1;
            y1 = out;
            x[n] = out;
        }
        state_q15[s][0] = (int16_t)x1;
        state_q15[s][1] = (int16_t)x2;
        state_q15[s][2] = (int16_t)y1;
        state_q15[s][3] = (int16_t)y2;
    }
}

static uint32_t outputs_hash(void) {
    uint32_t h = MB_SEED;
    h = mb_sum_words(h, (const uint32_t *)data, AXES * BLOCK);
    h = mb_sum_words(h, (const uint32_t *)state, AXES * STAGES * 2u);
    h = mb_sum_halves(h, (const uint16_t *)data_q15, Q15_BLOCK);
    h = mb_sum_halves(h, (const uint16_t *)state_q15, Q15_STAGES * 4u);
    return h;
}

static uint32_t expected, last_result;

/* The plain path: sample by sample through all stages, into the same buffers. */
static void plain_path(void) {
    for (uint32_t a = 0; a < AXES; a++) {
        float d[STAGES][2];
        for (uint32_t s = 0; s < STAGES; s++) d[s][0] = d[s][1] = 0.0f;
        for (uint32_t n = 0; n < BLOCK; n++) {
            float v = source[a][n];
            for (uint32_t s = 0; s < STAGES; s++) {
                const float *c = coeffs[a][s];
                float out = c[0] * v + d[s][0];
                d[s][0] = c[1] * v + c[3] * out + d[s][1];
                d[s][1] = c[2] * v + c[4] * out;
                v = out;
            }
            data[a][n] = v;
        }
        for (uint32_t s = 0; s < STAGES; s++) state[a][s][0] = d[s][0], state[a][s][1] = d[s][1];
    }
    int32_t st[Q15_STAGES][4];
    for (uint32_t s = 0; s < Q15_STAGES; s++)
        for (uint32_t k = 0; k < 4u; k++) st[s][k] = 0;
    for (uint32_t n = 0; n < Q15_BLOCK; n++) {
        int32_t v = source_q15[n];
        for (uint32_t s = 0; s < Q15_STAGES; s++) {
            const int16_t *c = coeffs_q15[s];
            int32_t acc = c[0] * v + c[1] * st[s][0] + c[2] * st[s][1] + c[3] * st[s][2] + c[4] * st[s][3];
            int32_t out = sat_q15(acc >> 14);
            st[s][1] = st[s][0];
            st[s][0] = v;
            st[s][3] = st[s][2];
            st[s][2] = out;
            v = out;
        }
        data_q15[n] = (int16_t)v;
    }
    for (uint32_t s = 0; s < Q15_STAGES; s++)
        for (uint32_t k = 0; k < 4u; k++) state_q15[s][k] = (int16_t)st[s][k];
}

void arrays_biquad_init(void) {
    uint32_t s = 0xB10Du;
    for (uint32_t a = 0; a < AXES; a++)
        for (uint32_t n = 0; n < BLOCK; n++) source[a][n] = (float)((int32_t)(mb_rand(&s) >> 22) - 512) * 0.01f;
    for (uint32_t n = 0; n < Q15_BLOCK; n++) source_q15[n] = (int16_t)((int32_t)(mb_rand(&s) >> 18) - 8192);
    plain_path();
    expected = outputs_hash();
}

uint32_t arrays_biquad_call(void) {
    for (uint32_t a = 0; a < AXES; a++) {
        for (uint32_t n = 0; n < BLOCK; n++) data[a][n] = source[a][n];
        for (uint32_t s = 0; s < STAGES; s++) state[a][s][0] = state[a][s][1] = 0.0f;
        cascade_f32(data[a], coeffs[a], state[a]);
    }
    for (uint32_t n = 0; n < Q15_BLOCK; n++) data_q15[n] = source_q15[n];
    for (uint32_t s = 0; s < Q15_STAGES; s++)
        for (uint32_t k = 0; k < 4u; k++) state_q15[s][k] = 0;
    cascade_q15(data_q15);
    last_result = outputs_hash();
    return last_result;
}

int arrays_biquad_verify(void) { return last_result == expected; }
