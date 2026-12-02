/* A4 `cipher` (membench-arrays): the patterns `table-lookup`, `unaligned-words`, and `fill`.
 *
 * The table's items and their code:
 * - AES-128 by tables generated into RAM: init computes the S-box from inverses in GF(2^8) and the four 1 KB round
 *   tables `ft0`-`ft3` into RAM (Mbed TLS's default); `aes_encrypt` loads the block as four little-endian words
 *   (unaligned where the block is), then per round 16 table loads indexed by state bytes and 4 round-key loads, the
 *   last round by S-box bytes; `aes_setkey` expands the key per call;
 * - GCM with a nibble table: `gcm_mult` multiplies in GF(2^128) by Shoup's method, 32 nibble steps per block, each
 *   loading a 64-bit pair from `hh` and `hl` (16 entries each, built from H per call) and a reduction word from
 *   `last4` (flash);
 * - XOR at record offsets 5 and 13: two TLS records whose payloads start at offsets 5 and 13 of their buffers;
 *   `gcm_crypt` XORs the key stream into them a word at a time with unaligned loads and stores (`mb_ld32u`,
 *   `mb_st32u`), 3 accesses per 4 bytes;
 * - byte-wise CCM: `ccm_crypt` updates the CBC-MAC block and XORs the counter pad one byte at a time, an AES block
 *   per 16 bytes (OpenThread);
 * - CRC-32 by a 16-word flash table: `crc32`, two nibble lookups per byte in `crc_table` (LittleFS);
 * - glyph opacity through a 16-entry table after a binary search: `render_text` finds each character in the sorted
 *   code points of a 64-glyph font (flash) by binary search, then maps every 4-bit pixel of its 8 x 12 bitmap
 *   (flash) through `opacity` (flash) into an 8-bit mask (LVGL);
 * - contexts zeroed after: `zeroize` clears the round keys, the GHASH tables and state, and the CCM state at the end
 *   of every call, through a `volatile` pointer.
 * The key and data are fixed. Verify checks AES against the FIPS-197 example, decrypts both GCM records and the CCM
 * message back to their plaintexts and checks their tags, the tags also against a bitwise GHASH, the CRC against a
 * bitwise CRC, and the glyph mask against direct indexing. */
#include "membench.h"
#include "membench_common.h"

/* ---- AES ---- */
static uint8_t fsb[256];
static uint32_t ft0[256], ft1[256], ft2[256], ft3[256];
static uint32_t rcon[10];
static uint32_t rk[44];

static inline uint32_t xtime(uint32_t x) { return ((x << 1) ^ ((x & 0x80u) ? 0x1Bu : 0u)) & 0xFFu; }
static inline uint32_t rotl8(uint32_t x, uint32_t n) { return ((x << n) | (x >> (8u - n))) & 0xFFu; }
static inline uint32_t rotl32(uint32_t x, uint32_t n) { return (x << n) | (x >> (32u - n)); }

static void aes_tables(void) {
    uint8_t pow[256], log[256];
    uint32_t x = 1;
    for (uint32_t i = 0; i < 256u; i++) {
        pow[i] = (uint8_t)x;
        log[x] = (uint8_t)i;
        x ^= xtime(x);
    }
    for (uint32_t i = 0; i < 10u; i++) rcon[i] = i ? xtime(rcon[i - 1u]) : 1u;
    for (uint32_t i = 0; i < 256u; i++) {
        uint32_t inv = i ? pow[255u - log[i]] : 0u;
        fsb[i] = (uint8_t)(inv ^ rotl8(inv, 1) ^ rotl8(inv, 2) ^ rotl8(inv, 3) ^ rotl8(inv, 4) ^ 0x63u);
    }
    for (uint32_t i = 0; i < 256u; i++) {
        uint32_t s = fsb[i], s2 = xtime(s);
        ft0[i] = s2 ^ (s << 8) ^ (s << 16) ^ ((s2 ^ s) << 24);
        ft1[i] = rotl32(ft0[i], 8);
        ft2[i] = rotl32(ft0[i], 16);
        ft3[i] = rotl32(ft0[i], 24);
    }
}

