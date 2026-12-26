/* The probe of the bench board's hosts (specs/architecture/bench-competitors.md, "The probe"): whether QEMU with
 * -icount and Renode raise the board's interrupts at their instants, let it move the machine's memory, and wake a
 * sleeping core. tools/bench/dma_probe.py builds it per host and rate and runs it; it's no benchmark.
 *
 * The defines of that script: the bench clock's rate, CYCLES per INSTRUCTIONS; ACCESS, 1 where an access's instant
 * counts its own instruction (QEMU) and 0 where it doesn't (Renode); MEMORY_END, the first address past the RAM; and
 * the bounds of an interrupt's lateness in instructions, LATE for a running core, LATE_SLEEP for a sleeping one,
 * LATE_SAME_BLOCK for a line that rises in the start's own translation block, LATE_PENDING for an unmasked sleep with
 * the interrupt pending before it, and LATE_AROUND for one entered around the line's rise or masked after it. With
 * HELD 1 or 0, the firmware is the measurement of a line held high, or of none, instead.
 *
 * With RESET 1, the firmware resets the machine once, the board in the middle of its work, and the checks follow.
 *
 * It prints a line per check, compared with expected.txt, and measured numbers in lines that begin with '#'. */
#include "bench.h"
#include "bench_regs.h"

#ifndef HELD
#define HELD -1
#endif
#ifndef RESET
#define RESET 0
#endif
#define ARRAY(a) (sizeof(a) / sizeof(a)[0])
#define NVIC_ISER3 (*(volatile uint32_t *)0xE000E10Cu)
#define NVIC_ISPR3 (*(volatile uint32_t *)0xE000E20Cu)
#define SYST_CSR (*(volatile uint32_t *)0xE000E010u)
#define SYST_RVR (*(volatile uint32_t *)0xE000E014u)
#define SYST_CVR (*(volatile uint32_t *)0xE000E018u)
#define LINES_AT 4 /* bit of the interrupt 100 in ISER3 */
#define COPY (DMA_SINC | DMA_DINC | DMA_WORD)

/* What the handlers saw since `forget`. */
static struct {
    uint32_t line, up, executed;
} volatile taken[16];
static volatile uint32_t takes;
volatile uint32_t probe_resume, probe_before, probe_sled;

static uint32_t from[2048], to[2048];
static const uint32_t CONSTANTS[8] = {0x11111111, 0x22222222, 0x33333333, 0x44444444,
                                      0x55555555, 0x66666666, 0x77777777, 0x88888888};
static int ok = 1;

/* The handler of LINE, with the UP it read first and r6 of the interrupted code: lowers the line, and wakes a WFE. */
void line_taken(uint32_t line, uint32_t up, uint32_t executed) {
    if (line < 8) BDMA(line)->STATUS = DMA_DONE | DMA_HALF | DMA_ERR | DMA_MARK;
    else if (line == 8) BDMA2D->STATUS2D = DMA2D_DONE | DMA2D_ERR;
    else BFIFO1->STATUS = FIFO_IDLE;
    uint32_t n = takes;
    if (n < ARRAY(taken)) {
        taken[n].line = line;
        taken[n].up = up;
        taken[n].executed = executed;
    }
    takes = n + 1;
    __asm volatile("dsb\n"
                   "sev" ::: "memory");
}

static void forget(void) { takes = 0; }

static void verdict(const char *name, int good) {
    bench_printf("%s: %s\n", name, good ? "ok" : "FAILED");
    ok &= good;
}

/* ------------------------------------------------------------------------------------------------ a line's instant */

/* Cycles to instructions, rounded up. */
static int32_t instructions(int32_t cycles) {
    int64_t n = (int64_t)cycles * INSTRUCTIONS;
    return (int32_t)(n > 0 ? (n + CYCLES - 1) / CYCLES : -(-n / CYCLES));
}

/* The instructions from the UP read of a start to the start; and from a handler's first instruction to what its UP
 * read, the third one, shows: on QEMU three, itself counted, on Renode none, since it takes an access at the start of
 * its block, which the handler's entry begins. */
