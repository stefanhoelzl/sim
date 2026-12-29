/* fpbench-switch: a context switch between two threads that both use the FPU, the pattern of FreeRTOS-Kernel V11.3.3's
 * PendSV_Handler of its Armv8-M port (portable/GCC/ARM_CM33_NTZ/non_secure/portasm.c:418-503): it tests FType, bit 4 of
 * EXC_RETURN, and saves S16 to S31 of a thread with an FP frame (:427-429), then LR and R4 to R11 (:433-434), and
 * restores both of the next thread (:493-498). The hardware saves S0 to S15 and FPSCR in the frame, lazily: the
 * handler's store of S16 to S31 is its first FP instruction, so it completes the save. A yield is vPortYield's
 * (port.c:1040-1049): a write of ICSR.PENDSVSET, a DSB, and an ISB. Left out are PSPLIM, PAC, and BASEPRI, and the
 * scheduler is the pick of the other thread, as in irqbench-pendsv-switch (irqbench/pendsv_switch.c), whose shape this
 * kernel has.
 *
 * Both threads run privileged on process stacks of their own and hold 32 values in S0 to S31. Each makes STEPS steps of
 * arithmetic on them with a yield after each, then stores all 32 and yields once more, so a register that a switch
 * loses or swaps changes the result. Their count, addresses, and constant are in R4 to R7 across the yields. A call
 * builds the second thread's first frame anew and enters the first thread itself (run); the first thread's last yield
 * returns to it when the second has stored its values too, and the second stays suspended in its last yield.
 *
 * The second thread never ran, so it has no EXC_RETURN yet: its saved LR is 0, which the handler replaces by the LR of
 * the entry it runs in, the call's first, with FType 1. A constant would name a security state: QEMU's AN505 runs
 * Secure, Renode's L552 without the Security Extension. The thread's first frame is thus a basic one, the other side of
 * the test of FType.
 *
 * The checksum is of both threads' values and the count of switches. Verify computes the same values by a direct loop
 * and checks the count and that the call was whole. */
#include "fpbench.h"
#include "irqbench.h"
#include "membench_common.h"

#define STEPS 64u                    /* of each thread in a call, each with a yield */
#define SWITCHES (2u * (STEPS + 1u)) /* of a call: a yield per step and the last one */
#define REGS 32u                     /* S0 to S31 */
#define STACK_WORDS 64u              /* an FP frame of 26, S16 to S31, LR and R4 to R11: 51 */
#define FRAME_WORDS 8u               /* the basic frame: r0 to r3, r12, lr, the return address, xPSR */
#define SAVED_WORDS 9u               /* LR, then R4 to R11 */
#define XPSR_T (1u << 24)

/* A thread's control block: its stack pointer while it doesn't run (FreeRTOS's pxTopOfStack), and the thread that runs
 * after it. */
struct thread {
    uint32_t *top;
    struct thread *next;
};

static uint32_t stacks[2][STACK_WORDS] __attribute__((aligned(8)));
static struct thread threads[2];
struct thread *volatile fpbench_current; /* the thread that runs (FreeRTOS's pxCurrentTCB) */
volatile uint32_t fpbench_switches;      /* PendSV's, of this call */

static float seeds[2][REGS], values[2][REGS];
static uint32_t checksum;

/* The handler. r3 is the thread's EXC_RETURN, as in FreeRTOS's. */
__attribute__((naked)) void PendSV_Handler(void) {
    __asm volatile("mrs r0, psp\n"
                   "tst lr, #0x10\n" /* FType: 0 with an FP frame */
                   "it eq\n"
                   "vstmdbeq r0!, {s16-s31}\n"
                   "mov r3, lr\n"
                   "stmdb r0!, {r3-r11}\n"
                   "movw r1, #:lower16:fpbench_current\n"
                   "movt r1, #:upper16:fpbench_current\n"
                   "ldr r2, [r1]\n"
                   "str r0, [r2]\n"     /* its stack pointer */
                   "ldr r2, [r2, #4]\n" /* the other thread */
                   "str r2, [r1]\n"
                   "movw r1, #:lower16:fpbench_switches\n"
                   "movt r1, #:upper16:fpbench_switches\n"
                   "ldr r3, [r1]\n"
                   "adds r3, r3, #1\n"
                   "str r3, [r1]\n"
                   "ldr r0, [r2]\n"
                   "ldmia r0!, {r3-r11}\n"
                   "cmp r3, #0\n" /* a thread that never ran */
                   "it eq\n"
                   "orreq r3, lr, #0x10\n"
                   "tst r3, #0x10\n"
                   "it eq\n"
                   "vldmiaeq r0!, {s16-s31}\n"
                   "msr psp, r0\n"
                   "bx r3\n");
}

/* A thread: r0 its 32 values, before and after, r1 its count of steps. A step is steps()'s; the yield is
 * vPortYield's. */
