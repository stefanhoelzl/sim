/* irqbench-systick-poll: a delay that polls a tick word, with SysTick at 1 kHz
 * (specs/planned/interrupts/irqbench-interrupts.md), the pattern of STM32CubeU5 1.9.0's HAL_Delay, HAL_IncTick, and
 * SysTick_Handler with CMSIS's SysTick_Config (specs/planned/interrupts/irqbench-interrupts-report.md). SysTick's
 * handler adds 1 to the tick word; the delay reads the word, then polls it until the wait has passed, the delay plus
 * one tick, as HAL_Delay's.
 *
 * A call is one delay. It reads the tick word before it starts SysTick, not after, as HAL_Delay does on a timer that
 * never stops: a tick that landed before the read would be lost to the delay, and the handler stops SysTick at the tick
 * that ends the wait. IRQBENCH_RELOAD is the target's reload (tools/bench/build.py).
 *
 * The checksum is of the ticks that the delay saw. Verify computes it from the delay's length and checks that every
 * tick was one of a call's and that the last call was whole. */
#include "irqbench.h"
#include "membench_common.h"

#define DELAY 4u           /* HAL_Delay's argument */
#define TICKS (DELAY + 1u) /* of a call */

static volatile uint32_t tick;      /* HAL's uwTick */
static volatile uint32_t last_tick; /* its value at this call's last tick */
static uint32_t calls, checksum;

void SysTick_Handler(void) {
    uint32_t now = tick + 1u;
    tick = now;
    if (now == last_tick) irqbench_systick_stop();
}

void irqbench_systick_poll_init(void) { tick = last_tick = calls = checksum = 0; }

uint32_t irqbench_systick_poll_call(void) {
    uint32_t start = tick;
    last_tick = start + TICKS;
    irqbench_systick_start(IRQBENCH_RELOAD);
    while (tick - start < TICKS) {}
    calls++;
    checksum = mb_mix(MB_SEED, tick - start);
    return checksum;
}

int irqbench_systick_poll_verify(void) {
    return checksum == mb_mix(MB_SEED, TICKS) && tick == calls * TICKS && irqbench_whole_systick();
}