#define TO_START 2
#define TO_HANDLER_READ (ACCESS ? 3 : 0)

/* How late the handler K is, in instructions, for a line that rises CYCLES_LATER after the start whose UP was BEFORE,
 * and a core that can take it no sooner than READY instructions after the start. */
static int32_t lateness(uint32_t k, uint32_t before, uint32_t cycles_later, int32_t ready) {
    int32_t rise = instructions((int32_t)cycles_later), at = rise > ready ? rise : ready;
    return instructions((int32_t)(taken[k].up - before)) - TO_START - TO_HANDLER_READ - at;
}

struct range {
    int32_t least, most;
};
static void widen(struct range *r, int32_t value) {
    if (value < r->least) r->least = value;
    if (value > r->most) r->most = value;
}
#define EMPTY {0x7FFFFFFF, -0x7FFFFFFF}
#define SLACK (CYCLES != INSTRUCTIONS) /* another rate: within one instruction, either way */

static void in_bound(const char *name, struct range r, int32_t bound) {
    bench_printf("# %s: %d to %d late\n", name, (int)r.least, (int)r.most);
    verdict(name, r.least >= -SLACK && r.most <= bound + SLACK);
}

/* A block of N beats on channel 0, by TIMED: whether its interrupt came once. */
static int block(void (*timed)(volatile uint32_t *, uint32_t), uint32_t n) {
    forget();
    BDMA(0)->SRC = (uint32_t)from;
    BDMA(0)->DST = (uint32_t)to;
    BDMA(0)->COUNT = n;
    timed(&BDMA(0)->CTRL, DMA_EN | DMA_DONEIE | COPY);
    return takes == 1 && taken[0].line == 0;
}

void probe_running(volatile uint32_t *, uint32_t);
void probe_after_loop(volatile uint32_t *, uint32_t);
void probe_same_block(volatile uint32_t *, uint32_t);
void probe_wfi_masked(volatile uint32_t *, uint32_t);
void probe_wfi_masked_pending(volatile uint32_t *, uint32_t);
void probe_wfi(volatile uint32_t *, uint32_t);
void probe_wfi_pending(volatile uint32_t *, uint32_t);
void probe_wfe(volatile uint32_t *, uint32_t);
void probe_wfe_pending(volatile uint32_t *, uint32_t);
void probe_wfi_masked_sled(volatile uint32_t *, uint32_t);
void probe_wfi_sled(volatile uint32_t *, uint32_t);
void probe_wfe_sled(volatile uint32_t *, uint32_t);
extern const uint16_t probe_wfi_masked_sled_start[], probe_wfi_sled_start[], probe_wfe_sled_start[];
uint32_t probe_sleep_compute(volatile uint32_t *, uint32_t, uint32_t);

static const uint32_t LENGTHS[] = {1, 2, 3, 4, 5, 8, 13, 50, 100, 500, 1000, 1500, 2047, 2048};

/* A running core: the instructions it counted itself, and none was executed twice or left out if UP agrees. */
static void running(void) {
    struct range counted = EMPTY, read = EMPTY;
    int once = 1;
    for (uint32_t k = 0; k < ARRAY(LENGTHS); k++) {
        once &= block(probe_running, LENGTHS[k]);
        widen(&counted, (int32_t)taken[0].executed + !ACCESS - instructions((int32_t)(4 * LENGTHS[k])));
        widen(&read, lateness(0, probe_before, 4 * LENGTHS[k], 0));
    }
    in_bound("running, by its own count", counted, LATE);
    in_bound("running, by UP", read, LATE);
    verdict("running, each interrupt once", once);
}

/* Starts after a computation of 10 000 to 20 000 instructions without an access to the board, each an instruction
 * nearer to a multiple of 10 000: the ends of Renode's quantum, where an access once found a time that lay up to a
 * quantum back (specs/architecture/bench-competitors.md, "The hosts"). */
