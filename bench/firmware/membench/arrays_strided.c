/* A3b `strided` (membench-arrays): the pattern `strided-2d`, the covariance and patch part of the report's A3 row.
 *
 * The table's items and their code:
 * - a 24 x 24 covariance predict: `predict` adds rows to rows and columns to columns of a float matrix (the columns at
 *   a 96-byte stride) and the process noise to its diagonal, then mirrors the upper triangle into the lower;
 * - rank-one updates with mirrored stores: `fuse`, twelve scalar fusions per call (`fusions`); each reads a column at
 *   the 96-byte stride, then updates the upper triangle and stores every element a second time at its mirrored place;
 * - a 3 x 3 patch gather widened to int16: `gather`, 3 x 3 x 3 int8 patches of a 10 x 10 x 3 image gathered into an
 *   int16 scratch row per output position, 32 positions (CMSIS-NN's im2col).
 * The human's decision split the report's A3 into `fft` (the 1 024-point FFT) and this kernel. The proportions: the
 * table's rows give the covariance about 75 % of A3 (PX4's .601 and ArduPilot's .72) and the patches about 8 %
 * (CMSIS-NN's .15), so here about 90 % and 10 %; twelve fusions and 32 patches come to 88 % and 12 % of a call of
 * about 22 300 accesses (fusions 16 400, predict and copy 2 700, patches 2 600, matrix hash 600). The call copies the
 * matrix in first, so it repeats the same work. The floats are soft-float library calls under -mfloat-abi=soft.
 * Verify compares the matrix with a plain full-matrix computation (and checks its symmetry), the patches with direct
 * indexing, and the call's hash with the outputs. */
#include "membench.h"
#include "membench_common.h"

/* ---- the covariance ---- */
#define S 24u
static float P0[S][S], P[S][S];
static float row_m[S], gain[S];
static const float process_noise[S] = {0.01f, 0.01f, 0.01f, 0.02f, 0.02f, 0.02f, 0.001f, 0.001f,
                                       0.001f, 0.005f, 0.005f, 0.005f, 0.0001f, 0.0001f, 0.0001f, 0.0002f,
                                       0.0002f, 0.0002f, 0.003f, 0.003f, 0.003f, 0.0005f, 0.0005f, 0.0005f};
#define DT 0.01f

static MB_NOINLINE void predict(float (*p)[S]) {
    for (uint32_t i = 0; i < 6u; i++) /* rows: position += dt * velocity */
        for (uint32_t j = 0; j < S; j++) p[i][j] += DT * p[i + 6u][j];
    for (uint32_t i = 0; i < 6u; i++) /* columns, at a 96-byte stride */
        for (uint32_t j = 0; j < S; j++) p[j][i] += DT * p[j][i + 6u];
    for (uint32_t i = 0; i < S; i++) p[i][i] += process_noise[i];
    for (uint32_t i = 0; i < S; i++)
        for (uint32_t j = i + 1u; j < S; j++) p[j][i] = p[i][j]; /* mirrored */
}

static MB_NOINLINE void fuse(float (*p)[S], uint32_t m, float r) {
    float s = p[m][m] + r;
    for (uint32_t i = 0; i < S; i++) gain[i] = p[i][m] / s; /* a column, at a 96-byte stride */
    for (uint32_t j = 0; j < S; j++) row_m[j] = p[m][j];
    for (uint32_t i = 0; i < S; i++) {
        float k = gain[i];
        for (uint32_t j = i; j < S; j++) {
            float v = p[i][j] - k * row_m[j];
            p[i][j] = v;
            p[j][i] = v; /* mirrored */
        }
    }
}

/* ---- the patch gather ---- */
#define IMG 10u
#define CH 3u
#define PATCH (9u * CH)
#define POSITIONS 32u
static int8_t image[IMG * IMG * CH];
static int16_t scratch[POSITIONS][PATCH];

static MB_NOINLINE void gather(void) {
    for (uint32_t p = 0; p < POSITIONS; p++) {
        uint32_t y = (p / 8u) * 2u, x = p % 8u; /* four rows of eight, overlapping */
        int16_t *out = scratch[p];
        for (uint32_t ky = 0; ky < 3u; ky++) {
            const int8_t *row = &image[((y + ky) * IMG + x) * CH];
            for (uint32_t k = 0; k < 3u * CH; k++) *out++ = (int16_t)(row[k] + 128); /* widened, input offset */
        }
    }
}

