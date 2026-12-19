/* The sig C model (sig_peripherals.h); its rules are specs/architecture/bench-board.md's "`sigbench`'s bench blocks",
 * each at the function that keeps it. Every instant is in bench-clock cycles since reset, but the one an access passes
 * in (bench_cycle).
 *
 * The model steps from event to event: each access first fires, in time order, every model event up to its instant
 * (a timer's update or match, a conversion's end), then acts. Events at one instant fire in a fixed order: the
 * converter, TIM0 to TIM3; a trigger between blocks acts inside its source event, at its instant. The rules the note
 * leaves open, which no kernel reaches, are named where they are kept ("open:").
 *
 * A debug build (SP_PRINT_EVENTS defined) prints the event counts to stderr at a write to CLK + 0xFFC, which only a
 * debug build of a sigbench ELF makes after its window. */
#include "sig_peripherals.h"

#include <stdlib.h>
#ifdef SP_PRINT_EVENTS
#include <stdio.h>
#endif


#define NEVER UINT64_MAX

enum { TIMERS = 4, TABLE_SIZE = 16, CAPTURES = 32, RING = 32 };
enum { B_ADC = 6, B_CLK = 8 }; /* the blocks, offset / 0x1000; TIMn at n; none at 4, 5, and 7 */

/* ------------------------------------------------------------------------------------------------ the clocks */

/* Each clock is an exact ratio P/Q of the bench clock, anchored at reset: its count at t is floor(t P / Q), its k-th
 * tick at ceil(k Q / P). The bench clock, 32.768 kHz, 48 MHz, 120 MHz. */
enum { CK_BENCH, CK_32K, CK_48M, CK_120M, CK_BUS };
static const uint64_t RATIO_P[] = {1, 16, 3, 3};
static const uint64_t RATIO_Q[] = {1, 78125, 10, 4};

static uint64_t mul_sat(uint64_t a, uint64_t b) { return b && a > NEVER / b ? NEVER : a * b; }
static uint64_t add_sat(uint64_t a, uint64_t b) { return a > NEVER - b ? NEVER : a + b; }

static uint64_t ratio_count(int clock, uint64_t t) { return mul_sat(t, RATIO_P[clock]) / RATIO_Q[clock]; }

static uint64_t ratio_time(int clock, uint64_t k) {
    uint64_t kq = mul_sat(k, RATIO_Q[clock]);
    return kq == NEVER ? NEVER : (kq + RATIO_P[clock] - 1) / RATIO_P[clock];
}

/* --------------------------------------------------------------------------------------------------- the state */

#define TIM_EN 0x1u
#define TIM_TRGEN 0x8u
#define SR_UIF 0x1u
#define SR_CCIF 0x2u
#define SR_CMPOK 0x4u
#define SR_OVR 0x100u

struct tim {
    uint32_t ctrl, psc, arr, ccr, burst, table[TABLE_SIZE];
    uint32_t arr_next, psc_next; /* written while EN is set: they act at the next update */
    int arr_pending, psc_pending;
    int running;                 /* counting; EN with TRGEN waits for the trigger without counting */
    uint64_t base;               /* the source's count at the period's start */
    uint32_t held;               /* CNT while not counting */
    int matched;                 /* the count reached CCR in this period, or CCR was written at or below it */
    uint32_t sr;
    uint64_t cmpok[4];           /* the instants CMPOK sets at, unfired: at most three source ticks ahead */
    int cmpoks;
    uint32_t cap[CAPTURES], cap_head, caps;
    uint32_t step, updates;      /* the burst: the next TABLE index, the updates since its start */
    int level;                   /* the output */
};

#define ADC_EN 0x1u
#define ADC_LEVEL 0x8u
#define ADC_EOC 0x1u
#define ADC_HALF 0x2u
#define ADC_FULL 0x4u
#define ADC_OVR 0x100u
#define ADC_CYCLES 3721u

struct adc {
    uint32_t ctrl, lvl, sr;
    uint16_t ring[RING];
    uint32_t head, n;
    int converting;
    uint64_t end, en_at, tim0_start;
    uint32_t code;
};

#define CLK_SWF 0x1u
#define CLK_OVR 0x100u

struct clk {
    uint32_t src, div, sr, enr; /* SRC and DIV as written; sr: SWF and OVR */
    int pending;
    /* the bus clock: its source (0 48 MHz, 1 120 MHz) and divider in use, since the switch at `at`, where its count
     * was `count` */
    uint32_t bus_src, bus_div;
    uint64_t at, count;
};