#define QUANTUM 10000u
static void after_a_computation(void) {
    struct range counted = EMPTY;
    int once = 1;
    for (uint32_t k = 0; k < 600; k++) {
        BDMA(0)->SRC = (uint32_t)from;
        BDMA(0)->DST = (uint32_t)to;
        BDMA(0)->COUNT = 13;
        forget();
        __asm volatile("isb");
        uint32_t now = (uint32_t)instructions((int32_t)(BCOUNTER->UP & 0x0FFFFFFFu));
        uint32_t gap = 2 * QUANTUM - now % QUANTUM - 100u + k % 200u + k / 200u;
        probe_sled = gap / 2u;
        if (gap & 1u) __asm volatile("nop\n"
                                     "nop\n"
                                     "nop");
        probe_after_loop(&BDMA(0)->CTRL, DMA_EN | DMA_DONEIE | COPY);
        once &= takes == 1;
        widen(&counted, (int32_t)taken[0].executed + !ACCESS - instructions(52));
    }
    in_bound("after a computation", counted, LATE);
    verdict("after a computation, each once", once);
}

/* The same across a sleep: a masked core sleeps until the line, computes, and reads UP, which must show the start's
 * instant, the block's length, and the instructions since the wake, by the core's own count. */
static void after_a_sleep(void) {
    struct range late = EMPTY;
    for (uint32_t k = 0; k < 2000; k++) {
        uint32_t beats = 20 + k % 300u, n = 1 + k * 1237u % 5000u;
        BDMA(0)->SRC = (uint32_t)from;
        BDMA(0)->DST = (uint32_t)to;
        BDMA(0)->COUNT = beats;
        forget();
        uint32_t cycles = probe_sleep_compute(&BDMA(0)->CTRL, DMA_EN | DMA_DONEIE | COPY, n);
        __asm volatile("cpsie i\n"
                       "isb" ::: "memory");
        int32_t since_the_wake = 2 * (int32_t)n + 1 + ACCESS;
        widen(&late, instructions((int32_t)cycles) - TO_START - instructions((int32_t)(4 * beats)) - since_the_wake);
    }
    in_bound("time after a sleep and a computation", late, LATE);
}

static void same_block(void) {
    struct range counted = EMPTY;
    int once = 1;
    for (uint32_t n = 1; n <= 100; n++) {
        once &= block(probe_same_block, n);
        widen(&counted, (int32_t)taken[0].executed + !ACCESS - instructions((int32_t)(4 * n)));
    }
    in_bound("in the start's block", counted, LATE_SAME_BLOCK);
    verdict("in the start's block, each once", once);
}

/* A sleeping core: BEFORE instructions lie between the start and the sleep, and AFTER between the wake and the
 * interrupt, the CPSIE. */
static void asleep(const char *name, void (*timed)(volatile uint32_t *, uint32_t), uint32_t most, int32_t before,
                   int32_t after, int32_t bound) {
    struct range late = EMPTY;
    int once = 1;
    for (uint32_t k = 0; k < ARRAY(LENGTHS) && LENGTHS[k] <= most; k++) {
        once &= block(timed, LENGTHS[k]);
        int32_t slept = after ? before + 1 + !ACCESS : 0; /* masked, the sleep's end comes before the interrupt */
        widen(&late, lateness(0, probe_before, 4 * LENGTHS[k], slept) - after);
    }
    in_bound(name, late, bound);
    verdict("  each once", once);
}

/* The line rises 16 cycles after the start, the core sleeps by its BEFORE-th instruction after it, from 2 to 26. */
static void around_the_sleep(const char *name, void (*timed)(volatile uint32_t *, uint32_t), const uint16_t *sled,
                             int masked) {
    struct range late = EMPTY;
    int once = 1;
    for (int32_t before = 1; before <= 25; before++) {
        probe_sled = (uint32_t)(sled + 25 - before) | 1u;
        once &= block(timed, 4);
        widen(&late, lateness(0, probe_before, 16, masked ? before + 1 + !ACCESS : 0) - masked);
    }
    in_bound(name, late, LATE_AROUND);
    verdict("  each once", once);
}

