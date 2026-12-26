/* The differential run of feature 3c (specs/planned/dma/bench-board-one.md, "How each claim is shown"): the C models of
 * 0f777c49b, bp_* and sp_*, beside the one board, bench_board_*, over the same seeded accesses. run.py builds it with
 * both and runs it.
 *
 *   differential check <accesses> <cycles> <instructions>   compares each access's return code and value and, after it,
 *                                                           every event count; exit 1 at the first difference
 *   differential time <accesses> <cycles> <instructions>    the ns per access of both on four recorded streams
 *
 * The old models are two, each with a previous access of its own. After each access to one the driver reads a register
 * without effect of the other at the same instant, so that both have the board's previous access: the old models' own
 * answers then decide what is refused as earlier. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "bench_board.h"
#include "bench_peripherals.h"
#include "sig_peripherals.h"

#define SIG 0x5000u
#define IDLE_BP 0x3000u         /* BenchPort.OUT */
#define IDLE_SP 0x500Cu         /* CLK.ENR, from SP_BASE */

struct access {
    uint64_t at;
    uint32_t offset, value;
    int write;
};

struct old {
    struct bp *bp;
    struct sp *sp;
};

static uint64_t rng;
static uint64_t draw(void) {
    rng ^= rng >> 12, rng ^= rng << 25, rng ^= rng >> 27;
    return rng * 2685821657736338717ull;
}
static uint32_t below(uint32_t n) { return (uint32_t)(draw() % n); }

/* What an adapter of 0f777c49b did for an access (qemu-bench-peripherals.c, BenchPeripherals.cs). */
static int old_access(struct old *o, const struct access *a, uint32_t *value) {
    if (a->offset >= SIG)
        return a->write ? sp_write(o->sp, a->offset - SIG, a->at, a->value)
                        : sp_read(o->sp, a->offset - SIG, a->at, value);
    uint64_t t = sp_cycle(o->sp, a->at);
    return a->write ? bp_write(o->bp, a->offset, t, a->value) : bp_read(o->bp, a->offset, t, value);
}

static int new_access(struct bench_board *b, const struct access *a, uint32_t *value) {
    return a->write ? bench_board_write(b, a->offset, a->at, a->value) : bench_board_read(b, a->offset, a->at, value);
}

/* A value that the register at REG of SLOT is written with: small counts, so that events happen, and any bits now and
 * then. */
static uint32_t any_value(uint32_t slot, uint32_t reg) {
    if (below(40) == 0) return (uint32_t)draw();
    if (slot == 0) return reg == 0x08 ? below(400) : below(0x10000);
    if (slot == 1) return below(60);
    if (slot == 2) return below(3) ? 0x10u | below(16) : below(32);
    if (slot < 5) return (uint32_t)draw();
    if (slot < 9) {
        if (reg == 0x00) return below(4) ? 1u | below(0x40) : below(0x40);
        if (reg == 0x04) return below(4);
        if (reg == 0x24) return below(5);
        return below(below(4) ? 300 : 6000);
    }
    if (slot == 9) return reg == 0x14 ? below(3500000) : below(4) ? 1u | below(16) : below(16);
    if (reg == 0x0C) return below(4) ? 0xFu : below(16);
    return below(4);
}

/* The start of an episode of EPISODE accesses, the K-th since a reset: every other one sets up events that meet at one
 * instant, which random values miss, and reads for a while before the random writes begin. TIM0's update every 3 721
 * cycles triggers the converter as its conversion ends; or TIM1 captures TIM0's edges and updates with it. */
enum { EPISODE = 2000, QUIET = 300 };
static int scripted(long episode, long k, struct access *a) {
    static const struct access MEET[2][6] = {
        {{0, 0x9000, 3, 1}, {0, 0x5008, 3720, 1}, {0, 0x6008, 3720, 1}, {0, 0x6000, 9, 1}, {0, 0x5000, 1, 1}, {0}},
        {{0, 0x5008, 99, 1}, {0, 0x6008, 99, 1}, {0, 0x7008, 99, 1}, {0, 0x7000, 0x21, 1}, {0, 0x6000, 0x21, 1},
         {0, 0x5000, 0x11, 1}}};
    if (episode % 2 || k >= 6) return 0;
    *a = MEET[episode / 2 % 2][k];
    return 1;
}

