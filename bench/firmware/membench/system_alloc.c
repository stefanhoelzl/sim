/* S4 `alloc` (membench-system): the patterns `block-pool`, `heap-walk`, and `bit-table`.
 *
 * The table's items and their code:
 * - a 16 x 128 B pool: `pool`, its free list threaded through the free blocks' first word; `pool_alloc` pops the
 *   head, `pool_free` pushes, so the last freed block comes back first (3-5 word accesses each);
 * - an 8 KB first-fit heap with 8-byte headers, 16-bit index links, and a flag in the size's top bit: `heap`, 1 024
 *   units of 8 B; a header is {32-bit size in bytes with the allocated flag in bit 31, 16-bit unit index of the next
 *   free block}; `heap_alloc` walks the address-ordered free list loading size and link per block until one fits,
 *   and splits it; `heap_free` walks to the insertion point and merges with both neighbours (FreeRTOS's heap_4);
 * - a fixed sequence of sizes fragments the heap: the operations come from the kernel's own generator, restarted
 *   from the same seed in every call, over 32 handles; the heap starts as one free block in every call;
 * - a 2-bit block table: `atb`, 2 bits per block of a 512-block region (free, head, tail), byte read-modify-writes;
 *   `atb_alloc` scans for a free run from a remembered start (MicroPython's allocation table), `atb_free` clears a
 *   head and its tails;
 * - 96 16-bit key counters: `debounce`, ZMK's per-key counters; each scan reads a key's input bit and its state bit
 *   and updates its 16-bit counter, and flips the state bit (a 1-bit field, byte read-modify-write) when the counter
 *   passes the threshold.
 * Results are unit and block indices, never addresses. Verify walks the heap's blocks and its free list, the pool's
 * free list, and the block table, and checks that each is consistent with the handles still held. */
#include "membench.h"
#include "membench_common.h"

#define HEAP_BYTES 8192u
#define UNIT 8u
#define UNITS (HEAP_BYTES / UNIT)
#define NONE 0xFFFFu
#define ALLOCATED 0x80000000u
#define MIN_BLOCK 16u
#define HANDLES 32u
#define HEAP_OPS 128u

#define POOL_BLOCKS 16u
#define POOL_BLOCK 128u
#define POOL_OPS 48u

#define ATB_BLOCKS 512u
#define ATB_OPS 40u
#define ATB_HANDLES 12u
#define ATB_FREE 0u
#define ATB_HEAD 1u
#define ATB_TAIL 2u

#define KEYS 96u
#define SCANS 10u
#define DEBOUNCE 3u

struct header {
    uint32_t size; /* bytes, header included; bit 31: allocated */
    uint16_t next; /* the next free block's unit index */
    uint16_t pad;
};

static union {
    struct header h[UNITS];
    uint32_t w[HEAP_BYTES / 4u];
} heap;
static uint16_t free_head;
static uint16_t handles[HANDLES];

static uint32_t pool[POOL_BLOCKS][POOL_BLOCK / 4u];
static uint32_t *pool_free_list;
static uint32_t *pool_held[POOL_BLOCKS];

static uint8_t atb[ATB_BLOCKS / 4u] __attribute__((aligned(4)));
static uint32_t atb_first_free;
static uint16_t atb_handles[ATB_HANDLES];

static uint16_t debounce[KEYS];
static uint8_t key_state[KEYS / 8u];
static uint32_t last_result;

static MB_NOINLINE uint32_t heap_alloc(uint32_t bytes) {
    uint32_t need = (bytes + sizeof(struct header) + UNIT - 1u) & ~(UNIT - 1u);
    if (need < MIN_BLOCK) need = MIN_BLOCK;
    uint32_t prev = NONE, cur = free_head;
    while (cur != NONE) {
        struct header *b = &heap.h[cur];
        uint32_t size = b->size;
        if (size >= need) {
            uint32_t next = b->next;
            if (size - need >= MIN_BLOCK) { /* split: the rest stays free */
                uint32_t rest = cur + need / UNIT;
                heap.h[rest].size = size - need;
                heap.h[rest].next = (uint16_t)next;
                next = rest;
                size = need;
            }
            if (prev == NONE) free_head = (uint16_t)next;
            else heap.h[prev].next = (uint16_t)next;
            b->size = size | ALLOCATED;
            b->next = NONE;
            return cur;
        }
        prev = cur;
        cur = b->next;
    }
    return NONE;
}

