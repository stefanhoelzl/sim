/* S6 `calls` (membench-system): the patterns `call-frames`, `context-save`, `pointer-dispatch`, and `fill` (guard
 * words).
 *
 * The table's items and their code:
 * - S1 to S5's operations, small: a ring put and get (S2), a queue send and receive of 8-byte records (S1), a sorted
 *   insert into and a pop from an 8-node list (S3), a pool allocation and release (S4), and a big-endian field read
 *   with a short checksum (S5); each touches only a few words, so most of a call's accesses are frames;
 * - called 3-6 frames deep: `api_call` (1) loads the device from the device table and its operations table, both in
 *   flash, and calls the driver's operation indirectly (2); the driver takes the device's lock in `critical` (3),
 *   which calls the work function through the pointer in the device's RAM data (4); some work functions call a leaf
 *   (5), and `forward` calls `api_call` again from inside a driver (up to 6 and more); every function is
 *   `noipa` and keeps its arguments live across its call, so each non-leaf one stores and loads its saved registers
 *   with one store-multiple and one load-multiple (`call-frames`);
 * - a device table in flash and function pointers in RAM: `devices` and the `*_ops` tables are `static const`; the
 *   work pointers are in `struct dev_data`, written by init (`pointer-dispatch`: device, operations, function, data);
 * - a switch stores 10 words to a save area and loads the next: `ctx_switch` is a function, not an exception; it
 *   stores sp, r4-r11, and lr with one STM to the outgoing context and loads the incoming one with one LDM
 *   (`context-save`); three tasks with stacks of 1 KB each take turns with the call's own context, one operation per
 *   turn;
 * - checks 4 guard words: every call paints 4 guard words at the bottom of each task's stack (`fill`), and every
 *   switch away from a task loads them to check them.
 * Verify checks the guard words, the data structures' invariants, and every task's operation count. */
#include "membench.h"
#include "membench_common.h"

#define TASKS 3u
#define STACK_WORDS 256u
#define GUARD_WORDS 4u
#define GUARD 0xDEADBEEFu
#define ROUNDS 40u

/* ---- the context switch ---- */
struct context {
    uint32_t words[10]; /* sp, r4-r11, lr */
};

/* Stores sp, r4-r11, and lr to SAVE, loads them from LOAD, and returns into the loaded context. */
__attribute__((naked, noinline)) static void ctx_switch(__attribute__((unused)) struct context *save,
                                                         __attribute__((unused)) const struct context *load) {
    __asm volatile("mov r2, sp\n"
                   "stmia r0, {r2, r4-r11, lr}\n"
                   "ldmia r1, {r2, r4-r11, lr}\n"
                   "mov sp, r2\n"
                   "bx lr\n");
}

struct task {
    struct context ctx;
    uint32_t result;
    uint32_t ops;
    uint32_t seed;
    uint32_t guard_failures;
};

static uint32_t stacks[TASKS][STACK_WORDS] __attribute__((aligned(8)));
static struct task tasks[TASKS];
static struct context main_ctx;
static uint32_t current;

/* ---- the devices ---- */
struct device;
struct dev_data_s;
typedef uint32_t (*op_fn)(const struct device *d, uint32_t a, uint32_t b);
typedef uint32_t (*work_fn)(struct dev_data_s *dd, uint32_t a, uint32_t b);

struct device_ops {
    op_fn op[2];
};

struct device {
    const struct device_ops *ops;
    struct dev_data_s *data;
    const uint32_t *config;
};

struct dev_data_s {
    uint32_t lock;
    work_fn work[2]; /* in RAM: written by init */
    uint32_t calls;
    uint32_t state[24];
};

enum { DEV_RING, DEV_QUEUE, DEV_LIST, DEV_POOL, DEV_FIELD, DEVICES };

static struct dev_data_s dev_data[DEVICES];
static const uint32_t dev_config[DEVICES][2] = {{63u, 1u}, {7u, 2u}, {8u, 3u}, {8u, 4u}, {32u, 5u}};

static MB_NOIPA uint32_t api_call(uint32_t dev, uint32_t op, uint32_t a, uint32_t b);

