/* A7 `pixels` (membench-arrays): the patterns `pixel-stream` and `block-copy` (the byte fallback).
 *
 * The table's items and their code:
 * - a 320 x 24 RGB565 band: `band`, 15 KB of RAM, drawn from scratch by every call (no flush, no timer);
 * - opaque fills: `fill_rect` stores words, two pixels each, eight words per pass, with a halfword store where a row
 *   starts or ends on an odd pixel; the background covers the whole band, two panels of 121 x 20 and 159 x 20
 *   pixels at odd x;
 * - blends at opacity: `blend_rect` reads, mixes, and writes back every pixel of a 320 x 6 bar as a halfword (2
 *   accesses per pixel);
 * - rounded-corner mask rows: `rounded_rect` builds each row's A8 mask in `mask_row`, a byte store per pixel, then
 *   a byte read-modify-write per corner pixel by its coverage, then `blend_mask_row` blends the row through the mask;
 *   two of them, 48 x 16 and 120 x 20;
 * - A8 glyph masks: `draw_glyph` blends 18 glyphs of 10 x 14 8-bit coverage from flash, pixel by pixel, where the
 *   coverage is not zero;
 * - an image row at odd x: `blit_rows` copies the 24 rows of a 48 x 24 RGB565 image in flash to x = 101, so source
 *   and destination differ in alignment mod 4 and the copy falls back to bytes (LVGL's lv_memcpy);
 * - overdraw 3: the panels, the bar, the rounded rectangles, the glyphs, and the image lie over the background and
 *   over each other; their layers cover 22 040 pixels of the band's 7 680, about 2.9 draws per pixel.
 * Verify compares the band with a plain render made at init that draws every layer pixel by pixel with halfword
 * stores, by checksum. */
#include "membench.h"
#include "membench_common.h"

#define W 320u
#define H 24u

static uint16_t band[H][W] __attribute__((aligned(4)));
static uint8_t mask_row[W] __attribute__((aligned(4)));

/* ---- flash data ---- */
#define GW 10u
#define GH 14u
#define GLYPHS 16u
#define A1(i) (uint8_t)((MB_HASH((i) + 60000u) >> 24) > 0x90u ? (MB_HASH((i) + 60000u) >> 24) : 0u),
#define A4(i) A1(i) A1((i) + 1u) A1((i) + 2u) A1((i) + 3u)
#define A16(i) A4(i) A4((i) + 4u) A4((i) + 8u) A4((i) + 12u)
#define A64(i) A16(i) A16((i) + 16u) A16((i) + 32u) A16((i) + 48u)
#define A256(i) A64(i) A64((i) + 64u) A64((i) + 128u) A64((i) + 192u)
static const uint8_t glyphs[GLYPHS * GW * GH] = {A256(0u) A256(256u) A256(512u) A256(768u) A256(1024u)
                                                     A256(1280u) A256(1536u) A256(1792u) A64(2048u) A64(2112u)
                                                         A64(2176u)};

#define IW 48u
#define IH 24u
#define P1(i) (uint16_t)(MB_HASH((i) + 70000u) >> 16),
#define P4(i) P1(i) P1((i) + 1u) P1((i) + 2u) P1((i) + 3u)
#define P16(i) P4(i) P4((i) + 4u) P4((i) + 8u) P4((i) + 12u)
#define P64(i) P16(i) P16((i) + 16u) P16((i) + 32u) P16((i) + 48u)
#define P256(i) P64(i) P64((i) + 64u) P64((i) + 128u) P64((i) + 192u)
static const uint16_t image[IW * IH] __attribute__((aligned(4))) = {P256(0u) P256(256u) P256(512u) P256(768u)
                                                                       P64(1024u) P64(1088u)};

/* ---- the pixel operations ---- */
static inline uint16_t blend565(uint32_t fg, uint32_t bg, uint32_t opa) {
    uint32_t inv = 255u - opa;
    uint32_t r = (((fg >> 11) & 31u) * opa + ((bg >> 11) & 31u) * inv + 128u) >> 8;
    uint32_t g = (((fg >> 5) & 63u) * opa + ((bg >> 5) & 63u) * inv + 128u) >> 8;
    uint32_t b = ((fg & 31u) * opa + (bg & 31u) * inv + 128u) >> 8;
    return (uint16_t)((r << 11) | (g << 5) | b);
}

