/* K3 `serial` (sigbench): `byte-interrupt`, `burst-ring`, and `byte-poll` in their polled forms, and
 * `line-reconfigure` (specs/planned/connections/signal-report.md at caefe55d3, "Benchmarks and kernels"). Firmware's
 * polled forms: `HAL_UART_Transmit` and `HAL_UART_Receive` (H7), `HAL_UARTEx_ReceiveToIdle` (H8), NuttX's
 * `stm32_serial_dma_poll` (R11), every console's poll (R12).
 *
 * The table's items and their code:
 * - two UARTs, the transmit line of each wired to the receive line of the other: UART0 and UART1; the bursts go one way,
 *   then the other; the lines go through pins of port A, which `init` gives to the UARTs, and nets that join them;
 * - firmware sends bursts of 1-256 bytes polling TX empty: `burst_matched` writes TDR whenever SR shows TXE;
 * - it receives into a 16-byte FIFO by polling its count, the DMA's remaining count's role, and the idle flag:
 *   `burst_matched` pops RDR whenever RXCNT is not 0, then polls the receiver's SR until IDLE, as ReceiveToIdle ends;
 * - gaps of 0-1 ms between bursts: a wait on TIM0, free-running on the bench clock, after the receiver's IDLE;
 * - every few bursts it changes the baud rate or format, first of one side, then the other, as a probe does: `configure`
 *   disables the UART, writes BRR, and enables it with or without parity: 115 200 baud, 9 600, 500 000 with parity, and
 *   back; the bursts between the two sides' changes run at mismatched settings;
 * - it counts the framing and parity errors of the bursts sent between: `burst_mismatched` writes the whole burst, at
 *   most 16 bytes, into the transmit FIFO at once, checks TXCNT is its length minus one after the last write so the
 *   frames run back to back whatever the write instants, then counts the frames received, their FE and their PE.
 * The checksum folds in the bytes of the matched bursts and the frames, framing errors, and parity errors of each
 * mismatched burst, which the receiver model fixes at each frame's stop sample; never a count of polls. Each burst
 * starts after the previous burst's receiver saw IDLE, so its receiver hunts from a high line.
 *
 * The self-check of a mismatched burst: `init` runs the receiver's rule (specs/architecture/bench-peripherals.md, "The
 * UARTs") over the transmitted waveform and keeps the frames, FE, and PE each mismatched burst must give. */
#include "membench_common.h"
#include "sigbench.h"

#define BRR_115200 1389u
#define BRR_9600 16667u
#define BRR_500000 320u
#define US 160u /* bench cycles per microsecond */

enum { CONFIGURE, BURST };
enum { PATTERN, PROBE }; /* a burst's bytes: the matched bursts' pattern, or the probes' table */

struct step {
    uint8_t kind;
    uint8_t who;     /* CONFIGURE: the side, 0 UART0 or 1 UART1; BURST: the sender */
    uint8_t cr;      /* CONFIGURE: CR's value */
    uint8_t source;  /* BURST: PATTERN or PROBE */
    uint16_t len;    /* BURST: bytes */
    uint16_t at;     /* BURST: the first byte's index in its source */
    uint32_t value;  /* CONFIGURE: BRR; BURST: the gap after it in bench cycles */
};

#define CFG(side, brr, cr) {CONFIGURE, side, cr, 0, 0, 0, brr}
#define TX(from, source, at, len, gap) {BURST, from, 0, source, len, at, gap}
#define EN UART_CR_EN
#define EN_PARITY (UART_CR_EN | UART_CR_PCE)

/* One call's script, about 45 ms: 314 bytes in 8 matched bursts, and 6 mismatched bursts of 68 bytes, which the
 * receivers take as 45 frames (`init`'s rule; 30 with FE, 11 with PE). */
