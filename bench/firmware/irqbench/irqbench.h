/* The kernels of irqbench (specs/planned/exceptions/irqbench.md): patterns of open firmware that call a kernel or a
 * privileged service through SVC. Each kernel has membench's three entry points (membench.h), so that a kernel's own
 * ELF is built from membench/main_kernel.c, and its SVC handler:
 *   <kernel>_init()   sets up the kernel's data, outside the measured window;
 *   <kernel>_call()   makes the kernel's SVCs on the same input and returns that call's checksum; a call's result does
 *                     not depend on how many calls ran before it;
 *   <kernel>_verify() the kernel's self-check after the last call: 1 correct, 0 wrong;
 *   <kernel>_svc()    the kernel's SVC handler. In the kernel's own ELF it is SVC_Handler, at the SVCall vector; in the
 *                     mix (IRQBENCH_MIX defined) main_irqbench.c's SVC_Handler branches to it.
 * A handler finds the stacked frame by EXC_RETURN's bit 2 alone, and no value that depends on the security state
 * (EXC_RETURN, xPSR) goes into a checksum: QEMU's AN505 runs Secure, Renode's L552 without the Security Extension. */
#ifndef IRQBENCH_H
#define IRQBENCH_H

#include <stdint.h>

#define IRQBENCH_KERNEL(name)                                                                                          \
    void name##_init(void);                                                                                            \
    uint32_t name##_call(void);                                                                                        \
    int name##_verify(void);                                                                                           \
    void name##_svc(void);

IRQBENCH_KERNEL(irqbench_svc_call)
IRQBENCH_KERNEL(irqbench_svc_number)
IRQBENCH_KERNEL(irqbench_svc_unprivileged)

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

#endif