static MB_NOINLINE void fill_rect(uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint16_t color) {
    uint32_t pair = color | ((uint32_t)color << 16);
    for (uint32_t row = y; row < y + h; row++) {
        uint16_t *p = &band[row][x];
        uint32_t n = w;
        if (x & 1u) { /* a halfword to reach a word */
            *p++ = color;
            n--;
        }
        uint32_t *q = (uint32_t *)p;
        for (; n >= 16u; n -= 16u, q += 8) {
            q[0] = pair;
            q[1] = pair;
            q[2] = pair;
            q[3] = pair;
            q[4] = pair;
            q[5] = pair;
            q[6] = pair;
            q[7] = pair;
        }
        for (; n >= 2u; n -= 2u) *q++ = pair;
        if (n) *(uint16_t *)q = color; /* a halfword at the row's end */
    }
}

static MB_NOINLINE void blend_rect(uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint16_t color, uint32_t opa) {
    for (uint32_t row = y; row < y + h; row++) {
        uint16_t *p = &band[row][x];
        for (uint32_t i = 0; i < w; i++) p[i] = blend565(color, p[i], opa);
    }
}

/* The coverage of pixel (px, py) of a w x h rectangle with corners of radius r, 0-256. */
static uint32_t corner_coverage(uint32_t px, uint32_t py, uint32_t w, uint32_t h, uint32_t r) {
    uint32_t dx = px < r ? r - px : px >= w - r ? px - (w - r) + 1u : 0u;
    uint32_t dy = py < r ? r - py : py >= h - r ? py - (h - r) + 1u : 0u;
    if (!dx || !dy) return 256u;
    uint32_t ex = 2u * dx - 1u, ey = 2u * dy - 1u, d2 = ex * ex + ey * ey; /* twice the distance, squared */
    uint32_t in = (2u * r - 2u) * (2u * r - 2u), out = 4u * r * r;
    if (d2 <= in) return 256u;
    if (d2 >= out) return 0u;
    return (out - d2) * 256u / (out - in);
}

/* Blends one row through `mask_row`, in a function of its own as LVGL's blend step is, so the row's values stay in
 * registers. */
static MB_NOINLINE void blend_mask_row(uint16_t *p, uint32_t w, uint16_t color, uint32_t opa) {
    for (uint32_t i = 0; i < w; i++) {
        uint32_t m = mask_row[i];
        if (m) p[i] = blend565(color, p[i], (m * opa) >> 8);
    }
}

static MB_NOINLINE void rounded_rect(uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint32_t r, uint16_t color,
                                     uint32_t opa) {
    for (uint32_t row = 0; row < h; row++) {
        for (uint32_t i = 0; i < w; i++) mask_row[i] = 255u;
        if (row < r || row >= h - r)
            for (uint32_t i = 0; i < w; i++) {
                if (i == r && w > 2u * r) i = w - r; /* only the corners */
                uint32_t cov = corner_coverage(i, row, w, h, r);
                mask_row[i] = (uint8_t)((mask_row[i] * cov) >> 8);
            }
        blend_mask_row(&band[y + row][x], w, color, opa);
    }
}

static MB_NOINLINE void draw_glyph(uint32_t x, uint32_t y, uint32_t g, uint16_t color) {
    const uint8_t *a8 = &glyphs[g * GW * GH];
    for (uint32_t row = 0; row < GH; row++) {
        uint16_t *p = &band[y + row][x];
        for (uint32_t i = 0; i < GW; i++) {
            uint32_t m = a8[row * GW + i];
            if (m) p[i] = blend565(color, p[i], m);
        }
    }
}

/* LVGL's copy: words where both ends agree mod 4, bytes where they do not */
static MB_NOINLINE void copy_bytes_or_words(uint8_t *dst, const uint8_t *src, uint32_t n) {
    if ((((uintptr_t)dst ^ (uintptr_t)src) & 3u) == 0u) {
        while (n && ((uintptr_t)dst & 3u)) {
            *dst++ = *src++;
            n--;
        }
        for (; n >= 4u; n -= 4u, dst += 4, src += 4) *(uint32_t *)dst = *(const uint32_t *)src;
    }
    while (n--) *dst++ = *src++;
}

static MB_NOINLINE void blit_rows(uint32_t x, uint32_t y, uint32_t rows) {
    for (uint32_t r = 0; r < rows; r++)
        copy_bytes_or_words((uint8_t *)&band[y + r][x], (const uint8_t *)&image[r * IW], IW * 2u);
}

