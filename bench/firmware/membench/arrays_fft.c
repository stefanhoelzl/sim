/* A3a `fft` (membench-arrays): the pattern `strided-2d`, the FFT part of the report's A3 row.
 *
 * The table's item and its code:
 * - a 1 024-point complex FFT in place with twiddles and a permutation table from flash: `fft`, a radix-4
 *   decimation-in-frequency FFT of 1 024 q31 complex points (8 KB), five stages, each butterfly 8 words n2 apart
 *   (n2 = 256, 64, 16, 4, 1 points) read, combined, and written back, with three twiddles of `twiddles` (8 KB of
 *   flash, generated at compile time from a series), each stage scaled by 1/4; then `digit_reverse` swaps the points
 *   by the 1 024-entry table `reversed` (2 KB of flash). The first stage reads the input array and writes the data
 *   array (the copy that makes every call transform the same points, folded into the stage); the other four work in
 *   place. Plain C, as the human decided, with GCC's pre-allocation scheduling off for `fft` (`FFT_NO_SCHEDULE`);
 *   about 10 words of each butterfly still go through the stack. A call is about 48 300
 *   accesses: 41 400 for the stages, 4 900 for the permutation, 2 000 for the hash.
 * The human's decision split the report's A3 into this kernel (the FFT, 17 % of A3) and `strided` (the covariance
 * and the patches). The call hashes the transformed points. Verify compares eight bins with a direct DFT of the
 * input computed at init (a second, plain path through the same twiddles) and the call's hash with the data. */
#include "membench.h"
#include "membench_common.h"

/* ---- the FFT ---- */
#define N 1024u

#define PI2N (6.283185307179586 / 1024.0)
#define COS_SERIES(x)                                                                                                  \
    (1.0 - (x) * (x) / 2.0 *                                                                                           \
               (1.0 - (x) * (x) / 12.0 *                                                                               \
                          (1.0 - (x) * (x) / 30.0 *                                                                    \
                                     (1.0 - (x) * (x) / 56.0 *                                                         \
                                                (1.0 - (x) * (x) / 90.0 *                                              \
                                                           (1.0 - (x) * (x) / 132.0 *                                  \
                                                                      (1.0 - (x) * (x) / 182.0 *                       \
                                                                                 (1.0 - (x) * (x) / 240.0))))))))
/* cos(2 pi k / 1024) by quarter waves, so the series only sees angles up to pi / 2 */
#define QCOS(k)                                                                                                        \
    ((k) <= 256u    ? COS_SERIES((double)(k) * PI2N)                                                                    \
     : (k) <= 512u ? -COS_SERIES((double)(512u - (k)) * PI2N)                                                           \
     : (k) <= 768u ? -COS_SERIES((double)((k) - 512u) * PI2N)                                                           \
                   : COS_SERIES((double)(1024u - (k)) * PI2N))
#define QSIN(k) QCOS(((k) + 768u) % 1024u)
#define Q31(v) ((v) >= 1.0 ? 2147483647 : (int32_t)((v) * 2147483648.0 + ((v) >= 0.0 ? 0.5 : -0.5)))
#define TW1(k) Q31(QCOS(k)), Q31(QSIN(k)),
#define TW4(k) TW1(k) TW1((k) + 1u) TW1((k) + 2u) TW1((k) + 3u)
#define TW16(k) TW4(k) TW4((k) + 4u) TW4((k) + 8u) TW4((k) + 12u)
#define TW64(k) TW16(k) TW16((k) + 16u) TW16((k) + 32u) TW16((k) + 48u)
#define TW256(k) TW64(k) TW64((k) + 64u) TW64((k) + 128u) TW64((k) + 192u)
/* cos and sin of 2 pi k / 1024, q31: 8 KB */
static const int32_t twiddles[2u * N] = {TW256(0u) TW256(256u) TW256(512u) TW256(768u)};

/* base-4 digit reversal of 5 digits */
#define REV5(i)                                                                                                        \
    ((((i) & 3u) << 8) | ((((i) >> 2) & 3u) << 6) | ((((i) >> 4) & 3u) << 4) | ((((i) >> 6) & 3u) << 2) |             \
     (((i) >> 8) & 3u))
#define R1(i) (uint16_t) REV5(i),
#define R4(i) R1(i) R1((i) + 1u) R1((i) + 2u) R1((i) + 3u)
#define R16(i) R4(i) R4((i) + 4u) R4((i) + 8u) R4((i) + 12u)
#define R64(i) R16(i) R16((i) + 16u) R16((i) + 32u) R16((i) + 48u)
#define R256(i) R64(i) R64((i) + 64u) R64((i) + 128u) R64((i) + 192u)
static const uint16_t reversed[N] = {R256(0u) R256(256u) R256(512u) R256(768u)};

static int32_t fft_input[2u * N], fft_data[2u * N];


/* p times conj(w) = p e^(-i theta): the forward FFT's twiddle */
static inline __attribute__((always_inline)) void twiddle(int32_t *re, int32_t *im, uint32_t k) {
    int32_t c = twiddles[2u * k], s = twiddles[2u * k + 1u];
    int32_t r = *re, i = *im;
    *re = (int32_t)(((int64_t)r * c + (int64_t)i * s) >> 31); /* a multiply and a multiply-accumulate */
    *im = (int32_t)(((int64_t)i * c - (int64_t)r * s) >> 31);
}