static MB_NOINLINE void heap_free(uint32_t blk) {
    struct header *b = &heap.h[blk];
    uint32_t size = b->size & ~ALLOCATED;
    uint32_t prev = NONE, cur = free_head;
    while (cur != NONE && cur < blk) { /* address order */
        prev = cur;
        cur = heap.h[cur].next;
    }
    if (cur != NONE && blk + size / UNIT == cur) { /* merge with the next block */
        size += heap.h[cur].size;
        cur = heap.h[cur].next;
    }
    if (prev != NONE && prev + heap.h[prev].size / UNIT == blk) { /* merge into the previous block */
        heap.h[prev].size += size;
        heap.h[prev].next = (uint16_t)cur;
        return;
    }
    b->size = size;
    b->next = (uint16_t)cur;
    if (prev == NONE) free_head = (uint16_t)blk;
    else heap.h[prev].next = (uint16_t)blk;
}

static MB_NOINLINE uint32_t *pool_alloc(void) {
    uint32_t *b = pool_free_list;
    if (b) pool_free_list = *(uint32_t **)(void *)b; /* the next free block, kept in the first word */
    return b;
}

static MB_NOINLINE void pool_free(uint32_t *b) {
    *(uint32_t **)(void *)b = pool_free_list;
    pool_free_list = b;
}

static inline uint32_t atb_get(uint32_t block) { return (atb[block >> 2] >> ((block & 3u) * 2u)) & 3u; }

static inline void atb_set(uint32_t block, uint32_t v) {
    uint32_t sh = (block & 3u) * 2u;
    uint8_t *p = &atb[block >> 2];
    *p = (uint8_t)((*p & ~(3u << sh)) | (v << sh));
}

/* A run of n free blocks, scanned from the remembered first free block. */
static MB_NOINLINE uint32_t atb_alloc(uint32_t n) {
    uint32_t run = 0;
    for (uint32_t b = atb_first_free; b < ATB_BLOCKS; b++) {
        if (atb_get(b) != ATB_FREE) {
            run = 0;
            continue;
        }
        if (++run == n) {
            uint32_t start = b + 1u - n;
            atb_set(start, ATB_HEAD);
            for (uint32_t t = start + 1u; t <= b; t++) atb_set(t, ATB_TAIL);
            if (start == atb_first_free) atb_first_free = b + 1u;
            return start;
        }
    }
    return NONE;
}

static MB_NOINLINE void atb_free(uint32_t start) {
    atb_set(start, ATB_FREE);
    for (uint32_t b = start + 1u; b < ATB_BLOCKS && atb_get(b) == ATB_TAIL; b++) atb_set(b, ATB_FREE);
    if (start < atb_first_free) atb_first_free = start;
}

/* One keyboard scan: each key's input bit against its state bit, through its 16-bit counter. */
static MB_NOINLINE uint32_t debounce_scan(const uint32_t *input, uint32_t h) {
    for (uint32_t k = 0; k < KEYS; k++) {
        uint32_t in = (input[k >> 5] >> (k & 31u)) & 1u;
        uint8_t *s = &key_state[k >> 3];
        uint32_t bit = 1u << (k & 7u);
        uint32_t state = (*s & bit) != 0u;
        if (in == state) {
            debounce[k] = 0u;
            continue;
        }
        uint32_t c = debounce[k] + 1u;
        if (c >= DEBOUNCE) {
            *s = (uint8_t)(*s ^ bit);
            c = 0u;
            h = mb_mix(h, k | (in << 8));
        }
        debounce[k] = (uint16_t)c;
    }
    return h;
}

static void reset(void) {
    free_head = 0u;
    heap.h[0].size = HEAP_BYTES;
    heap.h[0].next = NONE;
    for (uint32_t i = 0; i < HANDLES; i++) handles[i] = NONE;
    pool_free_list = 0;
    for (uint32_t i = POOL_BLOCKS; i-- > 0;) pool_free(pool[i]);
    for (uint32_t i = 0; i < POOL_BLOCKS; i++) pool_held[i] = 0;
    for (uint32_t i = 0; i < sizeof atb; i++) atb[i] = 0u;
    atb_first_free = 0u;
    for (uint32_t i = 0; i < ATB_HANDLES; i++) atb_handles[i] = NONE;
    for (uint32_t i = 0; i < KEYS; i++) debounce[i] = 0u;
    for (uint32_t i = 0; i < sizeof key_state; i++) key_state[i] = 0u;
}

void system_alloc_init(void) { reset(); }

