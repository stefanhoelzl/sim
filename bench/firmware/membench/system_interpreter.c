/* S8 `interpreter` (membench-system): the patterns `bytecode-dispatch`, `hash-probe`, `conservative-mark`, and
 * `bit-table`.
 *
 * The table's items and their code:
 * - a bytecode loop with its opcode table in flash: `run` loads an opcode byte and jumps through `table`, 256 label
 *   addresses in a `static const` array (GCC's computed goto, as MicroPython builds it); the program `program` is
 *   `static const`, a fixed loop of 22 iterations defined below;
 * - a value stack and locals: one state array, the value stack growing up from its bottom and the locals at
 *   negative offsets from its top (`fastn[-i]`); object words move between them;
 * - 7-bit operands: every operand is a varint of 7 bits per byte with a continuation bit; jump offsets always take
 *   two bytes;
 * - a backward branch reads two RAM flags: `pending_exception` and `sched_state`, `volatile`;
 * - a probed map: the globals are 64 pairs of 8 bytes, {key, value}, probed linearly from the key's hash modulo 64
 *   (`map_lookup`); a method call goes object, type (in flash), method slot (`OP_LOAD_METHOD`);
 * - allocation from a 2-bit table: `atb`, 2 bits per 16-byte block of a 16 KB heap (free, head, tail, mark); an
 *   allocation scans for a free run from the remembered first free block and zeroes the new blocks;
 * - a conservative mark of the 16 KB heap: `gc` scans every word of the roots (the whole state array, live or not,
 *   and the globals), follows every word that falls in the heap to an unmarked head, marks it in the table, and
 *   pushes it on a 64-entry stack; then every word of every marked object is scanned the same way; the sweep frees
 *   every unmarked object by byte read-modify-writes of the table.
 * A reference is a block index, tagged (index << 2 | 2), never an address; a small integer is tagged (v << 1 | 1);
 * so the program's result does not depend on where the heap is. Verify compares the program's result and its list
 * with a plain C computation of the same program made at init, and checks the table after the last collection. */
#include "membench.h"
#include "membench_common.h"

#define BLOCKS 1024u
#define BLOCK_WORDS 4u
#define ATB_FREE 0u
#define ATB_HEAD 1u
#define ATB_TAIL 2u
#define ATB_MARK 3u
#define MAP_SIZE 64u
#define STATE_WORDS 40u
#define MARK_STACK 64u
#define ITERATIONS 22u

#define SMALL(v) (((uint32_t)(v) << 1) | 1u)
#define UNSMALL(o) ((o) >> 1)
#define REF(b) (((uint32_t)(b) << 2) | 2u)
#define IS_REF(o) (((o) & 3u) == 2u)
#define BLOCK(o) ((o) >> 2)

/* object type words: multiples of 4, so a scan never takes them for references */
enum { TYPE_TUPLE = 4, TYPE_LIST = 8, TYPE_ARRAY = 12 };

static uint32_t heap[BLOCKS][BLOCK_WORDS];
static uint8_t atb[BLOCKS / 4u] __attribute__((aligned(4)));
static uint32_t first_free;
static uint32_t map[MAP_SIZE][2];
static uint32_t state[STATE_WORDS];
static uint32_t mark_stack[MARK_STACK];
static volatile uint32_t pending_exception, sched_state;
static uint32_t gc_freed, gc_runs;

/* ---- the block table and the heap ---- */
static inline uint32_t atb_get(uint32_t b) { return (atb[b >> 2] >> ((b & 3u) * 2u)) & 3u; }

static inline void atb_set(uint32_t b, uint32_t v) {
    uint32_t sh = (b & 3u) * 2u;
    uint8_t *p = &atb[b >> 2];
    *p = (uint8_t)((*p & ~(3u << sh)) | (v << sh));
}

