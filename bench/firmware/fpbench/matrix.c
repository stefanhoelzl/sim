/* fpbench-matrix: products of matrices, then the normalization of a vector, as an attitude filter propagates its
 * quaternion, the pattern of CMSIS-DSP's arm_mat_mult_f32 (Source/MatrixFunctions/arm_mat_mult_f32.c:597-734 at
 * 4b6f26593): per element a sum that starts at 0 and a fused sum per column of the first matrix (:654, :696-706), and
 * of arm_quaternion_normalize_f32 (Source/QuaternionMathFunctions/arm_quaternion_normalize_f32.c:84-104): the sum of
 * the squares, its square root, and a division per element.
 *
 * A call starts at one quaternion and makes STEPS steps: the product of two 4 x 4 matrices, its product with the
 * quaternion, and the normalization of the result, which the next step starts at. The matrices' elements are of -1 to
 * 1, so no length nears 0. The checksum is of every step's quaternion and of the last product. Verify makes the same
 * steps on arrays of rows, element by element, without the general product's pointers. */
#include "fpbench.h"
#include "membench_common.h"

#define N 4u
#define STEPS 16u

static float first[STEPS][N * N], second[STEPS][N * N];
static const float start[N] = {0.5f, -0.5f, 0.5f, 0.5f};

struct outputs {
    float product[N * N];
    float quaternions[STEPS][N];
};

static struct outputs made;
static uint32_t checksum;

/* OUT = A * B, of ROWS x INNER and INNER x COLS elements, row by row. */
static MB_NOIPA void multiply(const float *a, const float *b, float *out, uint32_t rows, uint32_t inner,
                              uint32_t cols) {
    for (uint32_t i = 0; i < rows; i++, a += inner)
        for (uint32_t j = 0; j < cols; j++) {
            const float *row = a, *column = b + j;
            float sum = 0.0f;
            for (uint32_t k = 0; k < inner; k++, column += cols) sum = FP_FMA(*row++, *column, sum);
            *out++ = sum;
        }
}

static MB_NOINLINE void normalize(const float *in, float *out) {
    float sum = FP_FMA(in[0], in[0], in[1] * in[1]);
    sum = FP_FMA(in[2], in[2], sum);
    sum = FP_FMA(in[3], in[3], sum);
    float length = __builtin_sqrtf(sum);
    for (uint32_t k = 0; k < N; k++) out[k] = in[k] / length;
}

static uint32_t fold(const struct outputs *o) {
    uint32_t h = mb_sum_words(MB_SEED, (const uint32_t *)o->product, N * N);
    return mb_sum_words(h, (const uint32_t *)o->quaternions, STEPS * N);
}

void fpbench_matrix_init(void) {
    uint32_t s = 0x4A7u;
    for (uint32_t n = 0; n < STEPS; n++)
        for (uint32_t k = 0; k < N * N; k++) {
            first[n][k] = (float)((int32_t)(mb_rand(&s) >> 16) - 32768) * (1.0f / 32768.0f);
            second[n][k] = (float)((int32_t)(mb_rand(&s) >> 16) - 32768) * (1.0f / 32768.0f);
        }
    checksum = 0;
}

uint32_t fpbench_matrix_call(void) {
    const float *q = start;
    for (uint32_t n = 0; n < STEPS; n++) {
        float moved[N];
        multiply(first[n], second[n], made.product, N, N, N);
        multiply(made.product, q, moved, N, N, 1u);
        normalize(moved, made.quaternions[n]);
        q = made.quaternions[n];
    }
    checksum = fold(&made);
    return checksum;
}

int fpbench_matrix_verify(void) {
    static struct outputs direct;
    float q[N] = {start[0], start[1], start[2], start[3]};
    for (uint32_t n = 0; n < STEPS; n++) {
        float moved[N];
        for (uint32_t i = 0; i < N; i++) {
            const float *a = &first[n][N * i];
            float *p = &direct.product[N * i];
            for (uint32_t j = 0; j < N; j++) {
                p[j] = a[0] * second[n][j];
                for (uint32_t k = 1; k < N; k++) p[j] = FP_FMA(a[k], second[n][N * k + j], p[j]);
            }
            moved[i] = FP_FMA(p[3], q[3], FP_FMA(p[2], q[2], FP_FMA(p[1], q[1], p[0] * q[0])));
        }
        float squares = FP_FMA(moved[0], moved[0], moved[1] * moved[1]);
        for (uint32_t k = 2; k < N; k++) squares = FP_FMA(moved[k], moved[k], squares);
        for (uint32_t k = 0; k < N; k++) direct.quaternions[n][k] = q[k] = moved[k] / __builtin_sqrtf(squares);
    }
    return checksum == fold(&direct);
}
