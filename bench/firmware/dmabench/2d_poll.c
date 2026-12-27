/* dmabench-2d-poll: the 2D unit's operations, each waited for by a poll of its register (the study's `twod-fill`,
 * `twod-blend`, and `twod-copy`, polled).
 * - LVGL's draw unit (LB1, LB2, lvgl src/draw/dma2d/lv_draw_dma2d.c:193-276, 352-393, 467): opaque fills, a translucent
 *   fill that blends a constant color into the buffer in place, and an image blended by its own alpha with the draw
 *   buffer as background and output; the core spins on the start bit.
 * - Cube's copy into a frame buffer with a line offset (H14, HAL_DMA2D_PollForTransfer, stm32u5xx_hal_dma2d.c:1427-1468;
 *   DSI_VideoMode_SingleBuffer/Src/main.c:166-174).
 *
 * A call draws a frame into an RGB565 buffer of 128 x 102 pixels: the background, an opaque and a translucent widget of
 * 64 x 51, an icon of 64 x 64 ARGB8888 pixels from flash; then copies 40 x 32 ARGB8888 pixels from flash, 20 skipped
 * after each line of the output. Two frames alternate, with another background and another part of the image copied, so
 * a pixel that wasn't written leaves the other frame's. A frame's checksum is of every 61st pixel of the one and every
 * 31st of the other; a call returns the first frame's, and each must be that of its frame before. Verify computes every
 * pixel by the core: the last frame's, against both buffers whole, and the second frame's checksum.
 *
 * Every count of a call is fixed: 24 960 pixels, 52 480 bytes of output. How often it polls isn't, and isn't printed. */
#include "dmabench.h"

#define WIDTH 128u
#define LINES 102u
#define WIDGET_W 64u
#define WIDGET_H 51u
#define ICON 64u
#define COPY_W 40u
#define COPY_H 32u
#define SCREEN_W 60u
#define OPERATIONS 5u
#define SAMPLE_BUFFER 61u
#define SAMPLE_SCREEN 31u

static uint16_t buffer[WIDTH * LINES] __attribute__((aligned(4)));
static uint32_t screen[SCREEN_W * COPY_H];
_Static_assert(sizeof(buffer) + sizeof(screen) <= 33u * 1024u, "2d-poll's RAM");

#define PIXELS_4(i) MB_HASH(i), MB_HASH((i) + 1), MB_HASH((i) + 2), MB_HASH((i) + 3)
#define PIXELS_16(i) PIXELS_4(i), PIXELS_4((i) + 4), PIXELS_4((i) + 8), PIXELS_4((i) + 12)
#define PIXELS_64(i) PIXELS_16(i), PIXELS_16((i) + 16), PIXELS_16((i) + 32), PIXELS_16((i) + 48)
#define PIXELS_256(i) PIXELS_64(i), PIXELS_64((i) + 64), PIXELS_64((i) + 128), PIXELS_64((i) + 192)
#define PIXELS_1024(i) PIXELS_256(i), PIXELS_256((i) + 256), PIXELS_256((i) + 512), PIXELS_256((i) + 768)
static const uint32_t image[ICON * ICON] = {PIXELS_1024(0), PIXELS_1024(1024), PIXELS_1024(2048), PIXELS_1024(3072)};

/* The frame's rectangles, and their colors. */
struct place {
    uint32_t x, y, width, lines;
};
static const struct place opaque = {8, 8, WIDGET_W, WIDGET_H}, translucent = {56, 40, WIDGET_W, WIDGET_H},
                          icon = {32, 20, ICON, ICON};
#define OPAQUE 0xFD20u
#define TRANSLUCENT 0x30A0E0u /* R, G, B */
#define OPACITY 0x80u

static const uint16_t backgrounds[2] = {0x2945, 0x9A6D};
static const uint32_t *const copied[2] = {image, image + COPY_W * COPY_H};

static uint32_t checksums[2], calls, failures;
DMABENCH_HANDLERS(dmabench_2d_poll, .tick = 0) /* no interrupt */

static uint16_t *at(const struct place *p) { return &buffer[p->y * WIDTH + p->x]; }

/* An operation into P of the draw buffer, or, P NULL, of the whole of it: LVGL's order, the start last after a DSB. */
static void output(const struct place *p) {
    BDMA2D->OUTADDR = (uint32_t)(p ? at(p) : buffer);
    BDMA2D->OUTOFF = p ? WIDTH - p->width : 0;
    BDMA2D->AREA = p ? p->width << 16 | p->lines : WIDTH << 16 | LINES;
}
static void background(const struct place *p) {
    BDMA2D->BGADDR = (uint32_t)at(p);
    BDMA2D->BGOFF = WIDTH - p->width;
}
static void run(uint32_t ctrl) {
    __asm volatile("dsb" ::: "memory");
    BDMA2D->CTRL2D = DMA2D_START | ctrl;
    while (BDMA2D->CTRL2D & DMA2D_START) {}
    dmabench_barrier();
    if (BDMA2D->STATUS2D != DMA2D_DONE) failures++;
    BDMA2D->STATUS2D = DMA2D_DONE | DMA2D_ERR;
}

