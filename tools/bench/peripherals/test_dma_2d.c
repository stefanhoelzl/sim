/* BenchDma's 2D unit: its hand-worked cases (specs/architecture/bench-dma.md, "BenchDma's 2D unit"), then what those
 * leave out. */
#include "test_cases.h"

enum {
    CTRL2D = DMA + 0x100, STATUS2D = DMA + 0x104, AREA = DMA + 0x108, FGADDR = DMA + 0x10C, FGOFF = DMA + 0x110,
    BGADDR = DMA + 0x114, BGOFF = DMA + 0x118, OUTADDR = DMA + 0x11C, OUTOFF = DMA + 0x120, COLOR = DMA + 0x124,
    ALPHA = DMA + 0x128,
};

/* A blend of the pixel FG at 0 over BG at 0x100, in place. */
#define BLEND(fg, bg, alpha)                                                                                           \
    S(0, 0, fg), S(0, 0x100, bg), W(0, ALPHA, alpha), W(0, BGADDR, 0x100), W(0, OUTADDR, 0x100), W(0, AREA, 0x10001),  \
        W(0, CTRL2D, 0x621)

static void table(void) {
    check("a fill of 2 x 2", CASE(
        W(0, OUTADDR, 0x100), W(0, OUTOFF, 1), W(0, AREA, 0x20002), W(0, COLOR, 0xF800), W(0, CTRL2D, 0x403),
        RE(7, CTRL2D, 0x403), H(7, 0x108, 0), RE(8, CTRL2D, 0x402), RE(8, STATUS2D, 1), L(8, 0x100),
        H(8, 0x100, 0xF800), H(8, 0x102, 0xF800), H(8, 0x104, 0), H(8, 0x106, 0xF800), H(8, 0x108, 0xF800)));
    check("a copy to RGB565", CASE(
        S(0, 0, 0xFF123456u), W(0, OUTADDR, 0x100), W(0, AREA, 0x10001), W(0, CTRL2D, 0x411), H(4, 0x100, 0x11AA)));
    check("RGB565 into ARGB8888", CASE(
        W(0, OUTADDR, 0x100), W(0, AREA, 0x10001), W(0, CTRL2D, 0x111), RE(0, STATUS2D, 2), RE(0, CTRL2D, 0x110)));
    check("a blend in place", CASE(BLEND(0x80336699u, 0xC25C, 0xFF), H(5, 0x100, 0xC25C), H(6, 0x100, 0x7AB7)));
    check("a blend with ALPHA", CASE(BLEND(0x80FF8040u, 0x07E0, 0x80), H(5, 0x100, 0x07E0), H(6, 0x100, 0x46E2)));
    /* a = 0xC0 x 0x7F / 255 = 95.6: 95, where the nearest is 96 */
    check("the product of the alphas", CASE(
        S(0, 0, 0xC0FF0000u), W(0, ALPHA, 0x7F), W(0, BGADDR, 0x100), W(0, OUTADDR, 0x100), W(0, AREA, 0x10001),
        W(0, CTRL2D, 0x21), M(6, 0x100, 0xFF5F0000u)));
    check("alpha 0", CASE(BLEND(0x00123456, 0xABCD, 0xFF), H(5, 0x100, 0xABCD), H(6, 0x100, 0xABCD)));
    check("a constant over 2 lines, in place", CASE(
        S(0, 0x100, 0x123407E0), S(0, 0x104, 0xFFFF), W(0, BGADDR, 0x100), W(0, BGOFF, 1), W(0, OUTADDR, 0x100),
        W(0, OUTOFF, 1), W(0, COLOR, 0xFF8040), W(0, ALPHA, 0x80), W(0, AREA, 0x10002), W(0, CTRL2D, 0x633),
        H(3, 0x100, 0x07E0), H(4, 0x100, 0x85E4), H(8, 0x104, 0xFDF3), H(8, 0x102, 0x1234)));
    check("a 2D address that isn't aligned", CASE(
        W(0, OUTADDR, 0x101), W(0, AREA, 0x10001), W(0, CTRL2D, 0x401), RE(1, STATUS2D, 0), RE(2, STATUS2D, 2)));
    check("a 2D error", CASE(
        W(0, OUTADDR, 0xFFFE), W(0, AREA, 0x20001), W(0, CTRL2D, 0x405), RE(2, STATUS2D, 0), RE(4, STATUS2D, 2),
        L(4, 0x100)));
}

/* An address that the operation doesn't use is never checked. */
static void unused_addresses(void) {
    check("a foreground that isn't read", CASE(
        S(0, 0x100, 0x07E0), W(0, FGADDR, 0x101), W(0, BGADDR, 0x100), W(0, OUTADDR, 0x100), W(0, COLOR, 0xFF8040),
        W(0, ALPHA, 0x80), W(0, AREA, 0x10001), W(0, CTRL2D, 0x633), RE(4, STATUS2D, 1), H(4, 0x100, 0x85E4)));
    check("a background that isn't read", CASE(
        S(0, 0, 5), W(0, BGADDR, 0x101), W(0, OUTADDR, 0x100), W(0, AREA, 0x10001), W(0, CTRL2D, 0x11),
        RE(4, STATUS2D, 1), M(4, 0x100, 5), W(4, FGADDR, 0x101), W(4, CTRL2D, 1), RE(6, STATUS2D, 1)));
}

