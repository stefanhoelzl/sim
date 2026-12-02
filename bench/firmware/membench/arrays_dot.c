/* A1 `dot` (membench-arrays): the patterns `coefficient-stream` and `unaligned-words`.
 *
 * The table's items and their code:
 * - a q15 FIR of 64 taps: `fir_q15`, the taps in flash, two per aligned word load; the state window starts at every
 *   sample offset, so its two-sample words are loaded unaligned (`mb_ld32u`) at odd offsets; the block's input is
 *   copied into the state and the last 63 samples are copied back to its start after the block (CMSIS-DSP); one block
 *   of 64 samples per call;
 * - an f32 FIR of 64 taps: `fir_f32`, taps in flash, state copied in and back the same way; one block of 64 samples
 *   per call (the floats are soft-float library calls under -mfloat-abi=soft, which touch no memory);
 * - an int8 layer with 16 KB of weights in flash, rows of 27 bytes: `weights`, 606 rows of 3 x 3 x 3; the call runs
 *   8 row pairs spread over the whole 16 KB against all 37 columns of the 2 KB activation buffer (an im2col buffer
 *   of 27 int8 values per column widened to q15, as CMSIS-NN's s8 convolution builds it), so the activations are
 *   re-read per row pair; per 4 values of k a 2 x 2 block of dot products loads one word of 4 weights per row
 *   (widened in registers, `widen4`) and two words of 2 activations per column, 6 loads per 16
 *   multiply-accumulates (0.375 per MAC); rows start at multiples of 27 bytes and columns at multiples of 54, so
 *   both are read as unaligned words; the 3-value tails by bytes and halfwords;
 * - weight sums by bytes: `weight_sum` sums each used row's 27 bytes by byte loads first (the input offset term);
 * - depthwise reads at a channel stride: `depthwise` reads an 8 x 8 x 16 HWC activation map a byte at a time, 16
 *   bytes apart per channel step, for 8 of its channels, 3 x 3 kernels from flash.
 * The tables in flash are generated at compile time by MB_HASH. Verify compares the call's outputs with a plain
 * computation made at init (byte and element indexing, no word loads), by checksum. */
#include <arm_acle.h>

#include "membench.h"
#include "membench_common.h"

/* ---- the FIRs ---- */
#define TAPS 64u
#define BLOCK_Q15 64u
#define BLOCK_F32 64u

#define T1(i) (int16_t)((int32_t)(MB_HASH((i) + 5000u) >> 22) - 512),
#define T4(i) T1(i) T1((i) + 1u) T1((i) + 2u) T1((i) + 3u)
#define T16(i) T4(i) T4((i) + 4u) T4((i) + 8u) T4((i) + 12u)
static const int16_t taps_q15[TAPS] __attribute__((aligned(4))) = {T16(0u) T16(16u) T16(32u) T16(48u)};

#define TF1(i) ((float)((int32_t)(MB_HASH((i) + 7000u) >> 24) - 128) * (1.0f / 2048.0f)),
#define TF4(i) TF1(i) TF1((i) + 1u) TF1((i) + 2u) TF1((i) + 3u)
#define TF16(i) TF4(i) TF4((i) + 4u) TF4((i) + 8u) TF4((i) + 12u)
static const float taps_f32[TAPS] = {TF16(0u) TF16(16u) TF16(32u) TF16(48u)};

static int16_t state_q15[TAPS - 1u + BLOCK_Q15] __attribute__((aligned(4)));
static int16_t history_q15[TAPS - 1u], input_q15[BLOCK_Q15], out_q15[BLOCK_Q15];
static float state_f32[TAPS - 1u + BLOCK_F32];
static float history_f32[TAPS - 1u], input_f32[BLOCK_F32], out_f32[BLOCK_F32];

static MB_NOINLINE void fir_q15(void) {
    for (uint32_t i = 0; i < TAPS - 1u; i++) state_q15[i] = history_q15[i];
    for (uint32_t i = 0; i < BLOCK_Q15; i++) state_q15[TAPS - 1u + i] = input_q15[i];
    const uint32_t *h = (const uint32_t *)taps_q15;
    for (uint32_t n = 0; n < BLOCK_Q15; n++) {
        const int16_t *x = &state_q15[n];
        int32_t acc = 0;
        for (uint32_t k = 0; k < TAPS / 2u; k++) {
            uint32_t xx = mb_ld32u(x + 2u * k), hh = h[k];
            acc = __smlad(xx, hh, acc);
        }
        out_q15[n] = (int16_t)(acc >> 15);
    }
    for (uint32_t i = 0; i < TAPS - 1u; i++) state_q15[i] = state_q15[BLOCK_Q15 + i]; /* copied back */
}

