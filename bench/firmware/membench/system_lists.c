/* S3 `lists` (membench-system): the patterns `sorted-list` and `key-search`.
 *
 * The table's items and their code:
 * - 32 nodes inserted and removed by 32-bit wrap-safe and 64-bit keys: 16 timer nodes in `list32`, keyed by absolute
 *   32-bit wake-up times compared by signed difference (FreeRTOS's delayed list), and 16 in `list64`, keyed by 64-bit
 *   deltas to the previous node (Zephyr's timeout list: the insertion walk subtracts each walked key from the new
 *   one); an insertion walks from the head loading a next pointer and a key per node, an unlink stores to three nodes;
 * - the head checked per tick: `tick` looks only at each list's head (and decrements the 64-bit head's delta), and
 *   re-arms every expired node, which removes it and inserts it again further on;
 * - a 64-entry list and a 4-byte-stride array searched by 16-bit key: `search_list` chases next pointers through 64
 *   entries of 20 B and moves a hit to the front (TF-M); `search_array` compares the keys of a 128-entry array of
 *   {16-bit key, 16-bit value};
 * - list heads scanned at a 20-byte stride: `ready[8]`, FreeRTOS's per-priority list heads (count, index, and a
 *   3-word end marker); a fired timer makes its priority ready, and every tick scans from the top priority down for
 *   the first non-empty head;
 * - time is a counter the kernel advances: `now` starts 60 ticks before the 32-bit wrap, so the wrap-safe compare
 *   is exercised, and moves by one per tick.
 * Verify checks that both lists are sorted, hold all their nodes, and that every node fired the number of times its
 * period gives; that the search list still holds every key once. */
#include "membench.h"
#include "membench_common.h"

#define TIMERS 16u
#define TICKS 72u
#define ENTRIES 64u
#define ARRAY 128u
#define PRIORITIES 8u
#define NOW_START (0u - 60u)

struct node32 {
    struct node32 *next, *prev;
    uint32_t key; /* absolute wake-up time */
    uint32_t period;
    uint32_t fired;
};

struct node64 {
    struct node64 *next, *prev;
    int64_t delta; /* ticks after the previous node */
    uint32_t period;
    uint32_t fired;
};

struct entry {
    struct entry *next;
    uint16_t key;
    uint16_t value;
    uint32_t data[3];
};

struct array_entry {
    uint16_t key;
    uint16_t value;
};

/* FreeRTOS's list head: 20 bytes. */
struct list_head {
    uint32_t count;
    void *index;
    uint32_t end_value;
    void *end_next, *end_prev;
};

static const uint8_t periods32[TIMERS] = {5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61};
static const uint8_t periods64[TIMERS] = {4, 6, 9, 10, 14, 15, 21, 22, 25, 26, 33, 34, 35, 38, 39, 46};

static struct node32 nodes32[TIMERS];
static struct node64 nodes64[TIMERS];
static struct node32 *list32;
static struct node64 *list64;
static struct entry entries[ENTRIES];
static struct entry *entry_list;
static struct array_entry array[ARRAY];
static struct list_head ready[PRIORITIES];
static uint32_t now;
static uint32_t last_result;

static MB_NOINLINE void insert32(struct node32 *n) {
    struct node32 *prev = 0, *cur = list32;
    while (cur && (int32_t)(cur->key - n->key) <= 0) {
        prev = cur;
        cur = cur->next;
    }
    n->next = cur;
    n->prev = prev;
    if (cur) cur->prev = n;
    if (prev) prev->next = n;
    else list32 = n;
}

static inline void unlink32(struct node32 *n) {
    if (n->prev) n->prev->next = n->next;
    else list32 = n->next;
    if (n->next) n->next->prev = n->prev;
    n->next = n->prev = 0;
}

static MB_NOINLINE void insert64(struct node64 *n) {
    struct node64 *prev = 0, *cur = list64;
    int64_t d = n->delta;
    while (cur) {
        if (cur->delta > d) {
            cur->delta -= d;
            break;
        }
        d -= cur->delta;
        prev = cur;
        cur = cur->next;
    }
    n->delta = d;
    n->next = cur;
    n->prev = prev;
    if (cur) cur->prev = n;
    if (prev) prev->next = n;
    else list64 = n;
}

static inline void unlink64(struct node64 *n) {
    if (n->next) {
        n->next->delta += n->delta;
        n->next->prev = n->prev;
    }
    if (n->prev) n->prev->next = n->next;
    else list64 = n->next;
    n->next = n->prev = 0;
}

static inline void make_ready(uint32_t prio) {
    struct list_head *l = &ready[prio];
    l->count++;
    l->end_value = now;
}

