/* K5 `chain` (sigbench): `pin-scan`, `event-chain`, and the polled capture of `pin-edge`
 * (specs/planned/connections/signal-report.md at caefe55d3, "Benchmarks and kernels"). Firmware's polled forms: ZMK's
 * polling matrix (L16), pin reads (H11), input capture flags (`TIM_InputCapture_Init`, H11).
 *
 * The table's items and their code:
 * - per frame, 400 or 800 frames /s, firmware loads a table of 16 pulse widths, a bit every 1.67 us: DShot600, a bit of
 *   80 ticks of 48 MHz, a 1 high for 60 ticks and a 0 for 30; `frame_widths` builds each frame's 16 bits, an 11-bit
 *   throttle, the telemetry bit, and the 4-bit checksum; `load` writes them into TIM1's TABLE between frames;
 * - a timer's update steps a second timer through the table, DShot's DMA to the compare registers: TIM0 on the bench
 *   clock with the frame's period starts TIM1 (TRGEN), which runs a BURST of 16 periods, its CCR from TABLE;
 * - whose output pin is captured with a timestamp per edge by a third timer: TIM2 on 48 MHz captures TIM1's output at
 *   each edge (CAPSEL 2); firmware polls the capture count and checks every width: high widths equal the table, low
 *   widths the period minus it;
 * - then it scans a 4 x 6 pin matrix, the keyboard behind port A, one row per millisecond of timer time: TIM3 on the
 *   bench clock updates every 1 ms, the matrix's scan; after each, firmware takes the next row high, the others low,
 *   and reads the columns;
 * - and compares the keys seen: with the keys `init` replays from `key_changes`, the list that the keyboard replays
 *   from play's rise, just before TIM3's start. An entry for the scan n lies half a millisecond before it, so no
 *   simulator's timing decides what the scan reads.
 * The chain runs with no CPU between frames. The checksum folds in every width and the columns read at each scan,
 * which the models fix at their instants; never an absolute capture, which depends on when TIM2 started. TIM1's
 * updates, 267 bench cycles apart, are polled each loop pass, since a second one before the read is an overrun. */
#include "membench_common.h"
#include "sigbench.h"

#define BIT_TICKS 80u      /* DShot600's bit: 80 ticks of 48 MHz, exactly 1/600 000 s */
#define ONE_TICKS 60u
#define ZERO_TICKS 30u
#define BITS 16u
#define FRAMES 3u
#define PERIOD_400 400000u /* bench cycles: 400 frames /s */
#define PERIOD_800 200000u /* 800 frames /s */
#define EDGES (2u * BITS)  /* a rise at each bit's start, a fall at its match */
#define SCAN_PERIOD 160000u /* 1 ms of the bench clock */
#define SCAN_COUNT 8u

/* Each frame's throttle and telemetry bit. */
static const uint16_t throttle[FRAMES] = {48u, 1046u, 2047u};
static const uint8_t telemetry[FRAMES] = {0u, 1u, 0u};

/* The keyboard's list (specs/architecture/bench-peripherals.md, "The keyboard"): the key of ROW and COLUMN goes down or up for
 * the scan SCAN, from 1. */
static const struct {
    uint8_t scan, row, column, down;
} key_changes[] = {
    {2, 1, 3, 1}, {4, 1, 3, 0}, {5, 0, 5, 1}, {6, 1, 1, 1}, {6, 1, 4, 1}, {6, 2, 0, 1},
    {7, 3, 4, 1}, {8, 0, 5, 0}, {8, 1, 1, 0}, {8, 1, 4, 0}, {8, 2, 0, 0}, {8, 3, 4, 0},
};
#define KEY_CHANGES (sizeof key_changes / sizeof key_changes[0])

static uint32_t widths[FRAMES][BITS];
static uint8_t keys_seen[SCAN_COUNT]; /* the columns the row read at each scan must show */
static uint32_t fails, failures, calls;

/* The row firmware reads after the scan N, from 1: one row per millisecond. */
static inline uint32_t row_of(uint32_t n) { return (n - 1u) % KEYS_ROWS; }

/* DShot's frame: throttle << 1 | telemetry, then the checksum of its three nibbles, sent MSB first. */
static void frame_widths(uint32_t *w, uint32_t t, uint32_t telem) {
    uint32_t v = (t << 1) | telem;
    uint32_t packet = (v << 4) | ((v ^ (v >> 4) ^ (v >> 8)) & 0xFu);
    for (uint32_t i = 0u; i < BITS; i++) w[i] = (packet >> (BITS - 1u - i)) & 1u ? ONE_TICKS : ZERO_TICKS;
}

static void load(const uint32_t *w) {
    for (uint32_t i = 0u; i < BITS; i++) TIM1->TABLE[i] = w[i];
}

/* One frame: polls TIM1's updates and TIM2's captures until the burst's 16 updates and 32 edges, and checks every
 * width against W. */