static MB_NOINLINE void aes_setkey(const uint8_t *key) {
    for (uint32_t i = 0; i < 4u; i++) rk[i] = mb_ld32u(key + 4u * i);
    for (uint32_t i = 0; i < 10u; i++) {
        uint32_t *r = &rk[4u * i], t = r[3];
        r[4] = r[0] ^ rcon[i] ^ (uint32_t)fsb[(t >> 8) & 0xFFu] ^ ((uint32_t)fsb[(t >> 16) & 0xFFu] << 8) ^
               ((uint32_t)fsb[t >> 24] << 16) ^ ((uint32_t)fsb[t & 0xFFu] << 24);
        r[5] = r[1] ^ r[4];
        r[6] = r[2] ^ r[5];
        r[7] = r[3] ^ r[6];
    }
}

#define FROUND(y0, y1, y2, y3, x0, x1, x2, x3)                                                                         \
    do {                                                                                                               \
        y0 = *k++ ^ ft0[x0 & 0xFFu] ^ ft1[(x1 >> 8) & 0xFFu] ^ ft2[(x2 >> 16) & 0xFFu] ^ ft3[x3 >> 24];                \
        y1 = *k++ ^ ft0[x1 & 0xFFu] ^ ft1[(x2 >> 8) & 0xFFu] ^ ft2[(x3 >> 16) & 0xFFu] ^ ft3[x0 >> 24];                \
        y2 = *k++ ^ ft0[x2 & 0xFFu] ^ ft1[(x3 >> 8) & 0xFFu] ^ ft2[(x0 >> 16) & 0xFFu] ^ ft3[x1 >> 24];                \
        y3 = *k++ ^ ft0[x3 & 0xFFu] ^ ft1[(x0 >> 8) & 0xFFu] ^ ft2[(x1 >> 16) & 0xFFu] ^ ft3[x2 >> 24];                \
    } while (0)

#define FLAST(x0, x1, x2, x3)                                                                                          \
    (*k++ ^ (uint32_t)fsb[x0 & 0xFFu] ^ ((uint32_t)fsb[(x1 >> 8) & 0xFFu] << 8) ^                                      \
     ((uint32_t)fsb[(x2 >> 16) & 0xFFu] << 16) ^ ((uint32_t)fsb[x3 >> 24] << 24))

static MB_NOINLINE void aes_encrypt(const uint8_t *in, uint8_t *out) {
    const uint32_t *k = rk;
    uint32_t x0 = mb_ld32u(in) ^ *k++, x1 = mb_ld32u(in + 4) ^ *k++;
    uint32_t x2 = mb_ld32u(in + 8) ^ *k++, x3 = mb_ld32u(in + 12) ^ *k++;
    uint32_t y0, y1, y2, y3;
    for (uint32_t r = 0; r < 4u; r++) {
        FROUND(y0, y1, y2, y3, x0, x1, x2, x3);
        FROUND(x0, x1, x2, x3, y0, y1, y2, y3);
    }
    FROUND(y0, y1, y2, y3, x0, x1, x2, x3);
    mb_st32u(out, FLAST(y0, y1, y2, y3));
    mb_st32u(out + 4, FLAST(y1, y2, y3, y0));
    mb_st32u(out + 8, FLAST(y2, y3, y0, y1));
    mb_st32u(out + 12, FLAST(y3, y0, y1, y2));
}

/* ---- GCM ---- */
static uint64_t hl[16], hh[16];
static uint8_t gcm_s[16] __attribute__((aligned(4))), gcm_ctr[16] __attribute__((aligned(4)));
static uint8_t gcm_ek[16] __attribute__((aligned(4))), gcm_ek0[16] __attribute__((aligned(4)));

/* the reduction of the four bits shifted out, by the GCM polynomial */
static const uint16_t last4[16] = {0x0000, 0x1C20, 0x3840, 0x2460, 0x7080, 0x6CA0, 0x48C0, 0x54E0,
                                   0xE100, 0xFD20, 0xD940, 0xC560, 0x9180, 0x8DA0, 0xA9C0, 0xB5E0};

