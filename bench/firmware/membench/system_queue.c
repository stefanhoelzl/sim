/* S1 `queue` (membench-system): the patterns `record-queue` and `atomic-update`.
 *
 * The table's items and their code:
 * - four queues of 16 slots, records of 4, 12, 32, and 220 B: `queues[4]`, each a header (`struct queue`) and its
 *   slot storage in `storage`, 16 x (4 + 12 + 32 + 220) B = 4 288 B;
 * - copy in, copy out: `copy_words`, a loop of word loads and stores (1 to 55 words, ThreadX's form), into the slot
 *   at the write index and out of the slot at the read index;
 * - header RMW: the count, the indices, and the counters of `struct queue` are loaded and stored per message (5-10
 *   word accesses), the count by `atomic_add`, an exclusive load and store retried on failure (`atomic-update`); the
 *   receiver's waiting flag is a byte taken by a byte-wide exclusive pair on the same header (Embassy's mix);
 * - half the sends straight to a waiting receiver: on odd rounds a receiver waits on every queue, and `queue_send`
 *   copies the record once, into the receiver's buffer, instead of twice;
 * - no blocking: a send to a full queue and a receive from an empty one return 0, and the kernel counts them.
 * The messages come from a source pool in RAM, set up by init; the first word of each sent record is stamped with
 * its queue, round, and source index. Verify checks the queues' end state, then runs the same sequence again with
 * checks: every record received, from a slot or straight from a send, equals its source. */
#include "membench.h"
#include "membench_common.h"

#define QUEUES 4u
#define SLOTS 16u
#define ROUNDS 36u
#define SOURCES 4u /* source records per queue */
#define MAX_WORDS 55u

struct queue {
    uint32_t count;      /* messages waiting, updated by exclusives */
    uint32_t head;       /* write index */
    uint32_t tail;       /* read index */
    uint32_t words;      /* record size in words */
    uint32_t *slots;     /* SLOTS x words */
    uint32_t *receiver;  /* a waiting receiver's buffer */
    uint8_t waiting;     /* 1 while a receiver waits, taken by a byte-wide exclusive */
    uint8_t pad[3];
    uint32_t sent, received, full, empty;
};

static const uint32_t record_words[QUEUES] = {1u, 3u, 8u, 55u};

static uint32_t storage[SLOTS * (1u + 3u + 8u + 55u)];
static uint32_t sources[QUEUES][SOURCES][MAX_WORDS];
static uint32_t receive_buf[QUEUES][MAX_WORDS];
static struct queue queues[QUEUES];

/* An exclusive load and store of one word, retried on failure. */
static inline void atomic_add(uint32_t *p, int32_t d) { __atomic_fetch_add(p, (uint32_t)d, __ATOMIC_RELAXED); }

/* Takes the waiting flag: a byte-wide exclusive exchange; returns the old value. */
static inline uint8_t take_waiting(uint8_t *p) { return __atomic_exchange_n(p, 0u, __ATOMIC_RELAXED); }

static inline void copy_words(uint32_t *dst, const uint32_t *src, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) dst[i] = src[i];
}

static MB_NOINLINE int queue_send(struct queue *q, const uint32_t *rec) {
    uint32_t n = q->words;
    if (take_waiting(&q->waiting)) {
        copy_words(q->receiver, rec, n); /* straight to the receiver: one copy */
        q->sent++;
        q->received++;
        return 2;
    }
    if (q->count >= SLOTS) {
        q->full++;
        return 0;
    }
    uint32_t head = q->head;
    copy_words(q->slots + head * n, rec, n);
    q->head = (head + 1u) & (SLOTS - 1u);
    atomic_add(&q->count, 1);
    q->sent++;
    return 1;
}

static MB_NOINLINE int queue_receive(struct queue *q, uint32_t *dst) {
    if (q->count == 0u) {
        q->empty++;
        return 0;
    }
    uint32_t n = q->words, tail = q->tail;
    copy_words(dst, q->slots + tail * n, n);
    q->tail = (tail + 1u) & (SLOTS - 1u);
    atomic_add(&q->count, -1);
    q->received++;
    return 1;
}