static const struct step script[] = {
    CFG(0, BRR_115200, EN),
    CFG(1, BRR_115200, EN),
    TX(0, PATTERN, 0, 1, 0),
    TX(1, PATTERN, 1, 16, 100 * US),
    TX(0, PATTERN, 17, 256, 1000 * US),
    TX(1, PATTERN, 273, 5, 250 * US),
    CFG(0, BRR_9600, EN),             /* the probe: 9 600 baud on one side */
    TX(0, PROBE, 0, 2, 0),            /* 9 600 into 115 200 */
    TX(1, PROBE, 2, 16, 0),           /* 115 200 into 9 600 */
    CFG(1, BRR_9600, EN),             /* the other side follows */
    TX(0, PATTERN, 278, 1, 0),
    CFG(0, BRR_500000, EN_PARITY),    /* 500 000 baud with parity on one side */
    TX(0, PROBE, 18, 16, 0),          /* 500 000 with parity into 9 600 */
    TX(1, PROBE, 34, 2, 0),           /* 9 600 into 500 000 with parity */
    CFG(1, BRR_500000, EN_PARITY),
    TX(1, PATTERN, 279, 16, 0),
    TX(0, PATTERN, 295, 16, 0),
    CFG(0, BRR_115200, EN),           /* back to 115 200 without parity */
    TX(0, PROBE, 36, 16, 0),          /* 115 200 into 500 000 with parity */
    TX(1, PROBE, 52, 16, 0),          /* 500 000 with parity into 115 200 */
    CFG(1, BRR_115200, EN),
    TX(0, PATTERN, 311, 3, 0),
};
#define STEPS (sizeof script / sizeof script[0])
#define PATTERN_BYTES 314u
#define PROBE_BYTES 68u
#define MISMATCHED 6u

/* The probes' bytes: runs of zeros and ones, alternating bits, and single edges. */
static const uint8_t probe[PROBE_BYTES] = {
    0x00, 0xFF,                                                                                     /* 0 */
    0x55, 0xAA, 0x00, 0xFF, 0x0F, 0xF0, 0x01, 0x80, 0x7E, 0x81, 0x33, 0xCC, 0x00, 0x10, 0xFE, 0x3C, /* 2 */
    0x00, 0x55, 0xFF, 0xAA, 0x80, 0x01, 0xF0, 0x0F, 0x24, 0xDB, 0x00, 0x00, 0x99, 0x66, 0x7F, 0xE0, /* 18 */
    0x00, 0xAA,                                                                                     /* 34 */
    0xA5, 0x5A, 0x00, 0xFF, 0x11, 0xEE, 0x0F, 0xF0, 0x55, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, /* 36 */
    0xC3, 0x3C, 0x00, 0xFF, 0x55, 0xAA, 0x6D, 0xB6, 0x80, 0x00, 0x7F, 0x01, 0x18, 0xE7, 0x00, 0x42, /* 52 */
};

static uint8_t pattern[PATTERN_BYTES];

/* What a mismatched burst must give: frames received, and those with FE and with PE. */
struct expect {
    uint32_t frames, fe, pe;
};
static struct expect expected[MISMATCHED];
static uint32_t ambiguous; /* an edge or a sample at the same instant as the other's: the script must avoid them */

/* The firmware's view of each side's settings. */
static uint32_t brr[2], cr[2];
static uint32_t fails, failures, calls;

static inline struct bench_uart_regs *uart(uint32_t side) { return side ? UART1 : UART0; }

static inline uint32_t parity8(uint32_t b) {
    b ^= b >> 4;
    b ^= b >> 2;
    b ^= b >> 1;
    return b & 1u;
}

/* The transmitted line at T cycles after the first start bit: LEN frames back to back of BRR cycles per bit, high
 * before and after. */
static uint32_t line(const uint8_t *d, uint32_t len, uint32_t brr_t, uint32_t pce, int64_t t) {
    if (t < 0) return 1u;
    uint64_t frame = (uint64_t)(pce ? 11u : 10u) * brr_t;
    uint64_t k = (uint64_t)t / frame;
    if (k >= len) return 1u;
    uint32_t bit = (uint32_t)(((uint64_t)t - k * frame) / brr_t);
    if (bit == 0u) return 0u;
    if (bit <= 8u) return (d[k] >> (bit - 1u)) & 1u;
    if (pce && bit == 9u) return parity8(d[k]);
    return 1u;
}

/* The receiver's rule over that line: hunting from a high line, a falling edge at e, the bit i sampled at
 * e + floor(BRR x (2i + 1) / 2); a start sample of 1 ends the frame unreceived; FE for a stop sample of 0, PE for a
 * parity that differs; then it hunts for a falling edge after its last sample. */
