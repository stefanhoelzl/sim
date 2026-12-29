/* The Cortex-M33 start-up of the benchmarks: the vector table up to SysTick, the .data copy, the .bss clear, then
 * main(), whose result ends the run (bench_exit). Every exception vector but SVCall, PendSV, and SysTick points at one
 * handler that ends the run as a failure, so that a fault stops cleanly on every simulator
 * (specs/architecture/benchmarks.md, "The benchmark firmware"). HardFault and DebugMonitor, where a BKPT goes
 * without halting debug, point at Trigger_Handler: that handler unless a platform layer's trigger.c defines its own
 * (QEMU's and Renode's, specs/architecture/benchmarks.md, "The stop protocol"). SVCall, PendSV, and SysTick point at
 * SVC_Handler, PendSV_Handler, and SysTick_Handler: that handler too, a failure, unless the firmware defines its own
 * (irqbench's kernels, specs/planned/exceptions/irqbench.md and specs/architecture/benchmarks.md; fpbench's switch
 * kernel). With BENCH_FPU defined, which tools/bench/build.py does for fpbench's ELFs on every target but Unicorn, the
 * start-up turns the FPU on first; no other ELF has a byte of it. */
#include <stdint.h>

#include "bench.h"

extern uint32_t __stack_top, __data_load, __data_start, __data_end, __bss_start, __bss_end;
extern int main(void);

#ifdef BENCH_FPU
#define CPACR (*(volatile uint32_t *)0xE000ED88u) /* [DDI0553 rB.z §D1.2.14 p.1483] */
#define CPACR_CP10_CP11_FULL (0xFu << 20)
#endif

BENCH_BOOT void Reset_Handler(void) {
#ifdef BENCH_FPU
    CPACR |= CPACR_CP10_CP11_FULL;
    __asm volatile("dsb\n"
                   "isb" ::: "memory");
#endif
    uint32_t *src = &__data_load, *dst = &__data_start;
    while (dst < &__data_end) *dst++ = *src++;
    for (dst = &__bss_start; dst < &__bss_end;) *dst++ = 0;
    bench_exit(main() == 0);
}

/* Any exception: the run failed. */
BENCH_BOOT void Exception_Handler(void) { bench_exit(0); }

/* A BKPT's exception on a simulator without halting debug: a failure, unless the platform layer handles it. */
void Trigger_Handler(void) __attribute__((weak, alias("Exception_Handler")));

/* An SVC: a failure, unless the firmware handles it. */
void SVC_Handler(void) __attribute__((weak, alias("Exception_Handler")));

/* PendSV and SysTick's exception: a failure, unless the firmware handles them. */
void PendSV_Handler(void) __attribute__((weak, alias("Exception_Handler")));
void SysTick_Handler(void) __attribute__((weak, alias("Exception_Handler")));

typedef void (*vector_t)(void);
/* The system vectors [DDI0553 rB.z §B3.9 p.80] [DDI0553 rB.z §B3.30 p.141]: SP, Reset, NMI, HardFault, MemManage,
 * BusFault, UsageFault, SecureFault, three reserved, SVCall, DebugMonitor, one reserved, PendSV, SysTick. */
__attribute__((section(".vectors"), used)) const vector_t vectors[16] = {
    (vector_t)&__stack_top, Reset_Handler, Exception_Handler, Trigger_Handler, Exception_Handler, Exception_Handler,
    Exception_Handler, Exception_Handler, 0, 0, 0, SVC_Handler, Trigger_Handler, 0, PendSV_Handler,
    SysTick_Handler,
};
