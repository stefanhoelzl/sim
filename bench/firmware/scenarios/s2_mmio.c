/* S2 MMIO-heavy: GPIO set/clear/output writes, UART status polling and read-modify-write of a control register.
 * One iteration = 9 MMIO accesses (5 writes, 4 reads). Built twice: S2_CONST (addresses are compile-time
 * constants, PLAT_* macros) and S2_PTR (HAL style: addresses loaded from a register-set struct reached through
 * a volatile pointer, so the compiler cannot fold them). */
#include "bench.h"

#ifndef S2_ITERS
#define S2_ITERS 1000000u
#endif

/* The checksum of the two status reads of an iteration (s1 before, s2 after the control-register RMW). Every read
 * value and the iteration index change the result, for a constant status as well: a plain `acc += s; acc ^= s`
 * is 0 for every constant s. legacy/tools/bench/bench.py `s2_acc` is the reference implementation of this recurrence. */
static inline uint32_t s2_mix1(uint32_t acc, uint32_t s1, uint32_t i) {
    uint32_t x = acc + s1 + i;
    return (x << 5) | (x >> 27);
}
static inline uint32_t s2_mix2(uint32_t acc, uint32_t s2) { return acc ^ s2; }

#if defined(S2_CONST)
#define VARIANT "S2-const"
static uint32_t __attribute__((noinline)) run(uint32_t n) {
    uint32_t acc = 0;
    for (uint32_t i = 0; i < n; i++) {
        *PLAT_GPIO_SET = PLAT_GPIO_SET_VAL;
        *PLAT_GPIO_CLR = PLAT_GPIO_CLR_VAL;
        *PLAT_GPIO_OUT = i & PLAT_GPIO_OUT_MASK;
        acc = s2_mix1(acc, *PLAT_UART_STATUS, i);
        *PLAT_UART_CTRL |= PLAT_CTRL_BIT;
        *PLAT_UART_CTRL &= ~PLAT_CTRL_BIT;
        acc = s2_mix2(acc, *PLAT_UART_STATUS);
    }
    return acc;
}
#elif defined(S2_PTR)
#define VARIANT "S2-ptr"
static const struct plat_mmio *volatile regs_ptr = &plat_mmio;
static uint32_t __attribute__((noinline)) run(uint32_t n) {
    const struct plat_mmio *r = regs_ptr;
    uint32_t acc = 0;
    for (uint32_t i = 0; i < n; i++) {
        *r->gpio_set = r->gpio_set_val;
        *r->gpio_clr = r->gpio_clr_val;
        *r->gpio_out = i & r->gpio_out_mask;
        acc = s2_mix1(acc, *r->uart_status, i);
        *r->uart_ctrl |= r->ctrl_bit;
        *r->uart_ctrl &= ~r->ctrl_bit;
        acc = s2_mix2(acc, *r->uart_status);
    }
    return acc;
}
#else
#error "define S2_CONST or S2_PTR"
#endif

int main(void) {
    plat_init();
    uint32_t acc = run(S2_ITERS);
    bench_printf("BENCH scenario=%s target=%s iters=%u mmio=%u acc=0x%08x\n", VARIANT, PLAT_NAME,
                 (unsigned)S2_ITERS, (unsigned)(S2_ITERS * 9u), (unsigned)acc);
    return 0;
}
