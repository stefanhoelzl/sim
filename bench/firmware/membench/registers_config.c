/* R6 `config` (membench-registers): facts F, a peripheral reprogrammed per operation, and `register-config`.
 *
 * The table's items and their code:
 * - bursts of 12-30 writes and field RMWs: `port_setup` writes a six-word program to `CFG0`-`CFG5` (facts F's
 *   reprogramming), then per pin four field RMWs (read, clear the field, set it, write back): the mode (4 bits in
 *   `CFG0`-`CFG1`), the pull (2 bits in `CFG2`), the speed (2 bits in `CFG3`), and the alternate function (4 bits in
 *   `CFG4`-`CFG5`); 1 to 3 pins, so a burst is 14 to 30 accesses;
 * - GPIO set-up indexes a register array by pin: the mode and alternate-function words are `CFG[pin / 8]`;
 * - at a base held in a pointer: `port_setup` is one driver function (not inlined), its base an argument loaded from
 *   `ports`, a RAM array that init fills;
 * - alternating two instances: round r configures `ports[r % 2]`, the two `BenchPort`s.
 * The checksum folds in every value read and every value written back. Verify runs the same sequence again through
 * the same `port_setup` on two register blocks in RAM and compares their words and checksum with the ports'. */
#include "membench.h"
#include "membench_common.h"
#include "bench_regs.h"

#define ROUNDS 8u
#define MAX_PINS 3u

struct pin_cfg {
    uint8_t pin, mode, pull, speed, af;
};

struct setup {
    uint32_t program[6];
    uint32_t pins;
    struct pin_cfg pin[MAX_PINS];
};

#define PROG(r) {MB_HASH(6 * (r)), MB_HASH(6 * (r) + 1), MB_HASH(6 * (r) + 2), MB_HASH(6 * (r) + 3), \
                 MB_HASH(6 * (r) + 4), MB_HASH(6 * (r) + 5)}
static const struct setup setups[ROUNDS] = {
    {PROG(0), 3, {{0, 0x2, 0x1, 0x3, 0x7}, {9, 0x1, 0x0, 0x2, 0xA}, {15, 0xF, 0x2, 0x1, 0x4}}},
    {PROG(1), 2, {{3, 0x4, 0x2, 0x0, 0x1}, {12, 0x8, 0x1, 0x3, 0xE}}},
    {PROG(2), 1, {{6, 0x3, 0x3, 0x2, 0x5}}},
    {PROG(3), 3, {{1, 0x6, 0x0, 0x1, 0x2}, {8, 0x9, 0x2, 0x0, 0xC}, {14, 0x5, 0x1, 0x3, 0x9}}},
    {PROG(4), 2, {{7, 0xA, 0x1, 0x2, 0x3}, {10, 0x2, 0x3, 0x1, 0x8}}},
    {PROG(5), 3, {{2, 0xC, 0x2, 0x3, 0x6}, {5, 0x7, 0x0, 0x0, 0xB}, {11, 0x0, 0x1, 0x2, 0xF}}},
    {PROG(6), 1, {{13, 0xE, 0x3, 0x1, 0x0}}},
    {PROG(7), 2, {{4, 0x1, 0x2, 0x2, 0xD}, {15, 0xB, 0x0, 0x3, 0x4}}},
};

static struct bench_port_regs *ports[2];    /* the instances, a base each */
static struct bench_port_regs ram_ports[2]; /* verify's twins in RAM */

/* One field RMW of the word W at bit SHIFT, WIDTH bits; folds the value read and the value written into *H. */
static inline void field_rmw(volatile uint32_t *w, uint32_t shift, uint32_t width, uint32_t value, uint32_t *h) {
    uint32_t mask = ((1u << width) - 1u) << shift;
    uint32_t r = *w;
    *h = mb_mix(*h, r);
    r = (r & ~mask) | ((value << shift) & mask);
    *w = r;
    *h = mb_mix(*h, r);
}

/* The driver: the program burst, then each pin's four fields. */
static MB_NOINLINE uint32_t port_setup(struct bench_port_regs *p, const struct setup *s) {
    uint32_t h = MB_SEED;
    for (uint32_t i = 0; i < 6u; i++) p->CFG[i] = s->program[i];
    for (uint32_t k = 0; k < s->pins; k++) {
        const struct pin_cfg *c = &s->pin[k];
        uint32_t pin = c->pin;
        field_rmw(&p->CFG[pin >> 3], (pin & 7u) * 4u, 4u, c->mode, &h);
        field_rmw(&p->CFG[2], pin * 2u, 2u, c->pull, &h);
        field_rmw(&p->CFG[3], pin * 2u, 2u, c->speed, &h);
        field_rmw(&p->CFG[4 + (pin >> 3)], (pin & 7u) * 4u, 4u, c->af, &h);
    }
    return h;
}

static uint32_t config_run(struct bench_port_regs *const *targets) {
    uint32_t h = MB_SEED;
    for (uint32_t r = 0; r < ROUNDS; r++) h = mb_mix(h, port_setup(targets[r & 1u], &setups[r]));
    return h;
}

static uint32_t last; /* the last call's checksum */

void registers_config_init(void) {
    ports[0] = BPORT0;
    ports[1] = BPORT1;
}

uint32_t registers_config_call(void) {
    last = config_run(ports);
    return last;
}

int registers_config_verify(void) {
    struct bench_port_regs *twins[2] = {&ram_ports[0], &ram_ports[1]};
    if (config_run(twins) != last) return 0;
    for (uint32_t k = 0; k < 2u; k++)
        for (uint32_t i = 0; i < 6u; i++)
            if (ports[k]->CFG[i] != ram_ports[k].CFG[i]) return 0;
    return 1;
}
