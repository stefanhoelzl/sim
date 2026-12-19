/* code-ram-loaded (specs/architecture/benchmarks.md, "The test firmware of code in RAM"): the overlay and
 * PICO_COPY_TO_RAM patterns of the study (H15, H16, R19). Inside the window main copies the pieces of
 * ram_loaded_code.S from flash to RAM and calls them; each case checks that every RAM copy returns what the flash
 * original returns, and prints one line `checksum: 0x%08x` over its results. r0 is 1 when every check holds. */
#include "code_in_ram.h"

PIECE(loop);
PIECE(it);
PIECE(tbb);
PIECE(odd);
PIECE(literal);
PIECE(calls);
PIECE(square);
PIECE(first);
PIECE(second);

int code_ok = 1;

static code_t ram_loop, ram_it, ram_tbb, ram_odd, ram_literal, ram_calls, ram_square, ram_a, ram_b, ram_overlay;

/* The flash function that `calls` calls from RAM: it calls the RAM function RAM_FN through a register. */
static __attribute__((noinline)) uint32_t flash_middle(uint32_t x, uint32_t ram_fn) {
    return ((fn1_t)ram_fn)(x ^ 0x55u) + 3u;
}

/* The RAM copy's result R checked against the flash original's, FLASH, and mixed into H. */
static uint32_t same(uint32_t h, uint32_t r, uint32_t flash) {
    check(r == flash);
    return mix(h, r);
}

/* Functions copied from flash to RAM and called: a loop, an IT block, a TBB table, a 32-bit instruction at a halfword
 * that isn't word aligned, literal loads from the RAM copy. */
static uint32_t copied(void) {
    static const uint32_t n[] = {0, 1, 7, 33};
    static const uint32_t ab[][2] = {{9, 4}, {4, 9}, {6, 6}, {0, 100}};
    static const uint32_t x[] = {0, 1, 0xffffu, 0x12345u};
    copy_piece(ram_loop, loop_start, loop_end);
    copy_piece(ram_it, it_start, it_end);
    copy_piece(ram_tbb, tbb_start, tbb_end);
    copy_piece(ram_odd, odd_start, odd_end);
    copy_piece(ram_literal, literal_start, literal_end);
    uint32_t h = MIX_START;
    for (unsigned k = 0; k < 4; k++) h = same(h, call1(ram_loop, n[k]), call1(loop_start, n[k]));
    for (unsigned k = 0; k < 4; k++)
        h = same(h, call2(ram_it, ab[k][0], ab[k][1]), call2(it_start, ab[k][0], ab[k][1]));
    for (uint32_t k = 0; k < 6; k++) h = same(h, call1(ram_tbb, k), call1(tbb_start, k));
    for (unsigned k = 0; k < 4; k++) h = same(h, call1(ram_odd, x[k]), call1(odd_start, x[k]));
    for (unsigned k = 0; k < 4; k++) h = same(h, call1(ram_literal, x[k]), call1(literal_start, x[k]));
    return h;
}

/* Calls from RAM to flash and back: `calls` in RAM calls flash_middle, which calls `square` in RAM. */
static uint32_t across(void) {
    static const uint32_t x[] = {0, 3, 100, 0xffffu};
    copy_piece(ram_calls, calls_start, calls_end);
    copy_piece(ram_square, square_start, square_end);
    uint32_t h = MIX_START;
    for (unsigned k = 0; k < 4; k++) {
        uint32_t r = call3(ram_calls, x[k], thumb((const void *)flash_middle), thumb(ram_square));
        h = same(h, r, call3(calls_start, x[k], thumb((const void *)flash_middle), thumb(square_start)));
    }
    return h;
}

/* One function copied to two RAM addresses and run at both. */
static uint32_t twice(void) {
    copy_piece(ram_a, loop_start, loop_end);
    copy_piece(ram_b, loop_start, loop_end);
    uint32_t h = MIX_START;
    for (uint32_t n = 5; n <= 20; n += 15) {
        uint32_t flash = call1(loop_start, n);
        h = same(h, call1(ram_a, n), flash);
        h = same(h, call1(ram_b, n), flash);
    }
    return h;
}

/* An overlay: `second` copied over `first` at the same address and called, then `first` again. */
static uint32_t overlay(void) {
    static const uint32_t x[] = {3, 1000};
    uint32_t h = MIX_START;
    for (unsigned round = 0; round < 3; round++) {
        const uint8_t *start = round == 1 ? second_start : first_start, *end = round == 1 ? second_end : first_end;
        copy_piece(ram_overlay, start, end);
        for (unsigned k = 0; k < 2; k++) h = same(h, call1(ram_overlay, x[k]), call1(start, x[k]));
    }
    return h;
}

int main(void) {
    uint32_t h[4];
    bench_start_trigger();
    h[0] = copied();
    h[1] = across();
    h[2] = twice();
    h[3] = overlay();
    bench_stop_trigger();
    for (unsigned k = 0; k < 4; k++) bench_printf("checksum: 0x%08x\n", (unsigned)h[k]);
    return code_ok ? 0 : 1;
}