uint32_t system_alloc_call(void) {
    uint32_t h = MB_SEED, seed = 0xA110Cu;
    reset();

    /* the heap: sizes from 4 to 600 B, frees as the generator says */
    static const uint16_t sizes[16] = {24, 4, 120, 600, 48, 12, 200, 64, 32, 360, 16, 96, 8, 256, 40, 140};
    for (uint32_t op = 0; op < HEAP_OPS; op++) {
        uint32_t r = mb_rand(&seed), i = r % HANDLES;
        if (handles[i] == NONE) {
            uint32_t blk = heap_alloc(sizes[(r >> 8) & 15u]);
            handles[i] = (uint16_t)blk;
            if (blk != NONE) { /* the user writes its tag at both ends */
                uint32_t words = (heap.h[blk].size & ~ALLOCATED) / 4u;
                heap.w[blk * 2u + 2u] = op;
                heap.w[blk * 2u + words - 1u] = ~op;
            }
            h = mb_mix(h, blk);
        } else {
            uint32_t blk = handles[i];
            uint32_t words = (heap.h[blk].size & ~ALLOCATED) / 4u;
            h = mb_mix(h, heap.w[blk * 2u + 2u] ^ heap.w[blk * 2u + words - 1u]);
            heap_free(blk);
            handles[i] = NONE;
        }
    }
    for (uint32_t i = 0; i < HANDLES; i++) h = mb_mix(h, handles[i]);

    /* the pool */
    for (uint32_t op = 0; op < POOL_OPS; op++) {
        uint32_t r = mb_rand(&seed), i = r % POOL_BLOCKS;
        if (pool_held[i]) {
            h = mb_mix(h, pool_held[i][1]);
            pool_free(pool_held[i]);
            pool_held[i] = 0;
        } else {
            uint32_t *b = pool_alloc();
            pool_held[i] = b;
            if (b) {
                b[1] = op;
                h = mb_mix(h, (uint32_t)(b - pool[0]) / (POOL_BLOCK / 4u));
            }
        }
    }

    /* the block table */
    for (uint32_t op = 0; op < ATB_OPS; op++) {
        uint32_t r = mb_rand(&seed), i = r % ATB_HANDLES;
        if (atb_handles[i] == NONE) {
            atb_handles[i] = (uint16_t)atb_alloc(1u + ((r >> 8) % 12u));
            h = mb_mix(h, atb_handles[i]);
        } else {
            atb_free(atb_handles[i]);
            atb_handles[i] = NONE;
        }
    }
    h = mb_sum_words(h, (const uint32_t *)atb, sizeof atb / 4u);

    /* the key scans: inputs that change a few bits at a time, some for less than the debounce time */
    uint32_t input[KEYS / 32u] = {0u, 0u, 0u};
    for (uint32_t s = 0; s < SCANS; s++) {
        for (uint32_t w = 0; w < KEYS / 32u; w++) input[w] ^= mb_rand(&seed) & mb_rand(&seed) & mb_rand(&seed);
        h = debounce_scan(input, h);
    }
    h = mb_sum_halves(h, debounce, KEYS);
    last_result = h;
    return h;
}

int system_alloc_verify(void) {
    /* the heap: blocks tile it; the free blocks are exactly the free list, in address order, never adjacent */
    uint32_t at = 0, next_free = free_head, prev_was_free = 0, used = 0;
    while (at < UNITS) {
        uint32_t size = heap.h[at].size, bytes = size & ~ALLOCATED;
        if (bytes < MIN_BLOCK || bytes % UNIT) return 0;
        if (size & ALLOCATED) {
            prev_was_free = 0;
            used++;
        } else {
            if (at != next_free || prev_was_free) return 0;
            next_free = heap.h[at].next;
            prev_was_free = 1;
        }
        at += bytes / UNIT;
    }
    if (at != UNITS || next_free != NONE) return 0;
    uint32_t held = 0;
    for (uint32_t i = 0; i < HANDLES; i++)
        if (handles[i] != NONE) {
            if (!(heap.h[handles[i]].size & ALLOCATED)) return 0;
            held++;
        }
    if (held != used) return 0;
    /* the pool: the free blocks and the held ones are all 16, once each */
    uint32_t seen = 0, n = 0;
    for (uint32_t *b = pool_free_list; b; b = *(uint32_t **)(void *)b, n++) seen |= 1u << ((b - pool[0]) / (POOL_BLOCK / 4u));
    for (uint32_t i = 0; i < POOL_BLOCKS; i++)
        if (pool_held[i]) seen |= 1u << ((pool_held[i] - pool[0]) / (POOL_BLOCK / 4u)), n++;
    if (n != POOL_BLOCKS || seen != 0xFFFFu) return 0;
    /* the block table: every tail follows a head or a tail; the heads are the handles held */
    uint32_t heads = 0, live = 0;
    for (uint32_t b = 0; b < ATB_BLOCKS; b++) {
        uint32_t v = atb_get(b);
        if (v == 3u || (v == ATB_TAIL && (b == 0 || atb_get(b - 1u) == ATB_FREE))) return 0;
        heads += v == ATB_HEAD;
    }
    for (uint32_t i = 0; i < ATB_HANDLES; i++)
        if (atb_handles[i] != NONE) {
            if (atb_get(atb_handles[i]) != ATB_HEAD) return 0;
            live++;
        }
    if (heads != live) return 0;
    for (uint32_t k = 0; k < KEYS; k++)
        if (debounce[k] >= DEBOUNCE) return 0;
    return system_alloc_call() == last_result;
}
