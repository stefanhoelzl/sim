/* K2 `deadline` (sigbench): `deadline-compare` and `deferred-write` (specs/planned/connections/signal-report.md at
 * 7363a2d4d, "Benchmarks and kernels"). Firmware's polled forms: the head of a timeout list against a counter in lwIP's
 * NO_SYS loop, OpenThread's main loop, pico's busy_wait_until (P1, P12, H6); Cube's LPTIM driver polls ARROK and
 * CMPxOK; Embassy polls CMPOK (R3).
 *
 * The table's items and their code:
 * - a sorted list of 8-32 deadlines in timer ticks: `nodes`, 24 deadlines, held in two sorted lists of node indices;
 * - firmware writes the earliest into a compare, clamped to a 16-bit range, far ones taking intermediate matches:
 *   the fast list's timer, TIM0, counts 20 MHz ticks of the bench clock (PSC 7) with a 16-bit period (ARR 0xFFFF);
 *   `fast_arm` writes the head's deadline, or the last match plus CLAMP when the head is further, into CCR;
 * - it polls the match flag and runs the due nodes: CCIF in TIM0.SR, with the capture of the match (CAPSEL 1);
 * - it adds nearer ones (the compare moves earlier) and cancels (later): each node's action adds or cancels a node of
 *   either list, and an action on the other list's head rewrites that list's armed compare;
 * - a quarter go to a second timer on a 32.768 kHz clock: TIM3 with 6 of the 24 nodes, whose compare write sets CMPOK
 *   2-3 slow cycles later, polled, and checked against TIM0's count; no compare is written while one is unacknowledged;
 * - its bus clock firmware gates off while its list is empty: CLK.ENR's bit 3.
 * Each deadline is a count from its timer's start, so the run is the same from any instant. The checksum folds in each
 * list's captures, which equal its deadlines, and the order its nodes ran; never a counter read. A compare written
 * behind the count, read before the write, fails the self-check, as does a CMPOK delay outside 2 to 3 slow cycles. */
#include "membench_common.h"
#include "sigbench.h"

#define FAST_PSC 7u           /* 20 MHz ticks: 8 bench cycles each */
#define FAST_MASK 0xFFFFu     /* the fast timer's 16-bit range */
#define CLAMP 0xF000u         /* the furthest compare ahead of the last match, in fast ticks */
#define FAST_MARGIN 16u       /* fast ticks a compare must be ahead of the count at its write */
#define SLOW_MARGIN 2u        /* slow ticks a compare must be ahead of the count at its write */
/* CMPOK's delay in fast ticks, from TIM0's count read before the write to its count read when the flag is seen: 2 slow
 * cycles are 1 220.7 fast ticks, 3 are 1 831.1; the upper bound adds the poll's latency, a fast match's handling. */
#define CMPOK_MIN 1216u
#define CMPOK_MAX 2048u
#define SLOW_GATE (1u << 3)   /* CLK.ENR's bit of TIM3 */

enum { FAST, SLOW };
enum { NONE, ADD, CANCEL };

struct node {
    uint32_t deadline; /* ticks of its list's timer from the timer's start */
    uint8_t list;
    uint8_t initial;   /* in its list at the start, else added by an action */
    uint8_t action;
    uint8_t arg;       /* the node the action adds or cancels */
};

/* The script: 16 fast and 8 slow deadlines, about 5 ms. Fast ticks are 8 bench cycles, slow ones 4 882.8; the comments
 * give each deadline's instant in bench cycles. The actions across lists are at least 9 000 cycles from the deadlines
 * they move, so the slow clock's phase at the start, up to one slow tick, never reorders them. */
