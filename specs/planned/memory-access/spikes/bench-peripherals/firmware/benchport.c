/* Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never built by ./x: one firmware for
 * QEMU, Renode, and Unicorn on bench/firmware/'s platform layers. Between the triggers, SPIKE_N rounds of five
 * accesses: a BenchPort OUT write, a SETCLR write, an OUT read, a poll of BenchFifo STATUS.NE, and an RX read.
 * SPIKE_RAM builds the same loop (the same function) over two blocks of RAM instead, for the cost on RAM.
 *
 * Output (bench_out): "n N polls P sum S ticks T". P counts the poll's reads; S checks the values read and is the
 * verdict (r0 = 1 when it is the model's expected value); T is SysTick's current value read before and after the
 * loop, their difference modulo 2^24, a guest-visible time (0 where the platform has no SysTick). After the stop
 * trigger, a write to FIFO + 0xFFC (spike only) makes the model print its access counts. */
#include <stdint.h>

#include "bench.h"
#include "bench_plat.h"

enum { FIFO_CTRL = 0x00 / 4, FIFO_STATUS = 0x0C / 4, FIFO_RX = 0x08 / 4, FIFO_REPORT = 0xFFC / 4 };
enum { PORT_OUT = 0x00 / 4, PORT_SETCLR = 0x04 / 4 };
#define FIFO_READY (1u << 4)
#define SETCLR_VALUE (0x0001u | (0x8000u << 16)) /* sets pin 0, clears pin 15 */

#define SYST_CSR (*(volatile uint32_t *)0xE000E010u)
#define SYST_RVR (*(volatile uint32_t *)0xE000E014u)
#define SYST_CVR (*(volatile uint32_t *)0xE000E018u)

static uint32_t mix(uint32_t sum, uint32_t out, uint32_t item) { return (sum ^ out) * 0x01000193u + item; }

/* The measured loop; FIFO and PORT are the peripherals or RAM. Not inlined nor specialized (noipa),
 * so both builds run the same instructions. */
__attribute__((noipa)) static uint32_t rounds(volatile uint32_t *fifo, volatile uint32_t *port, uint32_t n,
                                              uint32_t *polls) {
    uint32_t sum = 0, p = 0;
    for (uint32_t i = 0; i < n; i++) {
        port[PORT_OUT] = (i * 0x9E37u) & 0xFFFFu;
        port[PORT_SETCLR] = SETCLR_VALUE;
        uint32_t out = port[PORT_OUT];
        do p++;
        while (!(fifo[FIFO_STATUS] & 1u));
        sum = mix(sum, out, fifo[FIFO_RX]);
    }
    *polls = p;
    return sum;
}

/* The expected sum: on the models, OUT reads back the write with pin 0 set and pin 15 clear and RX the counting
 * sequence from 0; on RAM, OUT reads back the write and RX its 0. */
static uint32_t expected(uint32_t n) {
    uint32_t sum = 0;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t v = (i * 0x9E37u) & 0xFFFFu;
#ifdef SPIKE_RAM
        sum = mix(sum, v, 0);
#else
        sum = mix(sum, (v | 1u) & ~0x8000u, i);
#endif
    }
    return sum;
}

#ifdef SPIKE_RAM
static uint32_t ram_fifo[1024], ram_port[8];
#endif

int main(void) {
#ifdef SPIKE_RAM
    volatile uint32_t *fifo = ram_fifo, *port = ram_port;
    fifo[FIFO_STATUS] = 1u;
#else
    volatile uint32_t *fifo = (volatile uint32_t *)BENCH_FIFO, *port = (volatile uint32_t *)BENCH_PORT;
#endif
    fifo[FIFO_CTRL] = FIFO_READY;
    uint32_t polls = 0, t0 = 0, t1 = 0;
#if BENCH_HAS_SYSTICK
    SYST_RVR = 0xFFFFFFu;
    SYST_CVR = 0;
    SYST_CSR = 5u; /* enabled, the processor clock, no interrupt */
#endif
    bench_start_trigger();
#if BENCH_HAS_SYSTICK
    t0 = SYST_CVR;
#endif
    uint32_t sum = rounds(fifo, port, SPIKE_N, &polls);
#if BENCH_HAS_SYSTICK
    t1 = SYST_CVR;
#endif
    bench_stop_trigger();
    fifo[FIFO_REPORT] = 1u;
    bench_printf("n %u polls %u sum %x ticks %u\n", (unsigned)SPIKE_N, (unsigned)polls, (unsigned)sum,
                 (unsigned)((t0 - t1) & 0xFFFFFFu));
    return sum == expected(SPIKE_N) ? 0 : 1;
}