static inline uint64_t get_be64(const uint8_t *p) {
    uint64_t v = 0;
    for (uint32_t i = 0; i < 8u; i++) v = (v << 8) | p[i];
    return v;
}

static inline void put_be64(uint8_t *p, uint64_t v) {
    for (uint32_t i = 0; i < 8u; i++) p[i] = (uint8_t)(v >> (56u - 8u * i));
}

static MB_NOINLINE void gcm_setkey(void) {
    uint8_t h[16];
    for (uint32_t i = 0; i < 16u; i++) h[i] = 0u;
    aes_encrypt(h, h);
    uint64_t vh = get_be64(h), vl = get_be64(h + 8);
    hl[8] = vl;
    hh[8] = vh;
    hl[0] = hh[0] = 0u;
    for (uint32_t i = 4u; i > 0u; i >>= 1) {
        uint64_t t = (vl & 1u) ? 0xE1000000ull << 32 : 0u;
        vl = (vh << 63) | (vl >> 1);
        vh = (vh >> 1) ^ t;
        hl[i] = vl;
        hh[i] = vh;
    }
    for (uint32_t i = 2u; i <= 8u; i *= 2u)
        for (uint32_t j = 1u; j < i; j++) {
            hh[i + j] = hh[i] ^ hh[j];
            hl[i + j] = hl[i] ^ hl[j];
        }
}

/* x = x * H, Shoup's method with 4-bit tables */
static MB_NOINLINE void gcm_mult(uint8_t *x) {
    uint32_t lo = x[15] & 0xFu;
    uint64_t zh = hh[lo], zl = hl[lo];
    for (int i = 15; i >= 0; i--) {
        lo = x[i] & 0xFu;
        uint32_t hi = (x[i] >> 4) & 0xFu, rem;
        if (i != 15) {
            rem = (uint32_t)zl & 0xFu;
            zl = (zh << 60) | (zl >> 4);
            zh = (zh >> 4) ^ ((uint64_t)last4[rem] << 48);
            zh ^= hh[lo];
            zl ^= hl[lo];
        }
        rem = (uint32_t)zl & 0xFu;
        zl = (zh << 60) | (zl >> 4);
        zh = (zh >> 4) ^ ((uint64_t)last4[rem] << 48);
        zh ^= hh[hi];
        zl ^= hl[hi];
    }
    put_be64(x, zh);
    put_be64(x + 8, zl);
}

static void ghash_bytes(const uint8_t *p, uint32_t n) {
    while (n) {
        uint32_t c = n < 16u ? n : 16u;
        for (uint32_t i = 0; i < c; i++) gcm_s[i] ^= p[i];
        gcm_mult(gcm_s);
        p += c;
        n -= c;
    }
}

/* Encrypts or decrypts N bytes from IN to OUT (either may be unaligned) and writes the 16-byte tag. */
static MB_NOINLINE void gcm_crypt(int decrypt, const uint8_t *iv, const uint8_t *aad, uint32_t aad_len,
                                  const uint8_t *in, uint8_t *out, uint32_t n, uint8_t *tag) {
    for (uint32_t i = 0; i < 12u; i++) gcm_ctr[i] = iv[i];
    gcm_ctr[12] = gcm_ctr[13] = gcm_ctr[14] = 0u;
    gcm_ctr[15] = 1u;
    aes_encrypt(gcm_ctr, gcm_ek0);
    for (uint32_t i = 0; i < 16u; i++) gcm_s[i] = 0u;
    ghash_bytes(aad, aad_len);
    for (uint32_t done = 0; done < n; done += 16u) {
        for (int i = 15; i >= 12 && ++gcm_ctr[i] == 0u; i--) {
        }
        aes_encrypt(gcm_ctr, gcm_ek);
        uint32_t c = n - done < 16u ? n - done : 16u, i = 0;
        const uint8_t *src = in + done;
        uint8_t *dst = out + done;
        for (; i + 4u <= c; i += 4u) mb_st32u(dst + i, mb_ld32u(src + i) ^ mb_ld32u(gcm_ek + i));
        for (; i < c; i++) dst[i] = src[i] ^ gcm_ek[i];
        ghash_bytes(decrypt ? src : dst, c);
    }
    uint8_t lengths[16];
    put_be64(lengths, (uint64_t)aad_len * 8u);
    put_be64(lengths + 8, (uint64_t)n * 8u);
    ghash_bytes(lengths, 16u);
    for (uint32_t i = 0; i < 16u; i++) tag[i] = gcm_s[i] ^ gcm_ek0[i];
}

