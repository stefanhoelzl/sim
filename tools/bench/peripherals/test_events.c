/* The rule of struct peripheral (bench_board_internal.h) by which the board keeps its next event across a read, and
 * across a write to a peripheral without `next`: seeded reads and writes over every slot of the window, those of a
 * later peripheral too, while the timers and the converter run. tools/bench/test_peripherals.py builds the board with
 * BENCH_BOARD_CHECK, which aborts at an access that breaks the rule. */
#include "test_cases.h"

#ifndef BENCH_BOARD_CHECK
#error "build it with BENCH_BOARD_CHECK"
#endif

static uint64_t rng = 0x9E3779B97F4A7C15ull;
static uint32_t below(uint32_t n) {
    rng ^= rng >> 12, rng ^= rng << 25, rng ^= rng >> 27;
    return (uint32_t)((rng * 2685821657736338717ull >> 32) % n);
}

int main(void) {
    struct bench_board *b = bench_board_create();
    if (!b) return 1;
    uint64_t wraps = 0, codes = 0;
    for (int episode = 0; episode < 400; episode++) {
        bench_board_reset(b);
        uint64_t now = 0;
        for (uint32_t n = 0; n < 4; n++) { /* TIMn on any source, its period short */
            bench_board_write(b, TIM0 + (n << 12) + 0x08, now, 5 + below(300));
            bench_board_write(b, TIM0 + (n << 12), now, 1u | below(4) << 1);
        }
        bench_board_write(b, ADC, now, 5); /* the converter back to back */
        for (int k = 0; k < 500; k++) {
            uint32_t offset = below(32) << 12 | 4u * below(32), value = below(2) ? below(300) : below(0xFFFFFFFFu), v;
            int control = offset == ADC || offset == TIM0 || offset == TIM1 || offset == TIM2 || offset == TIM3;
            now += below(200);
            if (control || below(3) == 0) /* the running ones' CTRL stays, so that events keep coming */
                bench_board_read(b, offset, now, &v);
            else
                bench_board_write(b, offset, now, value);
        }
        for (int n = 0; n < 4; n++) wraps += bench_board_events(b, BENCH_BOARD_WRAP(n));
        codes += bench_board_events(b, BENCH_BOARD_CODE);
    }
    if (wraps < 100000 || codes < 1000) {
        printf("%llu wraps and %llu codes, too few events pending at a write\n", (unsigned long long)wraps,
               (unsigned long long)codes);
        failures++;
    }
    free(b);
    return verdict();
}