/* The next access: now and then refused, by its offset or by an instant before the last one's. */
static struct access any_access(uint64_t *now) {
    static const uint32_t WORDS[] = {5, 5, 5, 8, 8, 32, 32, 32, 32, 6, 4};
    struct access a = {.write = below(5) < 2};
    switch (below(10)) {
    case 0: case 1: break;
    case 2: case 3: case 4: *now += below(4); break;
    case 5: case 6: *now += below(64); break;
    case 7: case 8: *now += below(1000); break;
    default: *now += below(20) ? below(20000) : below(3000000); break;
    }
    a.at = *now;
    if (below(50) == 0) a.at -= below(300) % (a.at + 1);
    uint32_t slot = below(11), reg = 4u * (below(30) ? below(WORDS[slot]) : below(1024));
    a.offset = slot << 12 | reg;
    a.value = any_value(slot, reg);
    switch (below(60)) {
    case 0: a.offset = 0xB000u + 4u * below(0x5400); break; /* an empty slot */
    case 1: a.offset |= 1u + below(3); break;               /* not a word's */
    case 2: a.offset = (uint32_t)draw(); break;             /* past the window, mostly */
    default: break;
    }
    return a;
}

static struct old old_new(uint64_t cycles, uint64_t instructions) {
    struct old o = {bp_create(), sp_create()};
    if (!o.bp || !o.sp || sp_rate(o.sp, cycles, instructions)) exit(2);
    return o;
}

static struct bench_board *board_new(uint64_t cycles, uint64_t instructions) {
    struct bench_board *b = bench_board_create();
    if (!b || bench_board_rate(b, cycles, instructions)) exit(2);
    return b;
}

static int check(long accesses, uint64_t cycles, uint64_t instructions) {
    struct old o = old_new(cycles, instructions);
    struct bench_board *b = board_new(cycles, instructions);
    long refused[3] = {0}, reads = 0, slots[32] = {0};
    uint64_t events = 0, now = 0, kinds[BENCH_BOARD_KINDS] = {0};
    rng = 0x9E3779B97F4A7C15ull ^ cycles * 31 ^ instructions;
    for (long k = 0; k < accesses; k++) {
        if (k && k % EPISODE == 0) { /* a machine's reset, counts and all */
            for (int n = 0; n < BENCH_BOARD_KINDS; n++) kinds[n] += bench_board_events(b, n);
            bp_reset(o.bp), sp_reset(o.sp), bench_board_reset(b);
            now = 0;
        }
        struct access a, first;
        if (scripted(k / EPISODE, k % EPISODE, &first)) {
            a = first;
        } else {
            a = any_access(&now);
            if (!(k / EPISODE % 2) && k % EPISODE < QUIET) a.write = 0;
        }
        uint32_t was = 0xDEADBEEFu, is = 0xDEADBEEFu, idle;
        int r = old_access(&o, &a, &was), s = new_access(b, &a, &is);
        if (r != s || was != is) {
            printf("access %ld, %s +0x%x at %llu: %d 0x%x before, %d 0x%x on the board\n", k, a.write ? "W" : "R",
                   a.offset, (unsigned long long)a.at, r, was, s, is);
            return 1;
        }
        refused[r]++;
        if (!r) {
            reads += !a.write;
            slots[a.offset >> 12]++;
            if (a.offset >= SIG ? bp_read(o.bp, IDLE_BP, sp_cycle(o.sp, a.at), &idle)
                                : sp_read(o.sp, IDLE_SP, a.at, &idle)) {
                printf("access %ld: the mirrored read is refused\n", k);
                return 1;
            }
        }
        for (int n = -1; n <= SP_KINDS; n++)
            if (sp_events(o.sp, n) != bench_board_events(b, n)) {
                printf("access %ld: kind %d counts %llu before, %llu on the board\n", k, n,
                       (unsigned long long)sp_events(o.sp, n), (unsigned long long)bench_board_events(b, n));
                return 1;
            }
    }
    for (int n = 0; n < BENCH_BOARD_KINDS; n++) events += kinds[n] += bench_board_events(b, n);
    printf("%llu/%llu: %ld accesses alike, %ld accepted (%ld reads), %ld unmapped, %ld earlier; %llu events:",
           (unsigned long long)cycles, (unsigned long long)instructions, accesses, refused[0], reads, refused[1],
           refused[2], (unsigned long long)events);
    for (int n = 0; n < BENCH_BOARD_KINDS; n++) printf(" %llu", (unsigned long long)kinds[n]);
    printf("; per slot:");
    for (int n = 0; n < 11; n++) printf(" %ld", slots[n]);
    printf("\n");
    return 0;
}