static void queues_reset(void) {
    uint32_t *base = storage;
    for (uint32_t i = 0; i < QUEUES; i++) {
        struct queue *q = &queues[i];
        q->count = q->head = q->tail = 0u;
        q->words = record_words[i];
        q->slots = base;
        q->receiver = receive_buf[i];
        q->waiting = 0u;
        q->sent = q->received = q->full = q->empty = 0u;
        base += SLOTS * record_words[i];
    }
}

static uint32_t record_hash(uint32_t h, const uint32_t *r, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) h = mb_mix(h, r[i]);
    return h;
}

void system_queue_init(void) {
    uint32_t s = 0x51u;
    for (uint32_t q = 0; q < QUEUES; q++)
        for (uint32_t k = 0; k < SOURCES; k++)
            for (uint32_t i = 0; i < MAX_WORDS; i++) sources[q][k][i] = mb_rand(&s);
    queues_reset();
}

/* A received record matches its source: the stamp names queue I, a round of the call, and the source index that round
 * uses; the other words equal that source's. */
static int record_matches(uint32_t i, const uint32_t *rec, uint32_t n) {
    uint32_t r = (rec[0] >> 8) & 0xFFFFu, k = rec[0] & 0xFFu;
    if ((rec[0] >> 24) != i || k != (r + i) % SOURCES || r >= ROUNDS) return 0;
    for (uint32_t w = 1; w < n; w++)
        if (rec[w] != sources[i][k][w]) return 0;
    return 1;
}

/* The call's sequence; with CHECK, every record received is compared with its source (verify's rerun). */
static inline __attribute__((always_inline)) uint32_t queue_run(int check, int *ok) {
    uint32_t h = MB_SEED;
    queues_reset();
    for (uint32_t r = 0; r < ROUNDS; r++) {
        for (uint32_t i = 0; i < QUEUES; i++) {
            struct queue *q = &queues[i];
            uint32_t k = (r + i) % SOURCES;
            uint32_t *src = sources[i][k];
            src[0] = (i << 24) | (r << 8) | k; /* the producer stamps the record */
            if (r & 1u) q->waiting = 1u;  /* a receiver waits on odd rounds */
            int how = queue_send(q, src);
            h = mb_mix(h, (uint32_t)how);
            if (how == 2) {
                h = record_hash(h, q->receiver, q->words);
                if (check && !record_matches(i, q->receiver, q->words)) *ok = 0;
            }
            /* the consumer is idle for the first 32 rounds, so the queue fills, then drains five per round */
            uint32_t drain = r >= 32u ? 5u : 0u;
            for (uint32_t d = 0; d < drain; d++) {
                int got = queue_receive(q, receive_buf[i]);
                h = mb_mix(h, (uint32_t)got);
                if (got) {
                    h = record_hash(h, receive_buf[i], q->words);
                    if (check && !record_matches(i, receive_buf[i], q->words)) *ok = 0;
                }
            }
        }
    }
    for (uint32_t i = 0; i < QUEUES; i++) {
        struct queue *q = &queues[i];
        h = mb_mix(h, q->count);
        h = mb_mix(h, q->head | (q->tail << 8));
        h = mb_mix(h, q->sent ^ (q->received << 8) ^ (q->full << 16) ^ (q->empty << 24));
    }
    return h;
}

uint32_t system_queue_call(void) {
    int ok = 1;
    return queue_run(0, &ok);
}

int system_queue_verify(void) {
    /* the end state of the last call */
    for (uint32_t i = 0; i < QUEUES; i++) {
        const struct queue *q = &queues[i];
        if (q->count > SLOTS || ((q->tail + q->count) & (SLOTS - 1u)) != q->head) return 0;
        if (q->sent != q->received + q->count) return 0;
        if (q->sent + q->full != ROUNDS || q->full == 0u || q->empty == 0u) return 0;
    }
    /* the same sequence again, every received record checked against its source */
    int ok = 1;
    queue_run(1, &ok);
    return ok;
}
