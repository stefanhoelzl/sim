/* The start-up of the study's programs (README.md) on the bench's qemu-an505 platform layer: as
 * bench/firmware/common/startup.c, plus the vectors an RTOS needs (SVCall, PendSV, SysTick, weak, so that a port
 * defines them) and a fault entry that finds the stacked frame on either stack. A trigger (BKPT #1 or #2) in a task
 * that runs on the process stack stacks its frame there; bench's trigger handler reads it from the main stack only.
 * The trigger() of bench/firmware/targets/qemu-an505/trigger.c does the rest. */
#include <stdint.h>

#include "bench.h"
#include "study.h"

extern uint32_t __stack_top, __data_load, __data_start, __data_end, __bss_start, __bss_end;
extern int main(void);
void trigger(uint32_t *frame);

void Reset_Handler(void) {
    uint32_t *src = &__data_load, *dst = &__data_start;
    while (dst < &__data_end) *dst++ = *src++;
    for (dst = &__bss_start; dst < &__bss_end;) *dst++ = 0;
    bench_exit(main() == 0);
}

void Fail_Handler(void) { bench_exit(0); }

/* A BKPT escalates to HardFault: bit 2 of EXC_RETURN says which stack holds the frame. */
__attribute__((naked)) void Study_Trigger_Handler(void) {
    __asm volatile("tst lr, #4\n"
                   "ite eq\n"
                   "mrseq r0, msp\n"
                   "mrsne r0, psp\n"
                   "push {r0, lr}\n"
                   "bl trigger\n"
                   "pop {r0, pc}\n");
}

void SVC_Handler(void) __attribute__((weak, alias("Fail_Handler")));
void PendSV_Handler(void) __attribute__((weak, alias("Fail_Handler")));
void SysTick_Handler(void) __attribute__((weak, alias("Fail_Handler")));

typedef void (*vector_t)(void);
/* SP, Reset, NMI, HardFault, MemManage, BusFault, UsageFault, SecureFault, three reserved, SVCall, DebugMonitor, one
 * reserved, PendSV, SysTick. */
__attribute__((section(".vectors"), used)) const vector_t vectors[16] = {
    (vector_t)&__stack_top, Reset_Handler, Fail_Handler, Study_Trigger_Handler, Fail_Handler, Fail_Handler,
    Fail_Handler, Fail_Handler, 0, 0, 0, SVC_Handler, Study_Trigger_Handler, 0, PendSV_Handler, SysTick_Handler,
};

__attribute__((noinline)) void study_start(void) { bench_start_trigger(); }
__attribute__((noinline)) void study_stop(void) { bench_stop_trigger(); }
