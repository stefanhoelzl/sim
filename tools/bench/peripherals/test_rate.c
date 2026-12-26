/* The board's rate (bench_board_rate; specs/architecture/bench-board.md, "The guest's time"): an access's instant is a
 * count of instructions, which the board turns into bench cycles. TIM0 on the bench clock from 0 shows the cycle in
 * CNT, and BenchCounter's UP reads it. */
#include "test_cases.h"

enum { CTRL = TIM0, PSC = TIM0 + 0x04, CNT = TIM0 + 0x0C, SR = TIM0 + 0x10, UP = CTR + 0x10 };

/* One read: the word at OFFSET at the count of instructions AT must return RESULT, and WANT where that is 0. */
static void reads(const char *name, struct bench_board *b, uint64_t at, uint32_t offset, int result, uint32_t want) {
    uint32_t got = 0;
    int r = bench_board_read(b, offset, at, &got);
    if (r != result || (r == 0 && got != want)) {
        printf("%s: +0x%04x at the count %llu returned %d and 0x%08x, not %d and 0x%08x\n", name, (unsigned)offset,
               (unsigned long long)at, r, (unsigned)got, result, (unsigned)want);
        failures++;
    }
}

int main(void) {
    struct bench_board *b = bench_board_create();
    if (!b || bench_board_rate(b, 7, 4) || bench_board_write(b, CTRL, 0, 1)) {
        printf("the rate: set-up failed\n");
        free(b);
        return 1;
    }
    /* 7 cycles per 4 instructions: floor(7 n / 4) */
    reads("the rate 7 to 4", b, 0, CNT, 0, 0);
    reads("the rate 7 to 4", b, 1, CNT, 0, 1);
    reads("the rate 7 to 4", b, 3, CNT, 0, 5);
    reads("the rate 7 to 4", b, 3, UP, 0, 5);
    reads("the rate 7 to 4", b, 4, CNT, 0, 7);
    reads("the rate 7 to 4", b, 4, UP, 0, 7);
    reads("time backwards at a rate", b, 3, CNT, BENCH_BOARD_TIME, 0);
    /* a 0 on either side is refused, and the rate stays */
    if (bench_board_rate(b, 0, 4) != BENCH_BOARD_RATE || bench_board_rate(b, 7, 0) != BENCH_BOARD_RATE ||
        bench_board_rate(b, 0, 0) != BENCH_BOARD_RATE) {
        printf("a rate of 0: not refused\n");
        failures++;
    }
    reads("after a refused rate", b, 8, CNT, 0, 14);
    /* a machine's reset keeps the rate */
    bench_board_reset(b);
    if (bench_board_write(b, CTRL, 0, 1)) failures++;
    reads("the rate after bench_board_reset", b, 4, CNT, 0, 7);
    /* a write's instant takes the rate too: a start at the count 4 is at the cycle 7, so the count 8, the cycle 14,
     * shows 7 */
    bench_board_reset(b);
    if (bench_board_write(b, CTRL, 4, 1)) failures++;
    reads("a write at a rate", b, 8, CNT, 0, 7);
    /* floor((2^64 - 1) x 7 / 4) passes 64 bits: held at 2^64 - 1, where a count of one tick per 2^32 cycles shows
     * 0xFFFF_FFFF, its update one cycle later. The product's low 64 bits would show another count. */
    bench_board_reset(b);
    if (bench_board_write(b, PSC, 0, 0xFFFFFFFFu) || bench_board_write(b, CTRL, 0, 1)) failures++;
    reads("a count past 64 bits", b, UINT64_MAX, CNT, 0, 0xFFFFFFFFu);
    reads("a count past 64 bits", b, UINT64_MAX, SR, 0, 0);
    reads("a count past 64 bits", b, UINT64_MAX, UP, 0, 0xFFFFFFFFu);
    free(b);
    return verdict();
}
