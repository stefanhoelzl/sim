/* The bench board (bench_board.h): the slots, the instants, and the events' order
 * (specs/architecture/bench-competitors.md, "The competitors' model"). It alone turns a host's instant into a bench
 * cycle, fires the peripherals' events in time order, and finds the slot of an offset; the peripherals' rules are in
 * their files. */
#include "bench_board_internal.h"

#include <stddef.h>
#include <stdlib.h>
#ifdef BENCH_BOARD_CHECK
#include <stdio.h>
#endif

/* The slots of the window that hold a peripheral, each at its number x SLOT_SIZE from the base; those past them are
 * empty. `state` is the instance in struct bench_board. `order` decides between events at one instant, the lower first:
 * the peripherals' own, then the beats and pixels of BenchDma, which see them. The BenchFifos and the counters hear
 * nothing of each other; the converter comes before TIM0 to TIM3; the UARTs after the timers, which they hear nothing of.
 * `only`, where set, has the bit n for the word n of the slot that has a register; every other word of it is refused, as
 * in an empty slot. `lines` of its lines, from bit 0, reach the
 * interrupt controller, as the board's from `line` on. */
#define SLOT_SIZE 0x1000u
struct slot {
    const struct peripheral *peripheral;
    size_t state;
    int order;
    uint32_t only;
    int line, lines;
};
#define STATE(member) offsetof(struct bench_board, member)
static const struct slot SLOTS[] = {
    [0] = {.peripheral = &bench_board_flag, .state = STATE(flag)},
    [1] = {.peripheral = &bench_board_counter, .state = STATE(counter[0]), .order = 1},
    [2] = {.peripheral = &bench_board_fifo, .state = STATE(fifo[0]), .order = 0},
    [3] = {.peripheral = &bench_board_port, .state = STATE(port[0])},
    [4] = {.peripheral = &bench_board_port, .state = STATE(port[1])},
    [5] = {.peripheral = &bench_board_timer, .state = STATE(timer[0]), .order = 3},
    [6] = {.peripheral = &bench_board_timer, .state = STATE(timer[1]), .order = 4},
    [7] = {.peripheral = &bench_board_timer, .state = STATE(timer[2]), .order = 5},
    [8] = {.peripheral = &bench_board_timer, .state = STATE(timer[3]), .order = 6},
    [9] = {.peripheral = &bench_board_converter, .state = STATE(converter), .order = 2},
    [10] = {.peripheral = &bench_board_clock_block, .state = STATE(clock_block)},
    [11] = {.peripheral = &bench_board_dma, .state = STATE(dma), .order = 8, .line = 0, .lines = 9},
    [12] = {.peripheral = &bench_board_fifo, .state = STATE(fifo[1]), .order = 0, .line = 9, .lines = 1},
    [13] = {.peripheral = &bench_board_counter, .state = STATE(counter[1]), .order = 1},
    [14] = {.peripheral = &bench_board_counter, .state = STATE(counter[2]), .order = 1},
    [15] = {.peripheral = &bench_board_uart, .state = STATE(uart[0]), .order = 7},
    [16] = {.peripheral = &bench_board_uart, .state = STATE(uart[1]), .order = 7},
    [17] = {.peripheral = &bench_board_gpio, .state = STATE(gpio), .only = 1u << 0 | 1u << 4 | 1u << 5},
};
enum { SLOT_COUNT = sizeof SLOTS / sizeof SLOTS[0] };

/* The slot of OFFSET, a word's; -1 where it has no register there or is empty. */
static int slot_of(uint32_t offset) {
    uint32_t slot = offset / SLOT_SIZE, word = offset % SLOT_SIZE / 4u;
    if ((offset & 3u) || slot >= SLOT_COUNT) return -1;
    uint32_t only = SLOTS[slot].only;
    return only && (word >= 32u || !(only >> word & 1u)) ? -1 : (int)slot;
}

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
    b->now = b->next;
    b->changed = 1;
    SLOTS[b->next_slot].peripheral->fire(b, slot_state(b, b->next_slot));
    find_next(b);
}

/* The board at the cycle T: every event up to it fired. A level of a BenchFifo is a request as it stands at the end of
 * its cycle, after every access of it, so it is judged once the time goes on, whatever moves it. */
