/* The checksums of whole arrays (membench_common.h). */
#include "membench_common.h"

uint32_t mb_sum_bytes(uint32_t h, const uint8_t *p, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) h = mb_mix(h, p[i] + (i << 8));
    return h;
}

uint32_t mb_sum_halves(uint32_t h, const uint16_t *p, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) h = mb_mix(h, p[i] + (i << 16));
    return h;
}

uint32_t mb_sum_words(uint32_t h, const uint32_t *p, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) h = mb_mix(h + i, p[i]);
    return h;
}
