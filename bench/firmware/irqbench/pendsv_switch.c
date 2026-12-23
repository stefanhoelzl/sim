/* irqbench-pendsv-switch: a context switch between two threads through PendSV
 * (specs/planned/interrupts/irqbench-interrupts.md), the pattern of FreeRTOS-Kernel V11.3.3's Armv8-M port
 * (portable/GCC/ARM_CM33_NTZ/non_secure: portasm.c's PendSV_Handler and port.c's vPortYield) and of Zephyr 4.4.2's
 * z_arm_pendsv (arch/arm/core/cortex_m/swap_helper.S; specs/planned/interrupts/irqbench-interrupts-report.md). A thread
 * yields by a write of ICSR.PENDSVSET, a DSB, and an ISB. PendSV, at the lowest priority, stores r4 to r11 on the
 * stack of the thread that ran and that thread's stack pointer in its control block, picks the other thread, and
 * restores its registers and its PSP.
 *
 * Both threads run privileged on process stacks of their own, since an unprivileged write of ICSR is a bus fault. Each
 * runs STEPS steps of work on the eight values it keeps in r4 to r11, with a yield after each step, so a register that
 * a switch loses or swaps changes the result. A call builds the second thread's first frame anew and enters the first
 * thread itself (run): it sets the PSP and CONTROL.SPSEL, without an exception. The first thread's last yield
 * returns to it when both have made their steps; run then clears SPSEL, and the second thread stays suspended in its
 * last yield.
 *
 * The checksum is of both threads' values and the count of switches. Verify computes the same values by a direct loop
 * and checks the count and that the call was whole. */
#include "irqbench.h"
#include "membench_common.h"

#define STEPS 16u             /* of each thread in a call, each with a yield */
#define SWITCHES (2u * STEPS) /* of a call */
#define REGS 8u               /* r4 to r11 */
#define STACK_WORDS 64u
#define FRAME_WORDS 8u        /* r0 to r3, r12, lr, the return address, xPSR */
#define XPSR_T (1u << 24)

/* A thread's control block: its stack pointer while it doesn't run, at its r4 to r11 below its frame (FreeRTOS's
 * pxTopOfStack), and the thread that runs after it. */
struct thread {
    uint32_t *top;
    struct thread *next;
};

static uint32_t stacks[2][STACK_WORDS] __attribute__((aligned(8)));
static struct thread threads[2];
struct thread *volatile irqbench_current; /* the thread that runs (FreeRTOS's pxCurrentTCB) */
volatile uint32_t irqbench_switches;      /* PendSV's, of this call */

static const uint32_t seeds[2][REGS] = {
    {0x243F6A88u, 0x85A308D3u, 0x13198A2Eu, 0x03707344u, 0xA4093822u, 0x299F31D0u, 0x082EFA98u, 0xEC4E6C89u},
    {0x452821E6u, 0x38D01377u, 0xBE5466CFu, 0x34E90C6Cu, 0xC0AC29B7u, 0xC97C50DDu, 0x3F84D5B5u, 0xB5470917u},
};
static uint32_t checksum;

/* The handler (FreeRTOS's PendSV_Handler without its FPU, PSPLIM, PAC, and BASEPRI parts). LR keeps the EXC_RETURN of
 * the entry: both threads run in the same mode, on the process stack, without an FP frame. */
__attribute__((naked)) void PendSV_Handler(void) {
    __asm volatile("mrs r0, psp\n"
                   "stmdb r0!, {r4-r11}\n"  /* the thread that ran: its registers on its stack */
                   "movw r1, #:lower16:irqbench_current\n"
                   "movt r1, #:upper16:irqbench_current\n"
                   "ldr r2, [r1]\n"
                   "str r0, [r2]\n"         /* its stack pointer */
                   "ldr r2, [r2, #4]\n"     /* the other thread */
                   "str r2, [r1]\n"
                   "movw r1, #:lower16:irqbench_switches\n"
                   "movt r1, #:upper16:irqbench_switches\n"
                   "ldr r3, [r1]\n"
                   "adds r3, r3, #1\n"
                   "str r3, [r1]\n"
                   "ldr r0, [r2]\n"
                   "ldmia r0!, {r4-r11}\n"  /* the other thread's registers */
                   "msr psp, r0\n"
                   "bx lr\n");
}

