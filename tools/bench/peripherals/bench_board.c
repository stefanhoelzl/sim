/* The bench board (bench_board.h): the slots, the instants, and the events' order (specs/architecture/bench-board.md,
 * "The competitors' model"). It alone turns a host's instant into a bench cycle, fires the peripherals' events in time
 * order, and finds the slot of an offset; the peripherals' rules are in their files. */
#include "bench_board_internal.h"

#include <stddef.h>
#include <stdlib.h>
#ifdef BENCH_BOARD_CHECK
#include <stdio.h>
#endif

/* The slots of the window that hold a peripheral, each at its number x SLOT_SIZE from the base; those past them are
 * empty. `state` is the instance in struct bench_board. `order` decides between events at one instant,
 * the lower first: the converter, then TIM0 to TIM3. */
#define SLOT_SIZE 0x1000u
struct slot {
    const struct peripheral *peripheral;
    size_t state;
    int order;
};
#define STATE(member) offsetof(struct bench_board, member)
static const struct slot SLOTS[] = {
    [0] = {.peripheral = &bench_board_flag, .state = STATE(flag)},
    [1] = {.peripheral = &bench_board_counter, .state = STATE(counter)},
    [2] = {.peripheral = &bench_board_fifo, .state = STATE(fifo)},
    [3] = {.peripheral = &bench_board_port, .state = STATE(port[0])},
    [4] = {.peripheral = &bench_board_port, .state = STATE(port[1])},
    [5] = {.peripheral = &bench_board_timer, .state = STATE(timer[0]), .order = 1},
    [6] = {.peripheral = &bench_board_timer, .state = STATE(timer[1]), .order = 2},
    [7] = {.peripheral = &bench_board_timer, .state = STATE(timer[2]), .order = 3},
    [8] = {.peripheral = &bench_board_timer, .state = STATE(timer[3]), .order = 4},
    [9] = {.peripheral = &bench_board_converter, .state = STATE(converter), .order = 0},
    [10] = {.peripheral = &bench_board_clock_block, .state = STATE(clock_block)},
};
enum { SLOT_COUNT = sizeof SLOTS / sizeof SLOTS[0] };

static void *slot_state(struct bench_board *b, int slot) { return (char *)b + SLOTS[slot].state; }

/* ------------------------------------------------------------------------------------------------------ the events */

/* Asks every peripheral its next event: the earliest is kept, at one instant the lowest order's. */
static void find_next(struct bench_board *b) {
    b->next = NEVER;
    b->next_slot = 0;
    for (int slot = 0; slot < SLOT_COUNT; slot++) {
        const struct peripheral *p = SLOTS[slot].peripheral;
        if (!p->next) continue;
        uint64_t at = p->next(b, slot_state(b, slot));
        if (at < b->next || (at == b->next && at != NEVER && SLOTS[slot].order < SLOTS[b->next_slot].order)) {
            b->next = at;
            b->next_slot = slot;
        }
    }
}

/* Fires the kept event and finds the one after it. */
static void fire_next(struct bench_board *b) {
    SLOTS[b->next_slot].peripheral->fire(b, slot_state(b, b->next_slot));
    find_next(b);
}

/* ------------------------------------------------------------------------------------------ the state and the rate */

void bench_board_reset(struct bench_board *b) {
    b->last = 0;
    for (int kind = 0; kind < BENCH_BOARD_KINDS; kind++) b->events[kind] = 0;
    for (int slot = 0; slot < SLOT_COUNT; slot++) SLOTS[slot].peripheral->reset(slot_state(b, slot));
    find_next(b);
}

struct bench_board *bench_board_create(void) {
    struct bench_board *b = malloc(sizeof *b);
    if (!b) return NULL;
    b->rate_cycles = b->rate_instructions = 1;
    bench_board_reset(b);
    return b;
}

int bench_board_rate(struct bench_board *b, uint64_t cycles, uint64_t instructions) {
    if (!cycles || !instructions) return BENCH_BOARD_RATE;
    b->rate_cycles = cycles;
    b->rate_instructions = instructions;
    return 0;
}

uint64_t bench_board_events(const struct bench_board *b, int kind) {
    return kind >= 0 && kind < BENCH_BOARD_KINDS ? b->events[kind] : 0;
}

/* ---------------------------------------------------------------------------------------------------- the accesses */

/* The bench cycle of a host's instant: floor(instant x cycles / instructions), at most 2^64 - 1. */
static uint64_t cycle_of(const struct bench_board *b, uint64_t instant) {
    unsigned __int128 t = (unsigned __int128)instant * b->rate_cycles / b->rate_instructions;
    return t > UINT64_MAX ? UINT64_MAX : (uint64_t)t;
}

/* The access at OFFSET and INSTANT: 0 with its slot and its cycle, every event up to the cycle fired, or why it is
 * refused, nothing changed. */
static int begin(struct bench_board *b, uint32_t offset, uint64_t instant, int *slot, uint64_t *t) {
    uint32_t k = offset / SLOT_SIZE;
    if ((offset & 3u) || k >= SLOT_COUNT) return BENCH_BOARD_UNMAPPED;
    *t = cycle_of(b, instant);
    if (*t < b->last) return BENCH_BOARD_TIME;
    b->last = *t;
    *slot = (int)k;
    while (is_due(b->next, *t)) fire_next(b);
    return 0;
}

/* A read changes no peripheral's next event, so the kept one stays. */
int bench_board_read(struct bench_board *b, uint32_t offset, uint64_t instant, uint32_t *value) {
    int slot, refused;
    uint64_t t;
    if ((refused = begin(b, offset, instant, &slot, &t))) return refused;
    *value = SLOTS[slot].peripheral->read(b, slot_state(b, slot), offset % SLOT_SIZE, t);
    return 0;
}

/* A write to a peripheral without `next` moves no event (struct peripheral), so the kept one stays there too. The
 * tests' build (BENCH_BOARD_CHECK) asks after it all the same, and aborts where a peripheral breaks that rule. */
int bench_board_write(struct bench_board *b, uint32_t offset, uint64_t instant, uint32_t value) {
    int slot, refused;
    uint64_t t;
    if ((refused = begin(b, offset, instant, &slot, &t))) return refused;
    SLOTS[slot].peripheral->write(b, slot_state(b, slot), offset % SLOT_SIZE, value, t);
    if (SLOTS[slot].peripheral->next) find_next(b);
#ifdef BENCH_BOARD_CHECK
    uint64_t next = b->next;
    int next_slot = b->next_slot;
    find_next(b);
    if (b->next != next || b->next_slot != next_slot) {
        fprintf(stderr, "bench board: a write to +0x%x, whose peripheral has no `next`, moved an event\n",
                (unsigned)offset);
        abort();
    }
#endif
    return 0;
}