/* Allocates n words; returns the reference, or 0. */
static MB_NOINLINE uint32_t gc_alloc(uint32_t words) {
    uint32_t n = (words + BLOCK_WORDS - 1u) / BLOCK_WORDS, run = 0;
    for (uint32_t b = first_free; b < BLOCKS; b++) {
        if (atb_get(b) != ATB_FREE) {
            run = 0;
            continue;
        }
        if (++run == n) {
            uint32_t start = b + 1u - n;
            atb_set(start, ATB_HEAD);
            for (uint32_t t = start + 1u; t <= b; t++) atb_set(t, ATB_TAIL);
            if (start == first_free) first_free = b + 1u;
            uint32_t *w = heap[start];
            for (uint32_t i = 0; i < n * BLOCK_WORDS; i++) w[i] = 0u;
            return REF(start);
        }
    }
    return 0u;
}

static inline uint32_t *obj(uint32_t ref) { return heap[BLOCK(ref)]; }

static uint32_t mark_top;

static inline void mark_word(uint32_t w) {
    if (!IS_REF(w)) return;
    uint32_t b = BLOCK(w);
    if (b >= BLOCKS || atb_get(b) != ATB_HEAD) return;
    atb_set(b, ATB_MARK);
    if (mark_top < MARK_STACK) mark_stack[mark_top++] = b;
}

static MB_NOINLINE void gc(void) {
    mark_top = 0;
    for (uint32_t i = 0; i < STATE_WORDS; i++) mark_word(state[i]);
    for (uint32_t i = 0; i < MAP_SIZE; i++) mark_word(map[i][1]);
    while (mark_top) {
        uint32_t b = mark_stack[--mark_top];
        do {
            for (uint32_t i = 0; i < BLOCK_WORDS; i++) mark_word(heap[b][i]);
            b++;
        } while (b < BLOCKS && atb_get(b) == ATB_TAIL);
    }
    uint32_t freeing = 0, freed = 0;
    for (uint32_t b = 0; b < BLOCKS; b++) {
        uint32_t v = atb_get(b);
        if (v == ATB_HEAD) {
            atb_set(b, ATB_FREE);
            freeing = 1;
            freed++;
        } else if (v == ATB_MARK) {
            atb_set(b, ATB_HEAD);
            freeing = 0;
        } else if (v == ATB_TAIL && freeing) {
            atb_set(b, ATB_FREE);
            freed++;
        } else if (v == ATB_FREE) {
            freeing = 0;
        }
    }
    first_free = 0;
    gc_freed += freed;
    gc_runs++;
}

/* ---- the globals ---- */
static inline uint32_t map_hash(uint32_t key) { return (key * 2654435761u) >> 26; }

/* Returns the slot of KEY, adding it if ADD. */
static MB_NOINLINE uint32_t *map_lookup(uint32_t key, int add) {
    uint32_t i = map_hash(key);
    for (uint32_t probes = 0; probes < MAP_SIZE; probes++, i = (i + 1u) & (MAP_SIZE - 1u)) {
        if (map[i][0] == key) return &map[i][1];
        if (map[i][0] == 0u) {
            if (!add) return 0;
            map[i][0] = key;
            map[i][1] = SMALL(0);
            return &map[i][1];
        }
    }
    return 0;
}

/* ---- the types and their methods (in flash) ---- */
enum { Q_APPEND = 11, Q_LEN = 12, Q_GET = 13, Q_SUM = 14, Q_COUNT = 21, Q_TOTAL = 22, Q_FIRST_FILLER = 100 };

typedef uint32_t (*method_fn)(uint32_t self, const uint32_t *args, uint32_t n);

static uint32_t m_list_append(uint32_t self, const uint32_t *args, uint32_t n) {
    uint32_t *l = obj(self);
    uint32_t len = UNSMALL(l[1]), cap = UNSMALL(l[2]);
    if (len == cap) { /* grows: a new array, the items copied; the old one is garbage */
        uint32_t ncap = cap ? cap * 2u : 4u;
        uint32_t arr = gc_alloc(2u + ncap);
        if (!arr) return 0u;
        l = obj(self);
        uint32_t *a = obj(arr);
        a[0] = TYPE_ARRAY;
        a[1] = SMALL(ncap);
        if (cap) {
            const uint32_t *old = obj(l[3]);
            for (uint32_t i = 0; i < len; i++) a[2u + i] = old[2u + i];
        }
        l[2] = SMALL(ncap);
        l[3] = arr;
    }
    obj(l[3])[2u + len] = n ? args[0] : SMALL(0);
    l[1] = SMALL(len + 1u);
    return SMALL(0);
}

