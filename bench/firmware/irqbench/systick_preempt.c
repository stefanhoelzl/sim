/* irqbench-systick-preempt: SysTick at 100 kHz preempts the deferred work of PendSV's handler
 * (specs/planned/interrupts/irqbench-interrupts.md), with the priorities of Zephyr 4.4.2: PendSV at the lowest
 * (arch/arm/include/cortex_m/exception.h), the system timer's interrupt above it (drivers/timer/cortex_m_systick.c;
 * specs/planned/interrupts/irqbench-interrupts-report.md). Each tick is an entry from Handler mode and a return to it.
 *
 * A call pends PendSV, whose handler starts SysTick and works until the call's last tick has stopped it, so every tick
 * is nested. The tick's handler counts an entry as nested by bit 3 of its EXC_RETURN alone, Mode, 0 for a return to
 * Handler mode [DDI0553 rB.z §D1.2.96 pp.1628-1629]. IRQBENCH_RELOAD is the target's reload (tools/bench/build.py).
 *
 * The checksum is of the ticks and the nested entries counted, never of the work: how much fits between two ticks
 * depends on the simulator. Verify computes it from the call's count and checks that every tick was one of a call's,
 * that every one was nested, and that the last call was whole. */
#include "irqbench.h"
#include "membench_common.h"

#define TICKS 100u                  /* of a call */
#define PRIORITY_PENDSV 0xFFu       /* the lowest: Zephyr's _EXC_PENDSV_PRIO */
#define PRIORITY_SYSTICK 0x10u      /* level 1: Zephyr's _IRQ_PRIO_OFFSET, with the STM32U585's 4 priority bits */
#define EXC_RETURN_THREAD (1u << 3) /* Mode: a return to Thread mode */

static volatile uint32_t tick, nested;
static volatile uint32_t last_tick; /* the tick word at this call's last tick */
static volatile uint32_t work;      /* the deferred work's result, never printed */
static uint32_t calls, checksum;

/* SysTick's handler: its EXC_RETURN to the C part. */
__attribute__((naked)) void SysTick_Handler(void) {
    __asm volatile("mov r0, lr\n"
                   "b irqbench_systick_preempt_tick\n");
}

void irqbench_systick_preempt_tick(uint32_t exc_return) {
    uint32_t now = tick + 1u;
    tick = now;
    if (!(exc_return & EXC_RETURN_THREAD)) nested++;
    if (now == last_tick) irqbench_systick_stop();
}

void PendSV_Handler(void) {
    uint32_t start = tick, h = work, n = 0;
    last_tick = start + TICKS;
    irqbench_systick_start(IRQBENCH_RELOAD);
    while (tick - start < TICKS) h = mb_mix(h, n++);
    work = h;
}

void irqbench_systick_preempt_init(void) {
    tick = nested = last_tick = work = calls = checksum = 0;
    IRQBENCH_SHPR3 = IRQBENCH_SHPR3_PENDSV(PRIORITY_PENDSV) | IRQBENCH_SHPR3_SYSTICK(PRIORITY_SYSTICK);
}

uint32_t irqbench_systick_preempt_call(void) {
    uint32_t start = tick, start_nested = nested;
    IRQBENCH_ICSR = IRQBENCH_ICSR_PENDSVSET;
    __asm volatile("dsb\n"
                   "isb" ::: "memory"); /* PendSV is taken here, at the latest before the ISB ends */
    calls++;
    checksum = mb_mix(mb_mix(MB_SEED, tick - start), nested - start_nested);
    return checksum;
}

int irqbench_systick_preempt_verify(void) {
    return checksum == mb_mix(mb_mix(MB_SEED, TICKS), TICKS) && tick == calls * TICKS && nested == calls * TICKS &&
           irqbench_whole_systick();
}
