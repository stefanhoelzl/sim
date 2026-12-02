/* S7 `copies` (membench-system): the patterns `block-copy` and `fill`.
 *
 * The table's items and their code (Decisions 11: every copy and fill is a loop of the kernel's own, never a C
 * library routine; membench_common.h keeps GCC from substituting one):
 * - copies of 4 B to 4 KB at all four relative alignments: `copy_fwd` copies bytes up to the destination's word
 *   boundary, then words (four per pass), then the tail, where both ends have the same alignment, and byte by byte
 *   where they differ (LVGL's fallback); the call copies 4 KB once, then 16 ranges of 3 to 120 B with every pair of
 *   source and destination offsets mod 4;
 * - a front shift: `copy_fwd` within the destination, 500 B moved down by 37 bytes over themselves (coreMQTT);
 * - a descending copy: `copy_desc`, from the last byte down (NimBLE's radio copy);
 * - chunks through 256 B and 1 KB staging buffers: `copy_staged`, each chunk copied into the staging buffer and out
 *   of it;
 * - a source in flash: `flash_src`, 1 KB of `static const` words, copied into RAM;
 * - a byte loop through a `volatile` pointer: `copy_volatile` (FatFs's RAM disk);
 * - zero fills of released blocks: `fill_zero`, words with bytes at the edges, over three blocks.
 * Every copy's and fill's output range is folded into the checksum right after it, by words. Verify runs the same
 * sequence and compares every output with its source (or with zero) after each step. */
#include "membench.h"
#include "membench_common.h"

#define AREA 4096u
#define FLASH_BYTES 1024u

static uint32_t src_w[AREA / 4u];
static uint32_t dst_w[AREA / 4u];
static uint32_t stage_small_w[256u / 4u];
static uint32_t stage_big_w[1024u / 4u];
static uint8_t check_buf[512] __attribute__((aligned(4)));
#define SRC ((uint8_t *)src_w)
#define DST ((uint8_t *)dst_w)

#define F1(i) MB_HASH(i),
#define F4(i) F1(i) F1((i) + 1u) F1((i) + 2u) F1((i) + 3u)
#define F16(i) F4(i) F4((i) + 4u) F4((i) + 8u) F4((i) + 12u)
#define F64(i) F16(i) F16((i) + 16u) F16((i) + 32u) F16((i) + 48u)
static const uint32_t flash_src[FLASH_BYTES / 4u] = {F64(0u) F64(64u) F64(128u) F64(192u)};

static const uint8_t small_sizes[16] = {4, 7, 13, 29, 64, 100, 3, 120, 17, 48, 111, 9, 77, 90, 33, 5};

static MB_NOINLINE void copy_fwd(uint8_t *dst, const uint8_t *src, uint32_t n) {
    if ((((uintptr_t)dst ^ (uintptr_t)src) & 3u) == 0u) {
        while (n && ((uintptr_t)dst & 3u)) {
            *dst++ = *src++;
            n--;
        }
        uint32_t *d = (uint32_t *)dst;
        const uint32_t *s = (const uint32_t *)src;
        for (; n >= 16u; n -= 16u, d += 4, s += 4) {
            uint32_t a = s[0], b = s[1], c = s[2], e = s[3];
            d[0] = a;
            d[1] = b;
            d[2] = c;
            d[3] = e;
        }
        for (; n >= 4u; n -= 4u) *d++ = *s++;
        dst = (uint8_t *)d;
        src = (const uint8_t *)s;
    }
    while (n--) *dst++ = *src++;
}

static MB_NOINLINE void copy_desc(uint8_t *dst, const uint8_t *src, uint32_t n) {
    while (n) {
        n--;
        dst[n] = src[n];
    }
}

static MB_NOINLINE void copy_volatile(volatile uint8_t *dst, const uint8_t *src, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) dst[i] = src[i];
}

static MB_NOINLINE void copy_staged(uint8_t *dst, const uint8_t *src, uint32_t n, uint8_t *stage, uint32_t chunk) {
    while (n) {
        uint32_t c = n < chunk ? n : chunk;
        copy_fwd(stage, src, c);
        copy_fwd(dst, stage, c);
        dst += c;
        src += c;
        n -= c;
    }
}

