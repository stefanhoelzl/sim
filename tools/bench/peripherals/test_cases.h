/* The harness of the bench board's C tests (specs/architecture/bench-board.md, "Tests"): each test_<name>.c includes it
 * and runs its cases, each from reset at a rate of 1 to 1, against bench_board_create, _read, _write, and _events. A
 * wrong rule in the C model would pass both competitors alike, since QEMU and Renode both call it.
 *
 * The offsets are the docs', from the window's base, written here and in the tests and taken neither from the model nor
 * from the firmware's header. Each access is {kind, instant, offset, value, checked, expected}: `R` reads and, where
 * checked, expects the value; `W` writes; `X` reads and `Y` writes an offset in an empty slot or not a word's, which
 * must return BENCH_BOARD_UNMAPPED; `T` reads at an instant before the previous access's, which must return
 * BENCH_BOARD_TIME. No case reads a halfword: bench_board_read has no width, and each host refuses a narrower access. A
 * test prints one line per wrong access and exits 1 when any was wrong. */
#ifndef TEST_CASES_H
#define TEST_CASES_H

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#include "bench_board.h"

/* The slots' offsets from the window's base. */
enum {
    FLAG = 0x0000, CTR = 0x1000, FIFO = 0x2000, PORT = 0x3000, PORT2 = 0x4000,
    TIM0 = 0x5000, TIM1 = 0x6000, TIM2 = 0x7000, TIM3 = 0x8000, ADC = 0x9000, CLK = 0xA000,
};

struct access {
    char kind;
    uint64_t at;
    uint32_t offset, value;
    int checked;
    uint32_t expected;
};

#define W(t, off, v) {'W', (t), (off), (v), 0, 0}
#define R(t, off) {'R', (t), (off), 0, 0, 0}
#define RE(t, off, want) {'R', (t), (off), 0, 1, (want)}
#define X(t, off) {'X', (t), (off), 0, 0, 0}
#define Y(t, off, v) {'Y', (t), (off), (v), 0, 0}
#define T(t, off) {'T', (t), (off), 0, 0, 0}
#define END {0, 0, 0, 0, 0, 0}
#define CASE(...) (const struct access[]){__VA_ARGS__, END}

static int failures;

/* Runs the accesses A on a new board; returns the board for its events, or NULL. The caller frees it. */
static inline struct bench_board *run(const char *name, const struct access *a) {
    struct bench_board *b = bench_board_create();
    if (!b) {
        printf("%s: no board\n", name);
        failures++;
        return NULL;
    }
    for (int k = 0; a[k].kind; k++) {
        uint32_t got = 0xDEADBEEFu;
        int read = a[k].kind == 'R' || a[k].kind == 'X' || a[k].kind == 'T';
        int r = read ? bench_board_read(b, a[k].offset, a[k].at, &got)
                     : bench_board_write(b, a[k].offset, a[k].at, a[k].value);
        int want = a[k].kind == 'X' || a[k].kind == 'Y' ? BENCH_BOARD_UNMAPPED
                                                        : a[k].kind == 'T' ? BENCH_BOARD_TIME : 0;
        if (r != want) {
            printf("%s: access %d at +0x%04x @%llu returned %d, not %d\n", name, k + 1, (unsigned)a[k].offset,
                   (unsigned long long)a[k].at, r, want);
            failures++;
        } else if (r == 0 && a[k].checked && got != a[k].expected) {
            printf("%s: access %d reads +0x%04x @%llu as 0x%08x, not 0x%08x\n", name, k + 1, (unsigned)a[k].offset,
                   (unsigned long long)a[k].at, (unsigned)got, (unsigned)a[k].expected);
            failures++;
        } else if (r != 0 && got != 0xDEADBEEFu) {
            printf("%s: access %d wrote the value of a refused read\n", name, k + 1);
            failures++;
        }
    }
    return b;
}

/* Runs the accesses A on a new board. */
static inline void check(const char *name, const struct access *a) { free(run(name, a)); }

/* The board B counted WANT events of KIND, called WHAT. */
static inline void counted(const char *name, const struct bench_board *b, const char *what, int kind, uint64_t want) {
    if (!b) return;
    uint64_t got = bench_board_events(b, kind);
    if (got != want) {
        printf("%s: %llu events of %s, not %llu\n", name, (unsigned long long)got, what, (unsigned long long)want);
        failures++;
    }
}

/* A test's exit code, after its count of wrong accesses. */
static inline int verdict(void) {
    if (failures) printf("%d wrong accesses\n", failures);
    return failures ? 1 : 0;
}

#endif
