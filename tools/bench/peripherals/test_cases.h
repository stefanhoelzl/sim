/* The harness of the bench board's C tests (specs/architecture/bench-board.md, "Tests"): each test_<name>.c includes it
 * and runs its cases, each from reset at a rate of 1 to 1, against bench_board_create, _read, _write, and _events. A
 * wrong rule in the C model would pass both competitors alike, since QEMU and Renode both call it.
 *
 * The offsets are the docs', from the window's base, written here and in the tests and taken neither from the model nor
 * from the firmware's header. Each access is {kind, instant, offset, value, checked, expected}: `R` reads and, where
 * checked, expects the value; `W` writes; `X` reads and `Y` writes an offset in an empty slot, not a word's, or of
 * a register that the C model leaves out, which must return BENCH_BOARD_UNMAPPED; `T` reads at an instant before the previous access's, which must return
 * BENCH_BOARD_TIME. No case reads a halfword of the window: bench_board_read has no width, and each host refuses a
 * narrower access.
 *
 * The machine's bus is `ram`, 64 KB at 0, all 0 at a case's start. It refuses each write from REFUSED on, 4 KB, by its
 * state: test_reach routes the range all the same. The 4 KB from READ_ONLY on have no route for a write. `M` and `H`
 * bring the board to the instant and expect the word or the halfword at an address of it, `S` stores a word there, as
 * the core does, and `L` expects the lines.
 *
 * A test prints one line per wrong access and exits 1 when any was wrong. */
#ifndef TEST_CASES_H
#define TEST_CASES_H

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "bench_board.h"

/* The slots' offsets from the window's base. */
enum {
    FLAG = 0x0000, CTR = 0x1000, FIFO = 0x2000, PORT = 0x3000, PORT2 = 0x4000,
    TIM0 = 0x5000, TIM1 = 0x6000, TIM2 = 0x7000, TIM3 = 0x8000, ADC = 0x9000, CLK = 0xA000,
    DMA = 0xB000, FIFO2 = 0xC000, CTR2 = 0xD000, CTR3 = 0xE000,
    UART0 = 0xF000, UART1 = 0x10000, PORTA = 0x11000,
};
#define AT(offset) (BENCH_BOARD_BASE + (offset)) /* a register's address, as a master writes it */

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
#define M(t, address, want) {'M', (t), (address), 0, 1, (want)}
#define H(t, address, want) {'H', (t), (address), 0, 1, (want)}
#define S(t, address, v) {'S', (t), (address), (v), 0, 0}
#define L(t, want) {'L', (t), 0, 0, 1, (want)}
#define END {0, 0, 0, 0, 0, 0}
#define CASE(...) (const struct access[]){__VA_ARGS__, END}

static int failures;

enum { RAM_SIZE = 0x10000, READ_ONLY = 0xC000, READ_ONLY_END = 0xD000, REFUSED = 0xE000, REFUSED_END = 0xF000 };
static uint8_t ram[RAM_SIZE];

static inline int test_bus(void *host, uint32_t address, void *data, uint32_t size, int write) {
    uint8_t *memory = host;
    if (address >= RAM_SIZE || size > RAM_SIZE - address) return 1;
    if (write && address < REFUSED_END && address + size > REFUSED) return 1;
    if (write && address < READ_ONLY_END && address + size > READ_ONLY) return 1;
    if (write) memcpy(memory + address, data, size);
    else memcpy(data, memory + address, size);
    return 0;
}

static inline uint32_t test_reach(void *host, uint32_t address, uint32_t size, int write) {
    (void)host;
    if (address >= RAM_SIZE || (write && address >= READ_ONLY && address < READ_ONLY_END)) return 0;
    uint32_t end = write && address < READ_ONLY ? READ_ONLY : RAM_SIZE;
    return size < end - address ? size : end - address;
}

/* The access A of the machine beside the window, `M`, `H`, `S`, or `L`, on the board B. */
static inline void beside(const char *name, int number, struct bench_board *b, const struct access *a) {
    uint32_t got = 0;
    if (bench_board_advance(b, a->at)) {
        printf("%s: access %d @%llu: no advance\n", name, number, (unsigned long long)a->at);
        failures++;
        return;
    }
    if (a->kind == 'S') {
        memcpy(ram + a->offset, &a->value, 4);
        return;
    }
    if (a->kind == 'L') got = bench_board_lines(b);
    else memcpy(&got, ram + a->offset, a->kind == 'H' ? 2 : 4);
    if (got != a->expected) {
        printf("%s: access %d, %c 0x%04x @%llu, is 0x%08x, not 0x%08x\n", name, number, a->kind, (unsigned)a->offset,
               (unsigned long long)a->at, (unsigned)got, (unsigned)a->expected);
        failures++;
    }
}

/* Runs the accesses A on a new board; returns the board for its events, or NULL. The caller frees it. */
static inline struct bench_board *run(const char *name, const struct access *a) {
    struct bench_board *b = bench_board_create();
    if (!b) {
        printf("%s: no board\n", name);
        failures++;
        return NULL;
    }
    memset(ram, 0, sizeof ram);
    bench_board_connect(b, test_bus, test_reach, ram);
    for (int k = 0; a[k].kind; k++) {
        if (strchr("MHSL", a[k].kind)) {
            beside(name, k + 1, b, &a[k]);
            continue;
        }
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
