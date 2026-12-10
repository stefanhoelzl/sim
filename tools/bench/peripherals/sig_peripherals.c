/* The sig C model (sig_peripherals.h); its rules are sigbench-competitors.md's "Behavior the models share", each at
 * the function that keeps it. Every instant is in bench-clock cycles since reset.
 *
 * The model steps from event to event: each access first fires, in time order, every model event up to its instant
 * (a timer's update or match, a UART's bit boundary or sample or idle line, a conversion's end), then acts. Events at
 * one instant fire in a fixed order: the converter, TIM0 to TIM3, the transmitters, the receivers; a trigger between
 * blocks acts inside its source event, at its instant. The rules the note leaves open, which no kernel reaches, are
 * named where they are kept ("open:").
 *
 * A debug build (SP_PRINT_EVENTS defined) prints the event counts to stderr at a write to CLK + 0xFFC, which only a
 * debug build of a sigbench ELF makes after its window. */
#include "sig_peripherals.h"

#include <stdlib.h>
#ifdef SP_PRINT_EVENTS
#include <stdio.h>
#endif

#include "sig_edges.h"

#define NEVER UINT64_MAX

enum { TIMERS = 4, UARTS = 2, TABLE_SIZE = 16, CAPTURES = 32, FIFO = 16, RING = 32 };
enum { B_UART0 = 4, B_UART1 = 5, B_ADC = 6, B_MX = 7, B_CLK = 8 }; /* the blocks, offset / 0x1000; TIMn at n */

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

#define UART_EN 0x1u
#define UART_PCE 0x2u
#define UART_IDLE 0x4u
#define UART_FE 0x100u
#define UART_PE 0x200u