/* ---- CCM, byte by byte ---- */
#define CCM_TAG 8u
static uint8_t ccm_x[16] __attribute__((aligned(4))), ccm_a[16] __attribute__((aligned(4)));
static uint8_t ccm_pad[16] __attribute__((aligned(4)));

static void ccm_mac_byte(uint32_t *pos, uint8_t b) {
    ccm_x[*pos] ^= b;
    if (++*pos == 16u) {
        aes_encrypt(ccm_x, ccm_x);
        *pos = 0;
    }
}

static MB_NOINLINE void ccm_crypt(int decrypt, const uint8_t *nonce, const uint8_t *aad, uint32_t aad_len,
                                  const uint8_t *in, uint8_t *out, uint32_t n, uint8_t *tag) {
    ccm_x[0] = (uint8_t)(0x40u | (((CCM_TAG - 2u) / 2u) << 3) | 1u);
    for (uint32_t i = 0; i < 13u; i++) ccm_x[1u + i] = nonce[i];
    ccm_x[14] = (uint8_t)(n >> 8);
    ccm_x[15] = (uint8_t)n;
    aes_encrypt(ccm_x, ccm_x);
    uint32_t pos = 0;
    ccm_mac_byte(&pos, (uint8_t)(aad_len >> 8));
    ccm_mac_byte(&pos, (uint8_t)aad_len);
    for (uint32_t i = 0; i < aad_len; i++) ccm_mac_byte(&pos, aad[i]);
    if (pos) {
        aes_encrypt(ccm_x, ccm_x);
        pos = 0;
    }
    ccm_a[0] = 1u;
    for (uint32_t i = 0; i < 13u; i++) ccm_a[1u + i] = nonce[i];
    for (uint32_t i = 0; i < n; i++) {
        if ((i & 15u) == 0u) {
            uint32_t block = i / 16u + 1u;
            ccm_a[14] = (uint8_t)(block >> 8);
            ccm_a[15] = (uint8_t)block;
            aes_encrypt(ccm_a, ccm_pad);
        }
        uint8_t p = decrypt ? (uint8_t)(in[i] ^ ccm_pad[i & 15u]) : in[i];
        out[i] = (uint8_t)(in[i] ^ ccm_pad[i & 15u]);
        ccm_mac_byte(&pos, p);
    }
    if (pos) aes_encrypt(ccm_x, ccm_x);
    ccm_a[14] = ccm_a[15] = 0u;
    aes_encrypt(ccm_a, ccm_pad);
    for (uint32_t i = 0; i < CCM_TAG; i++) tag[i] = ccm_x[i] ^ ccm_pad[i];
}

/* ---- CRC-32 by nibbles ---- */
static const uint32_t crc_table[16] = {0x00000000u, 0x1DB71064u, 0x3B6E20C8u, 0x26D930ACu, 0x76DC4190u, 0x6B6B51F4u,
                                       0x4DB26158u, 0x5005713Cu, 0xEDB88320u, 0xF00F9344u, 0xD6D6A3E8u, 0xCB61B38Cu,
                                       0x9B64C2B0u, 0x86D3D2D4u, 0xA00AE278u, 0xBDBDF21Cu};

static MB_NOINLINE uint32_t crc32(uint32_t crc, const uint8_t *p, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) {
        crc = (crc >> 4) ^ crc_table[(crc ^ p[i]) & 0xFu];
        crc = (crc >> 4) ^ crc_table[(crc ^ ((uint32_t)p[i] >> 4)) & 0xFu];
    }
    return crc;
}