struct sp {
    uint64_t rate_cycles, rate_instructions; /* sp_rate's */
    uint64_t last;      /* the previous access's instant */
    uint64_t next;      /* the earliest event's instant, NEVER when none */
    struct tim tim[TIMERS];
    struct adc adc;
    struct clk clk;
    uint64_t events[SP_KINDS];
};

/* The state at reset, its rate CYCLES per INSTRUCTIONS. */
static void reset_state(struct sp *sp, uint64_t cycles, uint64_t instructions) {
    *sp = (struct sp){.rate_cycles = cycles, .rate_instructions = instructions};
    for (int n = 0; n < TIMERS; n++) sp->tim[n].arr = 0xFFFFFFFFu;
    sp->clk.enr = 0xFu;
    sp->next = NEVER;
}

struct sp *sp_create(void) {
    struct sp *sp = malloc(sizeof *sp);
    if (sp) reset_state(sp, 1, 1);
    return sp;
}

void sp_reset(struct sp *sp) { reset_state(sp, sp->rate_cycles, sp->rate_instructions); }

int sp_rate(struct sp *sp, uint64_t cycles, uint64_t instructions) {
    if (!cycles || !instructions) return SP_RATE;
    sp->rate_cycles = cycles;
    sp->rate_instructions = instructions;
    return 0;
}

/* The bench cycle of the access after INSTRUCTIONS instructions, at the rate, at most 2^64 - 1. */
static uint64_t bench_cycle(const struct sp *sp, uint64_t instructions) {
    unsigned __int128 t = (unsigned __int128)instructions * sp->rate_cycles / sp->rate_instructions;
    return t > UINT64_MAX ? UINT64_MAX : (uint64_t)t;
}

uint64_t sp_events(const struct sp *sp, int kind) { return kind >= 0 && kind < SP_KINDS ? sp->events[kind] : 0; }

/* ------------------------------------------------------------------------------------------------ the bus clock */

/* The bus clock is every (DIV + 1)-th tick of its source, counted from reset: since the switch at `at` it counts the
 * new source's ticks after `at`, on that grid. */
static int bus_source(const struct clk *c) { return c->bus_src ? CK_120M : CK_48M; }

static uint64_t bus_count(const struct clk *c, uint64_t t) {
    uint64_t d = (uint64_t)c->bus_div + 1u;
    return c->count + ratio_count(bus_source(c), t) / d - ratio_count(bus_source(c), c->at) / d;
}

static uint64_t bus_time(const struct clk *c, uint64_t k) {
    if (k <= c->count) return c->at;
    uint64_t d = (uint64_t)c->bus_div + 1u;
    return ratio_time(bus_source(c), mul_sat(add_sat(ratio_count(bus_source(c), c->at) / d, k - c->count), d));
}

/* A timer's source: CKSEL, bits 2:1 of CTRL. */
static int tim_clock(const struct tim *m) {
    static const int CKSEL[] = {CK_BENCH, CK_32K, CK_48M, CK_BUS};
    return CKSEL[(m->ctrl >> 1) & 3u];
}

static uint64_t source_count(const struct sp *sp, int clock, uint64_t t) {
    return clock == CK_BUS ? bus_count(&sp->clk, t) : ratio_count(clock, t);
}

static uint64_t source_time(const struct sp *sp, int clock, uint64_t k) {
    return clock == CK_BUS ? bus_time(&sp->clk, k) : ratio_time(clock, k);
}

/* ------------------------------------------------------------------------------------------------- the timers */

static void adc_start(struct sp *sp, uint64_t t);
static void clk_switch(struct sp *sp, uint64_t t);
static void tim_fire(struct sp *sp, int n);
static uint64_t tim_next(const struct sp *sp, int n, int *update);

static uint64_t tim_divisor(const struct tim *m) { return (uint64_t)m->psc + 1u; }

/* CNT at t: the count rises by one every PSC + 1 source ticks from the period's start. */
static uint32_t tim_cnt(const struct sp *sp, int n, uint64_t t) {
    const struct tim *m = &sp->tim[n];
    if (!m->running) return m->held;
    return (uint32_t)((source_count(sp, tim_clock(m), t) - m->base) / tim_divisor(m));
}

