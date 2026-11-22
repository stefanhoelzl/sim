/* The counter firmware of tests/props/image_kinds.rs (the register image's kinds against the image off): TIM2 CNT
 * read in a loop, through a run-time address (the base hoisted into a register) and a constant address (MOVW/MOVT
 * in the block), while the loop changes the counter's form between the reads: PSC with an update event, ARR (wraps
 * at 101..356 counts), a stop and a restart of CEN, a write of CNT, and the full range. Every value read goes into a
 * hash in RAM, so a wrong count shows in `folded`. Built by gen_counter.py. */
#include "bench.h"

#define TIM2_BASE 0x40000000u
#define TIM_CR1 0x00u
#define TIM_EGR 0x14u
#define TIM_CNT 0x24u
#define TIM_PSC 0x28u
#define TIM_ARR 0x2Cu

static volatile uint32_t folded, rounds;

static inline uint32_t cnt_const(void) {
    uint32_t v;
    __asm__ volatile("movw %0, #0x24\n\tmovt %0, #0x4000\n\tldr %0, [%0]" : "=r"(v));
    return v;
}

int main(void) {
    plat_init();
    volatile uint32_t *tim = REG(TIM2_BASE);
    tim[TIM_PSC / 4] = 0u;
    tim[TIM_ARR / 4] = 999u;
    tim[TIM_CR1 / 4] = 1u; /* CEN */
    uint32_t h = 0, i = 0;
    for (;;) {
        for (unsigned k = 0; k < 200u; k++) {
            h = h * 31u + tim[TIM_CNT / 4];
            h = h * 31u + cnt_const();
        }
        switch ((i++) & 7u) {
        case 0: tim[TIM_PSC / 4] = i & 3u; tim[TIM_EGR / 4] = 1u; break;
        case 1: tim[TIM_ARR / 4] = 100u + (i & 255u); break;
        case 2: tim[TIM_CR1 / 4] = 0u; break;
        case 3: tim[TIM_CR1 / 4] = 1u; break;
        case 4: tim[TIM_CNT / 4] = i * 7u; break;
        case 5: tim[TIM_ARR / 4] = 0xFFFFFFFFu; break;
        default: break;
        }
        folded = h;
        rounds = i;
    }
}
