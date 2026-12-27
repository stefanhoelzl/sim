/* dmabench-periph: transfers into registers at the pace of timers, one kind with an end and one without (the study's
 * `timer-burst` and `table-out`).
 * - Motor frames: per frame a table of compare values goes to a timer's burst register, 4 beats per update, which
 *   forwards them to four compare registers; the complete interrupt stops the stream, and the output thread waits for it
 *   before the next frame. ArduPilot's and PX4's DShot600 (L1, RCOutput.cpp:329-366, 1871-1909; dshot.c:435-437), 17 to
 *   19 updates a frame.
 * - Tables that run without an end or an interrupt into a DAC's data register while the core sleeps by WFI: 128 words at
 *   32 000 a second, Cube's DAC example, and 64 at 1 000 000, MSPM0's (H9, dac12_dma_sampletimegen.c:36, 48-63). SETCLR
 *   stands in for the DAC's register: an entry sets some pins and clears all others.
 *
 * A call sends 4 frames of 17 requests and 8 of 19, a frame per tick, beside the two tables. It prints what each
 * frame left in CFG0 to CFG3. The tables' progress depends on when main stops them, so it isn't printed: the pins must
 * show the entry that the stopped channel's COUNT names.
 *
 * The data fixes the beats of channel 0, the frames', 880, and its 12 blocks. It doesn't fix those of channel 1, about
 * 19, and of channel 2, about 600, nor the board's sums over all channels. */
#include "dmabench.h"

#define FRAMES 12u
#define SHORTER 4u           /* the first frames, of */
#define SHORT 17u            /* requests, the others of */
#define LONG 19u
#define BEATS 4u             /* beats of a request */
#define BIT_RELOAD 266u      /* bench cycles less 1: 600 000 requests a second */
#define SLOW_RELOAD 4999u    /* 32 000 entries a second */
#define FAST_RELOAD 159u     /* 1 000 000 */
#define SLOW 128u
#define FAST 64u

static uint32_t frame[BEATS * LONG];
_Static_assert(sizeof(frame) <= 1024u, "periph's RAM");

/* An entry of a table: the pins that MB_HASH gives, every other one cleared. */
#define PINS(i) (MB_HASH(i) & 0xFFFFu)
#define ENTRY(i) (PINS(i) | (PINS(i) ^ 0xFFFFu) << 16)
#define ENTRY_4(i) ENTRY(i), ENTRY((i) + 1), ENTRY((i) + 2), ENTRY((i) + 3)
#define ENTRY_16(i) ENTRY_4(i), ENTRY_4((i) + 4), ENTRY_4((i) + 8), ENTRY_4((i) + 12)
#define ENTRY_64(i) ENTRY_16(i), ENTRY_16((i) + 16), ENTRY_16((i) + 32), ENTRY_16((i) + 48)
static const uint32_t slow[SLOW] = {ENTRY_64(1), ENTRY_64(65)}, fast[FAST] = {ENTRY_64(129)};

static volatile uint32_t sent, frames;
static uint32_t checksum, calls, failures;

void dmabench_periph_line0(void);
void dmabench_periph_line0(void) {
    (void)dmabench_flags(0, &failures);
    BDMA(0)->CTRL = 0;
    frames = frames + 1u;
    sent = 1;
}
DMABENCH_AT(Line0_Handler, dmabench_periph_line0)
DMABENCH_TICK(dmabench_periph)
DMABENCH_HANDLERS(dmabench_periph, .line = {[0] = dmabench_periph_line0}, .tick = dmabench_periph_tick)

static uint32_t value(uint32_t of_frame, uint32_t i) { return MB_HASH(128u * of_frame + i); }
static uint32_t requests(uint32_t of_frame) { return of_frame < SHORTER ? SHORT : LONG; }

static void table_on(uint32_t channel, struct bench_counter_regs *counter, uint32_t reload, const uint32_t *table,
                     struct bench_port_regs *port, uint32_t entries) {
    dmabench_start(channel, DMA_CIRC | DMA_SINC | DMA_WORD | DMA_REQ_COUNTER(channel), table, &port->SETCLR, entries);
    counter->RELOAD = reload;
    counter->CTRL = COUNTER_EN;
}

/* The table's end: the channel first, so that its COUNT names the entry that PORT shows. */
static void table_off(uint32_t channel, struct bench_counter_regs *counter, const uint32_t *table,
                      struct bench_port_regs *port, uint32_t entries) {
    dmabench_stop(channel, &failures);
    counter->CTRL = 0;
    uint32_t last = (2u * entries - BDMA(channel)->COUNT - 1u) % entries;
    if (port->OUT != (table[last] & 0xFFFFu)) failures++;
}

void dmabench_periph_init(void) { calls = frames = checksum = failures = 0; }

uint32_t dmabench_periph_call(void) {
    uint32_t h = MB_SEED, before = failures;
    dmabench_lines_on(DMABENCH_LINE(0));
    BCOUNTER->RELOAD = BIT_RELOAD;
    table_on(1, BCOUNTER1, SLOW_RELOAD, slow, BPORT0, SLOW);
    table_on(2, BCOUNTER2, FAST_RELOAD, fast, BPORT1, FAST);
    ticks_start(DMABENCH_PERIPH_RELOAD);
    for (uint32_t f = 0; f < FRAMES; f++) {
        uint32_t n = BEATS * requests(f);
        for (uint32_t k = 0; k < n; k++) frame[k] = value(f, k);
        sent = 0;
        BPORT_BURST(0)->BINDEX = 0;
        dmabench_start(0, DMA_DONEIE | DMA_ERRIE | DMA_SINC | DMA_WORD | DMA_REQ_COUNTER(0) | DMA_BURST(BEATS), frame,
                       &BPORT_BURST(0)->BURST, n);
        BCOUNTER->CTRL = COUNTER_EN;
        DMABENCH_WFI_UNTIL(sent);
        BCOUNTER->CTRL = 0;
        for (uint32_t k = 0; k < BEATS; k++) h = mb_mix(h, BPORT0->CFG[k]);
        wait_ticks(1);
    }
    irqbench_systick_stop();
    table_off(1, BCOUNTER1, slow, BPORT0, SLOW);
    table_off(2, BCOUNTER2, fast, BPORT1, FAST);
    dmabench_lines_off(DMABENCH_LINE(0));
    calls++;
    return dmabench_same(dmabench_end(h, FRAMES, failures - before), &checksum, &failures);
}

int dmabench_periph_verify(void) {
    uint32_t h = MB_SEED;
    for (uint32_t f = 0; f < FRAMES; f++)
        for (uint32_t k = 0; k < BEATS; k++) h = mb_mix(h, value(f, BEATS * (requests(f) - 1u) + k));
    return checksum == dmabench_end(h, FRAMES, 0) && frames == calls * FRAMES && failures == 0 && dmabench_whole();
}
