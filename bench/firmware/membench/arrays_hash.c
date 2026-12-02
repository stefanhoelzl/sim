/* A5 `hash` (membench-arrays): the patterns `hash-schedule` and `block-copy`.
 *
 * The table's items and their code:
 * - SHA-256 over 4 KB from flash and from RAM: two hashes per call, one over `input_flash` (4 KB, `static const`,
 *   generated at compile time) and one over `input_ram` (4 KB, filled by init); each takes 2 KB of its 4 KB, as the
 *   human decided (the whole 4 KB twice is about 70 000 accesses), in 8 pieces of 1 to 555 bytes spread over the
 *   whole input rather than one contiguous 2 KB, so most pieces end in a partial block that the next one completes
 *   (the staging the table names);
 * - per 64-byte block: `process` loads 16 big-endian words (one word load and a byte reverse each; unaligned where
 *   the piece is), builds the 64-word schedule in a stack area with back-references to t-2, t-7, t-15, and t-16,
 *   and runs 64 rounds, each loading its schedule word and a constant from `k256` (flash);
 * - partial blocks staged: `sha256_update` copies the bytes that do not fill a block into the context's 64-byte
 *   buffer with its own byte loop, and hashes full blocks straight from the input (Mbed TLS);
 * - the stack area zeroed: `process` clears its schedule and working variables through a `volatile` pointer after
 *   every block.
 * Verify checks the FIPS 180-2 example ("abc") through the same code, and both digests against a second, plain
 * implementation that takes the same pieces one byte at a time, computed at init. */
#include "membench.h"
#include "membench_common.h"

#define INPUT 4096u
#define PIECES 8u

static const uint32_t k256[64] = {
    0x428A2F98u, 0x71374491u, 0xB5C0FBCFu, 0xE9B5DBA5u, 0x3956C25Bu, 0x59F111F1u, 0x923F82A4u, 0xAB1C5ED5u,
    0xD807AA98u, 0x12835B01u, 0x243185BEu, 0x550C7DC3u, 0x72BE5D74u, 0x80DEB1FEu, 0x9BDC06A7u, 0xC19BF174u,
    0xE49B69C1u, 0xEFBE4786u, 0x0FC19DC6u, 0x240CA1CCu, 0x2DE92C6Fu, 0x4A7484AAu, 0x5CB0A9DCu, 0x76F988DAu,
    0x983E5152u, 0xA831C66Du, 0xB00327C8u, 0xBF597FC7u, 0xC6E00BF3u, 0xD5A79147u, 0x06CA6351u, 0x14292967u,
    0x27B70A85u, 0x2E1B2138u, 0x4D2C6DFCu, 0x53380D13u, 0x650A7354u, 0x766A0ABBu, 0x81C2C92Eu, 0x92722C85u,
    0xA2BFE8A1u, 0xA81A664Bu, 0xC24B8B70u, 0xC76C51A3u, 0xD192E819u, 0xD6990624u, 0xF40E3585u, 0x106AA070u,
    0x19A4C116u, 0x1E376C08u, 0x2748774Cu, 0x34B0BCB5u, 0x391C0CB3u, 0x4ED8AA4Au, 0x5B9CCA4Fu, 0x682E6FF3u,
    0x748F82EEu, 0x78A5636Fu, 0x84C87814u, 0x8CC70208u, 0x90BEFFFAu, 0xA4506CEBu, 0xBEF9A3F7u, 0xC67178F2u,
};

static const uint32_t h0[8] = {0x6A09E667u, 0xBB67AE85u, 0x3C6EF372u, 0xA54FF53Au,
                               0x510E527Fu, 0x9B05688Cu, 0x1F83D9ABu, 0x5BE0CD19u};

#define B1(i) (uint8_t)(MB_HASH((i) + 40000u) >> 24),
#define B4(i) B1(i) B1((i) + 1u) B1((i) + 2u) B1((i) + 3u)
#define B16(i) B4(i) B4((i) + 4u) B4((i) + 8u) B4((i) + 12u)
#define B64(i) B16(i) B16((i) + 16u) B16((i) + 32u) B16((i) + 48u)
#define B256(i) B64(i) B64((i) + 64u) B64((i) + 128u) B64((i) + 192u)
#define B1024(i) B256(i) B256((i) + 256u) B256((i) + 512u) B256((i) + 768u)
static const uint8_t input_flash[INPUT] __attribute__((aligned(4))) = {
    B1024(0u) B1024(1024u) B1024(2048u) B1024(3072u)};
static uint8_t input_ram[INPUT] __attribute__((aligned(4)));