/* One tick: only the heads are checked; every expired node is re-armed. */
static MB_NOINLINE uint32_t tick(uint32_t h) {
    now++;
    struct node32 *a;
    while ((a = list32) != 0 && (int32_t)(now - a->key) >= 0) {
        unlink32(a);
        a->fired++;
        a->key = now + a->period;
        insert32(a);
        uint32_t id = (uint32_t)(a - nodes32);
        make_ready(id & 7u);
        h = mb_mix(h, id + (now << 8));
    }
    struct node64 *b = list64;
    if (b) b->delta--;
    while ((b = list64) != 0 && b->delta <= 0) {
        unlink64(b);
        b->fired++;
        b->delta = b->period;
        insert64(b);
        uint32_t id = (uint32_t)(b - nodes64);
        make_ready((id + 3u) & 7u);
        h = mb_mix(h, 0x100u + id + (now << 8));
    }
    /* the scheduler: the first non-empty head from the top priority down, at a 20-byte stride */
    for (int p = PRIORITIES - 1; p >= 0; p--) {
        if (ready[p].count) {
            ready[p].count--;
            h = mb_mix(h, (uint32_t)p);
            break;
        }
    }
    return h;
}

static MB_NOINLINE struct entry *search_list(uint16_t key) {
    struct entry *prev = 0, *cur = entry_list;
    while (cur && cur->key != key) {
        prev = cur;
        cur = cur->next;
    }
    if (cur && prev) { /* move to front */
        prev->next = cur->next;
        cur->next = entry_list;
        entry_list = cur;
    }
    return cur;
}

static MB_NOINLINE int search_array(uint16_t key) {
    for (uint32_t i = 0; i < ARRAY; i++)
        if (array[i].key == key) return (int)i;
    return -1;
}

static uint16_t entry_key(uint32_t i) { return (uint16_t)(MB_HASH(i + 1u) >> 16); }

void system_lists_init(void) {
    for (uint32_t i = 0; i < ENTRIES; i++) {
        entries[i].key = entry_key(i);
        entries[i].value = (uint16_t)(i * 977u);
        for (uint32_t k = 0; k < 3u; k++) entries[i].data[k] = MB_HASH(i * 3u + k);
    }
    for (uint32_t i = 0; i < ARRAY; i++) {
        array[i].key = (uint16_t)(MB_HASH(i + 1000u) >> 16);
        array[i].value = (uint16_t)(i * 31u + 7u);
    }
}

uint32_t system_lists_call(void) {
    uint32_t h = MB_SEED, seed = 0x1157u;
    /* the starting state: empty lists, entries in index order */
    now = NOW_START;
    list32 = 0;
    list64 = 0;
    for (uint32_t p = 0; p < PRIORITIES; p++) ready[p].count = 0u;
    for (uint32_t i = 0; i < ENTRIES; i++) entries[i].next = i + 1u < ENTRIES ? &entries[i + 1u] : 0;
    entry_list = &entries[0];
    for (uint32_t i = 0; i < TIMERS; i++) {
        struct node32 *a = &nodes32[i];
        a->period = periods32[(i * 5u) % TIMERS];
        a->key = now + a->period;
        a->fired = 0u;
        insert32(a);
        struct node64 *b = &nodes64[i];
        b->period = periods64[(i * 7u) % TIMERS];
        b->delta = b->period;
        b->fired = 0u;
        insert64(b);
    }
    for (uint32_t t = 0; t < TICKS; t++) {
        h = tick(h);
        if ((t & 3u) == 0u) {
            /* requests: most for a few hot keys, the rest for any key, some for keys that are absent */
            uint32_t r = mb_rand(&seed);
            uint32_t i = (r & 3u) ? (r >> 8) % 6u : (r >> 8) % ENTRIES;
            uint16_t key = (r & 0x30u) == 0x30u ? (uint16_t)(r >> 16) : entry_key(i);
            struct entry *e = search_list(key);
            h = mb_mix(h, e ? e->value + (e->data[(r >> 4) % 3u] << 16) : 0xFFFFFFFFu);
            int k = search_array((uint16_t)(MB_HASH(1000u + (r >> 12) % (ARRAY + 16u)) >> 16));
            h = mb_mix(h, k >= 0 ? array[k].value : 0xFFFFu);
        }
    }
    for (uint32_t i = 0; i < TIMERS; i++) h = mb_mix(h, nodes32[i].fired | (nodes64[i].fired << 16));
    last_result = h;
    return h;
}

int system_lists_verify(void) {
    uint32_t n = 0;
    for (const struct node32 *a = list32; a; a = a->next, n++) {
        if (a->next && (int32_t)(a->next->key - a->key) < 0) return 0;
        if ((int32_t)(a->key - now) <= 0) return 0;
    }
    if (n != TIMERS) return 0;
    n = 0;
    for (const struct node64 *b = list64; b; b = b->next, n++)
        if (b->delta < 0 || (b == list64 && b->delta == 0)) return 0;
    if (n != TIMERS) return 0;
    for (uint32_t i = 0; i < TIMERS; i++) {
        if (nodes32[i].fired != TICKS / nodes32[i].period) return 0;
        if (nodes64[i].fired != TICKS / nodes64[i].period) return 0;
    }
    uint64_t seen = 0;
    n = 0;
    for (const struct entry *e = entry_list; e; e = e->next, n++) seen |= 1ull << (uint32_t)(e - entries);
    if (n != ENTRIES || seen != ~0ull) return 0;
    return system_lists_call() == last_result;
}