static MB_NOINLINE void fill_zero(uint8_t *p, uint32_t n) {
    while (n && ((uintptr_t)p & 3u)) {
        *p++ = 0u;
        n--;
    }
    uint32_t *w = (uint32_t *)p;
    for (; n >= 4u; n -= 4u) *w++ = 0u;
    p = (uint8_t *)w;
    while (n--) *p++ = 0u;
}

/* Folds the destination's words that hold [off, off + n) into the checksum. */
static uint32_t hash_span(uint32_t h, uint32_t off, uint32_t n) {
    uint32_t first = off / 4u, last = (off + n + 3u) / 4u;
    return mb_sum_words(mb_mix(h, off | (n << 16)), dst_w + first, last - first);
}

static int same(const uint8_t *a, const uint8_t *b, uint32_t n) {
    for (uint32_t i = 0; i < n; i++)
        if (a[i] != b[i]) return 0;
    return 1;
}

static int zero(const uint8_t *a, uint32_t n) {
    for (uint32_t i = 0; i < n; i++)
        if (a[i]) return 0;
    return 1;
}

static uint32_t copies_run(int check, int *ok) {
    uint32_t h = MB_SEED;

    copy_fwd(DST, SRC, AREA);
    h = hash_span(h, 0u, AREA);
    if (check && !same(DST, SRC, AREA)) *ok = 0;

    for (uint32_t k = 0; k < 16u; k++) {
        uint32_t s = k * 200u + (k & 3u), d = k * 128u + (k >> 2), n = small_sizes[k];
        copy_fwd(DST + d, SRC + s, n);
        h = hash_span(h, d, n);
        if (check && !same(DST + d, SRC + s, n)) *ok = 0;
    }

    /* the front shift */
    if (check) copy_desc(check_buf, DST + 2048u + 37u, 500u);
    copy_fwd(DST + 2048u, DST + 2048u + 37u, 500u);
    h = hash_span(h, 2048u, 500u);
    if (check && !same(DST + 2048u, check_buf, 500u)) *ok = 0;

    copy_desc(DST + 2600u, SRC + 1000u, 256u);
    h = hash_span(h, 2600u, 256u);
    if (check && !same(DST + 2600u, SRC + 1000u, 256u)) *ok = 0;

    copy_staged(DST + 2900u, SRC + 2000u, 600u, (uint8_t *)stage_small_w, 256u);
    h = hash_span(h, 2900u, 600u);
    if (check && !same(DST + 2900u, SRC + 2000u, 600u)) *ok = 0;

    copy_staged(DST + 800u, SRC + 2800u, 1200u, (uint8_t *)stage_big_w, 1024u);
    h = hash_span(h, 800u, 1200u);
    if (check && !same(DST + 800u, SRC + 2800u, 1200u)) *ok = 0;

    copy_fwd(DST + 3500u, (const uint8_t *)flash_src, 596u);
    h = hash_span(h, 3500u, 596u);
    if (check && !same(DST + 3500u, (const uint8_t *)flash_src, 596u)) *ok = 0;

    copy_volatile(DST + 1201u, SRC + 3001u, 128u);
    h = hash_span(h, 1201u, 128u);
    if (check && !same(DST + 1201u, SRC + 3001u, 128u)) *ok = 0;

    /* released blocks, zeroed */
    static const uint16_t blocks[3][2] = {{100u, 256u}, {2100u, 128u}, {3001u, 499u}};
    for (uint32_t b = 0; b < 3u; b++) {
        fill_zero(DST + blocks[b][0], blocks[b][1]);
        h = hash_span(h, blocks[b][0], blocks[b][1]);
        if (check && !zero(DST + blocks[b][0], blocks[b][1])) *ok = 0;
    }
    return h;
}

static uint32_t last_result;

void system_copies_init(void) {
    uint32_t s = 0xC0B1u;
    for (uint32_t i = 0; i < AREA / 4u; i++) src_w[i] = mb_rand(&s);
}

uint32_t system_copies_call(void) {
    int ok = 1;
    last_result = copies_run(0, &ok);
    return last_result;
}

int system_copies_verify(void) {
    int ok = 1;
    uint32_t h = copies_run(1, &ok);
    return ok && h == last_result;
}
