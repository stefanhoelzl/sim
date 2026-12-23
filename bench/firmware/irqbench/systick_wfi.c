/* irqbench-systick-wfi: an idle loop that sleeps by WFI between the ticks of SysTick at 100 kHz
 * (specs/planned/interrupts/irqbench-interrupts.md), the pattern of Zephyr 4.4.2's arch_cpu_idle and FreeRTOS-Kernel
 * V11.3.3's vPortSuppressTicksAndSleep (specs/planned/interrupts/irqbench-interrupts-report.md). The loop masks
 * interrupts by PRIMASK, tests whether work is due, sleeps where none is, and unmasks, where the tick's exception is
 * taken.
 *
 * The work due is the end of the call, its last tick, which stops SysTick. The loop can't miss it: PRIMASK is set from
 * the test to the WFI, and a pending exception that PRIMASK alone masks ends the sleep [DDI0553 rB.z §B2.1.2 p.64].
 * IRQBENCH_RELOAD is the target's reload (tools/bench/build.py).
 *
 * The checksum is of the ticks counted, never of the sleeps. Verify computes it from the call's count and checks that
 * every tick was one of a call's and that the last call was whole. */
#include "irqbench.h"
#include "membench_common.h"

#define TICKS 100u /* of a call */

static volatile uint32_t tick;
static volatile uint32_t last_tick; /* its value at this call's last tick */
static uint32_t calls, checksum;

void SysTick_Handler(void) {
    uint32_t now = tick + 1u;
    tick = now;
    if (now == last_tick) irqbench_systick_stop();
}

void irqbench_systick_wfi_init(void) { tick = last_tick = calls = checksum = 0; }

uint32_t irqbench_systick_wfi_call(void) {
    uint32_t start = tick;
    last_tick = start + TICKS;
    irqbench_systick_start(IRQBENCH_RELOAD);
    for (;;) {
        __asm volatile("cpsid i" ::: "memory");
        if (tick - start >= TICKS) break;
        __asm volatile("dsb\n"
                       "wfi\n"
                       "cpsie i\n" /* the tick's exception is taken here, at the latest before the ISB ends */
                       "isb" ::: "memory");
    }
    __asm volatile("cpsie i\n"
                   "isb" ::: "memory");
    calls++;
    checksum = mb_mix(MB_SEED, tick - start);
    return checksum;
}

int irqbench_systick_wfi_verify(void) {
    return checksum == mb_mix(MB_SEED, TICKS) && tick == calls * TICKS && irqbench_whole_systick();
}