static MB_NOINLINE void fir_f32(void) {
    for (uint32_t i = 0; i < TAPS - 1u; i++) state_f32[i] = history_f32[i];
    for (uint32_t i = 0; i < BLOCK_F32; i++) state_f32[TAPS - 1u + i] = input_f32[i];
    for (uint32_t n = 0; n < BLOCK_F32; n++) {
        float acc = 0.0f;
        for (uint32_t k = 0; k < TAPS; k++) acc += state_f32[n + k] * taps_f32[k];
        out_f32[n] = acc;
    }
    for (uint32_t i = 0; i < TAPS - 1u; i++) state_f32[i] = state_f32[BLOCK_F32 + i];
}

/* ---- the int8 layer ---- */
#define ROW 27u
#define ROWS 606u
#define COLS 37u
#define ROW_PAIRS 8u
#define IN_OFFSET 128

#define W1(i) (int8_t)(MB_HASH(i) >> 24),
#define W4(i) W1(i) W1((i) + 1u) W1((i) + 2u) W1((i) + 3u)
#define W16(i) W4(i) W4((i) + 4u) W4((i) + 8u) W4((i) + 12u)
#define W64(i) W16(i) W16((i) + 16u) W16((i) + 32u) W16((i) + 48u)
#define W256(i) W64(i) W64((i) + 64u) W64((i) + 128u) W64((i) + 192u)
#define W1024(i) W256(i) W256((i) + 256u) W256((i) + 512u) W256((i) + 768u)
#define W4096(i) W1024(i) W1024((i) + 1024u) W1024((i) + 2048u) W1024((i) + 3072u)
static const int8_t weights[16384] __attribute__((aligned(4))) = {W4096(0u) W4096(4096u) W4096(8192u)
                                                                       W4096(12288u)};

static const uint16_t pair_rows[ROW_PAIRS] = {0u, 76u, 150u, 226u, 302u, 378u, 454u, 604u};

/* the im2col buffer: 37 columns of 27 int8 values widened to q15, 1 998 bytes */
static int16_t activations[COLS * ROW] __attribute__((aligned(4)));
static int8_t out_layer[2u * ROW_PAIRS][COLS] __attribute__((aligned(4)));

/* Four int8 weights of W widened to two q15 pairs in order, (w0, w1) and (w2, w3): CMSIS-NN's read_and_pad. */
static inline void widen4(uint32_t w, uint32_t *lo, uint32_t *hi) {
    uint32_t even = __sxtb16(w), odd = __sxtb16(__ror(w, 8)); /* (w0, w2), (w1, w3) */
    *lo = (even & 0xFFFFu) | (odd << 16);
    *hi = (even >> 16) | (odd & 0xFFFF0000u);
}

static MB_NOINLINE int32_t weight_sum(const int8_t *w) {
    int32_t s = 0;
    for (uint32_t k = 0; k < ROW; k++) s += w[k];
    return s;
}

static inline int8_t requantize(int32_t acc, int32_t wsum) {
    int32_t v = (acc + wsum * IN_OFFSET) >> 8;
    return (int8_t)(v > 127 ? 127 : v < -128 ? -128 : v);
}

/* Per 4 values of k, a 2 x 2 block loads one word of 4 weights per row and two words of 2 q15 activations per column:
 * 6 loads for 16 multiply-accumulates, 0.375 per MAC (CMSIS-NN's arm_nn_mat_mult_kernel_s8_s16). */