static uint32_t frame(uint32_t h, const uint32_t *w) {
    uint32_t updates = 0u, edges_seen = 0u, prev = 0u, n = SIG_TIMEOUT;
    while (updates < BITS || edges_seen < EDGES) {
        uint32_t s = TIM1->SR;
        if (s & TIM_SR_OVR) fails++;
        updates += s & TIM_SR_UIF;
        if (TIM2->CAPN != 0u) {
            uint32_t c = TIM2->CAPT;
            if (edges_seen != 0u) {
                uint32_t width = c - prev, bit = (edges_seen - 1u) / 2u;
                /* an odd edge ends a bit's high part, an even one its low part */
                uint32_t expect = edges_seen & 1u ? w[bit] : BIT_TICKS - w[bit];
                if (width != expect) fails++;
                h = mb_mix(h, width);
            }
            prev = c;
            edges_seen++;
        }
        if (--n == 0u) {
            fails++;
            break;
        }
    }
    if (updates != BITS || edges_seen != EDGES) fails++;
    return h;
}

void sigbench_chain_init(void) {
    for (uint32_t f = 0u; f < FRAMES; f++) frame_widths(widths[f], throttle[f], telemetry[f]);
    uint8_t keys[KEYS_ROWS] = {0u, 0u, 0u, 0u};
    for (uint32_t n = 1u, e = 0u; n <= SCAN_COUNT; n++) {
        for (; e < KEY_CHANGES && key_changes[e].scan <= n; e++) {
            uint8_t bit = (uint8_t)(1u << key_changes[e].column);
            uint8_t *row = &keys[key_changes[e].row];
            *row = key_changes[e].down ? *row | bit : *row & (uint8_t)~bit;
        }
        keys_seen[n - 1u] = keys[row_of(n)];
    }
    PORTA->MODE = (PORTA->MODE & ~PORTA_MODE_KEYS_MASK) | PORTA_MODE_KEYS;
    fails = failures = calls = 0u;
}

uint32_t sigbench_chain_call(void) {
    fails = 0u;
    calls++;
    for (uint32_t t = 0u; t < 4u; t++) (void)sig_tim_stop(BENCH_TIMER(t));
    PORTA->SETCLR = PORTA_CLEAR(KEYS_PLAY | KEYS_ROW_PINS);
    uint32_t h = MB_SEED;

    /* The chain: TIM0 starts TIM1's burst each frame; TIM2 captures TIM1's output. */
    sig_tim_setup(TIM2, 0u, 0xFFFFFFFFu, SIG_NO_MATCH);
    sig_tim_setup(TIM1, 0u, BIT_TICKS - 1u, SIG_NO_MATCH);
    TIM1->BURST = BITS;
    load(widths[0]);
    sig_tim_setup(TIM0, 0u, PERIOD_400 - 1u, SIG_NO_MATCH);
    (void)TIM1->SR;
    (void)TIM2->SR;
    TIM2->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_48M | TIM_CTRL_CAPSEL_EDGE;
    TIM1->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_48M | TIM_CTRL_TRGEN;
    TIM0->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BENCH;
    for (uint32_t f = 0u; f < FRAMES; f++) {
        h = frame(h, widths[f]);
        uint32_t s = TIM0->SR; /* the update that started this frame */
        if ((s & (TIM_SR_UIF | TIM_SR_OVR)) != TIM_SR_UIF) fails++;
        if (f + 1u < FRAMES) {
            load(widths[f + 1u]);
            /* At the next update, the next frame's start: the frames 1/400 s apart until then, then 1/800 s. */
            TIM0->ARR = PERIOD_800 - 1u;
        }
    }
    fails += sig_tim_stop(TIM0);
    fails += sig_tim_stop(TIM1);
    fails += sig_tim_stop(TIM2);

    /* The matrix: a scan at each TIM3 update, one row read per scan. */
    sig_tim_setup(TIM3, 0u, SCAN_PERIOD - 1u, SIG_NO_MATCH);
    (void)TIM3->SR;
    PORTA->SETCLR = KEYS_PLAY;
    TIM3->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BENCH;
    for (uint32_t n = 1u; n <= SCAN_COUNT; n++) {
        uint32_t s, k = SIG_TIMEOUT;
        do {
            s = TIM3->SR;
            if (s & TIM_SR_OVR) fails++;
        } while (!(s & TIM_SR_UIF) && --k);
        if (k == 0u) fails++;
        uint32_t row = KEYS_ROW(row_of(n));
        PORTA->SETCLR = PORTA_CLEAR(KEYS_ROW_PINS & ~row) | row;
        uint32_t columns = KEYS_COLUMNS(PORTA->IDR);
        if (columns != keys_seen[n - 1u]) fails++;
        h = mb_mix(h, columns);
    }
    fails += sig_tim_stop(TIM3);
    PORTA->SETCLR = PORTA_CLEAR(KEYS_PLAY | KEYS_ROW_PINS);
    failures += fails;
    return mb_mix(h, fails);
}

int sigbench_chain_verify(void) {
    return calls != 0u && failures == 0u && keys_seen[1] == 0x08u && keys_seen[5] == 0x12u;
}