static double ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return 1e9 * (double)t.tv_sec + (double)t.tv_nsec;
}

/* The best of 15 passes of the stream A of N accesses through the old models and the board, in turn. */
static void timed(const char *name, const struct access *a, long n, uint64_t cycles, uint64_t instructions) {
    double best[2] = {1e30, 1e30};
    uint32_t sum = 0, v = 0;
    for (int pass = 0; pass < 15; pass++) {
        struct old o = old_new(cycles, instructions);
        struct bench_board *b = board_new(cycles, instructions);
        double t0 = ns();
        for (long k = 0; k < n; k++) old_access(&o, &a[k], &v), sum += v;
        double t1 = ns();
        for (long k = 0; k < n; k++) new_access(b, &a[k], &v), sum -= v;
        double t2 = ns();
        if (t1 - t0 < best[0]) best[0] = t1 - t0;
        if (t2 - t1 < best[1]) best[1] = t2 - t1;
        free(o.bp), free(o.sp), free(b);
    }
    printf("%s: %.2f ns per access before, %.2f on the board (sum %u)\n", name, best[0] / (double)n,
           best[1] / (double)n, sum);
}

/* The accesses of membench-registers' kinds, no timer running, and those of sigbench's: polls of timers that run. */
static void time_both(long n, uint64_t cycles, uint64_t instructions) {
    struct access *a = calloc((size_t)n, sizeof *a);
    if (!a) exit(2);
    static const struct access MEMBENCH[] = {
        {0, 0x0008, 40, 1}, {0, 0x0004, 0, 1}, {0, 0x000C, 0, 0}, {0, 0x000C, 0, 0}, {0, 0x1008, 0, 0},
        {0, 0x100C, 0, 0},  {0, 0x1010, 0, 0}, {0, 0x200C, 0, 0}, {0, 0x2008, 0, 0}, {0, 0x3004, 0x10001, 1},
        {0, 0x3000, 0x55, 1}, {0, 0x4008, 7, 1}, {0, 0x4000, 0, 0}};
    for (long k = 0; k < n; k++) a[k] = MEMBENCH[k % 13], a[k].at = (uint64_t)k * 5;
    a[0] = (struct access){0, 0x1004, 159, 1}, a[1] = (struct access){0, 0x1000, 1, 1};
    a[2] = (struct access){0, 0x2000, 0x10, 1};
    timed("membench's accesses, of 13 5 writes", a, n, cycles, instructions);
    for (long k = 0; k < n; k++) a[k] = (struct access){(uint64_t)k * 5, 0x3000, 0, 0};
    timed("reads of BenchPort alone", a, n, cycles, instructions);
    for (long k = 0; k < n; k++) a[k] = (struct access){(uint64_t)k * 5, 0x3004, 0x10001, 1};
    timed("writes of BenchPort alone", a, n, cycles, instructions);
    for (long k = 0; k < n; k++) a[k] = (struct access){(uint64_t)k * 5, k % 4 == 3 ? 0x5010u : 0x500Cu, 0, 0};
    a[0] = (struct access){0, 0x5008, 7999, 1}, a[1] = (struct access){0, 0x5000, 1, 1};
    a[2] = (struct access){0, 0x8008, 1599, 1}, a[3] = (struct access){0, 0x8000, 1, 1};
    timed("polls of a timer, two timers running", a, n, cycles, instructions);
    free(a);
}

int main(int argc, char **argv) {
    if (argc != 5) return 2;
    long n = atol(argv[2]);
    uint64_t cycles = strtoull(argv[3], NULL, 10), instructions = strtoull(argv[4], NULL, 10);
    if (!strcmp(argv[1], "check")) return check(n, cycles, instructions);
    time_both(n, cycles, instructions);
    return 0;
}