static void sleeping(void) {
    asleep("WFI, masked", probe_wfi_masked, 2048, 0, 1, LATE_SLEEP);
    asleep("WFI, unmasked", probe_wfi, 2048, 0, 0, LATE_SLEEP);
    asleep("WFE, unmasked", probe_wfe, 2048, 0, 0, LATE_SLEEP);
    bench_printf("# WFE: %u returns in the last block of 2048 beats\n", (unsigned)taken[0].executed);
    /* a WFE that never sleeps returns about 2 700 times; one return is the event that an earlier exception left */
    verdict("WFE, unmasked, it sleeps", taken[0].executed <= 2);
    asleep("WFI, masked, pending before", probe_wfi_masked_pending, 1, 20, 1, LATE_AROUND);
    asleep("WFI, unmasked, pending before", probe_wfi_pending, 5, 0, 0, LATE_PENDING);
    asleep("WFE, unmasked, pending before", probe_wfe_pending, 5, 0, 0, LATE_PENDING);
    around_the_sleep("WFI, masked, around the rise", probe_wfi_masked_sled, probe_wfi_masked_sled_start, 1);
    around_the_sleep("WFI, unmasked, around the rise", probe_wfi_sled, probe_wfi_sled_start, 0);
    around_the_sleep("WFE, unmasked, around the rise", probe_wfe_sled, probe_wfe_sled_start, 0);
    /* a start refused at once raises its line inside the store: before a masked sleep, and before an ISB, which
     * firmware needs there where it sleeps unmasked */
    struct range masked = EMPTY, isb = EMPTY;
    BDMA(0)->COUNT = 0;
    forget();
    probe_wfi_masked(&BDMA(0)->CTRL, DMA_EN | DMA_ERRIE | COPY);
    widen(&masked, lateness(0, probe_before, 0, 1 + !ACCESS) - 1);
    in_bound("WFI, masked, the line up in the store", masked, LATE_AROUND);
    forget();
    probe_running(&BDMA(0)->CTRL, DMA_EN | DMA_ERRIE | COPY);
    widen(&isb, lateness(0, probe_before, 0, 0));
    in_bound("an ISB, the line up in the store", isb, LATE_AROUND);
    /* firmware's loop: the handler sets a flag and wakes it by SEV, also where it runs between the test and the WFE */
    for (uint32_t n = 1; n <= 40; n++) {
        forget();
        BDMA(0)->SRC = (uint32_t)from;
        BDMA(0)->DST = (uint32_t)to;
        BDMA(0)->COUNT = n;
        BDMA(0)->CTRL = DMA_EN | DMA_DONEIE | COPY;
        __asm volatile("isb");
        while (!takes) __asm volatile("wfe");
    }
    verdict("WFE in a loop on a flag", 1);
}

/* -------------------------------------------------------------------------------------------- the machine's memory */

static void sleep_until(uint32_t n) {
    for (;;) {
        __asm volatile("cpsid i" ::: "memory");
        if (takes >= n) break;
        __asm volatile("dsb\n"
                       "wfi\n"
                       "cpsie i\n"
                       "isb" ::: "memory");
    }
    __asm volatile("cpsie i\n"
                   "isb" ::: "memory");
}

static void start(uint32_t channel, uint32_t ctrl, const void *src, const void *dst, uint32_t n) {
    BDMA(channel)->SRC = (uint32_t)src;
    BDMA(channel)->DST = (uint32_t)dst;
    BDMA(channel)->COUNT = n;
    BDMA(channel)->CTRL = DMA_EN | ctrl;
}

static int same(const uint32_t *a, const uint32_t *b, uint32_t n) {
    for (uint32_t k = 0; k < n; k++)
        if (a[k] != b[k]) return 0;
    return 1;
}