#define NODES 24u
static const struct node nodes[NODES] = {
    /*  0 A  */ {2000u, FAST, 1, NONE, 0},      /*  16 000 */
    /*  1 B  */ {4000u, FAST, 1, NONE, 0},      /*  32 000 */
    /*  2 C  */ {6000u, FAST, 1, ADD, 3},       /*  48 000: a nearer node of its own list */
    /*  3 M1 */ {8000u, FAST, 0, NONE, 0},      /*  64 000 */
    /*  4 D  */ {10000u, FAST, 1, ADD, 18},     /*  80 000: the slow compare moves earlier, 40 to 30 */
    /*  5 E  */ {12000u, FAST, 1, CANCEL, 6},   /*  96 000: cancels the next */
    /*  6 F  */ {14000u, FAST, 1, NONE, 0},     /* 112 000, cancelled */
    /*  7 G  */ {18000u, FAST, 1, NONE, 0},     /* 144 000 */
    /*  8 H  */ {22000u, FAST, 1, NONE, 0},     /* 176 000 */
    /*  9 M2 */ {26000u, FAST, 0, NONE, 0},     /* 208 000 */
    /* 10 I  */ {28000u, FAST, 1, NONE, 0},     /* 224 000 */
    /* 11 J  */ {30000u, FAST, 1, CANCEL, 20},  /* 240 000: the slow compare moves later, 54 to 58 */
    /* 12 P  */ {38000u, FAST, 1, NONE, 0},     /* 304 000, cancelled */
    /* 13 K  */ {94000u, FAST, 1, ADD, 23},     /* 752 000: the slow timer's gate on again */
    /* 14 L  */ {96000u, FAST, 1, NONE, 0},     /* 768 000 */
    /* 15 N  */ {98000u, FAST, 1, NONE, 0},     /* 784 000 */
    /* 16 S0 */ {12u, SLOW, 1, CANCEL, 17},     /*  53 700 to  58 600 */
    /* 17 S6 */ {25u, SLOW, 1, NONE, 0},        /* cancelled */
    /* 18 S4 */ {30u, SLOW, 0, NONE, 0},        /* 141 600 to 146 500 */
    /* 19 S1 */ {40u, SLOW, 1, ADD, 9},         /* 190 400 to 195 300: the fast compare moves earlier, I to M2 */
    /* 20 S7 */ {54u, SLOW, 1, NONE, 0},        /* cancelled */
    /* 21 S5 */ {58u, SLOW, 1, CANCEL, 12},     /* 278 300 to 283 200: the fast compare moves later, P to the clamp */
    /* 22 S2 */ {70u, SLOW, 1, NONE, 0},        /* 336 900 to 341 800, then the slow list is empty: gate off */
    /* 23 S3 */ {165u, SLOW, 0, NONE, 0},       /* 800 800 to 805 700 */
};
/* The fast list's matches: A B C M1 D E G H M2 I J, the intermediate match at J + CLAMP = 91 440, K L N. */
#define FAST_RUNS 14u
static const uint8_t fast_order[FAST_RUNS] = {0, 1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 13, 14, 15};
#define FAST_MATCHES (FAST_RUNS + 1u)
#define SLOW_RUNS 6u
static const uint8_t slow_order[SLOW_RUNS] = {16, 18, 19, 21, 22, 23};

/* A list: node indices sorted by deadline. */
struct list {
    uint8_t at[NODES];
    uint32_t n;
};

static struct list lists[2];
static uint64_t fast_ref;     /* the last fast match's target: the reference of the fast count's 16 bits */
static uint64_t fast_target;  /* the armed fast compare */
static int fast_armed;
static uint32_t slow_target;  /* the armed slow compare */
static int slow_armed;
static int slow_pending;      /* a slow compare written, its CMPOK not yet seen */
static int slow_dirty;        /* the slow head changed while CMPOK was pending */
static uint32_t slow_write_cnt; /* TIM0's count before the pending slow write */
static int slow_gated;
static uint32_t runs[2], matches[2];
static uint32_t hash[2];
static uint32_t fails, failures, calls;

static void insert(uint32_t index) {
    struct list *l = &lists[nodes[index].list];
    uint32_t i = l->n++;
    while (i > 0u && nodes[l->at[i - 1u]].deadline > nodes[index].deadline) {
        l->at[i] = l->at[i - 1u];
        i--;
    }
    l->at[i] = (uint8_t)index;
}

static void cancel(uint32_t index) {
    struct list *l = &lists[nodes[index].list];
    uint32_t i = 0u;
    while (i < l->n && l->at[i] != index) i++;
    if (i == l->n) {
        fails++;
        return;
    }
    for (l->n--; i < l->n; i++) l->at[i] = l->at[i + 1u];
}

static void pop_head(struct list *l) {
    l->n--;
    for (uint32_t i = 0u; i < l->n; i++) l->at[i] = l->at[i + 1u];
}

/* Writes the fast compare: the head's deadline, or the last match plus CLAMP; checks it is ahead of the count. */
static void fast_arm(void) {
    struct list *l = &lists[FAST];
    if (l->n == 0u) {
        fast_armed = 0;
        return;
    }
    uint64_t t = nodes[l->at[0]].deadline;
    if (t - fast_ref > CLAMP) t = fast_ref + CLAMP;
    uint32_t cnt = TIM0->CNT;
    uint64_t now = fast_ref + ((cnt - (uint32_t)fast_ref) & FAST_MASK);
    if (t < now + FAST_MARGIN) fails++; /* a compare behind the count */
    TIM0->CCR = (uint32_t)t & FAST_MASK;
    fast_target = t;
    fast_armed = 1;
}

/* Writes the slow compare, or defers it until the pending one's CMPOK; gates the slow timer on first if it is off. */
static void slow_arm(void) {
    struct list *l = &lists[SLOW];
    if (l->n == 0u) {
        slow_armed = 0;
        return;
    }
    if (slow_pending) {
        slow_dirty = 1;
        return;
    }
    if (slow_gated) {
        CLK->ENR = CLK_ENR_ALL;
        slow_gated = 0;
    }
    uint32_t t = nodes[l->at[0]].deadline;
    uint32_t cnt = TIM3->CNT;
    if (t < cnt + SLOW_MARGIN) fails++; /* a compare behind the count */
    slow_write_cnt = TIM0->CNT;
    TIM3->CCR = t;
    slow_target = t;
    slow_armed = 1;
    slow_pending = 1;
    slow_dirty = 0;
}