/* ---- the scene ---- */
#define BG 0x2945u
#define PANEL 0x632Cu
#define PANEL2 0x4A69u
#define ACCENT 0xFD20u
#define ACCENT2 0x07FFu
#define TEXT 0xFFFFu
#define BLIT_X 101u
#define BLIT_Y 0u
#define BLIT_ROWS IH
#define TEXT_LEN 6u
#define TEXT2_LEN 12u
#define TEXT2_X 186u
static const uint8_t text_glyphs[TEXT_LEN] = {3u, 14u, 7u, 7u, 0u, 11u};
static const uint8_t text2_glyphs[TEXT2_LEN] = {9u, 1u, 12u, 5u, 15u, 2u, 2u, 8u, 13u, 4u, 10u, 6u};

/* The layers, back to front; 22 040 layer pixels over the 7 680 of the band, about 2.9 draws per pixel. */
static void draw_scene(void) {
    fill_rect(0, 0, W, H, BG);
    fill_rect(23, 2, 121, 20, PANEL);
    fill_rect(161, 2, 159, 20, PANEL2);
    blend_rect(0, 14, W, 6, ACCENT, 96u);
    rounded_rect(60, 4, 48, 16, 6u, ACCENT, 160u);
    rounded_rect(190, 2, 120, 20, 8u, ACCENT2, 128u);
    for (uint32_t c = 0; c < TEXT_LEN; c++) draw_glyph(30u + c * 11u, 5u, text_glyphs[c], TEXT);
    for (uint32_t c = 0; c < TEXT2_LEN; c++) draw_glyph(TEXT2_X + c * 11u, 5u, text2_glyphs[c], TEXT);
    blit_rows(BLIT_X, BLIT_Y, BLIT_ROWS);
}

static uint32_t band_hash(void) { return mb_sum_words(MB_SEED, (const uint32_t *)band, W * H / 2u); }

/* The plain render: every layer pixel by pixel. */
static void plain_fill(uint32_t x0, uint32_t y0, uint32_t w, uint32_t h, uint16_t color) {
    for (uint32_t y = y0; y < y0 + h; y++)
        for (uint32_t x = x0; x < x0 + w; x++) band[y][x] = color;
}

static void plain_blend(uint32_t x0, uint32_t y0, uint32_t w, uint32_t h, uint16_t color, uint32_t opa) {
    for (uint32_t y = y0; y < y0 + h; y++)
        for (uint32_t x = x0; x < x0 + w; x++) band[y][x] = blend565(color, band[y][x], opa);
}

static void plain_rounded(uint32_t x0, uint32_t y0, uint32_t w, uint32_t h, uint32_t r, uint16_t color,
                          uint32_t opa) {
    for (uint32_t y = 0; y < h; y++)
        for (uint32_t x = 0; x < w; x++) {
            uint32_t m = (255u * corner_coverage(x, y, w, h, r)) >> 8;
            if (m) band[y0 + y][x0 + x] = blend565(color, band[y0 + y][x0 + x], (m * opa) >> 8);
        }
}

static void plain_glyph(uint32_t x0, uint32_t y0, uint32_t g) {
    for (uint32_t y = 0; y < GH; y++)
        for (uint32_t x = 0; x < GW; x++) {
            uint32_t m = glyphs[g * GW * GH + y * GW + x];
            if (m) band[y0 + y][x0 + x] = blend565(TEXT, band[y0 + y][x0 + x], m);
        }
}

static void plain_render(void) {
    plain_fill(0, 0, W, H, BG);
    plain_fill(23, 2, 121, 20, PANEL);
    plain_fill(161, 2, 159, 20, PANEL2);
    plain_blend(0, 14, W, 6, ACCENT, 96u);
    plain_rounded(60, 4, 48, 16, 6u, ACCENT, 160u);
    plain_rounded(190, 2, 120, 20, 8u, ACCENT2, 128u);
    for (uint32_t c = 0; c < TEXT_LEN; c++) plain_glyph(30u + c * 11u, 5u, text_glyphs[c]);
    for (uint32_t c = 0; c < TEXT2_LEN; c++) plain_glyph(TEXT2_X + c * 11u, 5u, text2_glyphs[c]);
    for (uint32_t y = 0; y < BLIT_ROWS; y++)
        for (uint32_t x = 0; x < IW; x++) band[BLIT_Y + y][BLIT_X + x] = image[y * IW + x];
}

static uint32_t expected, last_result;

void arrays_pixels_init(void) {
    plain_render();
    expected = band_hash();
}

uint32_t arrays_pixels_call(void) {
    draw_scene();
    last_result = band_hash();
    return last_result;
}

int arrays_pixels_verify(void) { return last_result == expected; }