static void go_to(struct bench_board *b, uint64_t t) {
    for (;;) {
        int due = is_due(b->next, t);
        if (b->dma.level && (due ? b->next : t) > b->now && bench_board_dma_judge(b)) {
            find_next(b);
            continue;
        }
        if (!due) break;
        fire_next(b);
    }
    b->now = t;
}

/* The lines and the bound on their next rise, found again after an event or a write that can move them. A read only
 * delays a rise, and a bound stays one until its cycle. */
static void find_lines(struct bench_board *b) {
    if (!b->changed && b->rise > b->now) return;
    b->changed = 0;
    b->lines = 0;
    b->rise = NEVER;
    for (int slot = 0; slot < SLOT_COUNT; slot++) {
        const struct slot *s = &SLOTS[slot];
        if (!s->lines) continue;
        b->lines |= s->peripheral->lines(slot_state(b, slot)) << s->line;
        uint64_t rise = s->peripheral->rise(b, slot_state(b, slot));
        if (rise < b->rise) b->rise = rise;
    }
}

/* ------------------------------------------------------------------------------------------ the state and the rate */

void bench_board_reset(struct bench_board *b) {
    b->now = 0;
    for (int kind = 0; kind < BENCH_BOARD_KINDS; kind++) b->events[kind] = 0;
    for (int slot = 0; slot < SLOT_COUNT; slot++) SLOTS[slot].peripheral->reset(slot_state(b, slot));
    find_next(b);
    b->changed = 1;
    find_lines(b);
}

struct bench_board *bench_board_create(void) {
    struct bench_board *b = malloc(sizeof *b);
    if (!b) return NULL;
    b->rate_cycles = b->rate_instructions = 1;
    bench_board_connect(b, NULL, NULL, NULL);
    bench_board_reset(b);
    return b;
}

void bench_board_connect(struct bench_board *b, bench_board_bus bus, bench_board_reach reach, void *host) {
    b->bus = bus;
    b->reach = reach;
    b->host = host;
}

int bench_board_rate(struct bench_board *b, uint64_t cycles, uint64_t instructions) {
    if (!cycles || !instructions) return BENCH_BOARD_RATE;
    b->rate_cycles = cycles;
    b->rate_instructions = instructions;
    return 0;
}

uint64_t bench_board_events(const struct bench_board *b, int kind) {
    if (kind == BENCH_BOARD_BEATS) {
        uint64_t beats = 0;
        for (int n = 0; n < CHANNELS; n++) beats += b->events[BENCH_BOARD_CHANNEL_BEATS(n)];
        return beats;
    }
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
    int k = slot_of(offset);
    if (k < 0) return BENCH_BOARD_UNMAPPED;
    *t = cycle_of(b, instant);
    if (*t < b->now) return BENCH_BOARD_TIME;
    *slot = k;
    go_to(b, *t);
    return 0;
}

/* The kept event is still the earliest after an access at OFFSET, which the board doesn't ask after: the tests' build
 * (BENCH_BOARD_CHECK) aborts where a peripheral breaks the rule of struct peripheral. */
static void check_next(struct bench_board *b, uint32_t offset) {
#ifdef BENCH_BOARD_CHECK
    uint64_t next = b->next;
    int next_slot = b->next_slot;
    find_next(b);
    if (b->next != next || b->next_slot != next_slot) {
        fprintf(stderr, "bench board: an access at +0x%x moved an event\n", (unsigned)offset);
        abort();
    }
#else
    (void)b, (void)offset;
#endif
}

/* A read changes no peripheral's next event, so the kept one stays. */
int bench_board_read(struct bench_board *b, uint32_t offset, uint64_t instant, uint32_t *value) {
    int slot, refused;
    uint64_t t;
    if ((refused = begin(b, offset, instant, &slot, &t))) return refused;
    *value = SLOTS[slot].peripheral->read(b, slot_state(b, slot), offset % SLOT_SIZE, t);
    check_next(b, offset);
    find_lines(b);
    return 0;
}

/* A write to a peripheral without `next` moves no event (struct peripheral), so the kept one stays there too, and
 * so do the lines. */