static uint32_t crc32_bitwise(uint32_t crc, const uint8_t *p, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) {
        crc ^= p[i];
        for (uint32_t b = 0; b < 8u; b++) crc = (crc >> 1) ^ ((crc & 1u) ? 0xEDB88320u : 0u);
    }
    return crc;
}

/* ---- glyphs ---- */
#define GLYPHS 64u
#define GLYPH_W 8u
#define GLYPH_H 12u
#define GLYPH_BYTES (GLYPH_W * GLYPH_H / 2u)
#define TEXT_LEN 6u

#define CP1(i) (uint16_t)(0x20u + (i)),
#define CP4(i) CP1(i) CP1((i) + 1u) CP1((i) + 2u) CP1((i) + 3u)
#define CP16(i) CP4(i) CP4((i) + 4u) CP4((i) + 8u) CP4((i) + 12u)
static const uint16_t code_points[GLYPHS] = {CP16(0u) CP16(16u) CP16(32u) CP16(48u)};

#define G1(i) (uint8_t)(MB_HASH((i) + 20000u) >> 24),
#define G4(i) G1(i) G1((i) + 1u) G1((i) + 2u) G1((i) + 3u)
#define G16(i) G4(i) G4((i) + 4u) G4((i) + 8u) G4((i) + 12u)
#define G64(i) G16(i) G16((i) + 16u) G16((i) + 32u) G16((i) + 48u)
#define G256(i) G64(i) G64((i) + 64u) G64((i) + 128u) G64((i) + 192u)
#define G1024(i) G256(i) G256((i) + 256u) G256((i) + 512u) G256((i) + 768u)
static const uint8_t bitmaps[GLYPHS * GLYPH_BYTES] = {G1024(0u) G1024(1024u) G1024(2048u)};

#define O1(i) (uint8_t)((i) * 17u),
static const uint8_t opacity[16] = {O1(0) O1(1) O1(2) O1(3) O1(4) O1(5) O1(6) O1(7) O1(8) O1(9) O1(10) O1(11)
                                        O1(12) O1(13) O1(14) O1(15)};

static const char text[TEXT_LEN] = {'M', 'C', 'U', 'S', 'I', 'M'};
static uint8_t mask[GLYPH_H][TEXT_LEN * GLYPH_W] __attribute__((aligned(4)));

static MB_NOINLINE int find_glyph(uint32_t cp) {
    int lo = 0, hi = GLYPHS - 1;
    while (lo <= hi) {
        int mid = (lo + hi) / 2;
        uint32_t v = code_points[mid];
        if (v == cp) return mid;
        if (v < cp) lo = mid + 1;
        else hi = mid - 1;
    }
    return -1;
}

static MB_NOINLINE void render_text(void) {
    for (uint32_t c = 0; c < TEXT_LEN; c++) {
        int g = find_glyph((uint8_t)text[c]);
        const uint8_t *bm = g >= 0 ? &bitmaps[(uint32_t)g * GLYPH_BYTES] : bitmaps;
        for (uint32_t y = 0; y < GLYPH_H; y++) {
            uint8_t *row = &mask[y][c * GLYPH_W];
            for (uint32_t x = 0; x < GLYPH_W; x += 2u) {
                uint32_t b = bm[(y * GLYPH_W + x) / 2u];
                row[x] = opacity[b >> 4];
                row[x + 1u] = opacity[b & 0xFu];
            }
        }
    }
}

/* ---- the kernel ---- */
#define RECORD 96u
static const uint8_t key[16] __attribute__((aligned(4))) = {0x2B, 0x7E, 0x15, 0x16, 0x28, 0xAE, 0xD2, 0xA6,
                                                           0xAB, 0xF7, 0x15, 0x88, 0x09, 0xCF, 0x4F, 0x3C};
static const uint8_t iv1[12] __attribute__((aligned(4))) = {
    0xCA, 0xFE, 0xBA, 0xBE, 0xFA, 0xCE, 0xDB, 0xAD, 0xDE, 0xCA, 0xF8, 0x88};
static const uint8_t iv2[12] __attribute__((aligned(4))) = {
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B};
static const uint8_t nonce[13] __attribute__((aligned(4))) = {
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C};