/* The lock: an exclusive pair on the device's lock word; then the work through the RAM pointer. */
static MB_NOIPA uint32_t critical(struct dev_data_s *dd, uint32_t k, uint32_t a, uint32_t b) {
    uint32_t prev = __atomic_exchange_n(&dd->lock, 1u, __ATOMIC_ACQUIRE);
    uint32_t r = dd->work[k](dd, a, b);
    __atomic_store_n(&dd->lock, prev, __ATOMIC_RELEASE);
    dd->calls++;
    return r ^ (prev << 31) ^ (k << 30) ^ a;
}

/* The drivers' operations: the second level, called through the operations table. */
static MB_NOIPA uint32_t drv_op0(const struct device *d, uint32_t a, uint32_t b) {
    uint32_t r = critical(d->data, 0u, a & d->config[0], b);
    return r + d->config[1] + a;
}

static MB_NOIPA uint32_t drv_op1(const struct device *d, uint32_t a, uint32_t b) {
    uint32_t r = critical(d->data, 1u, a & d->config[0], b);
    return r - d->config[1] + b;
}

static const struct device_ops ring_ops = {{drv_op0, drv_op1}};
static const struct device_ops queue_ops = {{drv_op0, drv_op1}};
static const struct device_ops list_ops = {{drv_op1, drv_op0}};
static const struct device_ops pool_ops = {{drv_op0, drv_op1}};
static const struct device_ops field_ops = {{drv_op1, drv_op0}};

static const struct device devices[DEVICES] = {
    {&ring_ops, &dev_data[DEV_RING], dev_config[DEV_RING]},
    {&queue_ops, &dev_data[DEV_QUEUE], dev_config[DEV_QUEUE]},
    {&list_ops, &dev_data[DEV_LIST], dev_config[DEV_LIST]},
    {&pool_ops, &dev_data[DEV_POOL], dev_config[DEV_POOL]},
    {&field_ops, &dev_data[DEV_FIELD], dev_config[DEV_FIELD]},
};

/* ---- the work functions ---- */
/* ring: state[0] head, state[1] tail, state[2..17] 64 bytes */
static MB_NOIPA uint32_t ring_put1(struct dev_data_s *dd, uint32_t byte) {
    uint32_t head = dd->state[0];
    if (head - dd->state[1] >= 64u) return 0u;
    ((uint8_t *)&dd->state[2])[head & 63u] = (uint8_t)byte;
    dd->state[0] = head + 1u;
    return 1u;
}

static MB_NOIPA uint32_t ring_put(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    uint32_t n = ring_put1(dd, a);
    n += ring_put1(dd, b);
    return n + (a ^ b);
}

static MB_NOIPA uint32_t ring_get(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    uint32_t tail = dd->state[1], r = b;
    for (uint32_t i = 0; i < 3u && tail != dd->state[0]; i++, tail++)
        r = (r << 8) | ((const uint8_t *)&dd->state[2])[tail & 63u];
    dd->state[1] = tail;
    return r ^ a;
}

/* queue: state[0] head, state[1] tail, state[2] count, state[4..19] 8 slots of 2 words */
static MB_NOIPA uint32_t queue_send(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    if (dd->state[2] >= 8u) return 0u;
    uint32_t head = dd->state[0];
    dd->state[4u + 2u * head] = a;
    dd->state[5u + 2u * head] = b;
    dd->state[0] = (head + 1u) & 7u;
    dd->state[2]++;
    return 1u;
}

static MB_NOIPA uint32_t queue_receive(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    if (dd->state[2] == 0u) return a ^ b;
    uint32_t tail = dd->state[1];
    uint32_t r = dd->state[4u + 2u * tail] * 3u + dd->state[5u + 2u * tail];
    dd->state[1] = (tail + 1u) & 7u;
    dd->state[2]--;
    return r;
}

