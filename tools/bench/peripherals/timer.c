/* The timers, TIM0 to TIM3 (specs/architecture/bench-peripherals.md, "The timers"), four instances; the rules it leaves
 * open, which no kernel reaches, are named where they are kept ("open:").
 *
 * A timer's events are its match and its update. One acts on the next timer, the converter, and the clock block inside
 * itself, at its instant. */
#include "bench_board_internal.h"

#define TIM_EN 0x1u
#define TIM_TRGEN 0x8u
#define SR_UIF 0x1u
#define SR_CCIF 0x2u
#define SR_CMPOK 0x4u
#define SR_OVR 0x100u

static void timer_reset(void *self) { *(struct timer *)self = (struct timer){.arr = 0xFFFFFFFFu}; }

/* The N of TIMn whose state is SELF. */
static int timer_index(const struct bench_board *b, const void *self) {
    return (int)((const struct timer *)self - b->timer);
}

/* A timer's source: CKSEL, bits 2:1 of CTRL. */
static int timer_clock(const struct timer *m) {
    static const int CKSEL[] = {CK_BENCH, CK_32K, CK_48M, CK_BUS};
    return CKSEL[(m->ctrl >> 1) & 3u];
}

static uint32_t timer_capsel(const struct timer *m) { return (m->ctrl >> 4) & 3u; }

static uint64_t source_count(const struct bench_board *b, int clock, uint64_t t) {
    return clock == CK_BUS ? bench_board_bus_count(b, t) : bench_board_ratio_count(clock, t);
}

static uint64_t source_time(const struct bench_board *b, int clock, uint64_t k) {
    return clock == CK_BUS ? bench_board_bus_time(b, k) : bench_board_ratio_time(clock, k);
}

static uint64_t timer_divisor(const struct timer *m) { return (uint64_t)m->psc + 1u; }

/* CNT at t: the count rises by one every PSC + 1 source ticks from the period's start. */
static uint32_t timer_cnt(const struct bench_board *b, int n, uint64_t t) {
    const struct timer *m = &b->timer[n];
    if (!m->running) return m->held;
    return (uint32_t)((source_count(b, timer_clock(m), t) - m->base) / timer_divisor(m));
}

static void timer_capture(struct bench_board *b, int n, uint32_t value) {
    struct timer *m = &b->timer[n];
    if (m->caps == CAPTURES) {
        m->sr |= SR_OVR; /* a capture into a full FIFO */
        return;
    }
    m->cap[(m->cap_head + m->caps++) % CAPTURES] = value;
    b->events[BENCH_BOARD_CAPTURE(n)]++;
}

/* The output: high from each period's start to its match (while the count is below CCR), low after and while
 * stopped; TIMn's output is TIMn+1's capture input. */
static void timer_output(struct bench_board *b, int n, uint64_t t) {
    struct timer *m = &b->timer[n];
    int level = m->running && m->ccr != 0 && !m->matched;
    if (level == m->level) return;
    m->level = level;
    if (n + 1 < TIMERS) bench_board_timer_edge(b, n + 1, t);
}

/* A start at s counts the source's ticks after s, from 0; a burst loads CCR from TABLE[0]. Open: a pending ARR or
 * PSC waits for the next update. */
static void timer_start(struct bench_board *b, int n, uint64_t s) {
    struct timer *m = &b->timer[n];
    m->running = 1;
    m->base = source_count(b, timer_clock(m), s);
    m->matched = 0;
    m->updates = 0;
    if (m->burst) {
        m->ccr = m->table[0];
        m->step = 1;
    }
    if (n == 0) bench_board_converter_origin(b, s);
    timer_output(b, n, s);
}

static void timer_stop(struct bench_board *b, int n, uint64_t t, uint32_t held) {
    struct timer *m = &b->timer[n];
    m->held = held;
    m->running = 0;
    timer_output(b, n, t);
}

/* The next event of a counting timer: the tick of its match (CCR from 1 to ARR, once a period) or of its update (the
 * count at ARR + 1). *UPDATE says which. */