static MB_NOINLINE void layer(void) {
    for (uint32_t p = 0; p < ROW_PAIRS; p++) {
        uint32_t r = pair_rows[p];
        const int8_t *w0 = &weights[r * ROW], *w1 = w0 + ROW;
        int32_t s0 = weight_sum(w0), s1 = weight_sum(w1);
        int8_t *o0 = out_layer[2u * p], *o1 = out_layer[2u * p + 1u];
        uint32_t c = 0;
        for (; c + 1u < COLS; c += 2u) {
            const int16_t *a0 = &activations[c * ROW], *a1 = a0 + ROW;
            int32_t acc00 = 0, acc01 = 0, acc10 = 0, acc11 = 0;
            for (uint32_t k = 0; k < 24u; k += 4u) {
                uint32_t y0lo, y0hi, y1lo, y1hi;
                widen4(mb_ld32u(w0 + k), &y0lo, &y0hi);
                widen4(mb_ld32u(w1 + k), &y1lo, &y1hi);
                uint32_t x0lo = mb_ld32u(a0 + k), x0hi = mb_ld32u(a0 + k + 2u);
                uint32_t x1lo = mb_ld32u(a1 + k), x1hi = mb_ld32u(a1 + k + 2u);
                acc00 = __smlad(y0hi, x0hi, __smlad(y0lo, x0lo, acc00));
                acc01 = __smlad(y0hi, x1hi, __smlad(y0lo, x1lo, acc01));
                acc10 = __smlad(y1hi, x0hi, __smlad(y1lo, x0lo, acc10));
                acc11 = __smlad(y1hi, x1hi, __smlad(y1lo, x1lo, acc11));
            }
            for (uint32_t k = 24u; k < ROW; k++) {
                int32_t x0 = a0[k], x1 = a1[k], y0 = w0[k], y1 = w1[k];
                acc00 += y0 * x0;
                acc01 += y0 * x1;
                acc10 += y1 * x0;
                acc11 += y1 * x1;
            }
            o0[c] = requantize(acc00, s0);
            o0[c + 1u] = requantize(acc01, s0);
            o1[c] = requantize(acc10, s1);
            o1[c + 1u] = requantize(acc11, s1);
        }
        for (; c < COLS; c++) {
            const int16_t *a0 = &activations[c * ROW];
            int32_t acc0 = 0, acc1 = 0;
            for (uint32_t k = 0; k < 24u; k += 4u) {
                uint32_t y0lo, y0hi, y1lo, y1hi;
                widen4(mb_ld32u(w0 + k), &y0lo, &y0hi);
                widen4(mb_ld32u(w1 + k), &y1lo, &y1hi);
                uint32_t xlo = mb_ld32u(a0 + k), xhi = mb_ld32u(a0 + k + 2u);
                acc0 = __smlad(y0hi, xhi, __smlad(y0lo, xlo, acc0));
                acc1 = __smlad(y1hi, xhi, __smlad(y1lo, xlo, acc1));
            }
            for (uint32_t k = 24u; k < ROW; k++) {
                acc0 += w0[k] * a0[k];
                acc1 += w1[k] * a0[k];
            }
            o0[c] = requantize(acc0, s0);
            o1[c] = requantize(acc1, s1);
        }
    }
}

/* ---- the depthwise convolution ---- */
#define DW_SIZE 8u
#define DW_CH 16u
#define DW_USED 8u
#define DW_OUT 3u

#define K1(i) (int8_t)(MB_HASH((i) + 9000u) >> 25),
#define K9(i) K1(i) K1((i) + 1u) K1((i) + 2u) K1((i) + 3u) K1((i) + 4u) K1((i) + 5u) K1((i) + 6u) K1((i) + 7u) K1((i) + 8u)
/* [channel][ky][kx] */
static const int8_t dw_kernels[DW_USED * 9u] = {K9(0u) K9(9u) K9(18u) K9(27u) K9(36u) K9(45u) K9(54u) K9(63u)};

static int8_t dw_input[DW_SIZE * DW_SIZE * DW_CH] __attribute__((aligned(4)));
static int8_t dw_out[DW_OUT * DW_OUT * DW_USED] __attribute__((aligned(4)));

static MB_NOINLINE void depthwise(void) {
    for (uint32_t y = 0; y < DW_OUT; y++)
        for (uint32_t x = 0; x < DW_OUT; x++)
            for (uint32_t c = 0; c < DW_USED; c++) {
                const int8_t *in = &dw_input[((2u * y) * DW_SIZE + 2u * x) * DW_CH + 2u * c];
                const int8_t *k = &dw_kernels[c * 9u];
                int32_t acc = 0;
                for (uint32_t ky = 0; ky < 3u; ky++)
                    for (uint32_t kx = 0; kx < 3u; kx++) acc += in[(ky * DW_SIZE + kx) * DW_CH] * k[ky * 3u + kx];
                int32_t v = acc >> 6;
                dw_out[(y * DW_OUT + x) * DW_USED + c] = (int8_t)(v > 127 ? 127 : v < -128 ? -128 : v);
            }
}