static struct expect simulate(const uint8_t *d, uint32_t len, uint32_t brr_t, uint32_t pce_t, uint32_t brr_r,
                              uint32_t pce_r) {
    struct expect e = {0u, 0u, 0u};
    uint64_t end = (uint64_t)len * (pce_t ? 11u : 10u) * brr_t; /* the last boundary: the line high from here */
    uint32_t bits_r = pce_r ? 11u : 10u;
    int64_t hunt = -1; /* the receiver takes a falling edge after this instant */
    for (;;) {
        uint64_t m = hunt < 0 ? 0u : (uint64_t)hunt / brr_t + 1u;
        if (hunt >= 0 && (uint64_t)hunt % brr_t == 0u && line(d, len, brr_t, pce_t, hunt - 1) &&
            !line(d, len, brr_t, pce_t, hunt))
            ambiguous++;
        while (m * brr_t < end && !(line(d, len, brr_t, pce_t, (int64_t)(m * brr_t) - 1) &&
                                    !line(d, len, brr_t, pce_t, (int64_t)(m * brr_t))))
            m++;
        if (m * brr_t >= end) return e;
        uint64_t edge = m * brr_t;
        uint32_t data = 0u, bad_parity = 0u, stop = 1u;
        int64_t at = 0;
        for (uint32_t i = 0u; i < bits_r; i++) {
            at = (int64_t)(edge + (uint64_t)brr_r * (2u * i + 1u) / 2u);
            if (line(d, len, brr_t, pce_t, at - 1) != line(d, len, brr_t, pce_t, at)) ambiguous++; /* on an edge */
            uint32_t v = line(d, len, brr_t, pce_t, at);
            if (i == 0u) {
                if (v) break; /* a start sample of 1: unreceived */
            } else if (i <= 8u) {
                data |= v << (i - 1u);
            } else if (pce_r && i == 9u) {
                bad_parity = v != parity8(data);
            } else {
                stop = v;
            }
            if (i == bits_r - 1u) {
                e.frames++;
                e.fe += stop == 0u;
                e.pe += bad_parity;
            }
        }
        hunt = at;
    }
}

static const uint8_t *bytes_of(const struct step *s) { return (s->source == PATTERN ? pattern : probe) + s->at; }

static void configure(uint32_t side, uint32_t b, uint32_t c) {
    struct bench_uart_regs *u = uart(side);
    u->CR = 0u;
    u->BRR = b;
    u->CR = c;
    brr[side] = b;
    cr[side] = c;
}

static inline uint32_t read_sr(struct bench_uart_regs *u) {
    uint32_t s = u->SR;
    if (s & UART_SR_OVR) fails++;
    return s;
}

/* Polls the receiver's SR until IDLE. */
static void wait_idle(struct bench_uart_regs *rx) {
    uint32_t n = SIG_TIMEOUT;
    while (!(read_sr(rx) & UART_SR_IDLE))
        if (--n == 0u) {
            fails++;
            return;
        }
}

/* Waits CYCLES of the bench clock on TIM0. */
static void wait_cycles(uint32_t cycles) {
    uint32_t until = TIM0->CNT + cycles, n = SIG_TIMEOUT;
    while (sig_since(TIM0->CNT, until) < 0)
        if (--n == 0u) {
            fails++;
            return;
        }
}

/* A burst at matching settings: TX empty polled per byte, the receive FIFO's count polled, then IDLE. The receiver's
 * SR isn't read before the last byte, so IDLE and OVR wait in it. */
static uint32_t burst_matched(uint32_t h, struct bench_uart_regs *tx, struct bench_uart_regs *rx, const uint8_t *d,
                              uint32_t len) {
    uint32_t sent = 0u, got = 0u, n = SIG_TIMEOUT;
    while (got < len) {
        if (sent < len && (read_sr(tx) & UART_SR_TXE)) tx->TDR = d[sent++];
        if (rx->RXCNT != 0u) {
            uint32_t w = rx->RDR;
            if (w != d[got]) fails++;
            h = mb_mix(h, w);
            got++;
        }
        if (--n == 0u) {
            fails++;
            break;
        }
    }
    wait_idle(rx);
    return h;
}

/* A burst at mismatched settings: written at once, the receiver's frames counted until two of its frames after the
 * transmitter's last stop bit, by when IDLE is set if any frame came. */