/* Whether the event at AT is due at t: an event that never comes isn't, at the largest instant either. */
static int due(uint64_t at, uint64_t t) { return at <= t && at != NEVER; }

/* Timer N's own events up to t, fired before an access of another block reads its count at t. */
static void tim_catch_up(struct sp *sp, int n, uint64_t t) {
    int update;
    while (due(tim_next(sp, n, &update), t)) tim_fire(sp, n);
}

static void tim_capture(struct sp *sp, int n, uint32_t value) {
    struct tim *m = &sp->tim[n];
    if (m->caps == CAPTURES) {
        m->sr |= SR_OVR; /* a capture into a full FIFO */
        return;
    }
    m->cap[(m->cap_head + m->caps++) % CAPTURES] = value;
    sp->events[SP_CAPTURE(n)]++;
}

/* The output: high from each period's start to its match (while the count is below CCR), low after and while
 * stopped; TIMn's output is TIMn+1's capture input. */
static void tim_output(struct sp *sp, int n, uint64_t t) {
    struct tim *m = &sp->tim[n];
    int level = m->running && m->ccr != 0 && !m->matched;
    if (level == m->level) return;
    m->level = level;
    if (n + 1 < TIMERS && sp->tim[n + 1].running && ((sp->tim[n + 1].ctrl >> 4) & 3u) == 2u) {
        tim_catch_up(sp, n + 1, t);
        tim_capture(sp, n + 1, tim_cnt(sp, n + 1, t));
    }
}

/* A start at s counts the source's ticks after s, from 0; a burst loads CCR from TABLE[0]. Open: a pending ARR or
 * PSC waits for the next update. */
static void tim_start(struct sp *sp, int n, uint64_t s) {
    struct tim *m = &sp->tim[n];
    m->running = 1;
    m->base = source_count(sp, tim_clock(m), s);
    m->matched = 0;
    m->updates = 0;
    if (m->burst) {
        m->ccr = m->table[0];
        m->step = 1;
    }
    if (n == 0) sp->adc.tim0_start = s; /* the converter's input in MODE 1 is timed from TIM0's start */
    tim_output(sp, n, s);
}

static void tim_stop(struct sp *sp, int n, uint64_t t, uint32_t held) {
    struct tim *m = &sp->tim[n];
    m->held = held;
    m->running = 0;
    tim_output(sp, n, t);
}

/* The next event of a counting timer: the tick of its match (CCR from 1 to ARR, once a period) or of its update (the
 * count at ARR + 1). *UPDATE says which. */
static uint64_t tim_next(const struct sp *sp, int n, int *update) {
    const struct tim *m = &sp->tim[n];
    *update = 1;
    if (!m->running) return NEVER;
    uint64_t at = source_time(sp, tim_clock(m), add_sat(m->base, mul_sat((uint64_t)m->arr + 1u, tim_divisor(m))));
    if (!m->matched && m->ccr != 0 && m->ccr <= m->arr) {
        uint64_t match = source_time(sp, tim_clock(m), add_sat(m->base, mul_sat(m->ccr, tim_divisor(m))));
        if (match < at) {
            *update = 0;
            return match;
        }
    }
    return at;
}

/* A set of UIF or CCIF while it is set is an overrun. */
static void tim_flag(struct tim *m, uint32_t flag) {
    if (m->sr & flag) m->sr |= SR_OVR;
    m->sr |= flag;
}

static void tim_fire(struct sp *sp, int n) {
    struct tim *m = &sp->tim[n];
    int update;
    uint64_t t = tim_next(sp, n, &update);
    if (!update) {
        m->matched = 1;
        tim_flag(m, SR_CCIF);
        sp->events[SP_MATCH(n)]++;
        if (((m->ctrl >> 4) & 3u) == 1u) tim_capture(sp, n, m->ccr);
        tim_output(sp, n, t);
        return;
    }
    /* the update: the count back to 0, UIF; a pending ARR or PSC acts from here */
    m->base = add_sat(m->base, mul_sat((uint64_t)m->arr + 1u, tim_divisor(m)));
    if (m->arr_pending) m->arr = m->arr_next;
    if (m->psc_pending) m->psc = m->psc_next;
    m->arr_pending = m->psc_pending = 0;
    m->matched = 0;
    tim_flag(m, SR_UIF);
    sp->events[SP_WRAP(n)]++;
    if (tim_clock(m) == CK_BUS && (sp->clk.sr & CLK_SWF)) sp->clk.sr |= CLK_OVR;
    if (m->burst && ++m->updates >= m->burst) {
        tim_stop(sp, n, t, 0); /* the burst's last update: stopped until the next start */
    } else {
        if (m->burst) m->ccr = m->table[m->step++ % TABLE_SIZE];
        tim_output(sp, n, t);
    }
    /* the triggers: TIMn's update starts TIMn+1 with TRGEN; TIM0's starts the converter in MODE 1; TIM3's is the
     * clock block's switch */
    if (n + 1 < TIMERS && (sp->tim[n + 1].ctrl & (TIM_EN | TIM_TRGEN)) == (TIM_EN | TIM_TRGEN)) tim_start(sp, n + 1, t);
    if (n == 0 && (sp->adc.ctrl & ADC_EN) && ((sp->adc.ctrl >> 1) & 3u) == 1u) adc_start(sp, t);
    if (n == 3) clk_switch(sp, t);
}