static void memory(void) {
    for (uint32_t k = 0; k < ARRAY(from); k++) from[k] = k * 0x01000193u ^ 0x5A5A5A5Au;
    forget();
    start(0, DMA_DONEIE | COPY, CONSTANTS, to, 8);
    sleep_until(1);
    verdict("flash to RAM", same(to, CONSTANTS, 8));
    start(1, DMA_DONEIE | COPY, from, to, 2048);
    sleep_until(2);
    verdict("RAM to RAM", same(to, from, 2048));
    BDMA2D->OUTADDR = (uint32_t)to;
    BDMA2D->OUTOFF = 2;
    BDMA2D->AREA = 6u << 16 | 4u;
    BDMA2D->COLOR = 0xCAFE;
    BDMA2D->CTRL2D = DMA2D_START | DMA2D_DONEIE | DMA2D_FILL | DMA2D_OUT_RGB565;
    sleep_until(3);
    int good = 1;
    for (uint32_t y = 0; y < 4; y++)
        good &= to[4 * y] == 0xCAFECAFEu && to[4 * y + 2] == 0xCAFECAFEu && to[4 * y + 3] == from[4 * y + 3];
    verdict("a 2D fill", good);
    /* the board asks a range at the start: the third word lies past the RAM, and its error's line has an instant */
    forget();
    BDMA(0)->SRC = (uint32_t)from;
    BDMA(0)->DST = MEMORY_END - 8u;
    BDMA(0)->COUNT = 4;
    probe_running(&BDMA(0)->CTRL, DMA_EN | DMA_ERRIE | COPY);
    struct range late = EMPTY;
    widen(&late, (int32_t)taken[0].executed + !ACCESS - instructions(12));
    in_bound("an error's line", late, LATE);
    verdict("an error's COUNT", takes == 1 && BDMA(0)->COUNT == 2);
}

/* What a routed write into the firmware's flash returns: measured, for the limits of
 * specs/architecture/bench-competitors.md. The word is written back. */
static void flash(void) {
    static const uint32_t word __attribute__((aligned(4))) = 0xF1A5F1A5u;
    static const volatile uint32_t *const reads = &word;
    static uint32_t other[2] = {0x0DA7A0DAu, 0xF1A5F1A5u};
    uint32_t status[2], after[2];
    for (uint32_t k = 0; k < 2; k++) {
        start(0, COPY, &other[k], &word, 1);
        while (BDMA(0)->CTRL & DMA_EN) {}
        status[k] = BDMA(0)->STATUS;
        BDMA(0)->STATUS = 0x1F;
        after[k] = *reads;
    }
    bench_printf("# a write into flash: STATUS %x and %x, the word 0x%08x and 0x%08x\n", (unsigned)status[0],
                 (unsigned)status[1], (unsigned)after[0], (unsigned)after[1]);
}

/* `movs r0, #N; bx lr`, which a copy writes over the code that has just run. */
static void code(void) {
    static const uint32_t FUNCTIONS[2] = {0x47702001, 0x47702002};
    static uint32_t function[2] __attribute__((aligned(4)));
    int (*call)(void) = (int (*)(void))((uint32_t)function | 1u);
    int by_access = 1, by_timer = 1;
    for (uint32_t k = 0; k < 6; k++) {
        const uint32_t *next = &FUNCTIONS[k & 1u];
        BDMA(0)->STATUS = 0x1F;
        start(0, COPY, next, function, 1);
        while (!(BDMA(0)->STATUS & DMA_DONE)) {}
        __asm volatile("dsb\n"
                       "isb" ::: "memory");
        by_access &= call() == (int)(k & 1u) + 1;
    }
    for (uint32_t k = 0; k < 6; k++) {
        const uint32_t *next = &FUNCTIONS[k & 1u];
        forget();
        BDMA(0)->STATUS = 0x1F;
        start(0, DMA_DONEIE | COPY, next, function, 1);
        while (!takes) {}
        __asm volatile("dsb\n"
                       "isb" ::: "memory");
        by_timer &= call() == (int)(k & 1u) + 1;
    }
    verdict("code overwritten in an access", by_access);
    verdict("code overwritten by the timer", by_timer);
}

/* ------------------------------------------------------------------------------------------------ lines and timers */