static uint64_t timer_event(const struct bench_board *b, int n, int *update) {
    const struct timer *m = &b->timer[n];
    *update = 1;
    if (!m->running) return NEVER;
    uint64_t at = source_time(b, timer_clock(m), add_sat(m->base, mul_sat((uint64_t)m->arr + 1u, timer_divisor(m))));
    if (!m->matched && m->ccr != 0 && m->ccr <= m->arr) {
        uint64_t match = source_time(b, timer_clock(m), add_sat(m->base, mul_sat(m->ccr, timer_divisor(m))));
        if (match < at) {
            *update = 0;
            return match;
        }
    }
    return at;
}

static uint64_t timer_next(const struct bench_board *b, const void *self) {
    int update;
    return timer_event(b, timer_index(b, self), &update);
}

/* A set of UIF or CCIF while it is set is an overrun. */
static void timer_flag(struct timer *m, uint32_t flag) {
    if (m->sr & flag) m->sr |= SR_OVR;
    m->sr |= flag;
}

static void timer_fire(struct bench_board *b, void *self) {
    struct timer *m = self;
    int n = timer_index(b, self), update;
    uint64_t t = timer_event(b, n, &update);
    if (!update) {
        m->matched = 1;
        timer_flag(m, SR_CCIF);
        b->events[BENCH_BOARD_MATCH(n)]++;
        if (timer_capsel(m) == 1u) timer_capture(b, n, m->ccr);
        timer_output(b, n, t);
        return;
    }
    /* the update: the count back to 0, UIF; a pending ARR or PSC acts from here */
    m->base = add_sat(m->base, mul_sat((uint64_t)m->arr + 1u, timer_divisor(m)));
    if (m->arr_pending) m->arr = m->arr_next;
    if (m->psc_pending) m->psc = m->psc_next;
    m->arr_pending = m->psc_pending = 0;
    m->matched = 0;
    timer_flag(m, SR_UIF);
    b->events[BENCH_BOARD_WRAP(n)]++;
    if (timer_clock(m) == CK_BUS) bench_board_clock_overrun(b);
    if (m->burst && ++m->updates >= m->burst) {
        timer_stop(b, n, t, 0); /* the burst's last update: stopped until the next start */
    } else {
        if (m->burst) m->ccr = m->table[m->step++ % TABLE_SIZE];
        timer_output(b, n, t);
    }
    /* the triggers: TIMn's update starts TIMn+1 with TRGEN; TIM0's starts the converter in MODE 1; TIM3's is the
     * clock block's switch */
    if (n + 1 < TIMERS) bench_board_timer_trigger(b, n + 1, t);
    if (n == 0) bench_board_converter_trigger(b, t);
    if (n == 3) bench_board_clock_switch(b, t);
}

void bench_board_timer_trigger(struct bench_board *b, int n, uint64_t t) {
    if ((b->timer[n].ctrl & (TIM_EN | TIM_TRGEN)) == (TIM_EN | TIM_TRGEN)) timer_start(b, n, t);
}

void bench_board_timer_edge(struct bench_board *b, int n, uint64_t t) {
    struct timer *m = &b->timer[n];
    if (!m->running || timer_capsel(m) != 2u) return;
    while (is_due(timer_next(b, m), t)) timer_fire(b, m); /* its own events up to t come before the capture */
    timer_capture(b, n, timer_cnt(b, n, t));
}

/* CMPOK: set at the third tick of the timer's source after a compare write; fired when SR is read. */
static void timer_cmpok(struct timer *m, uint64_t t) {
    int kept = 0;
    for (int k = 0; k < m->cmpoks; k++) {
        if (m->cmpok[k] <= t)
            m->sr |= SR_CMPOK;
        else
            m->cmpok[kept++] = m->cmpok[k];
    }
    m->cmpoks = kept;
}