/* ---- the kernel ---- */
#define FUSIONS 12u
static const struct {
    uint8_t m;
    float r;
} fusions[FUSIONS] = {{3u, 0.05f}, {17u, 0.2f}, {9u, 0.1f},  {21u, 0.3f}, {0u, 0.08f},  {12u, 0.15f},
                      {6u, 0.12f}, {23u, 0.4f}, {14u, 0.06f}, {1u, 0.25f}, {19u, 0.09f}, {7u, 0.18f}};
static uint32_t last_result;

void arrays_strided_init(void) {
    uint32_t s = 0x57D2u;
    /* a symmetric positive definite start: a diagonal and small couplings */
    for (uint32_t i = 0; i < S; i++)
        for (uint32_t j = i; j < S; j++) {
            float v = i == j ? 1.0f + (float)i * 0.1f : (float)((int32_t)(mb_rand(&s) >> 24) - 128) * 0.0002f;
            P0[i][j] = P0[j][i] = v;
        }
    for (uint32_t i = 0; i < sizeof image; i++) image[i] = (int8_t)mb_rand(&s);
}

static uint32_t hash_outputs(void) {
    uint32_t h = mb_sum_words(MB_SEED, (const uint32_t *)P, S * S);
    return mb_sum_halves(h, (const uint16_t *)scratch, POSITIONS * PATCH);
}

uint32_t arrays_strided_call(void) {
    for (uint32_t i = 0; i < S; i++)
        for (uint32_t j = 0; j < S; j++) P[i][j] = P0[i][j];
    predict(P);
    for (uint32_t f = 0; f < FUSIONS; f++) fuse(P, fusions[f].m, fusions[f].r);
    gather();
    last_result = hash_outputs();
    return last_result;
}

static int close_enough(float a, float b) {
    float d = a - b, m = a < 0.0f ? -a : a;
    if (d < 0.0f) d = -d;
    return d <= 1e-4f * (m + 1e-3f);
}

int arrays_strided_verify(void) {
    /* the covariance: symmetric, and the same as a full-matrix computation */
    static float Q[S][S];
    for (uint32_t i = 0; i < S; i++)
        for (uint32_t j = 0; j < S; j++) {
            if (P[i][j] != P[j][i]) return 0;
            Q[i][j] = P0[i][j];
        }
    for (uint32_t i = 0; i < 6u; i++)
        for (uint32_t j = 0; j < S; j++) Q[i][j] += DT * Q[i + 6u][j];
    for (uint32_t i = 0; i < 6u; i++)
        for (uint32_t j = 0; j < S; j++) Q[j][i] += DT * Q[j][i + 6u];
    for (uint32_t i = 0; i < S; i++) Q[i][i] += process_noise[i];
    for (uint32_t f = 0; f < FUSIONS; f++) {
        uint32_t m = fusions[f].m;
        float s = Q[m][m] + fusions[f].r, k[S], rm[S];
        for (uint32_t i = 0; i < S; i++) k[i] = Q[i][m] / s, rm[i] = Q[m][i];
        for (uint32_t i = 0; i < S; i++)
            for (uint32_t j = 0; j < S; j++) Q[i][j] -= k[i] * rm[j];
    }
    for (uint32_t i = 0; i < S; i++)
        for (uint32_t j = i; j < S; j++)
            if (!close_enough(P[i][j], Q[i][j])) return 0;
    for (uint32_t p = 0; p < POSITIONS; p++) {
        uint32_t y = (p / 8u) * 2u, x = p % 8u;
        for (uint32_t ky = 0; ky < 3u; ky++)
            for (uint32_t kx = 0; kx < 3u; kx++)
                for (uint32_t c = 0; c < CH; c++)
                    if (scratch[p][(ky * 3u + kx) * CH + c] != image[((y + ky) * IMG + x + kx) * CH + c] + 128) return 0;
    }
    return last_result == hash_outputs();
}
