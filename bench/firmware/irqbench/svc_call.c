/* irqbench-svc-call: an API call through SVC #0, the pattern of CMSIS-RTOS2 RTX5 (CMSIS-RTX 5.9.1,
 * Source/rtx_core_cm.h and Source/GCC/irq_armv8mml.S; specs/planned/exceptions/irqbench-report.md at 53b89502d). Every
 * osXxx call from Thread mode loads the service function into r12 and its arguments into r0 to r3 and executes SVC #0.
 * The handler finds the stacked frame by EXC_RETURN's bit 2, checks that the SVC's number is 0, loads r0 to r3 and r12
 * from the frame, calls the function, and stores its result into the stacked r0, which the return restores.
 *
 * A call makes SVCS such calls, each service a few words of work on its arguments, the result of one the first argument
 * of the next. Verify makes the same calls directly and compares the result with the last call's. */
#include "irqbench.h"
#include "membench_common.h"

#define SVCS 8u

typedef uint32_t (*service_t)(uint32_t a, uint32_t b, uint32_t c, uint32_t d);

/* The services, functions of the kernel that the handler calls (RTX's svcRtx* functions). */
MB_NOIPA static uint32_t service_mix(uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    return mb_mix(mb_mix(a, b), c ^ d);
}
MB_NOIPA static uint32_t service_sum(uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    return a + b * 3u + c * 5u + d * 7u;
}
MB_NOIPA static uint32_t service_rotate(uint32_t a, uint32_t b, uint32_t c, __attribute__((unused)) uint32_t d) {
    uint32_t n = b & 31u;
    return ((a << n) | (a >> ((32u - n) & 31u))) ^ c;
}
MB_NOIPA static uint32_t service_select(uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    return (a & 1u) ? b ^ a : c - (a >> d);
}

struct step {
    service_t service;
    uint32_t b, c, d;
};

static const struct step steps[SVCS] = {
    {service_mix, 0x1234u, 0x5678u, 0x9ABCu},   {service_sum, 11u, 22u, 33u},
    {service_rotate, 7u, 0xA5A5A5A5u, 0u},      {service_select, 0x0F0F0F0Fu, 0x33333333u, 3u},
    {service_mix, 0xDEADu, 0xBEEFu, 0xC0DEu},   {service_rotate, 13u, 0x5A5A5A5Au, 0u},
    {service_sum, 0x101u, 0x202u, 0x303u},      {service_select, 0x77777777u, 0x12345678u, 5u},
};

static uint32_t last;

/* The call of SERVICE through SVC #0 (RTX's SVC0_4 and SVC_Call0): the function in r12, its arguments in r0 to r3. */
static inline uint32_t svc_call(service_t service, uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    register uint32_t r0 __asm("r0") = a;
    register uint32_t r1 __asm("r1") = b;
    register uint32_t r2 __asm("r2") = c;
    register uint32_t r3 __asm("r3") = d;
    register uint32_t r12 __asm("r12") = (uint32_t)service;
    __asm volatile("svc 0" : "+r"(r0) : "r"(r1), "r"(r2), "r"(r3), "r"(r12) : "memory");
    return r0;
}

/* The handler (RTX's SVC_Handler up to the call's result; its thread switch has no part here). An SVC other than 0
 * is a failure. */
__attribute__((naked)) void irqbench_svc_call_svc(void) {
    __asm volatile("tst lr, #4\n"          /* the stack of the frame: EXC_RETURN's bit 2 */
                   "ite eq\n"
                   "mrseq r0, msp\n"
                   "mrsne r0, psp\n"
                   "ldr r1, [r0, #24]\n"   /* the stacked pc */
                   "ldrb r1, [r1, #-2]\n"  /* the SVC's number */
                   "cmp r1, #0\n"
                   "bne Exception_Handler\n"
                   "push {r0, lr}\n"
                   "ldm r0, {r0-r3, r12}\n" /* the arguments and the function, from the frame */
                   "blx r12\n"
                   "pop {r12, lr}\n"
                   "str r0, [r12]\n"        /* the result into the stacked r0 */
                   "bx lr\n");
}

void irqbench_svc_call_init(void) { last = 0; }

uint32_t irqbench_svc_call_call(void) {
    uint32_t h = MB_SEED;
    for (uint32_t k = 0; k < SVCS; k++) h = svc_call(steps[k].service, h, steps[k].b, steps[k].c, steps[k].d);
    last = h;
    return h;
}

int irqbench_svc_call_verify(void) {
    uint32_t h = MB_SEED;
    for (uint32_t k = 0; k < SVCS; k++) h = steps[k].service(h, steps[k].b, steps[k].c, steps[k].d);
    return h == last;
}

#ifndef IRQBENCH_MIX
/* The kernel's own ELF: its handler at the SVCall vector. */
void SVC_Handler(void) __attribute__((alias("irqbench_svc_call_svc")));
#endif