int bench_board_write(struct bench_board *b, uint32_t offset, uint64_t instant, uint32_t value) {
    int slot, refused;
    uint64_t t;
    if ((refused = begin(b, offset, instant, &slot, &t))) return refused;
    SLOTS[slot].peripheral->write(b, slot_state(b, slot), offset % SLOT_SIZE, value, t);
    if (SLOTS[slot].peripheral->next) {
        find_next(b);
        b->changed = 1;
    }
    check_next(b, offset);
    find_lines(b);
    return 0;
}

/* ----------------------------------------------------------------------------------------------- the host's timer */

int bench_board_advance(struct bench_board *b, uint64_t instant) {
    uint64_t t = cycle_of(b, instant);
    if (t < b->now) return BENCH_BOARD_TIME;
    go_to(b, t);
    find_lines(b);
    return 0;
}

uint32_t bench_board_lines(const struct bench_board *b) { return b->lines; }

/* The first instruction whose access sees the cycle: ceil(cycle x instructions / cycles). */
uint64_t bench_board_next(const struct bench_board *b) {
    if (b->rise == NEVER) return UINT64_MAX;
    unsigned __int128 n = ((unsigned __int128)b->rise * b->rate_instructions + b->rate_cycles - 1) / b->rate_cycles;
    return n > UINT64_MAX ? UINT64_MAX : (uint64_t)n;
}

/* ---------------------------------------------------------------------------------------------- a master's accesses */

static int in_window(uint32_t address) { return address - BENCH_BOARD_BASE < BENCH_BOARD_SIZE; }

/* The slot of the register at ADDRESS of the window as a master reaches it: no empty one, nor the master's own; or
 * -1. */
static int master_slot(uint32_t address) {
    int slot = slot_of(address - BENCH_BOARD_BASE);
    return slot >= 0 && SLOTS[slot].peripheral != &bench_board_dma ? slot : -1;
}

int bench_board_master_read(struct bench_board *b, uint32_t address, uint32_t size, uint32_t *value) {
    *value = 0;
    if (!in_window(address)) return !b->bus || b->bus(b->host, address, value, size, 0) != 0;
    int slot = master_slot(address);
    if (slot < 0) return 1;
    *value = SLOTS[slot].peripheral->read(b, slot_state(b, slot), address % SLOT_SIZE, b->now);
    if (size < 4) *value &= (1u << 8 * size) - 1u;
    return 0;
}

int bench_board_master_write(struct bench_board *b, uint32_t address, uint32_t size, uint32_t value) {
    if (!in_window(address)) return !b->bus || b->bus(b->host, address, &value, size, 1) != 0;
    int slot = master_slot(address);
    if (slot < 0) return 1;
    SLOTS[slot].peripheral->write(b, slot_state(b, slot), address % SLOT_SIZE, value, b->now);
    return 0;
}

/* The bytes from ADDRESS on, up to BYTES, that a master of the run reaches, within one slot or one side of the
 * window. */
static uint64_t reach_from(const struct bench_board *b, const struct run *run, uint32_t address, uint64_t bytes) {
    if (in_window(address)) {
        uint64_t slot_left = SLOT_SIZE - address % SLOT_SIZE;
        int slot = master_slot(address);
        if (run->memory || slot < 0) return 0;
        if (SLOTS[slot].only) slot_left = 4; /* the next word may have no register */
        return bytes < slot_left ? bytes : slot_left;
    }
    uint64_t end = address < BENCH_BOARD_BASE ? BENCH_BOARD_BASE : (uint64_t)1 << 32, side = end - address;
    if (side > bytes) side = bytes;
    return b->reach ? b->reach(b->host, address, (uint32_t)side, run->write) : 0;
}

uint32_t bench_board_master_reach(const struct bench_board *b, const struct run *run) {
    if (run->address & (run->size - 1u)) return 0;
    uint32_t found = 0, address = run->address;
    while (found < run->count) {
        uint64_t bytes = (uint64_t)(run->stays ? 1u : run->count - found) * run->size;
        /* in the window a narrower unit is a register's, whose next one isn't at a multiple of 4 */
        if (in_window(address) && run->size < 4) bytes = run->size;
        uint32_t units = (uint32_t)(reach_from(b, run, address, bytes) / run->size);
        if (!units) break;
        if (run->stays) return run->count;
        found += units;
        address += units * run->size;
    }
    return found;
}