static void fill(const struct place *p, uint32_t color) {
    output(p);
    BDMA2D->COLOR = color;
    run(DMA2D_FILL | DMA2D_OUT_RGB565);
}
static void fill_translucent(const struct place *p) {
    output(p);
    background(p);
    BDMA2D->COLOR = TRANSLUCENT;
    BDMA2D->ALPHA = OPACITY;
    run(DMA2D_BLEND_CONSTANT | DMA2D_BG_RGB565 | DMA2D_OUT_RGB565);
}
static void blend(const struct place *p) {
    output(p);
    background(p);
    BDMA2D->FGADDR = (uint32_t)image;
    BDMA2D->FGOFF = 0;
    BDMA2D->ALPHA = 0xFF;
    run(DMA2D_BLEND | DMA2D_BG_RGB565 | DMA2D_OUT_RGB565);
}
static void copy(const uint32_t *from) {
    BDMA2D->FGADDR = (uint32_t)from;
    BDMA2D->FGOFF = 0;
    BDMA2D->OUTADDR = (uint32_t)screen;
    BDMA2D->OUTOFF = SCREEN_W - COPY_W;
    BDMA2D->AREA = COPY_W << 16 | COPY_H;
    run(DMA2D_COPY);
}

void dmabench_2d_poll_init(void) { checksums[0] = checksums[1] = calls = failures = 0; }

uint32_t dmabench_2d_poll_call(void) {
    uint32_t h = MB_SEED, before = failures, frame = calls++ & 1u;
    fill(0, backgrounds[frame]);
    fill(&opaque, OPAQUE);
    fill_translucent(&translucent);
    blend(&icon);
    copy(copied[frame]);
    for (uint32_t k = 0; k < WIDTH * LINES; k += SAMPLE_BUFFER) h = mb_mix(h, buffer[k]);
    for (uint32_t k = 0; k < SCREEN_W * COPY_H; k += SAMPLE_SCREEN) h = mb_mix(h, screen[k]);
    (void)dmabench_same(dmabench_end(h, OPERATIONS, failures - before), &checksums[frame], &failures);
    return checksums[0];
}

/* The 2D unit's arithmetic (specs/architecture/bench-dma.md), by the core. */
static uint32_t blended(uint32_t foreground, uint32_t alpha, uint32_t pixel) {
    uint32_t r = pixel >> 11, g = pixel >> 5 & 0x3Fu, b = pixel & 0x1Fu;
    r = ((foreground >> 16 & 0xFFu) * alpha + (r << 3 | r >> 2) * (255u - alpha)) / 255u;
    g = ((foreground >> 8 & 0xFFu) * alpha + (g << 2 | g >> 4) * (255u - alpha)) / 255u;
    b = ((foreground & 0xFFu) * alpha + (b << 3 | b >> 2) * (255u - alpha)) / 255u;
    return r >> 3 << 11 | g >> 2 << 5 | b >> 3;
}
static int inside(const struct place *p, uint32_t x, uint32_t y) {
    return x - p->x < p->width && y - p->y < p->lines;
}

/* The pixel at INDEX of the draw buffer and of the screen after the frame FRAME. */
static uint32_t drawn(uint32_t frame, uint32_t index) {
    uint32_t x = index % WIDTH, y = index / WIDTH, pixel = inside(&opaque, x, y) ? OPAQUE : backgrounds[frame];
    if (inside(&translucent, x, y)) pixel = blended(TRANSLUCENT, OPACITY, pixel);
    if (!inside(&icon, x, y)) return pixel;
    uint32_t foreground = image[(y - icon.y) * ICON + x - icon.x];
    return blended(foreground, foreground >> 24, pixel);
}
static uint32_t shown(uint32_t frame, uint32_t index) {
    uint32_t x = index % SCREEN_W;
    return x < COPY_W ? copied[frame][index / SCREEN_W * COPY_W + x] : 0;
}

int dmabench_2d_poll_verify(void) {
    uint32_t ok = calls != 0, last = (calls - 1u) & 1u, h = MB_SEED;
    for (uint32_t k = 0; k < WIDTH * LINES; k++) ok &= buffer[k] == drawn(last, k);
    for (uint32_t k = 0; k < SCREEN_W * COPY_H; k++) ok &= screen[k] == shown(last, k);
    for (uint32_t k = 0; k < WIDTH * LINES; k += SAMPLE_BUFFER) h = mb_mix(h, drawn(1, k));
    for (uint32_t k = 0; k < SCREEN_W * COPY_H; k += SAMPLE_SCREEN) h = mb_mix(h, shown(1, k));
    ok &= calls < 2u || checksums[1] == dmabench_end(h, OPERATIONS, 0);
    return ok && failures == 0 && dmabench_whole();
}
