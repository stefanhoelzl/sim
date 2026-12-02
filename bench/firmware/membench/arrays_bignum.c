/* A6 `bignum` (membench-arrays): the pattern `limb-mac`.
 *
 * The table's items and their code:
 * - Montgomery multiplies of 8, 32, and 64 limbs: `montmul`, per limb of A two passes of `mul_add` over the
 *   accumulator, one multiplying B by the limb and one N by the reduction factor; each pass reads two sequential word
 *   streams and writes one back, a single load or store per limb (3 accesses per limb product), then a final
 *   conditional subtraction (Mbed TLS's mpi_montmul);
 * - the proportions: the table names the three sizes without a split between them; a multiply costs about 6 n^2
 *   accesses plus the frames of its 2 n passes, so the call runs one 64-limb multiply (about 27 000 accesses), one
 *   32-limb (about 7 100), and two 8-limb (about 1 000 each): each size once, the smallest twice so it is not lost in
 *   the others; the call is about 36 000 accesses;
 * - no allocation per operation: the accumulator is static and cleared by the kernel's own loop per operation.
 * Verify compares every product with a radix-2 Montgomery multiply done bit by bit. */
#include "membench.h"
#include "membench_common.h"

#define SMALL 8u
#define SMALL_OPS 2u
#define MID 32u
#define BIG 64u

static uint32_t n_small[SMALL], a_small[SMALL_OPS][SMALL], b_small[SMALL_OPS][SMALL], r_small[SMALL_OPS][SMALL];
static uint32_t n_mid[MID], a_mid[MID], b_mid[MID], r_mid[MID];
static uint32_t n_big[BIG], a_big[BIG], b_big[BIG], r_big[BIG];
static uint32_t mm_small, mm_mid, mm_big;
static uint32_t acc[2u * BIG + 2u];
static uint32_t last_result;

/* d[0..n) += s[0..n) * b, the carry propagated beyond */
static MB_NOINLINE void mul_add(uint32_t n, const uint32_t *s, uint32_t *d, uint32_t b) {
    uint32_t c = 0;
    for (uint32_t j = 0; j < n; j++) {
        uint64_t t = (uint64_t)s[j] * b + d[j] + c;
        d[j] = (uint32_t)t;
        c = (uint32_t)(t >> 32);
    }
    for (uint32_t j = n; c; j++) {
        uint32_t v = d[j] + c;
        c = v < c;
        d[j] = v;
    }
}

/* r = a * b * R^-1 mod m, with R = 2^(32 n); a, b < m; the result is fully reduced */
static MB_NOINLINE void montmul(uint32_t n, const uint32_t *a, const uint32_t *b, const uint32_t *m, uint32_t mm,
                                uint32_t *r) {
    for (uint32_t i = 0; i < 2u * n + 2u; i++) acc[i] = 0u;
    uint32_t *d = acc;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t u0 = a[i], u1 = (d[0] + u0 * b[0]) * mm;
        mul_add(n, b, d, u0);
        mul_add(n, m, d, u1);
        d++;
    }
    /* d[0..n] holds the result, below 2m */
    uint32_t ge = d[n] != 0u;
    if (!ge) {
        ge = 1;
        for (uint32_t i = n; i-- > 0;)
            if (d[i] != m[i]) {
                ge = d[i] > m[i];
                break;
            }
    }
    uint32_t borrow = 0;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t x = d[i], y = ge ? m[i] : 0u;
        uint32_t v = x - y - borrow;
        borrow = (x < y) || (x - y < borrow);
        r[i] = v;
    }
}

/* -m^-1 mod 2^32 by Newton's iteration */
static uint32_t neg_inverse(uint32_t m0) {
    uint32_t x = m0;
    for (uint32_t i = 0; i < 5u; i++) x *= 2u - m0 * x;
    return 0u - x;
}

static void random_limbs(uint32_t *p, uint32_t n, uint32_t *s) {
    for (uint32_t i = 0; i < n; i++) p[i] = mb_rand(s);
}

