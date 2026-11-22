/* GPDMA1 transfers the core observes while they run, for the deferred writers (tests/deferred_writers.rs): the
 * results depend on the instant of every beat the core sees, so the runs with and without deferred beats must
 * print the same. One source, one case per image (gen_deferral.py: -DCASE_<name>); built like the other board
 * firmware (gen.py) with the benchmark's startup, output and u585 platform layer; plat_init selects 160 MHz.
 *
 * CASE_READ: channels 0 (words), 2 (half-words to words, HTIE) and 12 (bytes) copy at once, three rounds, while the
 * core reads their destinations, writes source words ahead of channel 0's copy and reads the channels' BR1, DAR
 * (channel 2's destination address, which DINC moves at each beat) and SR.
 * CASE_CODE: channel 0 copies 256 functions `movs r0, #k; bx lr` from flash into RAM that holds
 * `movs r0, #0xFF; bx lr` while the core calls them, 37 functions apart (ahead of the copy and behind it); with
 * CALL_FIRST the first one runs once before the copy starts (its page then holds translated code). */
#include "bench.h"

#define CH_SR 0x10u
#define CR_EN (1u << 0)
#define CR_TCIE (1u << 8)
#define CR_HTIE (1u << 9)
#define CR_PRIO(p) ((uint32_t)(p) << 22)
#define FCR_ALL 0x7F00u
#define SR_TCF (1u << 8)
#define SWREQ (1u << 9)
#define TR1(sdw, ddw) ((1u << 19) | ((uint32_t)(ddw) << 16) | (1u << 3) | (uint32_t)(sdw)) /* DINC, SINC */

static volatile uint32_t completed, halves;

/* Starts channel `x`: `bytes` bytes from `src` to `dst` with TR1 `tr1`, software request, `cr` (+ TCIE, EN). */
static void start(unsigned x, uint32_t tr1, const void *src, void *dst, uint32_t bytes, uint32_t cr) {
    uint32_t ch = GPDMA_CH(x);
    *REG(ch + CH_TR1) = tr1;
    *REG(ch + CH_TR2) = SWREQ;
    *REG(ch + CH_BR1) = bytes;
    *REG(ch + CH_SAR) = (uint32_t)(uintptr_t)src;
    *REG(ch + CH_DAR) = (uint32_t)(uintptr_t)dst;
    *REG(ch + CH_LLR) = 0u;
    *REG(ch + CH_CR) = cr | CR_TCIE | CR_EN;
}

/* Clears channel `x`'s flags; counts its completion (TCF) or else its half transfer. */
static void done(unsigned x) {
    uint32_t ch = GPDMA_CH(x);
    if (*REG(ch + CH_SR) & SR_TCF) completed++;
    else halves++;
    *REG(ch + CH_FCR) = FCR_ALL;
}

void IRQ29_Handler(void) { done(0); }
void IRQ31_Handler(void) { done(2); }
void IRQ84_Handler(void) { done(12); }

static inline uint32_t rotl(uint32_t v, unsigned n) { return v << n | v >> (32u - n); }

#if defined(CASE_READ)
#define WORDS 256u
#define HALVES 128u
#define BYTES 200u

static uint32_t src0[WORDS], dst0[WORDS], dst2[HALVES];
static uint16_t src2[HALVES];
static uint8_t src12[BYTES], dst12[BYTES];

int main(void) {
    plat_init();
    for (uint32_t i = 0; i < WORDS; i++) src0[i] = i * 0x9E3779B9u;
    for (uint32_t i = 0; i < HALVES; i++) src2[i] = (uint16_t)(0x8000u + 3u * i);
    for (uint32_t i = 0; i < BYTES; i++) src12[i] = (uint8_t)(7u * i);
    bench_irq_enable(29u);
    bench_irq_enable(31u);
    bench_irq_enable(84u);
    uint32_t acc = 0, n = 0;
    for (uint32_t round = 0; round < 3; round++) {
        start(0, TR1(2u, 2u), src0, dst0, 4u * WORDS, CR_PRIO(0));
        start(2, TR1(1u, 2u), src2, dst2, 2u * HALVES, CR_PRIO(1) | CR_HTIE);
        start(12, TR1(0u, 0u), src12, dst12, BYTES, CR_PRIO(2));
        while (completed < 3u * (round + 1u)) {
            uint32_t k = n % WORDS;
            acc = rotl(acc, 5) ^ dst0[k] ^ dst2[k % HALVES] << 1 ^ dst12[k % BYTES];
            if (n % 5u == 0) src0[(k + 3u) % WORDS] = n;
            if (n % 11u == 0)
                acc += *REG(GPDMA_CH(0) + CH_BR1) + *REG(GPDMA_CH(2) + CH_SR) + *REG(GPDMA_CH(12) + CH_BR1) +
                       *REG(GPDMA_CH(2) + CH_DAR);
            n++;
        }
    }
    uint32_t sum = 0;
    for (uint32_t i = 0; i < WORDS; i++) sum = rotl(sum, 3) ^ dst0[i] ^ dst2[i % HALVES] ^ dst12[i % BYTES];
    bench_printf("deferral-read acc=%08x loops=%u halves=%u sum=%08x\n", (unsigned)acc, (unsigned)n, (unsigned)halves,
                 (unsigned)sum);
    return 0;
}

#elif defined(CASE_CODE)
#define FUNCS 256u
#define F4(k) 0x47702000u | (k), 0x47702000u | ((k) + 1u), 0x47702000u | ((k) + 2u), 0x47702000u | ((k) + 3u)
#define F16(k) F4(k), F4((k) + 4u), F4((k) + 8u), F4((k) + 12u)
#define F64(k) F16(k), F16((k) + 16u), F16((k) + 32u), F16((k) + 48u)

static const uint32_t funcs[FUNCS] = {F64(0u), F64(64u), F64(128u), F64(192u)};
static uint32_t code[FUNCS] __attribute__((aligned(4096)));

static uint32_t call(uint32_t k) { return ((uint32_t (*)(void))((uintptr_t)&code[k] | 1u))(); }

int main(void) {
    plat_init();
    for (uint32_t i = 0; i < FUNCS; i++) code[i] = 0x477020FFu;
    __asm volatile("dsb\n isb" ::: "memory");
#if defined(CALL_FIRST)
    (void)call(0);
#endif
    bench_irq_enable(29u);
    start(0, TR1(2u, 2u), funcs, code, 4u * FUNCS, CR_PRIO(0));
    uint32_t old = 0, copied = 0, acc = 0, n = 0;
    while (completed < 1u) {
        uint32_t r = call(n * 37u % FUNCS);
        if (r == 0xFFu) old++;
        else {
            copied++;
            acc = acc * 31u + r;
        }
        n++;
    }
    bench_printf("deferral-code old=%u copied=%u acc=%08x\n", (unsigned)old, (unsigned)copied, (unsigned)acc);
    return 0;
}

#else
#error "no case"
#endif