/* The lines' step is taken modulo 2^32: an OFF of -2 pixels walks lines of 1 pixel backwards. */
static void steps_that_wrap(void) {
    check("lines that go backwards", CASE(
        W(0, OUTADDR, 0x104), W(0, OUTOFF, 0xFFFFFFFEu), W(0, AREA, 0x10002), W(0, COLOR, 7), W(0, CTRL2D, 1),
        M(2, 0x104, 7), M(3, 0x100, 0), M(4, 0x100, 7), RE(4, STATUS2D, 1)));
    /* a step of 0x8000_0000 pixels of 4 bytes is 0: every line is read at the first one's place */
    check("a step around all the addresses", CASE(
        S(0, 0, 0x11), S(0, 4, 0x22), W(0, OUTADDR, 0x100), W(0, FGOFF, 0x7FFFFFFFu), W(0, AREA, 0x10003),
        W(0, CTRL2D, 0x11), M(4, 0x100, 0x11), M(8, 0x104, 0x11), M(12, 0x108, 0x11), RE(12, STATUS2D, 1)));
}

/* Beyond the table. */
static void more(void) {
    check("reset", CASE(
        RE(0, CTRL2D, 0), RE(0, STATUS2D, 0), RE(0, AREA, 0), RE(0, FGADDR, 0), RE(0, FGOFF, 0), RE(0, BGADDR, 0),
        RE(0, BGOFF, 0), RE(0, OUTADDR, 0), RE(0, OUTOFF, 0), RE(0, COLOR, 0), RE(0, ALPHA, 0xFF)));
    check("an AREA with a 0", CASE(
        W(0, AREA, 0x10000), W(0, CTRL2D, 5), RE(0, STATUS2D, 2), RE(0, CTRL2D, 4), L(0, 0x100), W(0, STATUS2D, 2),
        L(0, 0), W(0, AREA, 1), W(0, CTRL2D, 1), RE(0, STATUS2D, 2)));
    /* while START is 1 only STATUS2D takes a write */
    check("writes while START is 1", CASE(
        W(0, OUTADDR, 0x100), W(0, AREA, 0x40001), W(0, COLOR, 7), W(0, CTRL2D, 1), W(3, COLOR, 9), W(3, CTRL2D, 0),
        W(3, OUTADDR, 0x200), RE(3, CTRL2D, 1), RE(7, STATUS2D, 0), RE(8, STATUS2D, 1), M(8, 0x10C, 7),
        RE(8, OUTADDR, 0x100), L(8, 0), W(8, STATUS2D, 1), RE(8, STATUS2D, 0)));
    /* the same format keeps every bit, the alpha too, and FGOFF skips a pixel after each line */
    check("a copy of ARGB8888 with offsets", CASE(
        S(0, 0, 0x12345678), S(0, 4, 0xAAAAAAAAu), S(0, 8, 0x9ABCDEF0u), W(0, FGOFF, 1), W(0, OUTADDR, 0x100),
        W(0, AREA, 0x10002), W(0, CTRL2D, 0x11), M(4, 0x100, 0x12345678), M(7, 0x104, 0), M(8, 0x104, 0x9ABCDEF0u)));
    /* R (255 x 128 + 0 x 127) / 255 = 128, G and B of the background 255 x 127 / 255 = 127; opaque */
    check("a blend to ARGB8888", CASE(
        S(0, 0, 0x80FF0000u), S(0, 0x100, 0x0000FFFF), W(0, BGADDR, 0x100), W(0, OUTADDR, 0x200), W(0, AREA, 0x10001),
        W(0, CTRL2D, 0x21), M(6, 0x200, 0xFF807F7Fu)));
    check("a refusal by state", CASE(
        W(0, OUTADDR, 0xDFFC), W(0, AREA, 0x40001), W(0, CTRL2D, 5), RE(2, STATUS2D, 0), RE(4, STATUS2D, 2),
        RE(4, CTRL2D, 4), L(4, 0x100)));
    /* memory only, though BenchPort would take the word */
    check("a 2D address in the window", CASE(
        W(0, OUTADDR, AT(PORT + 0x08)), W(0, AREA, 0x10001), W(0, CTRL2D, 1), RE(2, STATUS2D, 2),
        RE(2, PORT + 0x08, 0)));
    /* a beat at a pixel's instant comes first: the pixel's 9 stays */
    check("a channel before the 2D unit", CASE(
        S(0, 0, 5), W(0, DMA + 0x08, 0x104), W(0, DMA + 0x0C, 1), W(0, DMA, 0x401), W(0, OUTADDR, 0x100),
        W(0, AREA, 0x20001), W(0, COLOR, 9), W(0, CTRL2D, 1), M(4, 0x104, 9)));
    struct bench_board *b = run("the counts of a fill", CASE(
        W(0, OUTADDR, 0x100), W(0, AREA, 0x30002), W(0, CTRL2D, 0x401), RE(12, STATUS2D, 1)));
    counted("the counts of a fill", b, "pixels", BENCH_BOARD_PIXELS, 6);
    counted("the counts of a fill", b, "pixels' bytes", BENCH_BOARD_PIXEL_BYTES, 12);
    counted("the counts of a fill", b, "blocks", BENCH_BOARD_BLOCKS, 0);
    free(b);
}

int main(void) {
    table();
    unused_addresses();
    steps_that_wrap();
    more();
    return verdict();
}