__attribute__((naked)) void fpbench_switch_thread(void) {
    __asm volatile("mov r4, r1\n"
                   "movw r5, #0xED04\n" /* ICSR */
                   "movt r5, #0xE000\n"
                   "mov r6, #0x10000000\n" /* PENDSVSET */
                   "mov r7, r0\n"
                   "vldmia r0, {s0-s31}\n"
                   "1:\n"
                   "vadd.f32 s0, s0, s31\n"
                   "vsub.f32 s15, s15, s16\n"
                   "vfma.f32 s16, s1, s30\n"
                   "vmul.f32 s2, s2, s17\n"
                   "vfma.f32 s31, s18, s3\n"
                   "vadd.f32 s19, s19, s4\n"
                   "str r6, [r5]\n"
                   "dsb\n"
                   "isb\n"
                   "subs r4, r4, #1\n"
                   "bne 1b\n"
                   "vstmia r7, {s0-s31}\n"
                   "str r6, [r5]\n"
                   "dsb\n"
                   "isb\n"
                   "bx lr\n");
}

/* The first thread's run: its values VALUES in r0, its count of steps COUNT in r1, the top of its stack TOP in r2. The
 * pushes keep main's r4 to r11 and S16 to S31, which the thread changes, and the main stack 8-byte aligned. */
__attribute__((naked)) static void run(__attribute__((unused)) float *thread_values,
                                       __attribute__((unused)) uint32_t count, __attribute__((unused)) uint32_t *top) {
    __asm volatile("push {r3-r11, lr}\n"
                   "vpush {s16-s31}\n"
                   "msr psp, r2\n"
                   "mrs r3, control\n"
                   "orr r3, r3, #2\n" /* SPSEL: privileged on the process stack */
                   "msr control, r3\n"
                   "isb\n"
                   "bl fpbench_switch_thread\n"
                   "mrs r3, control\n"
                   "bic r3, r3, #2\n" /* the main stack again */
                   "msr control, r3\n"
                   "isb\n"
                   "vpop {s16-s31}\n"
                   "pop {r3-r11, pc}\n");
}

static uint32_t fold(const float (*v)[REGS], uint32_t switches) {
    return mb_mix(mb_sum_words(MB_SEED, (const uint32_t *)v, 2u * REGS), switches);
}

void fpbench_switch_init(void) {
    uint32_t s = 0x5317Cu;
    for (uint32_t t = 0; t < 2u; t++) /* each value of 0.5 to 1.5 */
        for (uint32_t k = 0; k < REGS; k++) seeds[t][k] = 0.5f + (float)(mb_rand(&s) >> 12) * (1.0f / 1048576.0f);
    checksum = 0;
    IRQBENCH_SHPR3 = IRQBENCH_SHPR3_PENDSV(0xFFu); /* the lowest priority */
}

uint32_t fpbench_switch_call(void) {
    for (uint32_t t = 0; t < 2u; t++)
        for (uint32_t k = 0; k < REGS; k++) values[t][k] = seeds[t][k];
    /* The second thread as if it had yielded at its start (FreeRTOS's pxPortInitialiseStack). It never returns: its lr
     * is 0, a fault. */
    uint32_t *frame = &stacks[1][STACK_WORDS - FRAME_WORDS], *top = frame - SAVED_WORDS;
    for (uint32_t k = 0; k < SAVED_WORDS + FRAME_WORDS; k++) top[k] = 0;
    frame[0] = (uint32_t)values[1];
    frame[1] = STEPS;
    frame[6] = (uint32_t)fpbench_switch_thread & ~1u;
    frame[7] = XPSR_T;
    threads[0].next = &threads[1];
    threads[1].next = &threads[0];
    threads[1].top = top;
    fpbench_current = &threads[0];
    fpbench_switches = 0;
    __asm volatile("" ::: "memory"); /* the threads' memory, which the handler and the threads read and write */
    run(values[0], STEPS, &stacks[0][STACK_WORDS]);
    __asm volatile("" ::: "memory");
    checksum = fold(values, fpbench_switches);
    return checksum;
}

/* A thread's STEPS steps on its values V, without a switch. */
static void steps(float v[REGS]) {
    for (uint32_t s = 0; s < STEPS; s++) {
        v[0] += v[31];
        v[15] -= v[16];
        v[16] = FP_FMA(v[1], v[30], v[16]);
        v[2] *= v[17];
        v[31] = FP_FMA(v[18], v[3], v[31]);
        v[19] += v[4];
    }
}

int fpbench_switch_verify(void) {
    float direct[2][REGS];
    for (uint32_t t = 0; t < 2u; t++) {
        for (uint32_t k = 0; k < REGS; k++) direct[t][k] = seeds[t][k];
        steps(direct[t]);
    }
    return checksum == fold(direct, SWITCHES) && fpbench_switches == SWITCHES && irqbench_whole();
}