/* ---- the checksum and the plain path ---- */
static uint32_t outputs_hash(void) {
    uint32_t h = MB_SEED;
    h = mb_sum_halves(h, (const uint16_t *)out_q15, BLOCK_Q15);
    h = mb_sum_halves(h, (const uint16_t *)state_q15, TAPS - 1u);
    h = mb_sum_words(h, (const uint32_t *)out_f32, BLOCK_F32);
    h = mb_sum_words(h, (const uint32_t *)state_f32, TAPS - 1u);
    h = mb_sum_words(h, (const uint32_t *)out_layer, sizeof out_layer / 4u);
    h = mb_sum_words(h, (const uint32_t *)dw_out, sizeof dw_out / 4u);
    return h;
}

static uint32_t expected, last_result;

/* The same outputs by element indexing, written into the same buffers. */
static void plain_path(void) {
    for (uint32_t n = 0; n < BLOCK_Q15; n++) {
        int32_t acc = 0;
        for (uint32_t k = 0; k < TAPS; k++) {
            uint32_t j = n + k;
            int32_t x = j < TAPS - 1u ? history_q15[j] : input_q15[j - (TAPS - 1u)];
            acc += x * taps_q15[k];
        }
        out_q15[n] = (int16_t)(acc >> 15);
    }
    for (uint32_t i = 0; i < TAPS - 1u; i++) {
        uint32_t j = BLOCK_Q15 + i;
        state_q15[i] = j < TAPS - 1u ? history_q15[j] : input_q15[j - (TAPS - 1u)];
    }
    for (uint32_t n = 0; n < BLOCK_F32; n++) {
        float acc = 0.0f;
        for (uint32_t k = 0; k < TAPS; k++) {
            uint32_t j = n + k;
            acc += (j < TAPS - 1u ? history_f32[j] : input_f32[j - (TAPS - 1u)]) * taps_f32[k];
        }
        out_f32[n] = acc;
    }
    for (uint32_t i = 0; i < TAPS - 1u; i++) {
        uint32_t j = BLOCK_F32 + i;
        state_f32[i] = j < TAPS - 1u ? history_f32[j] : input_f32[j - (TAPS - 1u)];
    }
    for (uint32_t p = 0; p < ROW_PAIRS; p++)
        for (uint32_t d = 0; d < 2u; d++) {
            uint32_t r = pair_rows[p] + d;
            int32_t s = 0;
            for (uint32_t k = 0; k < ROW; k++) s += weights[r * ROW + k];
            for (uint32_t c = 0; c < COLS; c++) {
                int32_t acc = 0;
                for (uint32_t k = 0; k < ROW; k++) acc += weights[r * ROW + k] * activations[c * ROW + k];
                out_layer[2u * p + d][c] = requantize(acc, s);
            }
        }
    for (uint32_t y = 0; y < DW_OUT; y++)
        for (uint32_t x = 0; x < DW_OUT; x++)
            for (uint32_t c = 0; c < DW_USED; c++) {
                int32_t acc = 0;
                for (uint32_t ky = 0; ky < 3u; ky++)
                    for (uint32_t kx = 0; kx < 3u; kx++)
                        acc += dw_input[((2u * y + ky) * DW_SIZE + 2u * x + kx) * DW_CH + 2u * c] *
                               dw_kernels[c * 9u + ky * 3u + kx];
                int32_t v = acc >> 6;
                dw_out[(y * DW_OUT + x) * DW_USED + c] = (int8_t)(v > 127 ? 127 : v < -128 ? -128 : v);
            }
}

void arrays_dot_init(void) {
    uint32_t s = 0xD07u;
    for (uint32_t i = 0; i < TAPS - 1u; i++) history_q15[i] = (int16_t)mb_rand(&s);
    for (uint32_t i = 0; i < BLOCK_Q15; i++) input_q15[i] = (int16_t)mb_rand(&s);
    for (uint32_t i = 0; i < TAPS - 1u; i++) history_f32[i] = (float)((int32_t)(mb_rand(&s) >> 20) - 2048);
    for (uint32_t i = 0; i < BLOCK_F32; i++) input_f32[i] = (float)((int32_t)(mb_rand(&s) >> 20) - 2048);
    for (uint32_t i = 0; i < COLS * ROW; i++) activations[i] = (int8_t)mb_rand(&s); /* int8 values, widened */
    for (uint32_t i = 0; i < sizeof dw_input; i++) dw_input[i] = (int8_t)mb_rand(&s);
    plain_path();
    expected = outputs_hash();
}

uint32_t arrays_dot_call(void) {
    fir_q15();
    fir_f32();
    layer();
    depthwise();
    last_result = outputs_hash();
    return last_result;
}

int arrays_dot_verify(void) { return last_result == expected; }