/* list: state[0] head index (8 = none), state[1] count, state[8 + i] key of node i, state[16 + i] next */
static MB_NOIPA uint32_t list_find_slot(struct dev_data_s *dd) {
    uint32_t used = 0;
    for (uint32_t i = dd->state[0]; i < 8u; i = dd->state[16u + i]) used |= 1u << i;
    for (uint32_t i = 0; i < 8u; i++)
        if (!(used & (1u << i))) return i;
    return 8u;
}

static MB_NOIPA uint32_t list_insert(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    uint32_t n = list_find_slot(dd);
    if (n >= 8u) return 0u;
    uint32_t key = (a * 2654435761u + b) >> 20;
    dd->state[8u + n] = key;
    uint32_t prev = 8u, cur = dd->state[0];
    while (cur < 8u && dd->state[8u + cur] <= key) {
        prev = cur;
        cur = dd->state[16u + cur];
    }
    dd->state[16u + n] = cur;
    if (prev < 8u) dd->state[16u + prev] = n;
    else dd->state[0] = n;
    dd->state[1]++;
    return key;
}

static MB_NOIPA uint32_t list_pop(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    uint32_t head = dd->state[0];
    if (head >= 8u) return a + b;
    dd->state[0] = dd->state[16u + head];
    dd->state[1]--;
    return dd->state[8u + head];
}

/* pool: state[0] free head index (8 = none), state[8 + i] next free, state[16 + i] the block's word */
static MB_NOIPA uint32_t pool_alloc(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    uint32_t i = dd->state[0];
    if (i >= 8u) return 0xFFu;
    dd->state[0] = dd->state[8u + i];
    dd->state[16u + i] = a ^ b;
    return i;
}

static MB_NOIPA uint32_t pool_free(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    uint32_t i = (a + b) & 7u;
    for (uint32_t k = dd->state[0]; k < 8u; k = dd->state[8u + k])
        if (k == i) return 0xFEu; /* already free */
    dd->state[8u + i] = dd->state[0];
    dd->state[0] = i;
    return dd->state[16u + i];
}

/* field: state[0..7] a 32-byte header */
static MB_NOIPA uint32_t field_get_be16(const uint8_t *p) {
    uint32_t x = p[0], y = p[1];
    MB_KEEP(x);
    MB_KEEP(y);
    return (x << 8) | y;
}

static MB_NOIPA uint32_t field_read(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    const uint8_t *hdr = (const uint8_t *)dd->state;
    uint32_t off = a & 30u;
    uint32_t v = field_get_be16(hdr + off);
    return v + field_get_be16(hdr + ((off + 2u + (b & 3u)) & 30u));
}

/* forward: reads a field and sends it on through the queue's API, from inside a driver */
static MB_NOIPA uint32_t field_forward(struct dev_data_s *dd, uint32_t a, uint32_t b) {
    uint32_t v = field_read(dd, a, b);
    uint32_t r = api_call(DEV_QUEUE, 0u, v, b);
    return v ^ (r << 16) ^ a;
}

static MB_NOIPA uint32_t api_call(uint32_t dev, uint32_t op, uint32_t a, uint32_t b) {
    const struct device *d = &devices[dev];
    uint32_t r = d->ops->op[op](d, a, b);
    return r ^ (a << 3) ^ (b >> 2) ^ dev;
}

/* ---- the tasks ---- */
static MB_NOIPA void task_yield(struct task *t, uint32_t index) {
    const uint32_t *guard = stacks[index];
    for (uint32_t i = 0; i < GUARD_WORDS; i++)
        if (guard[i] != GUARD) t->guard_failures++;
    ctx_switch(&t->ctx, &main_ctx);
}

static MB_NOIPA uint32_t task_op(struct task *t, uint32_t index) {
    uint32_t r = mb_rand(&t->seed);
    uint32_t dev = (r >> 4) % DEVICES, op = (r >> 8) & 1u;
    uint32_t a = r >> 12, b = (r ^ index) & 0x3FFu;
    return api_call(dev, op, a, b) ^ index;
}

static __attribute__((noreturn)) void task_entry(void) {
    for (;;) {
        uint32_t index = current;
        struct task *t = &tasks[index];
        uint32_t r = task_op(t, index);
        t->result = mb_mix(t->result, r);
        t->ops++;
        task_yield(t, index);
    }
}