/* One radix-4 butterfly: 8 words n2 apart read from IN, scaled by 1/4, written to OUT; the outputs are stored as
 * soon as they are known, so few values stay live. */
static inline __attribute__((always_inline)) void butterfly(const int32_t *in, int32_t *out, uint32_t o, uint32_t k1) {
    int32_t x0r = in[0] >> 2, x0i = in[1] >> 2, x2r = in[2u * o] >> 2, x2i = in[2u * o + 1u] >> 2;
    int32_t ar = x0r + x2r, ai = x0i + x2i, br = x0r - x2r, bi = x0i - x2i;
    int32_t x1r = in[o] >> 2, x1i = in[o + 1u] >> 2, x3r = in[3u * o] >> 2, x3i = in[3u * o + 1u] >> 2;
    int32_t cr = x1r + x3r, ci = x1i + x3i, dr = x1r - x3r, di = x1i - x3i;
    out[0] = ar + cr;
    out[1] = ai + ci;
    int32_t yr = ar - cr, yi = ai - ci;
    if (k1) twiddle(&yr, &yi, 2u * k1);
    out[2u * o] = yr;
    out[2u * o + 1u] = yi;
    yr = br + di; /* b - i d */
    yi = bi - dr;
    if (k1) twiddle(&yr, &yi, k1);
    out[o] = yr;
    out[o + 1u] = yi;
    yr = br - di; /* b + i d */
    yi = bi + dr;
    if (k1) twiddle(&yr, &yi, 3u * k1);
    out[3u * o] = yr;
    out[3u * o + 1u] = yi;
}

/* GCC's scheduling before register allocation hoists the twiddle loads and the butterfly's loads ahead of their
 * uses and spills about 20 words per butterfly (60 500 accesses a call); without it about 10 stack accesses remain per
 * butterfly (48 300 a call). */
#if defined(__GNUC__) && !defined(__clang__)
#define FFT_NO_SCHEDULE __attribute__((optimize("no-schedule-insns")))
#else
#define FFT_NO_SCHEDULE
#endif

/* The first stage reads the input and writes the data; the other four work in place, twiddle by twiddle: the three
 * twiddles of j come from flash once per j (GCC keeps them in stack slots across the groups); none for k1 = 0. */
static MB_NOINLINE FFT_NO_SCHEDULE void fft(const int32_t *src, int32_t *x) {
    for (uint32_t j = 0; j < N / 4u; j++) butterfly(&src[2u * j], &x[2u * j], N / 2u, j);
    for (uint32_t n1 = N / 4u; n1 >= 4u; n1 >>= 2) {
        uint32_t n2 = n1 >> 2, step = N / n1;
        for (uint32_t j = 0; j < n2; j++)
            for (uint32_t g = 0; g < N; g += n1) butterfly(&x[2u * (g + j)], &x[2u * (g + j)], 2u * n2, j * step);
    }
}

static MB_NOINLINE void digit_reverse(int32_t *x) {
    for (uint32_t i = 0; i < N; i++) {
        uint32_t j = reversed[i];
        if (i < j) {
            int32_t r = x[2u * i], m = x[2u * i + 1u];
            x[2u * i] = x[2u * j];
            x[2u * i + 1u] = x[2u * j + 1u];
            x[2u * j] = r;
            x[2u * j + 1u] = m;
        }
    }
}

/* ---- the kernel ---- */
#define BINS 8u
static const uint16_t bins[BINS] = {0u, 1u, 2u, 137u, 256u, 511u, 800u, 1023u};
static int32_t expected[BINS][2];
static uint32_t last_result;

void arrays_fft_init(void) {
    uint32_t s = 0x57D2u;
    for (uint32_t i = 0; i < 2u * N; i++) fft_input[i] = (int32_t)(mb_rand(&s) >> 4) - (1 << 27);
    /* the second path: a direct DFT of the bins, scaled by 1/1024 like the FFT */
    for (uint32_t b = 0; b < BINS; b++) {
        int64_t re = 0, im = 0;
        for (uint32_t n = 0; n < N; n++) {
            uint32_t k = (n * bins[b]) % N;
            int64_t c = twiddles[2u * k], sn = twiddles[2u * k + 1u], xr = fft_input[2u * n],
                    xi = fft_input[2u * n + 1u];
            re += (xr * c + xi * sn) >> 31;
            im += (xi * c - xr * sn) >> 31;
        }
        expected[b][0] = (int32_t)(re >> 10);
        expected[b][1] = (int32_t)(im >> 10);
    }
}

uint32_t arrays_fft_call(void) {
    fft(fft_input, fft_data);
    digit_reverse(fft_data);
    last_result = mb_sum_words(MB_SEED, (const uint32_t *)fft_data, 2u * N);
    return last_result;
}

int arrays_fft_verify(void) {
    for (uint32_t b = 0; b < BINS; b++) {
        int32_t dr = expected[b][0] - fft_data[2u * bins[b]], di = expected[b][1] - fft_data[2u * bins[b] + 1u];
        if (dr < -4096 || dr > 4096 || di < -4096 || di > 4096) return 0;
    }
    return last_result == mb_sum_words(MB_SEED, (const uint32_t *)fft_data, 2u * N);
}