static uint32_t m_list_len(uint32_t self, const uint32_t *args, uint32_t n) {
    (void)args;
    (void)n;
    return obj(self)[1];
}

static uint32_t m_list_get(uint32_t self, const uint32_t *args, uint32_t n) {
    const uint32_t *l = obj(self);
    uint32_t i = n ? UNSMALL(args[0]) : 0u;
    return i < UNSMALL(l[1]) ? obj(l[3])[2u + i] : SMALL(0);
}

static uint32_t m_tuple_sum(uint32_t self, const uint32_t *args, uint32_t n) {
    (void)args;
    (void)n;
    const uint32_t *t = obj(self);
    uint32_t s = 0, len = UNSMALL(t[1]);
    for (uint32_t i = 0; i < len; i++) s += UNSMALL(t[2u + i]);
    return SMALL(s);
}

static uint32_t m_tuple_get(uint32_t self, const uint32_t *args, uint32_t n) {
    const uint32_t *t = obj(self);
    uint32_t i = n ? UNSMALL(args[0]) : 0u;
    return i < UNSMALL(t[1]) ? t[2u + i] : SMALL(0);
}

struct method {
    uint32_t name;
    method_fn fn;
};

static const struct method methods[] = {
    {Q_APPEND, m_list_append}, {Q_LEN, m_list_len}, {Q_GET, m_list_get}, /* list: 0-2 */
    {Q_GET, m_tuple_get},      {Q_SUM, m_tuple_sum},                     /* tuple: 3-4 */
};

struct type {
    uint32_t name;
    uint32_t first, count; /* its methods */
};

/* indexed by type word / 4 */
static const struct type types[4] = {{0, 0, 0}, {1, 3, 2}, {2, 0, 3}, {3, 0, 0}};

/* ---- the bytecode ---- */
enum {
    OP_LOAD_INT = 0x14,
    OP_LOAD_GLOBAL = 0x1B,
    OP_LOAD_METHOD = 0x1E,
    OP_STORE_GLOBAL = 0x25,
    OP_CALL_METHOD = 0x36,
    OP_JUMP_BACK = 0x42,
    OP_JUMP_IF_FALSE = 0x44,
    OP_BUILD_TUPLE = 0x50,
    OP_LIST_NEW = 0x53,
    OP_POP = 0x59,
    OP_RETURN = 0x5B,
    OP_GC = 0x70,
    OP_LOAD_FAST = 0xB0,
    OP_STORE_FAST = 0xC0,
    OP_LT = 0xD7,
    OP_EQ = 0xD9,
    OP_AND = 0xEA,
    OP_ADD = 0xE5,
    OP_MUL = 0xF4,
    OP_MOD = 0xF8,
};

#define U2(n) (uint8_t)(((n) & 0x7Fu) | 0x80u), (uint8_t)((n) >> 7)
#define LEN(...) sizeof((const uint8_t[]){__VA_ARGS__})
#define V65535 0xFF, 0xFF, 0x03
#define V1023 0xFF, 0x07