/* CMPOK: set at the third tick of the timer's source after a compare write; fired when SR is read. */
static void tim_cmpok(struct tim *m, uint64_t t) {
    int kept = 0;
    for (int k = 0; k < m->cmpoks; k++) {
        if (m->cmpok[k] <= t)
            m->sr |= SR_CMPOK;
        else
            m->cmpok[kept++] = m->cmpok[k];
    }
    m->cmpoks = kept;
}

static uint32_t tim_read(struct sp *sp, int n, uint32_t reg, uint64_t t) {
    struct tim *m = &sp->tim[n];
    switch (reg) {
    case 0x00: return m->ctrl;
    case 0x04: return m->psc_pending ? m->psc_next : m->psc;
    case 0x08: return m->arr_pending ? m->arr_next : m->arr;
    case 0x0C: return tim_cnt(sp, n, t);
    case 0x10: { /* a read returns the flags and clears them all */
        tim_cmpok(m, t);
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

static void tim_write(struct sp *sp, int n, uint32_t reg, uint32_t value, uint64_t t) {
    struct tim *m = &sp->tim[n];
    int en = m->ctrl & TIM_EN;
    switch (reg) {
    case 0x00: { /* EN rising starts, or arms with TRGEN; EN falling stops, holding the count of the source the timer
                  * ran on, also where the write changes CKSEL. Open: a change of CKSEL or TRGEN while EN is set
                  * restarts. */
        uint32_t old = m->ctrl;
        uint32_t held = m->running ? tim_cnt(sp, n, t) : 0;
        m->ctrl = value & 0x3Fu;
        if (!(value & TIM_EN)) {
            if (m->running) tim_stop(sp, n, t, held);
        } else if (!(old & TIM_EN) || ((old ^ value) & 0xEu)) {
            if (m->running) tim_stop(sp, n, t, 0);
            if (value & TIM_TRGEN)
                m->held = 0; /* armed: starts at the previous timer's update */
            else
                tim_start(sp, n, t);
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
            m->base = source_count(sp, tim_clock(m), t);
            m->matched = 0;
            tim_output(sp, n, t);
        }
        break;
    case 0x18: /* a compare: matches in this period above CNT, after the next update at or below it; CMPOK later */
        m->ccr = value;
        m->matched = m->running && value <= tim_cnt(sp, n, t);
        tim_cmpok(m, t);
        {
            /* writes within one source tick set CMPOK at one instant, kept once, so the unfired instants are at most
             * three; a switch of the bus clock between writes can make more, and the last then takes the newest */
            uint64_t at = source_time(sp, tim_clock(m), add_sat(source_count(sp, tim_clock(m), t), 3));
            if (!m->cmpoks || m->cmpok[m->cmpoks - 1] != at) {
                if (m->cmpoks == 4) m->cmpoks--;
                m->cmpok[m->cmpoks++] = at;
            }
        }
        tim_output(sp, n, t);
        break;
    case 0x24: m->burst = value; break;
    default:
        if (reg >= 0x40 && reg < 0x80) m->table[(reg - 0x40) / 4] = value;
        break;
    }
}

/* ----------------------------------------------------------------------------------------------- the converter */

/* The input at tau: a 64-entry table in uV, 50 000 j for j < 32 and 50 000 (64 - j) after, one entry per 160 000
 * cycles, linear between, rounded down. */
static int64_t entry(uint64_t j) { return j < 32u ? 50000 * (int64_t)j : 50000 * (int64_t)(64u - j); }

static uint32_t input_uv(uint64_t tau) {
    uint64_t j = (tau / 160000u) % 64u;
    int64_t r = (int64_t)(tau % 160000u), a = entry(j), b = entry((j + 1u) % 64u);
    int64_t num = (b - a) * r, q = num / 160000;
    if (num % 160000 != 0 && num < 0) q--;
    return (uint32_t)(a + q);
}

static uint32_t adc_code(uint32_t uv) {
    uint64_t c = (uint64_t)uv * 4096u / 3300000u;
    return c > 4095u ? 4095u : (uint32_t)c;
}

/* A conversion samples at its start and ends ADC_CYCLES later; a start during one is dropped and sets OVR. The input
 * is timed from TIM0's start in MODE 1, from the EN write otherwise. */
static void adc_start(struct sp *sp, uint64_t t) {
    struct adc *a = &sp->adc;
    if (a->converting) {
        a->sr |= ADC_OVR;
        return;
    }
    a->converting = 1;
    a->end = t + ADC_CYCLES;
    uint64_t from = ((a->ctrl >> 1) & 3u) == 1u ? a->tim0_start : a->en_at;
    a->code = adc_code(a->ctrl & ADC_LEVEL ? a->lvl : input_uv(t - from));
}

/* The conversion's end: its code into the ring (OVR when full), EOC, HALF at 16, FULL at 32; back to back the next
 * starts at once while EN is set. */
static void adc_fire(struct sp *sp) {
    struct adc *a = &sp->adc;
    uint64_t t = a->end;
    a->converting = 0;
    if (a->n == RING) {
        a->sr |= ADC_OVR;
    } else {
        a->ring[(a->head + a->n++) % RING] = (uint16_t)a->code;
        sp->events[SP_CODE]++;
        a->sr |= ADC_EOC | (a->n == 16 ? ADC_HALF : 0) | (a->n == RING ? ADC_FULL : 0);
    }
    if ((a->ctrl & ADC_EN) && ((a->ctrl >> 1) & 3u) == 2u) adc_start(sp, t);
}

static uint32_t adc_read(struct sp *sp, uint32_t reg) {
    struct adc *a = &sp->adc;
    switch (reg) {
    case 0x00: return a->ctrl;
    case 0x08: { /* pops the oldest code, 0 when empty */
        if (!a->n) return 0;
        uint32_t v = a->ring[a->head];
        a->head = (a->head + 1u) % RING;
        a->n--;
        return v;
    }
    case 0x0C: return a->n;
    case 0x10: {
        uint32_t sr = a->sr;
        a->sr = 0;
        return sr;
    }
    case 0x14: return a->lvl;
    default: return 0;
    }
}

/* EN falling lets a conversion in flight end into the ring, and starts no more. */
static void adc_write(struct sp *sp, uint32_t reg, uint32_t value, uint64_t t) {
    struct adc *a = &sp->adc;
    switch (reg) {
    case 0x00: {
        uint32_t old = a->ctrl;
        a->ctrl = value & 0xFu;
        if ((value & ADC_EN) && !(old & ADC_EN)) a->en_at = t;
        if ((value & ADC_EN) && ((value >> 1) & 3u) == 2u && (!(old & ADC_EN) || ((old >> 1) & 3u) != 2u))
            adc_start(sp, t);
        break;
    }
    case 0x04:
        if ((a->ctrl & ADC_EN) && ((a->ctrl >> 1) & 3u) == 0u) adc_start(sp, t);
        break;
    case 0x14: a->lvl = value; break;
    default: break;
    }
}

/* ---------------------------------------------------------------------------------------------- the clock block */

/* A SRC or DIV write takes effect at TIM3's next update: the bus clock counts the old source's ticks up to it and the
 * new source's after it; SWF, and OVR when SWF was still set. */
static void clk_switch(struct sp *sp, uint64_t t) {
    struct clk *c = &sp->clk;
    if (!c->pending) return;
    c->count = bus_count(c, t);
    c->at = t;
    c->bus_src = c->src & 1u;
    c->bus_div = c->div;
    c->pending = 0;
    if (c->sr & CLK_SWF) c->sr |= CLK_OVR;
    c->sr |= CLK_SWF;
    sp->events[SP_SWITCH]++;
}

static uint32_t clk_read(struct sp *sp, uint32_t reg) {
    struct clk *c = &sp->clk;
    switch (reg) {
    case 0x00: return c->src;
    case 0x04: return c->div;
    case 0x08: { /* SWF, the source in use, OVR; the read clears SWF and OVR */
        uint32_t sr = c->sr | c->bus_src << 1;
        c->sr = 0;
        return sr;
    }
    case 0x0C: return c->enr;
    default: return 0;
    }
}

static void clk_write(struct sp *sp, uint32_t reg, uint32_t value, uint64_t t) {
    struct clk *c = &sp->clk;
    switch (reg) {
    case 0x00:
        c->src = value;
        c->pending = 1;
        break;
    case 0x04:
        c->div = value;
        c->pending = 1;
        break;
    case 0x0C: c->enr = value & 0xFu; break;
#ifdef SP_PRINT_EVENTS
    case 0xFFC: {
        static const char *const NAMES[SP_KINDS] = {
            "wrap0", "wrap1", "wrap2", "wrap3", "match0", "match1", "match2", "match3",
            "capture0", "capture1", "capture2", "capture3", "code", "switch"};
        fprintf(stderr, "sig-peripherals events at %llu:", (unsigned long long)t);
        for (int k = 0; k < SP_KINDS; k++) fprintf(stderr, " %s %llu", NAMES[k], (unsigned long long)sp->events[k]);
        fprintf(stderr, "\n");
        fflush(stderr);
        break;
    }
#endif
    default: break;
    }
    (void)t;
}

/* ------------------------------------------------------------------------------------------- the event stepping */

/* The earliest event: its instant, and which component holds it (0 the converter, 1 to 4 the timers), the first in
 * that order at one instant. */
static uint64_t earliest(const struct sp *sp, int *which) {
    uint64_t at = sp->adc.converting ? sp->adc.end : NEVER, t;
    int flag;
    *which = 0;
    for (int n = 0; n < TIMERS; n++)
        if ((t = tim_next(sp, n, &flag)) < at) at = t, *which = 1 + n;
    return at;
}

/* Fires every event up to t, in time order. */
static void advance(struct sp *sp, uint64_t t) {
    while (due(sp->next, t)) {
        int which;
        earliest(sp, &which);
        if (which == 0)
            adc_fire(sp);
        else
            tim_fire(sp, which - 1);
        sp->next = earliest(sp, &which);
    }
}

/* ------------------------------------------------------------------------------------------------- the window */

/* The block of OFFSET, or -1 for one outside the six blocks or not a word's. */
static int block_of(uint32_t offset) {
    int block = (int)(offset >> 12);
    return offset >= SP_SIZE || (offset & 3u) || (block >= TIMERS && block != B_ADC && block != B_CLK) ? -1 : block;
}

/* A timer whose CLK.ENR bit is clear: its registers read 0 and ignore writes, and it keeps counting. */
static int gated(const struct sp *sp, int block) { return block < TIMERS && !((sp->clk.enr >> block) & 1u); }

int sp_read(struct sp *sp, uint32_t offset, uint64_t instant, uint32_t *value) {
    int block = block_of(offset);
    uint32_t reg = offset & 0xFFFu;
    if (block < 0) return SP_UNMAPPED;
    instant = bench_cycle(sp, instant);
    if (instant < sp->last) return SP_TIME;
    sp->last = instant;
    advance(sp, instant);
    if (gated(sp, block))
        *value = 0;
    else if (block < TIMERS)
        *value = tim_read(sp, block, reg, instant);
    else if (block == B_ADC)
        *value = adc_read(sp, reg);
    else
        *value = clk_read(sp, reg);
    return 0;
}

int sp_write(struct sp *sp, uint32_t offset, uint64_t instant, uint32_t value) {
    int block = block_of(offset), which;
    uint32_t reg = offset & 0xFFFu;
    if (block < 0) return SP_UNMAPPED;
    instant = bench_cycle(sp, instant);
    if (instant < sp->last) return SP_TIME;
    sp->last = instant;
    advance(sp, instant);
    if (gated(sp, block))
        return 0;
    if (block < TIMERS)
        tim_write(sp, block, reg, value, instant);
    else if (block == B_ADC)
        adc_write(sp, reg, value, instant);
    else
        clk_write(sp, reg, value, instant);
    sp->next = earliest(sp, &which);
    return 0;
}
