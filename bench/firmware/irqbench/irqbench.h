/* The kernels of irqbench: patterns of open firmware that take exceptions. The SVC kernels
 * (specs/planned/exceptions/irqbench.md) call a kernel or a privileged service through SVC; the interrupt kernels
 * (specs/planned/interrupts/irqbench-interrupts.md) take PendSV and SysTick's exception. Each kernel has membench's
 * three entry points (membench.h), so that a kernel's own ELF is built from membench/main_kernel.c:
 *   <kernel>_init()   sets up the kernel's data, outside the measured window;
 *   <kernel>_call()   runs the kernel's pattern on the same input and returns that call's checksum; a call's result
 *                     does not depend on how many calls ran before it;
 *   <kernel>_verify() the kernel's self-check after the last call: 1 correct, 0 wrong.
 * An SVC kernel has its handler beside them:
 *   <kernel>_svc()    the kernel's SVC handler. In the kernel's own ELF it is SVC_Handler, at the SVCall vector; in the
 *                     mix (IRQBENCH_MIX defined) main_irqbench.c's SVC_Handler branches to it.
 * An interrupt kernel is in no mix, so it defines PendSV_Handler and SysTick_Handler itself. Its call is whole: it
 * starts and ends in privileged Thread mode on the main stack, with PRIMASK 0, SysTick off, and no exception pending.
 * An SVC handler finds the stacked frame by EXC_RETURN's bit 2 alone, and no value that depends on the security state
 * (EXC_RETURN, xPSR) goes into a checksum: QEMU's AN505 runs Secure, Renode's L552 without the Security Extension. */
#ifndef IRQBENCH_H
#define IRQBENCH_H

#include <stdint.h>

#define IRQBENCH_KERNEL(name)                                                                                          \
    void name##_init(void);                                                                                            \
    uint32_t name##_call(void);                                                                                        \
    int name##_verify(void);
#define IRQBENCH_SVC_KERNEL(name)                                                                                      \
    IRQBENCH_KERNEL(name)                                                                                              \
    void name##_svc(void);

IRQBENCH_SVC_KERNEL(irqbench_svc_call)
IRQBENCH_SVC_KERNEL(irqbench_svc_number)
IRQBENCH_SVC_KERNEL(irqbench_svc_unprivileged)
IRQBENCH_KERNEL(irqbench_pendsv_switch)
IRQBENCH_KERNEL(irqbench_systick_poll)
IRQBENCH_KERNEL(irqbench_systick_wfi)
IRQBENCH_KERNEL(irqbench_systick_preempt)

#undef IRQBENCH_SVC_KERNEL
#undef IRQBENCH_KERNEL

/* The frame a handler finds on the stack: r0, r1, r2, r3, r12, lr, the return address, xPSR. */
#define IRQBENCH_FRAME_PC 6

/* SVC #NUMBER with A in r0 and B in r1; its result is the r0 the return restores. */
#define IRQBENCH_SVC(number, a, b)                                                                                     \
    ({                                                                                                                 \
        register uint32_t r0_ __asm("r0") = (a);                                                                       \
        register uint32_t r1_ __asm("r1") = (b);                                                                       \
        __asm volatile("svc %2" : "+r"(r0_) : "r"(r1_), "i"(number) : "memory");                                     \
        r0_;                                                                                                           \
    })

/* The registers of the System Control Space that the interrupt kernels access, no others: ICSR and SHPR3, and in the
 * SysTick kernels alone SysTick's three (specs/planned/interrupts/irqbench-interrupts.md, "The kernels"). Their fields
 * are those of [DDI0553 rB.z §D1.2]. */
#define IRQBENCH_SYST_CSR (*(volatile uint32_t *)0xE000E010u)
#define IRQBENCH_SYST_RVR (*(volatile uint32_t *)0xE000E014u)
#define IRQBENCH_SYST_CVR (*(volatile uint32_t *)0xE000E018u)
#define IRQBENCH_ICSR (*(volatile uint32_t *)0xE000ED04u)
#define IRQBENCH_SHPR3 (*(volatile uint32_t *)0xE000ED20u)
#define IRQBENCH_CSR_ENABLE (1u << 0)
#define IRQBENCH_CSR_TICKINT (1u << 1)
#define IRQBENCH_CSR_CLKSOURCE (1u << 2) /* the processor clock */
#define IRQBENCH_ICSR_PENDSVSET (1u << 28)
#define IRQBENCH_ICSR_PENDSTSET (1u << 26)
#define IRQBENCH_ICSR_PENDSTCLR (1u << 25)
#define IRQBENCH_SHPR3_PENDSV(priority) ((uint32_t)(priority) << 16)
#define IRQBENCH_SHPR3_SYSTICK(priority) ((uint32_t)(priority) << 24)

/* SysTick's start with a period of RELOAD + 1 counts, in SysTick_Config's order (CMSIS_6, core_cm33.h): the reload, a
 * write of the current value, which is UNKNOWN at reset, then the enable with the interrupt and the processor clock. */
static inline void irqbench_systick_start(uint32_t reload) {
    IRQBENCH_SYST_RVR = reload;
    IRQBENCH_SYST_CVR = 0;
    IRQBENCH_SYST_CSR = IRQBENCH_CSR_CLKSOURCE | IRQBENCH_CSR_TICKINT | IRQBENCH_CSR_ENABLE;
}

/* SysTick's stop, in the handler of a call's last tick: the timer first, then the pending state of a tick that landed
 * inside the handler (plain QEMU's SysTick follows host time), so a call takes an exact count of ticks. */
static inline void irqbench_systick_stop(void) {
    IRQBENCH_SYST_CSR = 0;
    IRQBENCH_ICSR = IRQBENCH_ICSR_PENDSTCLR;
}

/* Whether the last call was whole, for a kernel's verify: CONTROL's nPRIV and SPSEL 0, PRIMASK 0, and PendSV and
 * SysTick's exception not pending. */
static inline int irqbench_whole(void) {
    uint32_t control, primask;
    __asm volatile("mrs %0, control\n"
                   "mrs %1, primask"
                   : "=r"(control), "=r"(primask));
    return (control & 3u) == 0 && (primask & 1u) == 0 &&
           (IRQBENCH_ICSR & (IRQBENCH_ICSR_PENDSVSET | IRQBENCH_ICSR_PENDSTSET)) == 0;
}

/* A SysTick kernel's: also SysTick off. Apart, since the switch kernel runs where SysTick's registers don't exist. */
static inline int irqbench_whole_systick(void) {
    return irqbench_whole() && (IRQBENCH_SYST_CSR & IRQBENCH_CSR_ENABLE) == 0;
}

#endif