/* lst = []; i = 0; acc = 0 */
#define P_INIT OP_LIST_NEW, OP_STORE_FAST, 2, OP_LOAD_INT, 0, OP_STORE_FAST, 0, OP_LOAD_INT, 0, OP_STORE_FAST, 1
/* while i < 22: */
#define P_HEAD OP_LOAD_FAST, 0, OP_LOAD_INT, ITERATIONS, OP_LT, OP_JUMP_IF_FALSE
/* t = (i * 7 + acc) & 1023; acc = (acc + t) & 65535; tmp = (i, t, acc); acc = (acc + tmp.sum()) & 65535 */
#define P_BODY                                                                                                         \
    OP_LOAD_FAST, 0, OP_LOAD_INT, 7, OP_MUL, OP_LOAD_FAST, 1, OP_ADD, OP_LOAD_INT, V1023, OP_AND, OP_STORE_FAST, 3,     \
        OP_LOAD_FAST, 1, OP_LOAD_FAST, 3, OP_ADD, OP_LOAD_INT, V65535, OP_AND, OP_STORE_FAST, 1, OP_LOAD_FAST, 0,      \
        OP_LOAD_FAST, 3, OP_LOAD_FAST, 1, OP_BUILD_TUPLE, 3, OP_STORE_FAST, 4, OP_LOAD_FAST, 1, OP_LOAD_FAST, 4,       \
        OP_LOAD_METHOD, Q_SUM, OP_CALL_METHOD, 0, OP_ADD, OP_LOAD_INT, V65535, OP_AND, OP_STORE_FAST, 1
/* if i % 3 == 0: lst.append((i, acc)) */
#define P_APPEND_TEST OP_LOAD_FAST, 0, OP_LOAD_INT, 3, OP_MOD, OP_LOAD_INT, 0, OP_EQ, OP_JUMP_IF_FALSE
#define P_APPEND                                                                                                       \
    OP_LOAD_FAST, 2, OP_LOAD_METHOD, Q_APPEND, OP_LOAD_FAST, 0, OP_LOAD_FAST, 1, OP_BUILD_TUPLE, 2, OP_CALL_METHOD, 1, \
        OP_POP
/* count = count + 1; total = total + lst.len() */
#define P_GLOBALS                                                                                                      \
    OP_LOAD_GLOBAL, Q_COUNT, OP_LOAD_INT, 1, OP_ADD, OP_STORE_GLOBAL, Q_COUNT, OP_LOAD_GLOBAL, Q_TOTAL, OP_LOAD_FAST,  \
        2, OP_LOAD_METHOD, Q_LEN, OP_CALL_METHOD, 0, OP_ADD, OP_STORE_GLOBAL, Q_TOTAL
/* if i % 15 == 14: gc() */
#define P_GC_TEST OP_LOAD_FAST, 0, OP_LOAD_INT, 15, OP_MOD, OP_LOAD_INT, 14, OP_EQ, OP_JUMP_IF_FALSE
#define P_GC OP_GC
/* i = i + 1 */
#define P_INC OP_LOAD_FAST, 0, OP_LOAD_INT, 1, OP_ADD, OP_STORE_FAST, 0
/* gc(); return acc + total */
#define P_END OP_GC, OP_LOAD_FAST, 1, OP_LOAD_GLOBAL, Q_TOTAL, OP_ADD, OP_RETURN

#define BODY_BYTES                                                                                                     \
    (LEN(P_BODY) + LEN(P_APPEND_TEST) + 2u + LEN(P_APPEND) + LEN(P_GLOBALS) + LEN(P_GC_TEST) + 2u + LEN(P_GC) +        \
     LEN(P_INC) + 1u + 2u)
#define LOOP_BYTES (LEN(P_HEAD) + 2u + BODY_BYTES)

static const uint8_t program[] = {
    P_INIT,    P_HEAD,    U2(BODY_BYTES), P_BODY, P_APPEND_TEST, U2(LEN(P_APPEND)), P_APPEND, P_GLOBALS,
    P_GC_TEST, U2(LEN(P_GC)), P_GC,       P_INC,  OP_JUMP_BACK,  U2(LOOP_BYTES),    P_END,
};

static inline uint32_t operand(const uint8_t **ip) {
    uint32_t v = 0, shift = 0, b;
    do {
        b = *(*ip)++;
        v |= (b & 0x7Fu) << shift;
        shift += 7u;
    } while (b & 0x80u);
    return v;
}

#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Woverride-init"