static uint8_t plain[RECORD] __attribute__((aligned(4)));
/* the payloads at offsets 5 and 13 */
static uint8_t record1[5u + RECORD] __attribute__((aligned(4))), record2[13u + RECORD] __attribute__((aligned(4)));
static uint8_t tags[2][16] __attribute__((aligned(4)));
static uint8_t frame[64] __attribute__((aligned(4))), frame_aad[8] __attribute__((aligned(4)));
static uint8_t ccm_tag[CCM_TAG] __attribute__((aligned(4)));
static uint32_t crc;
static uint32_t last_result;

static MB_NOINLINE void zeroize(void) {
    volatile uint32_t *p = rk;
    for (uint32_t i = 0; i < 44u; i++) p[i] = 0u;
    volatile uint64_t *q = hl, *r = hh;
    for (uint32_t i = 0; i < 16u; i++) q[i] = r[i] = 0u;
    volatile uint8_t *b[6] = {gcm_s, gcm_ctr, gcm_ek, gcm_ek0, ccm_x, ccm_pad};
    for (uint32_t k = 0; k < 6u; k++)
        for (uint32_t i = 0; i < 16u; i++) b[k][i] = 0u;
}

void arrays_cipher_init(void) {
    aes_tables();
    uint32_t s = 0xC1F3u;
    for (uint32_t i = 0; i < RECORD; i++) plain[i] = (uint8_t)mb_rand(&s);
    for (uint32_t i = 0; i < 5u; i++) record1[i] = (uint8_t)(0x17u + i * 3u);
    for (uint32_t i = 0; i < 13u; i++) record2[i] = (uint8_t)(0x16u + i * 5u);
    for (uint32_t i = 0; i < 8u; i++) frame_aad[i] = (uint8_t)(0x41u + i);
}

uint32_t arrays_cipher_call(void) {
    aes_setkey(key);
    gcm_setkey();
    gcm_crypt(0, iv1, record1, 5u, plain, record1 + 5, RECORD, tags[0]);
    gcm_crypt(0, iv2, record2, 13u, plain, record2 + 13, RECORD, tags[1]);
    ccm_crypt(0, nonce, frame_aad, 8u, plain, frame, sizeof frame, ccm_tag);
    zeroize();
    crc = crc32(0xFFFFFFFFu, plain, RECORD) ^ 0xFFFFFFFFu;
    render_text();
    uint32_t h = mb_sum_bytes(MB_SEED, record1 + 5, RECORD);
    h = mb_sum_bytes(h, record2 + 13, RECORD);
    h = mb_sum_words(h, (const uint32_t *)tags, 8u);
    h = mb_sum_words(h, (const uint32_t *)frame, sizeof frame / 4u);
    h = mb_sum_words(h, (const uint32_t *)ccm_tag, CCM_TAG / 4u);
    h = mb_mix(h, crc);
    h = mb_sum_words(h, (const uint32_t *)mask, sizeof mask / 4u);
    last_result = h;
    return h;
}

/* GHASH bit by bit (NIST SP 800-38D, algorithm 1), for the second path */
static void gf_mult_bitwise(uint8_t *x, uint64_t h_hi, uint64_t h_lo) {
    uint64_t zh = 0, zl = 0, vh = h_hi, vl = h_lo;
    for (uint32_t i = 0; i < 128u; i++) {
        if ((x[i / 8u] >> (7u - i % 8u)) & 1u) {
            zh ^= vh;
            zl ^= vl;
        }
        uint64_t lsb = vl & 1u;
        vl = (vl >> 1) | (vh << 63);
        vh >>= 1;
        if (lsb) vh ^= 0xE1ull << 56;
    }
    put_be64(x, zh);
    put_be64(x + 8, zl);
}