static void reset(void) {
    for (uint32_t i = 0; i < TASKS; i++) {
        struct task *t = &tasks[i];
        for (uint32_t k = 0; k < 10u; k++) t->ctx.words[k] = 0u;
        t->ctx.words[0] = (uint32_t)&stacks[i][STACK_WORDS];
        t->ctx.words[9] = (uint32_t)task_entry;
        t->result = MB_SEED + i;
        t->ops = 0u;
        t->seed = 0xCA11u + i * 0x1000u;
        t->guard_failures = 0u;
        for (uint32_t k = 0; k < GUARD_WORDS; k++) stacks[i][k] = GUARD; /* the guard words: painted */
    }
    for (uint32_t d = 0; d < DEVICES; d++) {
        struct dev_data_s *dd = &dev_data[d];
        dd->lock = 0u;
        dd->calls = 0u;
        for (uint32_t k = 0; k < 24u; k++) dd->state[k] = 0u;
    }
    dev_data[DEV_LIST].state[0] = 8u;
    dev_data[DEV_POOL].state[0] = 0u;
    for (uint32_t i = 0; i < 8u; i++) dev_data[DEV_POOL].state[8u + i] = i + 1u;
    uint8_t *hdr = (uint8_t *)dev_data[DEV_FIELD].state;
    for (uint32_t i = 0; i < 32u; i++) hdr[i] = (uint8_t)(MB_HASH(i) >> 24);
}

void system_calls_init(void) {
    dev_data[DEV_RING].work[0] = ring_put;
    dev_data[DEV_RING].work[1] = ring_get;
    dev_data[DEV_QUEUE].work[0] = queue_send;
    dev_data[DEV_QUEUE].work[1] = queue_receive;
    dev_data[DEV_LIST].work[0] = list_insert;
    dev_data[DEV_LIST].work[1] = list_pop;
    dev_data[DEV_POOL].work[0] = pool_alloc;
    dev_data[DEV_POOL].work[1] = pool_free;
    dev_data[DEV_FIELD].work[0] = field_read;
    dev_data[DEV_FIELD].work[1] = field_forward;
    reset();
}

static uint32_t last_result;

uint32_t system_calls_call(void) {
    reset();
    for (uint32_t r = 0; r < ROUNDS; r++)
        for (uint32_t i = 0; i < TASKS; i++) {
            current = i;
            ctx_switch(&main_ctx, &tasks[i].ctx);
        }
    uint32_t h = MB_SEED;
    for (uint32_t i = 0; i < TASKS; i++) h = mb_mix(mb_mix(h, tasks[i].result), tasks[i].ops);
    for (uint32_t d = 0; d < DEVICES; d++) {
        h = mb_mix(h, dev_data[d].calls);
        h = mb_sum_words(h, dev_data[d].state, 24u);
    }
    last_result = h;
    return h;
}

int system_calls_verify(void) {
    uint32_t calls = 0;
    for (uint32_t i = 0; i < TASKS; i++) {
        if (tasks[i].ops != ROUNDS || tasks[i].guard_failures) return 0;
        for (uint32_t k = 0; k < GUARD_WORDS; k++)
            if (stacks[i][k] != GUARD) return 0;
    }
    for (uint32_t d = 0; d < DEVICES; d++) {
        if (dev_data[d].lock) return 0;
        calls += dev_data[d].calls;
    }
    if (calls < TASKS * ROUNDS) return 0; /* forwards add calls */
    const uint32_t *rs = dev_data[DEV_RING].state, *qs = dev_data[DEV_QUEUE].state, *ls = dev_data[DEV_LIST].state;
    if (rs[0] - rs[1] > 64u || qs[2] > 8u || ((qs[1] + qs[2]) & 7u) != qs[0]) return 0;
    uint32_t n = 0, last = 0;
    for (uint32_t i = ls[0]; i < 8u; i = ls[16u + i], n++) {
        if (n > 8u || ls[8u + i] < last) return 0;
        last = ls[8u + i];
    }
    if (n != ls[1]) return 0;
    return system_calls_call() == last_result;
}