static uint32_t burst_mismatched(uint32_t h, struct bench_uart_regs *tx, struct bench_uart_regs *rx, uint32_t rx_side,
                                 const uint8_t *d, uint32_t len, const struct expect *e) {
    for (uint32_t i = 0u; i < len; i++) tx->TDR = d[i];
    if (tx->TXCNT != len - 1u) fails++; /* the first frame still running: the rest back to back */
    struct expect got = {0u, 0u, 0u};
    uint32_t settle = 2u * 11u * brr[rx_side] + 2000u, until = 0u, done = 0u, n = SIG_TIMEOUT;
    for (;;) {
        while (rx->RXCNT != 0u) {
            uint32_t w = rx->RDR;
            got.frames++;
            got.fe += (w & UART_RDR_FE) != 0u;
            got.pe += (w & UART_RDR_PE) != 0u;
        }
        if (!done) {
            if (read_sr(tx) & UART_SR_TC) {
                done = 1u;
                until = TIM0->CNT + settle;
            }
        } else if (sig_since(TIM0->CNT, until) >= 0) {
            break;
        }
        if (--n == 0u) {
            fails++;
            break;
        }
    }
    uint32_t s = read_sr(rx);
    if (got.frames != 0u && !(s & UART_SR_IDLE)) fails++;
    if (rx->RXCNT != 0u) fails++;
    if (got.frames != e->frames || got.fe != e->fe || got.pe != e->pe) fails++;
    h = mb_mix(h, got.frames);
    h = mb_mix(h, got.fe);
    return mb_mix(h, got.pe);
}

void sigbench_serial_init(void) {
    PORTA->MODE = (PORTA->MODE & ~PORTA_MODE_UARTS_MASK) | PORTA_MODE_UARTS;
    uint32_t r = 0x2545F491u;
    for (uint32_t i = 0u; i < PATTERN_BYTES; i++) pattern[i] = (uint8_t)(mb_rand(&r) >> 24);
    /* The script's settings, side by side, for what each mismatched burst must give. */
    uint32_t b[2] = {0u, 0u}, c[2] = {0u, 0u}, k = 0u;
    ambiguous = 0u;
    for (uint32_t i = 0u; i < STEPS; i++) {
        const struct step *s = &script[i];
        if (s->kind == CONFIGURE) {
            b[s->who] = s->value;
            c[s->who] = s->cr;
        } else if (b[0] != b[1] || c[0] != c[1]) {
            uint32_t from = s->who, to = from ^ 1u;
            if (k < MISMATCHED)
                expected[k] = simulate(bytes_of(s), s->len, b[from], c[from] & UART_CR_PCE, b[to], c[to] & UART_CR_PCE);
            k++;
        }
    }
    fails = failures = calls = 0u;
    if (k != MISMATCHED) failures++;
}

uint32_t sigbench_serial_call(void) {
    fails = 0u;
    calls++;
    (void)sig_tim_stop(TIM0);
    sig_tim_setup(TIM0, 0u, 0xFFFFFFFFu, SIG_NO_MATCH);
    TIM0->CTRL = TIM_CTRL_EN | TIM_CTRL_CKSEL_BENCH;
    uint32_t h = MB_SEED, k = 0u;
    for (uint32_t i = 0u; i < STEPS; i++) {
        const struct step *s = &script[i];
        if (s->kind == CONFIGURE) {
            configure(s->who, s->value, s->cr);
            if (i < 2u) { /* the call's start: nothing left over in the receiver */
                struct bench_uart_regs *u = uart(s->who);
                while (u->RXCNT != 0u) (void)u->RDR;
                (void)u->SR;
            }
            continue;
        }
        uint32_t from = s->who, to = from ^ 1u;
        if (brr[from] == brr[to] && cr[from] == cr[to]) {
            h = burst_matched(h, uart(from), uart(to), bytes_of(s), s->len);
        } else {
            h = burst_mismatched(h, uart(from), uart(to), to, bytes_of(s), s->len, &expected[k < MISMATCHED ? k : 0u]);
            k++;
        }
        if (s->value != 0u) wait_cycles(s->value);
    }
    for (uint32_t side = 0u; side < 2u; side++) {
        struct bench_uart_regs *u = uart(side);
        if (u->RXCNT != 0u) fails++;
        (void)read_sr(u);
        u->CR = 0u;
    }
    fails += sig_tim_stop(TIM0);
    failures += fails;
    return mb_mix(h, fails);
}

int sigbench_serial_verify(void) {
    return calls != 0u && failures == 0u && ambiguous == 0u;
}
