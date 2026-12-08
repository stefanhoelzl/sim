/* irqbench-svc-unprivileged: a thread on the process stack, unprivileged, calls privileged services, then returns to
 * privileged code on the main stack by a last SVC (specs/planned/exceptions/irqbench.md, "The unprivileged kernel's
 * call"). The patterns (specs/planned/exceptions/irqbench-report.md): Zephyr 4.4.2's user mode drops privilege by a
 * write of CONTROL.nPRIV in Thread mode (arch/arm/core/userspace.S), and its system call's SVC handler copies the
 * thread's stacked frame to another stack, clears the frame's xPSR bit 9, and clears CONTROL.nPRIV
 * (arch/arm/core/cortex_m/svc.S); FreeRTOS-Kernel V11.3.3's MPU port does the same in vSystemCallEnter
 * (portable/GCC/ARM_CM33/non_secure/port.c). Here the other stack is the main stack, chosen by the return's
 * EXC_RETURN.SPSEL, as an RTOS's first switch into a task chooses the process stack.
 *
 * A call enters the thread itself, privileged on the main stack (run): it sets the PSP to
 * the thread's stack and CONTROL.SPSEL and nPRIV, and calls the thread's function, which makes its service SVCs there.
 * The thread's last SVC, #0, has a handler that copies the thread's frame to the main stack, clears nPRIV, and returns
 * with EXC_RETURN.SPSEL 0, so the call goes on privileged on the main stack, where the triggers and bench_exit run.
 * Only privileged code writes nPRIV [DDI0553 rB.z §C2.4.126 p.763]; SPSEL follows EXC_RETURN on a return [DDI0553 rB.z
 * §D1.2.96 pp.1628-1629].
 *
 * The services find the frame by EXC_RETURN's bit 2 and dispatch by the SVC's number, as irqbench-svc-number's do;
 * service 3 folds in what only the handler sees: IPSR, 11 for SVCall, and the caller's CONTROL.nPRIV, 1. The thread
 * folds in its own CONTROL.SPSEL and nPRIV, 3. Verify makes the same calls directly with those values and compares the
 * result with the last call's, and checks that main runs privileged on the main stack again. */
#include "irqbench.h"
#include "membench_common.h"

#define STACK_WORDS 128u
#define THREAD_CONTROL 3u  /* CONTROL's SPSEL and nPRIV in the thread */
#define SERVICE_STATE 0xB01u /* in service 3: IPSR 11 in bits 8 up, the caller's nPRIV in bit 0 */

static uint32_t stack[STACK_WORDS] __attribute__((aligned(8)));
static uint32_t last, unknown;

/* The services, by number; verify's direct path and the handler share them. STATE: service 3's. */
static inline uint32_t work(uint32_t number, uint32_t a, uint32_t b, uint32_t state) {
    switch (number) {
    case 1: return mb_mix(a, b);
    case 2: return a + b * 5u;
    case 3: return mb_mix(a, state);
    default: unknown++; return a;
    }
}

/* The services' C part: FRAME is the thread's stacked frame, NUMBER the SVC's. */
void irqbench_svc_unprivileged_c(uint32_t *frame, uint32_t number) {
    uint32_t ipsr, control;
    __asm volatile("mrs %0, ipsr\n"
                   "mrs %1, control"
                   : "=r"(ipsr), "=r"(control));
    frame[0] = work(number, frame[0], frame[1], ((ipsr & 0x1FFu) << 8) | (control & 1u));
}

/* The handler. SVC #0 from the process stack is the thread's end: the thread's frame copied to the main stack (xPSR
 * bit 9 cleared, as the main stack needs no padding: it is 8-byte aligned at the run's push), nPRIV cleared, and the
 * return with EXC_RETURN.SPSEL 0 restores that frame from the main stack. Any other SVC is a service. */
__attribute__((naked)) void irqbench_svc_unprivileged_svc(void) {
    __asm volatile("tst lr, #4\n"
                   "ite eq\n"
                   "mrseq r0, msp\n"
                   "mrsne r0, psp\n"
                   "ldr r1, [r0, #24]\n"   /* the stacked pc */
                   "ldrb r1, [r1, #-2]\n"  /* the SVC's number */
                   "cbnz r1, 1f\n"
                   "tst lr, #4\n"
                   "bne 2f\n"
                   "1:\n"
                   "b irqbench_svc_unprivileged_c\n"
                   "2:\n"
                   "ldr r1, [r0, #16]\n"   /* r12, lr, the return address, xPSR */
                   "ldr r2, [r0, #20]\n"
                   "ldr r3, [r0, #24]\n"
                   "ldr r12, [r0, #28]\n"
                   "bic r12, r12, #0x200\n"
                   "push {r1, r2, r3, r12}\n"
                   "ldm r0, {r0-r3}\n"     /* r0 to r3 */
                   "push {r0-r3}\n"
                   "mrs r0, control\n"
                   "bic r0, r0, #1\n"      /* nPRIV 0: privileged */
                   "msr control, r0\n"
                   "bic lr, lr, #4\n"      /* EXC_RETURN.SPSEL 0: the main stack */
                   "bx lr\n");
}

/* The thread's services: X(number, b) per SVC. */
#define SEQUENCE(X) X(1, 0x1234u) X(2, 77u) X(3, 0u) X(1, 0xBEEFu) X(2, 0x55u) X(3, 0u)

/* The thread, unprivileged on the process stack: A, then its CONTROL, then its services. */
uint32_t irqbench_svc_unprivileged_thread(uint32_t a) {
    uint32_t control;
    __asm volatile("mrs %0, control" : "=r"(control));
    a = mb_mix(a, control & 3u);
#define BY_SVC(number, b) a = IRQBENCH_SVC(number, a, b);
    SEQUENCE(BY_SVC)
#undef BY_SVC
    return a;
}

/* One entry of the thread: A in r0, the top of its stack TOP in r1; returns its result, privileged on the main stack
 * again. The push keeps the main stack 8-byte aligned. */
__attribute__((naked)) static uint32_t run(__attribute__((unused)) uint32_t a, __attribute__((unused)) uint32_t *top) {
    __asm volatile("push {r4, lr}\n"
                   "msr psp, r1\n"
                   "mrs r2, control\n"
                   "orr r2, r2, #3\n"      /* SPSEL and nPRIV: unprivileged on the process stack */
                   "msr control, r2\n"
                   "isb\n"
                   "bl irqbench_svc_unprivileged_thread\n"
                   "svc 0\n"               /* the last SVC: privileged on the main stack again */
                   "pop {r4, pc}\n");
}

void irqbench_svc_unprivileged_init(void) { last = unknown = 0; }

uint32_t irqbench_svc_unprivileged_call(void) {
    last = run(MB_SEED, &stack[STACK_WORDS]);
    return last;
}

int irqbench_svc_unprivileged_verify(void) {
    uint32_t a = mb_mix(MB_SEED, THREAD_CONTROL), control;
#define DIRECT(number, b) a = work(number, a, b, SERVICE_STATE);
    SEQUENCE(DIRECT)
#undef DIRECT
    __asm volatile("mrs %0, control" : "=r"(control));
    return a == last && unknown == 0 && (control & 3u) == 0;
}

#ifndef IRQBENCH_MIX
/* The kernel's own ELF: its handler at the SVCall vector. */
void SVC_Handler(void) __attribute__((alias("irqbench_svc_unprivileged_svc")));
#endif