/* the pieces: 2 048 bytes in all, spread over the 4 KB, lengths that leave partial blocks */
static const uint16_t piece_offset[PIECES] = {3u, 611u, 700u, 1290u, 1500u, 1801u, 2500u, 3123u};
static const uint16_t piece_length[PIECES] = {300u, 37u, 410u, 129u, 1u, 555u, 200u, 416u};

struct sha256 {
    uint32_t state[8];
    uint32_t total;
    uint8_t buffer[64];
};

static struct sha256 ctx;
static uint8_t digests[2][32] __attribute__((aligned(4)));

#define ROTR(x, n) (((x) >> (n)) | ((x) << (32u - (n))))
#define S0(x) (ROTR(x, 7u) ^ ROTR(x, 18u) ^ ((x) >> 3))
#define S1(x) (ROTR(x, 17u) ^ ROTR(x, 19u) ^ ((x) >> 10))
#define S2(x) (ROTR(x, 2u) ^ ROTR(x, 13u) ^ ROTR(x, 22u))
#define S3(x) (ROTR(x, 6u) ^ ROTR(x, 11u) ^ ROTR(x, 25u))
#define CH(x, y, z) ((z) ^ ((x) & ((y) ^ (z))))
#define MAJ(x, y, z) (((x) & (y)) | ((z) & ((x) | (y))))

static MB_NOINLINE void process(struct sha256 *c, const uint8_t *data) {
    struct {
        uint32_t w[64];
        uint32_t a[8];
    } local;
    for (uint32_t i = 0; i < 8u; i++) local.a[i] = c->state[i];
    for (uint32_t i = 0; i < 16u; i++) local.w[i] = __builtin_bswap32(mb_ld32u(data + 4u * i));
    for (uint32_t i = 16u; i < 64u; i++)
        local.w[i] = S1(local.w[i - 2u]) + local.w[i - 7u] + S0(local.w[i - 15u]) + local.w[i - 16u];
    uint32_t a = local.a[0], b = local.a[1], cc = local.a[2], d = local.a[3];
    uint32_t e = local.a[4], f = local.a[5], g = local.a[6], h = local.a[7];
    for (uint32_t i = 0; i < 64u; i++) {
        uint32_t t1 = h + S3(e) + CH(e, f, g) + k256[i] + local.w[i];
        uint32_t t2 = S2(a) + MAJ(a, b, cc);
        h = g;
        g = f;
        f = e;
        e = d + t1;
        d = cc;
        cc = b;
        b = a;
        a = t1 + t2;
    }
    local.a[0] = a;
    local.a[1] = b;
    local.a[2] = cc;
    local.a[3] = d;
    local.a[4] = e;
    local.a[5] = f;
    local.a[6] = g;
    local.a[7] = h;
    for (uint32_t i = 0; i < 8u; i++) c->state[i] += local.a[i];
    volatile uint32_t *z = (volatile uint32_t *)&local; /* the stack area, zeroed */
    for (uint32_t i = 0; i < sizeof local / 4u; i++) z[i] = 0u;
}

static inline void copy_bytes(uint8_t *dst, const uint8_t *src, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) dst[i] = src[i];
}

static void sha256_start(struct sha256 *c) {
    for (uint32_t i = 0; i < 8u; i++) c->state[i] = h0[i];
    c->total = 0;
}

static MB_NOINLINE void sha256_update(struct sha256 *c, const uint8_t *p, uint32_t n) {
    uint32_t left = c->total & 63u, fill = 64u - left;
    c->total += n;
    if (left && n >= fill) {
        copy_bytes(c->buffer + left, p, fill);
        process(c, c->buffer);
        p += fill;
        n -= fill;
        left = 0;
    }
    for (; n >= 64u; p += 64, n -= 64u) process(c, p);
    copy_bytes(c->buffer + left, p, n);
}

static MB_NOINLINE void sha256_finish(struct sha256 *c, uint8_t *out) {
    uint32_t used = c->total & 63u, bits_hi = c->total >> 29, bits_lo = c->total << 3;
    c->buffer[used++] = 0x80u;
    if (used > 56u) {
        while (used < 64u) c->buffer[used++] = 0u;
        process(c, c->buffer);
        used = 0;
    }
    while (used < 56u) c->buffer[used++] = 0u;
    for (uint32_t i = 0; i < 4u; i++) {
        c->buffer[56u + i] = (uint8_t)(bits_hi >> (24u - 8u * i));
        c->buffer[60u + i] = (uint8_t)(bits_lo >> (24u - 8u * i));
    }
    process(c, c->buffer);
    for (uint32_t i = 0; i < 8u; i++) mb_st32u(out + 4u * i, __builtin_bswap32(c->state[i]));
}

