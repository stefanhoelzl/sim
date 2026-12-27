/* dmabench-2d-irq: a display's flush by the 2D unit, by interrupt, while the core draws (the study's `twod-copy`, by
 * interrupt).
 * - LVGL's LTDC driver with two render buffers (LB3, lvgl src/drivers/display/st_ltdc/lv_st_ltdc.c:77-85, 144-234,
 *   275-284; src/core/lv_refr.c:1486-1502): the unit copies the buffer just drawn into the frame buffer and converts its
 *   format, the core draws the next area into the other buffer and then waits on the RAM flag that the complete
 *   interrupt sets. Here the drawing takes longer than the copy, 5 instructions a pixel against 4 cycles, so the flag
 *   is up by the first look.
 *
 * A call flushes two areas of 128 x 51 ARGB8888 pixels, one after the other to the same place of an RGB565 frame buffer
 * with 32 pixels skipped after each line. It prints every 67th pixel of the first in the frame buffer, all of the
 * second, and every 67th of each area it drew. Verify compares the frame buffer whole, the skipped pixels 0.
 *
 * Every count of a call is fixed: 13 056 pixels, 26 112 bytes of output. */
#include "dmabench.h"

#define WIDTH 128u
#define LINES 51u
#define PIXELS (WIDTH * LINES)
#define FRAME_W 160u
#define AREAS 2u
#define SAMPLE 67u

static uint32_t render[AREAS][PIXELS];
static union {
    uint16_t pixels[FRAME_W * LINES];
    uint32_t words[FRAME_W * LINES / 2u];
} frame;
_Static_assert(sizeof(render) + sizeof(frame) <= 67u * 1024u, "2d-irq's RAM");
static volatile uint32_t flushed;
static uint32_t checksum, failures;

/* An area's first pixel, and what each next one adds. */
static const struct {
    uint32_t base, step;
} areas[AREAS] = {{0xFF102030u, 0x00030507u}, {0xFF805010u, 0x00070205u}};

void dmabench_2d_irq_line8(void);
void dmabench_2d_irq_line8(void) {
    uint32_t status = BDMA2D->STATUS2D;
    BDMA2D->STATUS2D = status;
    __asm volatile("dsb" ::: "memory");
    if (status != DMA2D_DONE) failures++;
    flushed = 1;
}
DMABENCH_AT(Line8_Handler, dmabench_2d_irq_line8)
DMABENCH_HANDLERS(dmabench_2d_irq, .line = {[8] = dmabench_2d_irq_line8})

static void draw(uint32_t area) {
    uint32_t pixel = areas[area].base, step = areas[area].step;
    for (uint32_t k = 0; k < PIXELS; k++, pixel += step) render[area][k] = pixel;
}

static void flush(uint32_t area) {
    flushed = 0;
    BDMA2D->FGADDR = (uint32_t)render[area];
    BDMA2D->FGOFF = 0;
    BDMA2D->OUTADDR = (uint32_t)&frame;
    BDMA2D->OUTOFF = FRAME_W - WIDTH;
    BDMA2D->AREA = WIDTH << 16 | LINES;
    __asm volatile("dsb" ::: "memory");
    BDMA2D->CTRL2D = DMA2D_START | DMA2D_DONEIE | DMA2D_ERRIE | DMA2D_COPY | DMA2D_OUT_RGB565;
}

static void wait_for_flush(void) {
    while (!flushed) {}
    dmabench_barrier();
}

static uint32_t sum_drawn(uint32_t h, uint32_t area) {
    for (uint32_t k = 0; k < PIXELS; k += SAMPLE) h = mb_mix(h, render[area][k]);
    return h;
}

void dmabench_2d_irq_init(void) {
    checksum = failures = 0;
    draw(0);
}

uint32_t dmabench_2d_irq_call(void) {
    uint32_t h = MB_SEED, before = failures;
    dmabench_lines_on(DMABENCH_LINE(8));
    flush(0);
    draw(1);
    wait_for_flush();
    for (uint32_t k = 0; k < PIXELS; k += SAMPLE) h = mb_mix(h, frame.pixels[k / WIDTH * FRAME_W + k % WIDTH]);
    h = sum_drawn(h, 1);
    flush(1);
    draw(0);
    wait_for_flush();
    for (uint32_t y = 0; y < LINES; y++) {
        const uint32_t *line = &frame.words[y * FRAME_W / 2u];
        for (uint32_t k = 0; k < WIDTH / 2u; k++) h = mb_mix(h, line[k]);
    }
    h = sum_drawn(h, 0);
    dmabench_lines_off(DMABENCH_LINE(8));
    return dmabench_same(dmabench_end(h, AREAS, failures - before), &checksum, &failures);
}

int dmabench_2d_irq_verify(void) {
    uint32_t ok = 1;
    for (uint32_t k = 0; k < FRAME_W * LINES; k++) {
        uint32_t x = k % FRAME_W, y = k / FRAME_W, p = areas[1].base + (y * WIDTH + x) * areas[1].step;
        uint32_t want = (p >> 19 & 0x1Fu) << 11 | (p >> 10 & 0x3Fu) << 5 | (p >> 3 & 0x1Fu);
        ok &= frame.pixels[k] == (x < WIDTH ? want : 0);
    }
    return ok && failures == 0 && dmabench_whole();
}
