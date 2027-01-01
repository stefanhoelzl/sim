/* The kernels of dmabench (specs/architecture/benchmarks.md, "dmabench"): the DMA patterns of open firmware, each in
 * the form firmware waits for it, by interrupt or by poll, on the bench DMA and the peripherals that pace it
 * (specs/architecture/bench-dma.md, bench-peripherals.md). The patterns, their votes, and the IDs that each source
 * cites are the study's (specs/planned/dma/dma-report.md at 70e57ea9b and its notes study/{rtos,hal,stacks,large}.md).
 *
 * Each kernel has membench's three entry points (membench.h), so that its own ELF is built from membench/main_kernel.c:
 *   <kernel>_init()   sets up the kernel's data, outside the measured window;
 *   <kernel>_call()   runs the kernel's pattern once and returns that call's checksum, which doesn't depend on how many
 *                     calls ran before it;
 *   <kernel>_verify() the kernel's self-check after the last call: 1 correct, 0 wrong.
 * An interrupt kernel has its handlers beside them, <kernel>_lineN for the bench board's line N and <kernel>_tick for
 * SysTick. In the kernel's own ELF they are at the vectors; in the mix (DMABENCH_MIX defined) main_dmabench.c's
 * vectors branch through the kernel's table, <kernel>_handlers.
 *
 * The rules every kernel keeps:
 * - A call is whole: it stops every channel, BenchFifo, counter, and SysTick that it started, takes its lines off the
 *   NVIC, and leaves nothing pending and nothing on the wire (dmabench_whole).
 * - A WFI sleeps with PRIMASK set around the test of its condition. A WFE sleeps unmasked in a loop on a flag that a
 *   handler sets before its SEV, and an ISB stands before it: on Renode a store that raises a line at once, in the
 *   block of an unmasked sleep, loses the wake (specs/architecture/bench-competitors.md, "Limits"). Both are 16-bit
 *   instructions, by the assembler's `.n`: Renode's guard of a sleep sees no other.
 * - Memory that a channel writes is read only after an access to that channel or in or after its handler, and a source
 *   ahead of a channel is written only then (bench-board.md, "What a core sees of memory").
 * - The core never reads RX or writes TX: each BenchFifo's items belong to a channel.
 * - A channel's ERR and OVR and a BenchFifo's OVR and TXOVR are failures, which the checksum and verify both hold.
 * - Every call moves the same data (2d-poll's every second one), so each call's checksum must be the one before's
 *   (dmabench_same).
 * - What a kernel prints is fixed by its counts and its data, never by an instant that the firmware picks. */
#ifndef DMABENCH_H
#define DMABENCH_H

#include <stdint.h>

#include "bench_regs.h"
#include "irqbench.h"
#include "membench_common.h"

#define DMABENCH_KERNEL(name)                                                                                          \
    void name##_init(void);                                                                                            \
    uint32_t name##_call(void);                                                                                        \
    int name##_verify(void);
DMABENCH_KERNEL(dmabench_copy)
DMABENCH_KERNEL(dmabench_message_irq)
DMABENCH_KERNEL(dmabench_message_poll)
DMABENCH_KERNEL(dmabench_ring_in)
DMABENCH_KERNEL(dmabench_ring_out)
DMABENCH_KERNEL(dmabench_periph)
DMABENCH_KERNEL(dmabench_list)
DMABENCH_KERNEL(dmabench_2d_poll)
DMABENCH_KERNEL(dmabench_2d_irq)
DMABENCH_KERNEL(dmabench_head)
#undef DMABENCH_KERNEL

/* ---------------------------------------------------------------------------------------------------- the handlers */

/* A kernel's handlers for the mix; a line it doesn't take is 0, a fault. */
struct dmabench_handlers {
    void (*line[10])(void);
    void (*tick)(void);
};

