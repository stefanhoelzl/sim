/* irqbench-svc-number: a service number in the instruction, the pattern of FreeRTOS's Armv8-M port
 * (FreeRTOS-Kernel V11.3.3, portable/GCC/ARM_CM33/non_secure: portasm.c's SVC_Handler and port.c's
 * vPortSVCHandler_C) and of Zephyr's Cortex-M SVC handler (Zephyr 4.4.2, arch/arm/core/cortex_m/svc.S;
 * specs/planned/exceptions/irqbench-report.md at 53b89502d). The handler finds the stacked frame by EXC_RETURN's bit 2
 * and passes it to a C function, which reads the stacked pc, loads the low byte of the SVC halfword before it, and
 * dispatches by a switch on that number; each service reads its arguments from the stacked r0 and r1 and writes its
 * result into the stacked r0.
 *
 * A call makes eight such calls (SEQUENCE), the result of one the first argument of the next. Verify makes the same
 * calls directly and compares the result with the last call's; a number without a service counts as a failure. */
#include "irqbench.h"
#include "membench_common.h"

static uint32_t last, unknown;

/* The services, by number; work (verify's direct path) and the handler share them. */
static inline uint32_t work(uint32_t number, uint32_t a, uint32_t b) {
    switch (number) {
    case 1: return mb_mix(a, b);
    case 2: return a + b * 3u;
    case 3: return (a << (b & 31u)) | (a >> ((32u - (b & 31u)) & 31u));
    case 4: return a ^ (b >> 3);
    case 5: return (a & 1u) ? a - b : a + (b << 1);
    case 6: return mb_mix(a ^ b, 0x9E3779B9u);
    default: unknown++; return a;
    }
}

/* The handler's C part (FreeRTOS's vPortSVCHandler_C): FRAME is the stacked frame. */
void irqbench_svc_number_c(uint32_t *frame) {
    uint32_t number = ((const uint8_t *)frame[IRQBENCH_FRAME_PC])[-2];
    frame[0] = work(number, frame[0], frame[1]);
}

/* The handler (FreeRTOS's SVC_Handler without the MPU): the frame's stack by EXC_RETURN's bit 2, then the C part. */
__attribute__((naked)) void irqbench_svc_number_svc(void) {
    __asm volatile("tst lr, #4\n"
                   "ite eq\n"
                   "mrseq r0, msp\n"
                   "mrsne r0, psp\n"
                   "b irqbench_svc_number_c\n");
}

/* The sequence of a call: X(number, b) per SVC. */
#define SEQUENCE(X)                                                                                                    \
    X(1, 0x1234u) X(2, 0x0BADu) X(3, 7u) X(4, 0xA5A5A5A5u) X(5, 0x0F0Fu) X(6, 0x5A5Au) X(3, 19u) X(1, 0xC0DEu)

void irqbench_svc_number_init(void) { last = unknown = 0; }

uint32_t irqbench_svc_number_call(void) {
    uint32_t h = MB_SEED;
#define BY_SVC(number, b) h = IRQBENCH_SVC(number, h, b);
    SEQUENCE(BY_SVC)
#undef BY_SVC
    last = h;
    return h;
}

int irqbench_svc_number_verify(void) {
    uint32_t h = MB_SEED;
#define DIRECT(number, b) h = work(number, h, b);
    SEQUENCE(DIRECT)
#undef DIRECT
    return h == last && unknown == 0;
}

#ifndef IRQBENCH_MIX
/* The kernel's own ELF: its handler at the SVCall vector. */
void SVC_Handler(void) __attribute__((alias("irqbench_svc_number_svc")));
#endif