/* ---- the second, plain path: a byte at a time, the schedule computed in a 16-word window ---- */
struct plain {
    uint32_t h[8];
    uint8_t block[64];
    uint32_t used, total;
};

static void plain_block(struct plain *p) {
    uint32_t w[16], v[8];
    for (uint32_t i = 0; i < 16u; i++)
        w[i] = ((uint32_t)p->block[4u * i] << 24) | ((uint32_t)p->block[4u * i + 1u] << 16) |
               ((uint32_t)p->block[4u * i + 2u] << 8) | p->block[4u * i + 3u];
    for (uint32_t i = 0; i < 8u; i++) v[i] = p->h[i];
    for (uint32_t t = 0; t < 64u; t++) {
        uint32_t wt;
        if (t < 16u) {
            wt = w[t];
        } else {
            uint32_t x2 = w[(t - 2u) & 15u], x15 = w[(t - 15u) & 15u];
            wt = S1(x2) + w[(t - 7u) & 15u] + S0(x15) + w[t & 15u];
            w[t & 15u] = wt;
        }
        uint32_t t1 = v[7] + S3(v[4]) + CH(v[4], v[5], v[6]) + k256[t] + wt;
        uint32_t t2 = S2(v[0]) + MAJ(v[0], v[1], v[2]);
        for (uint32_t i = 7u; i > 0u; i--) v[i] = v[i - 1u];
        v[4] += t1;
        v[0] = t1 + t2;
    }
    for (uint32_t i = 0; i < 8u; i++) p->h[i] += v[i];
}

static void plain_byte(struct plain *p, uint8_t b) {
    p->block[p->used++] = b;
    p->total++;
    if (p->used == 64u) {
        plain_block(p);
        p->used = 0;
    }
}

static void plain_digest(const uint8_t *input, uint8_t *out) {
    struct plain p;
    for (uint32_t i = 0; i < 8u; i++) p.h[i] = h0[i];
    p.used = p.total = 0;
    for (uint32_t k = 0; k < PIECES; k++)
        for (uint32_t i = 0; i < piece_length[k]; i++) plain_byte(&p, input[piece_offset[k] + i]);
    uint64_t bits = (uint64_t)p.total * 8u;
    plain_byte(&p, 0x80u);
    while (p.used != 56u) plain_byte(&p, 0u);
    for (uint32_t i = 0; i < 8u; i++) plain_byte(&p, (uint8_t)(bits >> (56u - 8u * i)));
    for (uint32_t i = 0; i < 32u; i++) out[i] = (uint8_t)(p.h[i / 4u] >> (24u - 8u * (i % 4u)));
}

/* ---- the kernel ---- */
static uint8_t expected[2][32] __attribute__((aligned(4)));
static uint32_t last_result;

void arrays_hash_init(void) {
    uint32_t s = 0x5A256u;
    for (uint32_t i = 0; i < INPUT; i++) input_ram[i] = (uint8_t)mb_rand(&s);
    plain_digest(input_flash, expected[0]);
    plain_digest(input_ram, expected[1]);
}

uint32_t arrays_hash_call(void) {
    const uint8_t *inputs[2] = {input_flash, input_ram};
    for (uint32_t d = 0; d < 2u; d++) {
        sha256_start(&ctx);
        for (uint32_t k = 0; k < PIECES; k++) sha256_update(&ctx, inputs[d] + piece_offset[k], piece_length[k]);
        sha256_finish(&ctx, digests[d]);
    }
    last_result = mb_sum_words(MB_SEED, (const uint32_t *)digests, 16u);
    return last_result;
}

int arrays_hash_verify(void) {
    static const uint8_t abc_digest[32] = {0xBA, 0x78, 0x16, 0xBF, 0x8F, 0x01, 0xCF, 0xEA, 0x41, 0x41, 0x40,
                                           0xDE, 0x5D, 0xAE, 0x22, 0x23, 0xB0, 0x03, 0x61, 0xA3, 0x96, 0x17,
                                           0x7A, 0x9C, 0xB4, 0x10, 0xFF, 0x61, 0xF2, 0x00, 0x15, 0xAD};
    for (uint32_t d = 0; d < 2u; d++)
        for (uint32_t i = 0; i < 32u; i++)
            if (digests[d][i] != expected[d][i]) return 0;
    uint8_t out[32];
    sha256_start(&ctx);
    sha256_update(&ctx, (const uint8_t *)"abc", 3u);
    sha256_finish(&ctx, out);
    for (uint32_t i = 0; i < 32u; i++)
        if (out[i] != abc_digest[i]) return 0;
    return 1;
}
