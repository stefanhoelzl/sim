/* plainregs (specs/architecture/benchmarks.md, "The test firmware of the u585p map"): word accesses to the registers of
 * the u585p map's 101 peripherals (sim-model-bench tests/benchmarks/u585p.rs: registers 1-2, 4-5, 7-8 of each plain
 * bytes of its view, 0, 3, 6, 9-11 callbacks), one peripheral after another in address order, ROUNDS rounds in the
 * window after one round outside it, and one line `sum %u` over the loads. WRITES: six stores per peripheral, else six
 * loads. CALLBACK: the callback registers, else the plain ones. RAM: the same code on 101 blocks of 12 words in SRAM in
 * place of the peripherals, the loop's measured baseline, not a test firmware. The bases are a table in SRAM, so the
 * loop's own loads are a memory's. The test firmware: plainregs-reads, -writes, -callback-reads, -callback-writes. */
#include <stdint.h>

#include "bench.h"

#define N 101u
#ifndef ROUNDS
#define ROUNDS 100u
#endif

static uint32_t bases[N] __attribute__((section(".data"))) = {
    0x40000000u, 0x40000400u, 0x40000800u, 0x40000C00u, 0x40001000u, 0x40001400u, 0x40002C00u,
    0x40003000u, 0x40003800u, 0x40004400u, 0x40004800u, 0x40004C00u, 0x40005000u, 0x40005400u,
    0x40005800u, 0x40006000u, 0x40008400u, 0x40009400u, 0x4000A400u, 0x4000AC00u, 0x4000DC00u,
    0x40012C00u, 0x40013000u, 0x40013400u, 0x40013800u, 0x40014000u, 0x40014400u, 0x40014800u,
    0x40015400u, 0x40015800u, 0x40020000u, 0x40021000u, 0x40021400u, 0x40022000u, 0x40023000u,
    0x40024000u, 0x40025000u, 0x40026000u, 0x4002B000u, 0x40030400u, 0x40031400u, 0x40032400u,
    0x40032800u, 0x40032C00u, 0x40033000u, 0x40033400u, 0x40036400u, 0x42020000u, 0x42020400u,
    0x42020800u, 0x42020C00u, 0x42021000u, 0x42021400u, 0x42021800u, 0x42021C00u, 0x42022000u,
    0x42028000u, 0x42028300u, 0x4202C000u, 0x4202C400u, 0x42040000u, 0x420C0000u, 0x420C0400u,
    0x420C0800u, 0x420C0C00u, 0x420C2000u, 0x420C4000u, 0x420C5000u, 0x420C5400u, 0x420C8000u,
    0x420C8400u, 0x420C8800u, 0x420C8C00u, 0x420CF000u, 0x420CF400u, 0x420D0400u, 0x420D1400u,
    0x420D2400u, 0x46000400u, 0x46002000u, 0x46002400u, 0x46002800u, 0x46004400u, 0x46004800u,
    0x46004C00u, 0x46005000u, 0x46005400u, 0x46007400u, 0x46007800u, 0x46007C00u, 0x46020000u,
    0x46020800u, 0x46020C00u, 0x46021000u, 0x46021800u, 0x46022000u, 0x46023000u, 0x46023400u,
    0x46023800u, 0x46024000u, 0x46025000u,
};

#ifdef CALLBACK
#define R0 0
#define R1 3
#define R2 6
#define R3 9
#define R4 10
#define R5 11
#else
#define R0 1
#define R1 2
#define R2 4
#define R3 5
#define R4 7
#define R5 8
#endif

#ifdef RAM
static uint32_t blocks[N * 12u];
#endif

/* One round over every peripheral: six stores or six loads each; the loads' sum. */
static __attribute__((noinline)) uint32_t round_of(uint32_t r) {
    uint32_t sum = 0u;
    (void)r;
    for (uint32_t k = 0u; k < N; k++) {
        volatile uint32_t *p = (volatile uint32_t *)bases[k];
#ifdef WRITES
        p[R0] = r;
        p[R1] = k;
        p[R2] = r + k;
        p[R3] = r ^ k;
        p[R4] = r - k;
        p[R5] = k + 1u;
#else
        sum += p[R0] + p[R1] + p[R2] + p[R3] + p[R4] + p[R5];
#endif
    }
    return sum;
}

int main(void) {
#ifdef RAM
    for (uint32_t k = 0u; k < N; k++) bases[k] = (uint32_t)&blocks[12u * k];
#endif
    uint32_t sum = round_of(0u);
    bench_start_trigger();
    for (uint32_t r = 1u; r <= ROUNDS; r++) sum += round_of(r);
    bench_stop_trigger();
    bench_printf("sum %u\n", (unsigned)sum);
    return 0;
}