/* Runs the program; returns its result object, or 0 on an error. */
static MB_NOINLINE uint32_t run(const uint8_t *code) {
    static const void *const table[256] = {
        [0 ... 255] = &&op_bad,
        [OP_LOAD_INT] = &&op_load_int,
        [OP_LOAD_GLOBAL] = &&op_load_global,
        [OP_LOAD_METHOD] = &&op_load_method,
        [OP_STORE_GLOBAL] = &&op_store_global,
        [OP_CALL_METHOD] = &&op_call_method,
        [OP_JUMP_BACK] = &&op_jump_back,
        [OP_JUMP_IF_FALSE] = &&op_jump_if_false,
        [OP_BUILD_TUPLE] = &&op_build_tuple,
        [OP_LIST_NEW] = &&op_list_new,
        [OP_POP] = &&op_pop,
        [OP_RETURN] = &&op_return,
        [OP_GC] = &&op_gc,
        [OP_LOAD_FAST] = &&op_load_fast,
        [OP_STORE_FAST] = &&op_store_fast,
        [OP_LT] = &&op_lt,
        [OP_EQ] = &&op_eq,
        [OP_AND] = &&op_and,
        [OP_ADD] = &&op_add,
        [OP_MUL] = &&op_mul,
        [OP_MOD] = &&op_mod,
    };
    const uint8_t *ip = code;
    uint32_t *sp = state - 1;                  /* the value stack grows up */
    uint32_t *fastn = &state[STATE_WORDS - 1u]; /* local i is fastn[-i] */
    uint32_t a, b, *slot;

#define DISPATCH() goto *table[*ip++]
    DISPATCH();
op_load_int:
    *++sp = SMALL(operand(&ip));
    DISPATCH();
op_load_fast:
    a = operand(&ip);
    *++sp = fastn[-(int32_t)a];
    DISPATCH();
op_store_fast:
    a = operand(&ip);
    fastn[-(int32_t)a] = *sp--;
    DISPATCH();
op_load_global:
    slot = map_lookup(operand(&ip), 0);
    if (!slot) return 0u;
    *++sp = *slot;
    DISPATCH();
op_store_global:
    slot = map_lookup(operand(&ip), 1);
    if (!slot) return 0u;
    *slot = *sp--;
    DISPATCH();
op_add:
    b = *sp--;
    *sp = SMALL(UNSMALL(*sp) + UNSMALL(b));
    DISPATCH();
op_mul:
    b = *sp--;
    *sp = SMALL(UNSMALL(*sp) * UNSMALL(b));
    DISPATCH();
op_and:
    b = *sp--;
    *sp = *sp & b;
    DISPATCH();
op_mod:
    b = *sp--;
    if (UNSMALL(b) == 0u) return 0u;
    *sp = SMALL(UNSMALL(*sp) % UNSMALL(b));
    DISPATCH();
op_lt:
    b = *sp--;
    *sp = SMALL(UNSMALL(*sp) < UNSMALL(b));
    DISPATCH();
op_eq:
    b = *sp--;
    *sp = SMALL(*sp == b);
    DISPATCH();
op_jump_if_false:
    a = operand(&ip);
    if (*sp-- == SMALL(0)) ip += a;
    DISPATCH();
op_jump_back:
    a = operand(&ip);
    ip -= a;
    if (pending_exception || sched_state) return 0u; /* the flags interrupts would set */
    DISPATCH();
op_build_tuple:
    a = operand(&ip);
    b = gc_alloc(2u + a);
    if (!b) return 0u;
    slot = obj(b);
    slot[0] = TYPE_TUPLE;
    slot[1] = SMALL(a);
    for (uint32_t i = a; i-- > 0;) slot[2u + i] = *sp--;
    *++sp = b;
    DISPATCH();
op_list_new:
    b = gc_alloc(4u);
    if (!b) return 0u;
    slot = obj(b);
    slot[0] = TYPE_LIST;
    slot[1] = SMALL(0);
    slot[2] = SMALL(0);
    slot[3] = SMALL(0);
    *++sp = b;
    DISPATCH();
op_load_method: {
    uint32_t name = operand(&ip), self = *sp;
    if (!IS_REF(self)) return 0u;
    const struct type *t = &types[obj(self)[0] >> 2];
    uint32_t m = t->first, end = t->first + t->count;
    while (m < end && methods[m].name != name) m++;
    if (m == end) return 0u;
    *sp = SMALL(m);
    *++sp = self;
    DISPATCH();
}
op_call_method: {
    uint32_t n = operand(&ip);
    uint32_t *base = sp - n - 1u; /* method, self, args */
    uint32_t r = methods[UNSMALL(base[0])].fn(base[1], base + 2, n);
    if (!r) return 0u;
    sp = base;
    *sp = r;
    DISPATCH();
}
op_pop:
    sp--;
    DISPATCH();
op_gc:
    gc();
    DISPATCH();
op_return:
    return *sp;
op_bad:
    return 0u;
#undef DISPATCH
}