static void ten_lines(void) {
    int good = 1;
    for (uint32_t line = 0; line < 10; line++) {
        forget();
        if (line < 8) {
            start(line, DMA_DONEIE | COPY, from, to, 10);
        } else if (line == 8) {
            BDMA2D->AREA = 5u << 16 | 1u;
            BDMA2D->CTRL2D = DMA2D_START | DMA2D_DONEIE;
        } else {
            BFIFO1->PERIOD = BFIFO->PERIOD = 20;
            BFIFO1->CTRL = FIFO_WIRE | FIFO_IE;
            BFIFO->TX = 1;
        }
        sleep_until(1);
        for (volatile uint32_t k = 0; k < 100; k++) {}
        good &= takes == 1 && taken[0].line == line;
    }
    BFIFO1->CTRL = FIFO_READY;
    BFIFO1->CTRL = 0;
    verdict("ten lines, each alone", good);
    /* the beats of both follow one wrap, the higher channel started first */
    BCOUNTER->RELOAD = 999;
    BCOUNTER->CTRL = COUNTER_EN;
    forget();
    start(6, DMA_DONEIE | DMA_REQ_COUNTER(0) | COPY, from, to, 1);
    start(2, DMA_DONEIE | DMA_REQ_COUNTER(0) | COPY, from, to, 1);
    sleep_until(2);
    for (volatile uint32_t k = 0; k < 100; k++) {}
    verdict("two at one instant, asleep", takes == 2 && taken[0].line == 2 && taken[1].line == 6);
    forget();
    start(6, DMA_DONEIE | DMA_REQ_COUNTER(0) | COPY, from, to, 1);
    start(2, DMA_DONEIE | DMA_REQ_COUNTER(0) | COPY, from, to, 1);
    while (takes < 2) {}
    for (volatile uint32_t k = 0; k < 100; k++) {}
    verdict("two at one instant, running", takes == 2 && taken[0].line == 2 && taken[1].line == 6);
    BCOUNTER->CTRL = 0;
}

/* A start whose instant is exact, as the timed blocks': the UP two instructions before it. */
static uint32_t exact_write(volatile uint32_t *address, uint32_t value) {
    uint32_t before;
    __asm volatile("isb\n"
                   "ldr %0, [%1]\n"
                   "isb\n"
                   "str %3, [%2]\n"
                   "isb"
                   : "=&r"(before)
                   : "r"(&BCOUNTER->UP), "r"(address), "r"(value)
                   : "memory");
    return before;
}

static void a_timer_that_moves(void) {
    struct range late = EMPTY;
    for (uint32_t channel = 0; channel < 2; channel++) {
        BDMA(channel)->SRC = (uint32_t)from;
        BDMA(channel)->DST = (uint32_t)to;
    }
    /* the second channel's end comes first */
    forget();
    BDMA(0)->COUNT = 1500;
    BDMA(1)->COUNT = 100;
    uint32_t first = exact_write(&BDMA(0)->CTRL, DMA_EN | DMA_DONEIE | COPY);
    uint32_t second = exact_write(&BDMA(1)->CTRL, DMA_EN | DMA_DONEIE | COPY);
    while (takes < 2) {}
    int good = takes == 2 && taken[0].line == 1 && taken[1].line == 0;
    widen(&late, lateness(0, second, 400, 0));
    widen(&late, lateness(1, first, 6000, 0));
    /* the first is stopped, so that the next rise is later than the timer stands */
    forget();
    BDMA(0)->COUNT = 500;
    BDMA(1)->COUNT = 1500;
    exact_write(&BDMA(0)->CTRL, DMA_EN | DMA_DONEIE | COPY);
    second = exact_write(&BDMA(1)->CTRL, DMA_EN | DMA_DONEIE | COPY);
    exact_write(&BDMA(0)->CTRL, 0);
    while (takes < 1) {}
    good &= takes == 1 && taken[0].line == 1 && BDMA(0)->COUNT > 0;
    widen(&late, lateness(0, second, 6000, 0));
    in_bound("a timer that moves", late, LATE);
    verdict("a timer that moves, the lines", good);
}

static volatile uint32_t ticks;
void SysTick_Handler(void) {
    if (++ticks == 100) SYST_CSR = 0;
}

static void systick(void) {
    ticks = 0;
    forget();
    SYST_RVR = 20;
    SYST_CVR = 0;
    SYST_CSR = 7;
    for (uint32_t k = 0; k < 60; k++) {
        start(k & 7u, DMA_DONEIE | COPY, from, to, 90 + k);
        sleep_until(k + 1);
    }
    while (ticks < 100) {}
    for (volatile uint32_t k = 0; k < 10000; k++) {}
    bench_printf("# SysTick: %u ticks, %u interrupts of the lines\n", (unsigned)ticks, (unsigned)takes);
    verdict("SysTick beside the lines", ticks == 100 && takes == 60);
}