void arrays_bignum_init(void) {
    uint32_t s = 0xB16Bu;
    random_limbs(n_small, SMALL, &s);
    n_small[0] |= 1u;
    n_small[SMALL - 1u] |= 0x80000000u;
    for (uint32_t k = 0; k < SMALL_OPS; k++) {
        random_limbs(a_small[k], SMALL, &s);
        random_limbs(b_small[k], SMALL, &s);
        a_small[k][SMALL - 1u] &= 0x7FFFFFFFu;
        b_small[k][SMALL - 1u] &= 0x7FFFFFFFu;
    }
    random_limbs(n_mid, MID, &s);
    n_mid[0] |= 1u;
    n_mid[MID - 1u] |= 0x80000000u;
    random_limbs(a_mid, MID, &s);
    random_limbs(b_mid, MID, &s);
    a_mid[MID - 1u] &= 0x7FFFFFFFu;
    b_mid[MID - 1u] &= 0x7FFFFFFFu;
    random_limbs(n_big, BIG, &s);
    n_big[0] |= 1u;
    n_big[BIG - 1u] |= 0x80000000u;
    random_limbs(a_big, BIG, &s);
    random_limbs(b_big, BIG, &s);
    a_big[BIG - 1u] &= 0x7FFFFFFFu;
    b_big[BIG - 1u] &= 0x7FFFFFFFu;
    mm_small = neg_inverse(n_small[0]);
    mm_mid = neg_inverse(n_mid[0]);
    mm_big = neg_inverse(n_big[0]);
}

uint32_t arrays_bignum_call(void) {
    uint32_t h = MB_SEED;
    for (uint32_t k = 0; k < SMALL_OPS; k++) {
        montmul(SMALL, a_small[k], b_small[k], n_small, mm_small, r_small[k]);
        h = mb_sum_words(h, r_small[k], SMALL);
    }
    montmul(MID, a_mid, b_mid, n_mid, mm_mid, r_mid);
    h = mb_sum_words(h, r_mid, MID);
    montmul(BIG, a_big, b_big, n_big, mm_big, r_big);
    h = mb_sum_words(h, r_big, BIG);
    last_result = h;
    return h;
}

/* ---- the second path ---- */
/* a * b * 2^-(32 n) mod m, a bit at a time: per bit of a, add b if the bit is set, add m if odd, halve */
static int montmul_bitwise_equals(uint32_t n, const uint32_t *a, const uint32_t *b, const uint32_t *m,
                                  const uint32_t *r) {
    uint32_t t[BIG + 1u];
    for (uint32_t i = 0; i <= n; i++) t[i] = 0u;
    for (uint32_t bit = 0; bit < 32u * n; bit++) {
        uint64_t c = 0;
        if ((a[bit / 32u] >> (bit % 32u)) & 1u)
            for (uint32_t i = 0; i <= n; i++) {
                c += (uint64_t)t[i] + (i < n ? b[i] : 0u);
                t[i] = (uint32_t)c;
                c >>= 32;
            }
        c = 0;
        if (t[0] & 1u)
            for (uint32_t i = 0; i <= n; i++) {
                c += (uint64_t)t[i] + (i < n ? m[i] : 0u);
                t[i] = (uint32_t)c;
                c >>= 32;
            }
        uint32_t top = (uint32_t)c; /* the bit above t[n] */
        for (uint32_t i = 0; i < n; i++) t[i] = (t[i] >> 1) | (t[i + 1u] << 31);
        t[n] = (t[n] >> 1) | (top << 31);
    }
    /* t < 2m: subtract m once if t >= m */
    int ge = t[n] != 0u;
    if (!ge) {
        ge = 1;
        for (uint32_t i = n; i-- > 0;)
            if (t[i] != m[i]) {
                ge = t[i] > m[i];
                break;
            }
    }
    uint64_t borrow = 0;
    for (uint32_t i = 0; i < n; i++) {
        uint64_t v = (uint64_t)t[i] - (ge ? m[i] : 0u) - borrow;
        borrow = (v >> 63) & 1u;
        if ((uint32_t)v != r[i]) return 0;
    }
    return 1;
}

int arrays_bignum_verify(void) {
    for (uint32_t k = 0; k < SMALL_OPS; k++)
        if (!montmul_bitwise_equals(SMALL, a_small[k], b_small[k], n_small, r_small[k])) return 0;
    if (!montmul_bitwise_equals(MID, a_mid, b_mid, n_mid, r_mid)) return 0;
    return montmul_bitwise_equals(BIG, a_big, b_big, n_big, r_big);
}