#pragma GCC diagnostic pop

/* ---- the kernel ---- */
static uint32_t expected_result, expected_list[ITERATIONS], expected_len, last_result;

static void reset(void) {
    for (uint32_t i = 0; i < sizeof atb / 4u; i++) ((uint32_t *)atb)[i] = 0u;
    first_free = 0;
    for (uint32_t i = 0; i < MAP_SIZE; i++) map[i][0] = map[i][1] = 0u;
    for (uint32_t i = 0; i < STATE_WORDS; i++) state[i] = SMALL(0);
    /* other globals, so the probes collide */
    for (uint32_t k = 0; k < 24u; k++) *map_lookup(Q_FIRST_FILLER + k * 7u, 1) = SMALL(k);
    *map_lookup(Q_COUNT, 1) = SMALL(0);
    *map_lookup(Q_TOTAL, 1) = SMALL(0);
    gc_freed = gc_runs = 0u;
}

void system_interpreter_init(void) {
    /* the second, plain path: the program in C */
    uint32_t acc = 0, total = 0, len = 0;
    for (uint32_t i = 0; i < ITERATIONS; i++) {
        uint32_t t = (i * 7u + acc) & 1023u;
        acc = (acc + t) & 65535u;
        acc = (acc + i + t + acc) & 65535u;
        if (i % 3u == 0u) expected_list[len++] = (i << 16) | acc;
        total += len;
    }
    expected_len = len;
    expected_result = SMALL(acc + total);
    reset();
}

uint32_t system_interpreter_call(void) {
    reset();
    uint32_t r = run(program);
    uint32_t h = mb_mix(MB_SEED, r);
    h = mb_mix(h, gc_freed | (gc_runs << 24));
    h = mb_sum_words(h, &map[0][0], 2u * MAP_SIZE);
    h = mb_sum_words(h, (const uint32_t *)atb, sizeof atb / 4u);
    last_result = h;
    return h;
}

int system_interpreter_verify(void) {
    reset();
    if (run(program) != expected_result) return 0;
    /* the list, local 2, and its items */
    uint32_t lst = state[STATE_WORDS - 1u - 2u];
    if (!IS_REF(lst) || atb_get(BLOCK(lst)) != ATB_HEAD) return 0;
    const uint32_t *l = obj(lst);
    if (l[0] != TYPE_LIST || UNSMALL(l[1]) != expected_len) return 0;
    const uint32_t *items = obj(l[3]);
    for (uint32_t i = 0; i < expected_len; i++) {
        const uint32_t *t = obj(items[2u + i]);
        if (atb_get(BLOCK(items[2u + i])) != ATB_HEAD || t[0] != TYPE_TUPLE) return 0;
        if (((UNSMALL(t[2]) << 16) | UNSMALL(t[3])) != expected_list[i]) return 0;
    }
    /* the table after the last collection: no marks left, every tail behind a head or a tail */
    for (uint32_t b = 0; b < BLOCKS; b++) {
        uint32_t v = atb_get(b);
        if (v == ATB_MARK || (v == ATB_TAIL && (b == 0 || atb_get(b - 1u) == ATB_FREE))) return 0;
    }
    return system_interpreter_call() == last_result;
}