/* ------------------------------------------------------------------------------------------------ a machine's reset */

#define AIRCR (*(volatile uint32_t *)0xE000ED0Cu)
#define AIRCR_SYSRESETREQ 0x05FA0004u
#define RESET_MARK 0x52534554u
/* Past .bss and the stack, which the start-up and the calls write: what the firmware keeps across the reset. */
#define KEPT ((volatile uint32_t *)(MEMORY_END - 32u))

/* The machine's reset, once: before it the core sleeps, computes, and leaves the board with a line up, a long block,
 * and its idle event under way. The UP at main's start, a fixed count of instructions after a reset, must be the same
 * as at the power-up. */
static void after_a_reset(void) {
    uint32_t up;
    __asm volatile("isb\n"
                   "ldr %0, [%1]" : "=r"(up) : "r"(&BCOUNTER->UP));
    if (KEPT[0] != RESET_MARK) {
        KEPT[0] = RESET_MARK;
        KEPT[1] = up;
        BDMA(0)->SRC = (uint32_t)from;
        BDMA(0)->DST = (uint32_t)to;
        BDMA(0)->COUNT = 2000;
        probe_sleep_compute(&BDMA(0)->CTRL, DMA_EN | DMA_DONEIE | COPY, 500000);
        BFIFO1->PERIOD = BFIFO->PERIOD = 100000;
        BFIFO1->CTRL = FIFO_WIRE | FIFO_IE;
        BFIFO->TX = 1;
        BDMA(1)->SRC = (uint32_t)from;
        BDMA(1)->DST = (uint32_t)to;
        BDMA(1)->COUNT = 2000;
        BDMA(1)->CTRL = DMA_EN | DMA_DONEIE | DMA_CIRC | COPY;
        __asm volatile("dsb");
        AIRCR = AIRCR_SYSRESETREQ;
        for (;;) {}
    }
    KEPT[0] = 0;
    bench_printf("# after a reset main starts at %u, before it at %u\n", (unsigned)up, (unsigned)KEPT[1]);
    verdict("the time after a reset", up == KEPT[1]);
    verdict("the board after a reset", BDMA(0)->STATUS == 0 && BDMA(1)->CTRL == 0 && BFIFO1->CTRL == 0 &&
                                           BFIFO->PERIOD == 0);
}

/* ------------------------------------------------------------------------------------------------- a line held high */

/* 200 M instructions with PRIMASK set, a line up where HELD is 1, between the triggers. */
static void held(void) {
    __asm volatile("cpsid i");
    if (HELD == 1) {
        start(0, DMA_DONEIE | COPY, from, to, 1);
        while (!(BDMA(0)->STATUS & DMA_DONE)) {}
    }
    bench_start_trigger();
    uint32_t n = 200000000u / 32u, x = 1;
    __asm volatile("1:\n"
                   ".rept 15\n"
                   "adds %1, %1, %0\n"
                   "eors %1, %1, %0\n"
                   ".endr\n"
                   "subs %0, %0, #1\n"
                   "bne 1b"
                   : "+l"(n), "+l"(x)
                   :
                   : "cc");
    bench_stop_trigger();
    verdict("held", (HELD == 1) == (NVIC_ISPR3 >> LINES_AT & 1u));
}

int main(void) {
    NVIC_ISER3 = 0x3FFu << LINES_AT;
    if (RESET) after_a_reset();
    if (HELD >= 0) {
        held();
        return ok ? 0 : 1;
    }
    bench_start_trigger();
    memory();
    flash();
    running();
    after_a_computation();
    after_a_sleep();
    same_block();
    sleeping();
    code();
    ten_lines();
    a_timer_that_moves();
    systick();
    bench_stop_trigger();
    verdict("nothing pends", !(NVIC_ISPR3 >> LINES_AT & 0x3FFu));
    return ok ? 0 : 1;
}