/* A thread: r0 its count of steps, its values in r4 to r11. A step is steps()'s; the yield is vPortYield's. */
__attribute__((naked)) void irqbench_pendsv_switch_thread(void) {
    __asm volatile("movw r1, #0xED04\n" /* ICSR */
                   "movt r1, #0xE000\n"
                   "mov r2, #0x10000000\n" /* PENDSVSET */
                   "1:\n"
                   "add r4, r4, r11, ror #7\n"
                   "eor r5, r5, r4\n"
                   "add r6, r6, r5, ror #11\n"
                   "eor r7, r7, r6\n"
                   "add r8, r8, r7, ror #13\n"
                   "eor r9, r9, r8\n"
                   "add r10, r10, r9, ror #17\n"
                   "eor r11, r11, r10\n"
                   "str r2, [r1]\n"
                   "dsb\n"
                   "isb\n"
                   "subs r0, r0, #1\n"
                   "bne 1b\n"
                   "bx lr\n");
}

/* The first thread's run: VALUES (its r4 to r11, before and after) in r0, the top of its stack TOP in r1, its count of
 * steps COUNT in r2. The push keeps main's r4 to r11, and the main stack 8-byte aligned. */
__attribute__((naked)) static void run(__attribute__((unused)) uint32_t *values, __attribute__((unused)) uint32_t *top,
                                       __attribute__((unused)) uint32_t count) {
    __asm volatile("push {r0, r4-r11, lr}\n"
                   "msr psp, r1\n"
                   "mrs r3, control\n"
                   "orr r3, r3, #2\n" /* SPSEL: privileged on the process stack */
                   "msr control, r3\n"
                   "isb\n"
                   "ldmia r0, {r4-r11}\n"
                   "mov r0, r2\n"
                   "bl irqbench_pendsv_switch_thread\n"
                   "mrs r3, control\n"
                   "bic r3, r3, #2\n" /* the main stack again */
                   "msr control, r3\n"
                   "isb\n"
                   "ldr r0, [sp]\n"
                   "stmia r0, {r4-r11}\n"
                   "pop {r0, r4-r11, pc}\n");
}

static uint32_t fold(const uint32_t *first, const uint32_t *second, uint32_t switches) {
    uint32_t h = MB_SEED;
    for (uint32_t k = 0; k < REGS; k++) h = mb_mix(h, first[k]);
    for (uint32_t k = 0; k < REGS; k++) h = mb_mix(h, second[k]);
    return mb_mix(h, switches);
}

void irqbench_pendsv_switch_init(void) {
    checksum = 0;
    IRQBENCH_SHPR3 = IRQBENCH_SHPR3_PENDSV(0xFFu); /* the lowest priority */
}

uint32_t irqbench_pendsv_switch_call(void) {
    uint32_t values[REGS];
    for (uint32_t k = 0; k < REGS; k++) values[k] = seeds[0][k];
    /* The second thread as if it had yielded at its start (FreeRTOS's pxPortInitialiseStack). It never returns: its lr
     * is 0, a fault. */
    uint32_t *frame = &stacks[1][STACK_WORDS - FRAME_WORDS], *top = frame - REGS;
    for (uint32_t k = 0; k < REGS; k++) top[k] = seeds[1][k];
    for (uint32_t k = 0; k < FRAME_WORDS; k++) frame[k] = 0;
    frame[0] = STEPS;
    frame[6] = (uint32_t)irqbench_pendsv_switch_thread & ~1u;
    frame[7] = XPSR_T;
    threads[0].next = &threads[1];
    threads[1].next = &threads[0];
    threads[1].top = top;
    irqbench_current = &threads[0];
    irqbench_switches = 0;
    __asm volatile("" ::: "memory"); /* the threads' memory, which the handler reads and writes */
    run(values, &stacks[0][STACK_WORDS], STEPS);
    __asm volatile("" ::: "memory");
    checksum = fold(values, threads[1].top, irqbench_switches);
    return checksum;
}

static inline uint32_t ror(uint32_t x, uint32_t n) { return (x >> n) | (x << (32u - n)); }

/* A thread's STEPS steps on its values R, without a switch. */
static void steps(uint32_t r[REGS]) {
    for (uint32_t s = 0; s < STEPS; s++) {
        r[0] += ror(r[7], 7);
        r[1] ^= r[0];
        r[2] += ror(r[1], 11);
        r[3] ^= r[2];
        r[4] += ror(r[3], 13);
        r[5] ^= r[4];
        r[6] += ror(r[5], 17);
        r[7] ^= r[6];
    }
}

int irqbench_pendsv_switch_verify(void) {
    uint32_t direct[2][REGS];
    for (uint32_t t = 0; t < 2u; t++) {
        for (uint32_t k = 0; k < REGS; k++) direct[t][k] = seeds[t][k];
        steps(direct[t]);
    }
    return checksum == fold(direct[0], direct[1], SWITCHES) && irqbench_switches == SWITCHES && irqbench_whole();
}