/* Runs a node's action. */
static void act(uint32_t index) {
    const struct node *d = &nodes[index];
    if (d->action == NONE) return;
    if (d->action == ADD)
        insert(d->arg);
    else
        cancel(d->arg);
    if (nodes[d->arg].list != d->list) {
        if (nodes[d->arg].list == FAST)
            fast_arm();
        else
            slow_arm();
    }
}

/* A match of list L at TARGET: checks the capture, folds it in, and runs the head if TARGET is its deadline. */
static void matched(uint32_t list, uint32_t capture, uint64_t target) {
    uint32_t mask = list == FAST ? FAST_MASK : 0xFFFFFFFFu;
    if (capture != ((uint32_t)target & mask)) fails++;
    hash[list] = mb_mix(hash[list], capture);
    matches[list]++;
    struct list *l = &lists[list];
    if (l->n != 0u && nodes[l->at[0]].deadline == target) {
        uint32_t index = l->at[0];
        const uint8_t *order = list == FAST ? fast_order : slow_order;
        uint32_t expected = list == FAST ? FAST_RUNS : SLOW_RUNS;
        if (runs[list] >= expected || order[runs[list]] != index) fails++;
        runs[list]++;
        hash[list] = mb_mix(hash[list], index);
        pop_head(l);
        act(index);
    }
}

static void poll_fast(void) {
    uint32_t s = TIM0->SR;
    if (s & TIM_SR_OVR) fails++;
    if (!(s & TIM_SR_CCIF)) return;
    if (!fast_armed || TIM0->CAPN != 1u) fails++;
    uint32_t c = TIM0->CAPT;
    uint64_t target = fast_target;
    fast_ref = target;
    matched(FAST, c, target);
    fast_arm();
}

static void poll_slow(void) {
    if (slow_gated) return;
    uint32_t s = TIM3->SR;
    if (s & TIM_SR_OVR) fails++;
    if (s & TIM_SR_CMPOK) {
        uint32_t d = (TIM0->CNT - slow_write_cnt) & FAST_MASK;
        if (!slow_pending || d < CMPOK_MIN || d > CMPOK_MAX) fails++;
        slow_pending = 0;
        if (slow_dirty) slow_arm();
    }
    if (s & TIM_SR_CCIF) {
        if (!slow_armed || TIM3->CAPN != 1u) fails++;
        uint32_t c = TIM3->CAPT;
        matched(SLOW, c, slow_target);
        slow_arm();
    }
    if (lists[SLOW].n == 0u && !slow_pending) { /* nothing to time: its bus clock off */
        CLK->ENR = CLK_ENR_ALL & ~SLOW_GATE;
        slow_gated = 1;
    }
}

void sigbench_deadline_init(void) {
    fails = failures = calls = 0u;
}

uint32_t sigbench_deadline_call(void) {
    fails = 0u;
    calls++;
    CLK->ENR = CLK_ENR_ALL;
    (void)sig_tim_stop(TIM0);
    (void)sig_tim_stop(TIM3);
    sig_tim_setup(TIM0, FAST_PSC, FAST_MASK, SIG_NO_MATCH);
    TIM3->PSC = 0u; /* no CCR write before the first compare: its CMPOK would come within the first one's */
    TIM3->ARR = FAST_MASK;
    TIM3->BURST = 0u;
    (void)TIM0->SR;
    (void)TIM3->SR;
    for (uint32_t list = 0u; list < 2u; list++) {
        lists[list].n = 0u;
        runs[list] = matches[list] = 0u;
        hash[list] = MB_SEED;
    }
    for (uint32_t i = 0u; i < NODES; i++)
        if (nodes[i].initial) insert(i);
    fast_ref = 0u;
    fast_armed = slow_armed = slow_pending = slow_dirty = slow_gated = 0;
    TIM3->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_32K | TIM_CTRL_CAPSEL_MATCH;
    TIM0->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BENCH | TIM_CTRL_CAPSEL_MATCH;
    slow_arm();
    fast_arm();
    uint32_t n = SIG_TIMEOUT;
    while (lists[FAST].n != 0u || lists[SLOW].n != 0u || slow_pending) {
        poll_fast();
        poll_slow();
        if (--n == 0u) {
            fails++;
            break;
        }
    }
    CLK->ENR = CLK_ENR_ALL;
    fails += sig_tim_stop(TIM0);
    fails += sig_tim_stop(TIM3);
    if (runs[FAST] != FAST_RUNS || runs[SLOW] != SLOW_RUNS || matches[FAST] != FAST_MATCHES ||
        matches[SLOW] != SLOW_RUNS)
        fails++;
    failures += fails;
    return mb_mix(mb_mix(hash[FAST], hash[SLOW]), fails);
}

int sigbench_deadline_verify(void) {
    return calls != 0u && failures == 0u && (CLK->ENR & CLK_ENR_ALL) == CLK_ENR_ALL;
}
