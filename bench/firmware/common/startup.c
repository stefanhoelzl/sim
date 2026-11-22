/* Cortex-M33 startup shared by every target: vector table (16 system + 128 device IRQs, weak handlers), .data
 * copy, .bss clear, then main(). */
#include <stdint.h>

extern uint32_t __stack_top, __data_load, __data_start, __data_end, __bss_start, __bss_end;
extern int main(void);
void bench_exit(int ok) __attribute__((noreturn));

void Default_Handler(void) { bench_exit(0); }

void Reset_Handler(void) {
    uint32_t *src = &__data_load, *dst = &__data_start;
    while (dst < &__data_end) *dst++ = *src++;
    for (dst = &__bss_start; dst < &__bss_end;) *dst++ = 0;
    bench_exit(main() == 0);
}

#define WEAK(n) void n(void) __attribute__((weak, alias("Default_Handler")));
WEAK(NMI_Handler) WEAK(HardFault_Handler) WEAK(MemManage_Handler) WEAK(BusFault_Handler)
WEAK(UsageFault_Handler) WEAK(SecureFault_Handler) WEAK(SVC_Handler) WEAK(DebugMon_Handler)
WEAK(PendSV_Handler) WEAK(SysTick_Handler)

#define IRQ8(b) WEAK(IRQ##b##0_Handler) WEAK(IRQ##b##1_Handler) WEAK(IRQ##b##2_Handler) WEAK(IRQ##b##3_Handler) \
    WEAK(IRQ##b##4_Handler) WEAK(IRQ##b##5_Handler) WEAK(IRQ##b##6_Handler) WEAK(IRQ##b##7_Handler)
#define IRQ10(b) IRQ8(b) WEAK(IRQ##b##8_Handler) WEAK(IRQ##b##9_Handler)
WEAK(IRQ0_Handler) WEAK(IRQ1_Handler) WEAK(IRQ2_Handler) WEAK(IRQ3_Handler) WEAK(IRQ4_Handler)
WEAK(IRQ5_Handler) WEAK(IRQ6_Handler) WEAK(IRQ7_Handler) WEAK(IRQ8_Handler) WEAK(IRQ9_Handler)
IRQ10(1) IRQ10(2) IRQ10(3) IRQ10(4) IRQ10(5) IRQ10(6) IRQ10(7) IRQ10(8) IRQ10(9) IRQ10(10) IRQ10(11)
IRQ8(12)

#define V8(b) IRQ##b##0_Handler, IRQ##b##1_Handler, IRQ##b##2_Handler, IRQ##b##3_Handler, IRQ##b##4_Handler, \
    IRQ##b##5_Handler, IRQ##b##6_Handler, IRQ##b##7_Handler
#define V10(b) V8(b), IRQ##b##8_Handler, IRQ##b##9_Handler

typedef void (*vector_t)(void);
__attribute__((section(".vectors"), used)) const vector_t vectors[16 + 128] = {
    (vector_t)&__stack_top, Reset_Handler, NMI_Handler, HardFault_Handler, MemManage_Handler, BusFault_Handler,
    UsageFault_Handler, SecureFault_Handler, 0, 0, 0, SVC_Handler, DebugMon_Handler, 0, PendSV_Handler,
    SysTick_Handler,
    IRQ0_Handler, IRQ1_Handler, IRQ2_Handler, IRQ3_Handler, IRQ4_Handler, IRQ5_Handler, IRQ6_Handler,
    IRQ7_Handler, IRQ8_Handler, IRQ9_Handler,
    V10(1), V10(2), V10(3), V10(4), V10(5), V10(6), V10(7), V10(8), V10(9), V10(10), V10(11), V8(12),
};