/* While the clock block's ENR bit is clear, the registers read 0 and ignore writes, and the timer keeps counting. */
static uint32_t timer_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    struct timer *m = self;
    int n = timer_index(b, self);
    if (!bench_board_clock_enabled(b, n)) return 0;
    switch (reg) {
    case 0x00: return m->ctrl;
    case 0x04: return m->psc_pending ? m->psc_next : m->psc;
    case 0x08: return m->arr_pending ? m->arr_next : m->arr;
    case 0x0C: return timer_cnt(b, n, t);
    case 0x10: { /* a read returns the flags and clears them all */
        timer_cmpok(m, t);
        uint32_t sr = m->sr;
        m->sr = 0;
        return sr;
    }
    case 0x18: return m->ccr;
    case 0x1C: { /* pops the oldest capture, 0 when empty */
        if (!m->caps) return 0;
        uint32_t v = m->cap[m->cap_head];
        m->cap_head = (m->cap_head + 1u) % CAPTURES;
        m->caps--;
        return v;
    }
    case 0x20: return m->caps;
    case 0x24: return m->burst;
    default: return reg >= 0x40 && reg < 0x80 ? m->table[(reg - 0x40) / 4] : 0;
    }
}

static void timer_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct timer *m = self;
    int n = timer_index(b, self), en = m->ctrl & TIM_EN;
    if (!bench_board_clock_enabled(b, n)) return;
    switch (reg) {
    case 0x00: { /* EN rising starts, or arms with TRGEN; EN falling stops, holding the count of the source the timer
                  * ran on, also where the write changes CKSEL. Open: a change of CKSEL or TRGEN while EN is set
                  * restarts. */
        uint32_t old = m->ctrl;
        uint32_t held = m->running ? timer_cnt(b, n, t) : 0;
        m->ctrl = value & 0x3Fu;
        if (!(value & TIM_EN)) {
            if (m->running) timer_stop(b, n, t, held);
        } else if (!(old & TIM_EN) || ((old ^ value) & 0xEu)) {
            if (m->running) timer_stop(b, n, t, 0);
            if (value & TIM_TRGEN)
                m->held = 0; /* armed: starts at the previous timer's update */
            else
                timer_start(b, n, t);
        }
        break;
    }
    case 0x04: /* open: PSC as ARR */
        if (en) {
            m->psc_next = value;
            m->psc_pending = 1;
        } else {
            m->psc = value;
            m->psc_pending = 0;
        }
        break;
    case 0x08: /* while EN is set at the next update, while clear at once */
        if (en) {
            m->arr_next = value;
            m->arr_pending = 1;
        } else {
            m->arr = value;
            m->arr_pending = 0;
        }
        break;
    case 0x14: /* EGR's UG: an update now, without UIF: the count from 0, a pending ARR and PSC act */
        if ((value & 1u) && m->running) {
            if (m->arr_pending) m->arr = m->arr_next;
            if (m->psc_pending) m->psc = m->psc_next;
            m->arr_pending = m->psc_pending = 0;
            m->base = source_count(b, timer_clock(m), t);
            m->matched = 0;
            timer_output(b, n, t);
        }
        break;
    case 0x18: /* a compare: matches in this period above CNT, after the next update at or below it; CMPOK later */
        m->ccr = value;
        m->matched = m->running && value <= timer_cnt(b, n, t);
        timer_cmpok(m, t);
        {
            /* writes within one source tick set CMPOK at one instant, kept once, so the unfired instants are at most
             * three; a switch of the bus clock between writes can make more, and the last then takes the newest */
            uint64_t at = source_time(b, timer_clock(m), add_sat(source_count(b, timer_clock(m), t), 3));
            if (!m->cmpoks || m->cmpok[m->cmpoks - 1] != at) {
                if (m->cmpoks == 4) m->cmpoks--;
                m->cmpok[m->cmpoks++] = at;
            }
        }
        timer_output(b, n, t);
        break;
    case 0x24: m->burst = value; break;
    default:
        if (reg >= 0x40 && reg < 0x80) m->table[(reg - 0x40) / 4] = value;
        break;
    }
}

const struct peripheral bench_board_timer = {
    .reset = timer_reset, .read = timer_read, .write = timer_write, .next = timer_next, .fire = timer_fire};