struct uart {
    uint32_t cr, brr, sr; /* sr: IDLE and OVR; TXE and TC are states */
    /* the transmitter: the FIFO, and the frame on the line, its bit `bit` from `start`, `bits` of `width` cycles */
    uint8_t txq[FIFO];
    uint32_t tx_head, txn;
    int busy, bit, bits;
    uint64_t start;
    uint32_t width, pattern;
    /* the receiver of the other UART's transmit line, `line` */
    int line, hunting, framing, idle_armed;
    uint64_t hunt_from, high_since, received_at, edge;
    uint32_t r_width, r_bits, r_bit, r_data, r_pe;
    uint16_t rxq[FIFO];
    uint32_t rx_head, rxn;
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

struct mx {
    uint32_t ctrl, row, scans, next;
    uint8_t keys[4];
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
    uint64_t last;      /* the previous access's instant */
    uint64_t next;      /* the earliest event's instant, NEVER when none */
    struct tim tim[TIMERS];
    struct uart uart[UARTS];
    struct adc adc;
    struct mx mx;
    struct clk clk;
    uint64_t events[SP_KINDS];
};

static void reset_state(struct sp *sp) {
    *sp = (struct sp){0};
    for (int n = 0; n < TIMERS; n++) sp->tim[n].arr = 0xFFFFFFFFu;
    for (int u = 0; u < UARTS; u++) sp->uart[u].line = 1; /* a line is high at reset */
    sp->clk.enr = 0xFu;
    sp->next = NEVER;
}

struct sp *sp_create(void) {
    struct sp *sp = malloc(sizeof *sp);
    if (sp) reset_state(sp);
    return sp;
}

void sp_reset(struct sp *sp) { reset_state(sp); }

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
static void mx_scan(struct sp *sp);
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

/* Timer N's own events up to t, fired before an access of another block reads its count at t. */
static void tim_catch_up(struct sp *sp, int n, uint64_t t) {
    int update;
    while (tim_next(sp, n, &update) <= t) tim_fire(sp, n);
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
     * matrix's scan and the clock block's switch */
    if (n + 1 < TIMERS && (sp->tim[n + 1].ctrl & (TIM_EN | TIM_TRGEN)) == (TIM_EN | TIM_TRGEN)) tim_start(sp, n + 1, t);
    if (n == 0 && (sp->adc.ctrl & ADC_EN) && ((sp->adc.ctrl >> 1) & 3u) == 1u) adc_start(sp, t);
    if (n == 3) {
        mx_scan(sp);
        clk_switch(sp, t);
    }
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
    case 0x00: { /* EN rising starts, or arms with TRGEN; EN falling stops. Open: a change of CKSEL or TRGEN while
                  * EN is set restarts. */
        uint32_t old = m->ctrl;
        m->ctrl = value & 0x3Fu;
        if (!(value & TIM_EN)) {
            if (m->running) tim_stop(sp, n, t, tim_cnt(sp, n, t));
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

/* --------------------------------------------------------------------------------------------------- the UARTs */

static uint32_t uart_width(uint32_t brr) { return brr < 16u ? 16u : brr; } /* BRR below 16 acts as 16 */
static uint32_t uart_bits(uint32_t cr) { return cr & UART_PCE ? 11u : 10u; }

static uint32_t parity8(uint32_t b) {
    b ^= b >> 4;
    b ^= b >> 2;
    b ^= b >> 1;
    return b & 1u;
}

/* A level change of UART U's transmit line at t, which UART U ^ 1 receives: a falling edge after the hunt's start
 * starts a frame. */
static void line_to(struct sp *sp, int u, int level, uint64_t t) {
    struct uart *rx = &sp->uart[u ^ 1];
    if (level == rx->line) return;
    rx->line = level;
    if (level) {
        rx->high_since = t;
    } else if ((rx->cr & UART_EN) && rx->hunting && t >= rx->hunt_from) {
        rx->hunting = 0;
        rx->framing = 1;
        rx->edge = t;
        rx->r_width = uart_width(rx->brr);
        rx->r_bits = uart_bits(rx->cr);
        rx->r_bit = rx->r_data = rx->r_pe = 0;
    }
}

/* A frame from the FIFO's head at t: a start bit 0, 8 data bits LSB first, even parity with PCE, a stop bit 1, each
 * BRR cycles, with BRR and CR as they are at its start. */
static void tx_frame(struct sp *sp, int u, uint64_t t) {
    struct uart *x = &sp->uart[u];
    uint32_t byte = x->txq[x->tx_head];
    x->tx_head = (x->tx_head + 1u) % FIFO;
    x->txn--;
    x->busy = 1;
    x->bit = 0;
    x->start = t;
    x->width = uart_width(x->brr);
    x->bits = (int)uart_bits(x->cr);
    x->pattern = byte << 1 | (x->cr & UART_PCE ? parity8(byte) << 9 : 0) | 1u << (x->bits - 1);
    line_to(sp, u, 0, t);
}

static uint64_t tx_next(const struct uart *x) {
    return x->busy ? add_sat(x->start, mul_sat((uint64_t)x->bit + 1u, x->width)) : NEVER;
}

/* A bit boundary: the next bit, or the frame's end, where the next frame starts at once if the FIFO holds one. Open:
 * frames start only while EN is set; with EN clear the FIFO is dropped. */
static void tx_fire(struct sp *sp, int u) {
    struct uart *x = &sp->uart[u];
    uint64_t t = tx_next(x);
    if (++x->bit < x->bits) {
        line_to(sp, u, (int)((x->pattern >> x->bit) & 1u), t);
        return;
    }
    x->busy = 0;
    if (x->txn && (x->cr & UART_EN))
        tx_frame(sp, u, t);
    else
        x->txn = 0;
}

/* The receiver's next event: the next sample of its frame at edge + floor(BRR (2i + 1) / 2), or IDLE once the line
 * has been high for one of its frames after a frame was received. *SAMPLE says which. */
static uint64_t rx_next(const struct uart *r, int *sample) {
    uint64_t at = NEVER;
    *sample = 0;
    if (r->idle_armed && r->line && (r->cr & UART_EN)) {
        uint64_t idle = add_sat(r->high_since, (uint64_t)uart_bits(r->cr) * uart_width(r->brr));
        at = idle > r->received_at ? idle : r->received_at;
    }
    if (r->framing) {
        uint64_t s = r->edge + (uint64_t)r->r_width * (2u * r->r_bit + 1u) / 2u;
        if (s <= at) {
            *sample = 1;
            at = s;
        }
    }
    return at;
}

static void rx_fire(struct sp *sp, int u) {
    struct uart *r = &sp->uart[u];
    int sample;
    uint64_t t = rx_next(r, &sample);
    if (!sample) {
        r->sr |= UART_IDLE;
        r->idle_armed = 0;
        return;
    }
    uint32_t v = (uint32_t)r->line, i = r->r_bit++;
    if (i == 0) {
        if (v) { /* a start sample of 1 ends the frame unreceived */
            r->framing = 0;
            r->hunting = 1;
            r->hunt_from = t + 1u;
        }
        return;
    }
    if (i <= 8) {
        r->r_data |= v << (i - 1);
    } else if (i + 1 < r->r_bits) {
        r->r_pe = v != parity8(r->r_data);
    }
    if (i + 1 < r->r_bits) return;
    /* the stop sample: the frame into the FIFO with FE and PE, then the hunt for a falling edge after it */
    r->framing = 0;
    r->hunting = 1;
    r->received_at = t;
    r->hunt_from = t + 1u;
    r->idle_armed = 1;
    if (r->rxn == FIFO) {
        r->sr |= SR_OVR;
        return;
    }
    r->rxq[(r->rx_head + r->rxn++) % FIFO] = (uint16_t)(r->r_data | (v ? 0 : UART_FE) | (r->r_pe ? UART_PE : 0));
    sp->events[SP_BYTE(u)]++;
}

static uint32_t uart_read(struct sp *sp, int u, uint32_t reg) {
    struct uart *x = &sp->uart[u];
    switch (reg) {
    case 0x00: return x->cr;
    case 0x04: return x->brr;
    case 0x0C: { /* pops the oldest frame, 0 when empty */
        if (!x->rxn) return 0;
        uint32_t v = x->rxq[x->rx_head];
        x->rx_head = (x->rx_head + 1u) % FIFO;
        x->rxn--;
        return v;
    }
    case 0x10: { /* TXE, TC; IDLE and OVR, which the read clears */
        uint32_t sr = (x->txn < FIFO ? 1u : 0u) | (!x->txn && !x->busy ? 2u : 0u) | x->sr;
        x->sr = 0;
        return sr;
    }
    case 0x14: return x->rxn;
    case 0x18: return x->txn;
    default: return 0;
    }
}

static void uart_write(struct sp *sp, int u, uint32_t reg, uint32_t value, uint64_t t) {
    struct uart *x = &sp->uart[u];
    switch (reg) {
    case 0x00: { /* EN rising starts the receiver's hunt; EN falling stops it. Open: a frame being received drops */
        uint32_t old = x->cr;
        x->cr = value & 3u;
        if ((value & UART_EN) && !(old & UART_EN)) {
            x->hunting = 1;
            x->hunt_from = t;
        } else if (!(value & UART_EN)) {
            x->hunting = x->framing = x->idle_armed = 0;
        }
        break;
    }
    case 0x04: x->brr = value; break;
    case 0x08: /* into the FIFO; an idle transmitter starts the frame now. Open: ignored while EN is clear */
        if (!(x->cr & UART_EN)) break;
        if (x->txn == FIFO) {
            x->sr |= SR_OVR;
            break;
        }
        x->txq[(x->tx_head + x->txn++) % FIFO] = (uint8_t)value;
        if (!x->busy) tx_frame(sp, u, t);
        break;
    default: break;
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

/* -------------------------------------------------------------------------------------------------- the matrix */

/* At each TIM3 update after EN, the scan n: every edge with a scan index up to n applies, and the keys latch. */
static void mx_scan(struct sp *sp) {
    struct mx *m = &sp->mx;
    if (!(m->ctrl & 1u)) return;
    m->scans++;
    for (; m->next < SIG_EDGE_COUNT && sig_edges[m->next].scan <= m->scans; m->next++) {
        const struct sig_edge *e = &sig_edges[m->next];
        uint8_t bit = (uint8_t)(1u << e->col);
        m->keys[e->row] = e->down ? (uint8_t)(m->keys[e->row] | bit) : (uint8_t)(m->keys[e->row] & ~bit);
    }
}

static uint32_t mx_read(const struct sp *sp, uint32_t reg) {
    const struct mx *m = &sp->mx;
    switch (reg) {
    case 0x00: return m->ctrl;
    case 0x04: return m->row;
    case 0x08: return m->row < 4u ? m->keys[m->row] : 0u;
    case 0x0C: return m->scans;
    default: return 0;
    }
}

/* EN rising restarts the scans and the keys at the edge list's start. */
static void mx_write(struct sp *sp, uint32_t reg, uint32_t value) {
    struct mx *m = &sp->mx;
    if (reg == 0x00) {
        if ((value & 1u) && !(m->ctrl & 1u)) *m = (struct mx){.row = m->row};
        m->ctrl = value & 1u;
    } else if (reg == 0x04) {
        m->row = value;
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
            "capture0", "capture1", "capture2", "capture3", "byte0", "byte1", "code", "switch"};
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

/* The earliest event: its instant, and which component holds it (0 the converter, 1 to 4 the timers, 5 and 6 the
 * transmitters, 7 and 8 the receivers), the first in that order at one instant. */
static uint64_t earliest(const struct sp *sp, int *which) {
    uint64_t at = sp->adc.converting ? sp->adc.end : NEVER, t;
    int flag;
    *which = 0;
    for (int n = 0; n < TIMERS; n++)
        if ((t = tim_next(sp, n, &flag)) < at) at = t, *which = 1 + n;
    for (int u = 0; u < UARTS; u++)
        if ((t = tx_next(&sp->uart[u])) < at) at = t, *which = 5 + u;
    for (int u = 0; u < UARTS; u++)
        if ((t = rx_next(&sp->uart[u], &flag)) < at) at = t, *which = 7 + u;
    return at;
}

/* Fires every event up to t, in time order. */
static void advance(struct sp *sp, uint64_t t) {
    while (sp->next <= t) {
        int which;
        earliest(sp, &which);
        if (which == 0)
            adc_fire(sp);
        else if (which <= TIMERS)
            tim_fire(sp, which - 1);
        else if (which <= TIMERS + UARTS)
            tx_fire(sp, which - 1 - TIMERS);
        else
            rx_fire(sp, which - 1 - TIMERS - UARTS);
        sp->next = earliest(sp, &which);
    }
}

/* ------------------------------------------------------------------------------------------------- the window */

/* The block of OFFSET, or -1 for one outside the nine blocks or not a word's. */
static int block_of(uint32_t offset) { return offset >= SP_SIZE || (offset & 3u) ? -1 : (int)(offset >> 12); }

/* A timer whose CLK.ENR bit is clear: its registers read 0 and ignore writes, and it keeps counting. */
static int gated(const struct sp *sp, int block) { return block < TIMERS && !((sp->clk.enr >> block) & 1u); }

int sp_read(struct sp *sp, uint32_t offset, uint64_t instant, uint32_t *value) {
    int block = block_of(offset);
    uint32_t reg = offset & 0xFFFu;
    if (block < 0) return SP_UNMAPPED;
    if (instant < sp->last) return SP_TIME;
    sp->last = instant;
    advance(sp, instant);
    if (gated(sp, block))
        *value = 0;
    else if (block < TIMERS)
        *value = tim_read(sp, block, reg, instant);
    else if (block == B_UART0 || block == B_UART1)
        *value = uart_read(sp, block - B_UART0, reg);
    else if (block == B_ADC)
        *value = adc_read(sp, reg);
    else if (block == B_MX)
        *value = mx_read(sp, reg);
    else
        *value = clk_read(sp, reg);
    return 0;
}

int sp_write(struct sp *sp, uint32_t offset, uint64_t instant, uint32_t value) {
    int block = block_of(offset), which;
    uint32_t reg = offset & 0xFFFu;
    if (block < 0) return SP_UNMAPPED;
    if (instant < sp->last) return SP_TIME;
    sp->last = instant;
    advance(sp, instant);
    if (gated(sp, block))
        return 0;
    if (block < TIMERS)
        tim_write(sp, block, reg, value, instant);
    else if (block == B_UART0 || block == B_UART1)
        uart_write(sp, block - B_UART0, reg, value, instant);
    else if (block == B_ADC)
        adc_write(sp, reg, value, instant);
    else if (block == B_MX)
        mx_write(sp, reg, value);
    else
        clk_write(sp, reg, value, instant);
    sp->next = earliest(sp, &which);
    return 0;
}