/* DMABENCH_AT(VECTOR, FUNCTION): FUNCTION at VECTOR in the kernel's own ELF. DMABENCH_HANDLERS(KERNEL, ...): the
 * kernel's table, in the mix. */
#ifdef DMABENCH_MIX
#define DMABENCH_AT(vector, function)
#define DMABENCH_HANDLERS(kernel, ...) const struct dmabench_handlers kernel##_handlers = {__VA_ARGS__};
#else
#define DMABENCH_AT(vector, function) void vector(void) __attribute__((alias(#function)));
#define DMABENCH_HANDLERS(kernel, ...)
#endif

/* SysTick's part of the kernel KERNEL, as firmware that a timer of its own starts: the count of ticks, its handler, and
 * the wait until a transfer's ticks are over, N after the one before. A call's ticks are fixed by that, not by how long
 * its work takes; work that outlasts them is a failure, of the file's `failures`. */
#define DMABENCH_TICK(kernel)                                                                                          \
    static volatile uint32_t ticks;                                                                                    \
    void kernel##_tick(void);                                                                                          \
    void kernel##_tick(void) { ticks = ticks + 1u; }                                                                   \
    DMABENCH_AT(SysTick_Handler, kernel##_tick)                                                                        \
    static uint32_t tick_0, due;                                                                                       \
    static void ticks_start(uint32_t reload) {                                                                         \
        tick_0 = ticks;                                                                                                \
        due = 0;                                                                                                       \
        irqbench_systick_start(reload);                                                                                \
    }                                                                                                                  \
    static void wait_ticks(uint32_t n) {                                                                               \
        due += n;                                                                                                      \
        if (ticks - tick_0 >= due) failures++;                                                                         \
        DMABENCH_WFI_UNTIL(ticks - tick_0 >= due);                                                                     \
    }

/* The lines at the NVIC, as a mask of the board's: interrupts 100 to 109 are the bits 4 to 13 of the fourth word. */
#define DMABENCH_LINE(n) (1u << (n))
#define DMABENCH_LINES_AT (BENCH_IRQ_CHANNEL(0) - 96u)
#define NVIC_ISER3 (*(volatile uint32_t *)0xE000E10Cu)
#define NVIC_ICER3 (*(volatile uint32_t *)0xE000E18Cu)
#define NVIC_ISPR3 (*(volatile uint32_t *)0xE000E20Cu)

static inline void dmabench_lines_on(uint32_t lines) {
    NVIC_ISER3 = lines << DMABENCH_LINES_AT;
    __asm volatile("dsb\n"
                   "isb" ::: "memory");
}
static inline void dmabench_lines_off(uint32_t lines) {
    NVIC_ICER3 = lines << DMABENCH_LINES_AT;
    __asm volatile("dsb\n"
                   "isb" ::: "memory");
}

/* Zephyr's idle thread (R1): masked by PRIMASK from the test to the WFI, which a pending interrupt ends. */
#define DMABENCH_WFI_UNTIL(condition)                                                                                  \
    do {                                                                                                               \
        for (;;) {                                                                                                     \
            __asm volatile("cpsid i" ::: "memory");                                                                    \
            if (condition) break;                                                                                      \
            __asm volatile("dsb\n"                                                                                     \
                           "wfi.n\n"                                                                                   \
                           "cpsie i\n"                                                                                 \
                           "isb" ::: "memory");                                                                        \
        }                                                                                                              \
        __asm volatile("cpsie i\n"                                                                                     \
                       "isb" ::: "memory");                                                                            \
    } while (0)

/* Embassy's executor (R2): the handler that makes the condition true runs SEV (dmabench_wake). */
#define DMABENCH_WFE_UNTIL(condition)                                                                                  \
    do {                                                                                                               \
        __asm volatile("isb" ::: "memory");                                                                            \
        while (!(condition)) __asm volatile("wfe.n" ::: "memory");                                                     \
    } while (0)
static inline void dmabench_wake(void) {
    __asm volatile("dsb\n"
                   "sev" ::: "memory");
}

/* ---------------------------------------------------------------------------------------------------- the channels */

#define DMABENCH_FLAGS (DMA_DONE | DMA_HALF | DMA_ERR | DMA_MARK | DMA_OVR)

/* The accesses to buffers before it stay before it, those after it behind: the compiler's order, which a volatile
 * access alone doesn't give. */
static inline void dmabench_barrier(void) { __asm volatile("" ::: "memory"); }

/* A block of COUNT beats on channel N, CTRL without EN. */
static inline void dmabench_start(uint32_t n, uint32_t ctrl, const volatile void *src, const volatile void *dst,
                                  uint32_t count) {
    BDMA(n)->SRC = (uint32_t)src;
    BDMA(n)->DST = (uint32_t)dst;
    BDMA(n)->COUNT = count;
    __asm volatile("dsb" ::: "memory");
    BDMA(n)->CTRL = DMA_EN | ctrl;
}

/* The flags of channel N, read and cleared: a handler's acknowledge. An error or a lost request adds to FAILURES. */
static inline uint32_t dmabench_flags(uint32_t n, uint32_t *failures) {
    uint32_t status = BDMA(n)->STATUS;
    BDMA(n)->STATUS = status;
    __asm volatile("dsb" ::: "memory");
    if (status & (DMA_ERR | DMA_OVR)) *failures += 1u;
    return status;
}

/* Channel N stopped, its flags read and cleared. */
static inline void dmabench_stop(uint32_t n, uint32_t *failures) {
    BDMA(n)->CTRL = 0;
    (void)dmabench_flags(n, failures);
}

/* ------------------------------------------------------------------------------------------------ the BenchFifos */

/* Both ends of the wire at an item each CYCLES bench cycles. */
static inline void dmabench_periods(uint32_t cycles) {
    BFIFO->PERIOD = cycles;
    BFIFO1->PERIOD = cycles;
}

/* Until what BenchFifo 0 sent has arrived, and the channel at the wire's other end has moved it. */
static inline void dmabench_wire_empty(void) {
    while (FIFO_SENDING(BFIFO->STATUS) != 0) {}
    while (FIFO_ITEMS(BFIFO1->STATUS) != 0) {}
    dmabench_barrier();
}

/* Both BenchFifos at reset but their PERIOD, after a look at their overruns: READY ends a running idle time and clears
 * the flags and the items. */
static inline void dmabench_fifos_reset(uint32_t *failures) {
    if ((BFIFO->STATUS | BFIFO1->STATUS) & (FIFO_OVR | FIFO_TXOVR)) *failures += 1u;
    BFIFO->CTRL = FIFO_READY;
    BFIFO1->CTRL = FIFO_READY;
    BFIFO->CTRL = 0;
    BFIFO1->CTRL = 0;
}

/* Whether the last call was whole, for a kernel's verify: irqbench's rule, no line pending, and both BenchFifos off.
 * Not SysTick's ENABLE, which an external line sets on Renode. */
static inline int dmabench_whole(void) {
    return irqbench_whole() && (NVIC_ISPR3 & 0x3FFu << DMABENCH_LINES_AT) == 0 &&
           (BFIFO->CTRL | BFIFO->STATUS | BFIFO1->CTRL | BFIFO1->STATUS) == 0;
}

/* The end of a kernel's checksum: its COUNT of blocks, frames, or events, and its FAILURES. */
static inline uint32_t dmabench_end(uint32_t h, uint32_t count, uint32_t failures) {
    return mb_mix(mb_mix(h, count), failures);
}

/* The checksum H of a call, against LAST, the one of a call before it that moved the same data, 0 where there was none:
 * a difference is a failure, so that verify sees every call and not the last alone. */
static inline uint32_t dmabench_same(uint32_t h, uint32_t *last, uint32_t *failures) {
    if (*last != 0 && h != *last) *failures += 1u;
    *last = h;
    return h;
}

#endif
