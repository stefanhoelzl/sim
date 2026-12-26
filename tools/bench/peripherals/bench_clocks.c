/* The fixed clocks' ticks as bench cycles (specs/architecture/bench-board.md, "Time and clocks"). */
#include "bench_board_internal.h"

uint64_t bench_board_ratio_time(int clock, uint64_t k) {
    uint64_t kq = mul_sat(k, RATIO_Q[clock]);
    return kq == NEVER ? NEVER : (kq + RATIO_P[clock] - 1) / RATIO_P[clock];
}