static int tag_bitwise_ok(const uint8_t *iv, const uint8_t *aad, uint32_t aad_len, const uint8_t *ct, uint32_t n,
                          const uint8_t *tag) {
    uint8_t h[16], j0[16], s[16] = {0}, e[16];
    for (uint32_t i = 0; i < 16u; i++) h[i] = 0u;
    aes_encrypt(h, h);
    uint64_t hh_ = get_be64(h), hl_ = get_be64(h + 8);
    const uint8_t *parts[2] = {aad, ct};
    uint32_t lens[2] = {aad_len, n};
    for (uint32_t k = 0; k < 2u; k++)
        for (uint32_t off = 0; off < lens[k]; off += 16u) {
            for (uint32_t i = 0; i < 16u && off + i < lens[k]; i++) s[i] ^= parts[k][off + i];
            gf_mult_bitwise(s, hh_, hl_);
        }
    uint8_t l[16];
    put_be64(l, (uint64_t)aad_len * 8u);
    put_be64(l + 8, (uint64_t)n * 8u);
    for (uint32_t i = 0; i < 16u; i++) s[i] ^= l[i];
    gf_mult_bitwise(s, hh_, hl_);
    for (uint32_t i = 0; i < 12u; i++) j0[i] = iv[i];
    j0[12] = j0[13] = j0[14] = 0u;
    j0[15] = 1u;
    aes_encrypt(j0, e);
    for (uint32_t i = 0; i < 16u; i++)
        if ((uint8_t)(s[i] ^ e[i]) != tag[i]) return 0;
    return 1;
}

int arrays_cipher_verify(void) {
    /* FIPS-197, appendix C.1 */
    static const uint8_t fk[16] = {0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
                                   0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F};
    static const uint8_t fp[16] = {0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77,
                                   0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF};
    static const uint8_t fc[16] = {0x69, 0xC4, 0xE0, 0xD8, 0x6A, 0x7B, 0x04, 0x30,
                                   0xD8, 0xCD, 0xB7, 0x80, 0x70, 0xB4, 0xC5, 0x5A};
    uint8_t out[16], back[RECORD], tag[16];
    aes_setkey(fk);
    aes_encrypt(fp, out);
    for (uint32_t i = 0; i < 16u; i++)
        if (out[i] != fc[i]) return 0;
    aes_setkey(key);
    gcm_setkey();
    const uint8_t *records[2] = {record1, record2}, *ivs[2] = {iv1, iv2};
    static const uint32_t offsets[2] = {5u, 13u};
    for (uint32_t k = 0; k < 2u; k++) {
        gcm_crypt(1, ivs[k], records[k], offsets[k], records[k] + offsets[k], back, RECORD, tag);
        for (uint32_t i = 0; i < RECORD; i++)
            if (back[i] != plain[i]) return 0;
        for (uint32_t i = 0; i < 16u; i++)
            if (tag[i] != tags[k][i]) return 0;
        if (!tag_bitwise_ok(ivs[k], records[k], offsets[k], records[k] + offsets[k], RECORD, tags[k])) return 0;
    }
    ccm_crypt(1, nonce, frame_aad, 8u, frame, back, sizeof frame, tag);
    for (uint32_t i = 0; i < sizeof frame; i++)
        if (back[i] != plain[i]) return 0;
    for (uint32_t i = 0; i < CCM_TAG; i++)
        if (tag[i] != ccm_tag[i]) return 0;
    zeroize();
    if (crc != (crc32_bitwise(0xFFFFFFFFu, plain, RECORD) ^ 0xFFFFFFFFu)) return 0;
    if ((crc32_bitwise(0xFFFFFFFFu, (const uint8_t *)"123456789", 9u) ^ 0xFFFFFFFFu) != 0xCBF43926u) return 0;
    for (uint32_t c = 0; c < TEXT_LEN; c++) {
        const uint8_t *bm = &bitmaps[((uint32_t)(uint8_t)text[c] - 0x20u) * GLYPH_BYTES];
        for (uint32_t y = 0; y < GLYPH_H; y++)
            for (uint32_t x = 0; x < GLYPH_W; x++) {
                uint32_t b = bm[(y * GLYPH_W + x) / 2u], nib = (x & 1u) ? (b & 0xFu) : (b >> 4);
                if (mask[y][c * GLYPH_W + x] != nib * 17u) return 0;
            }
    }
    return 1;
}
