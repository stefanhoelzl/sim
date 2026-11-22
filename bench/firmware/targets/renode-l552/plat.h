/* Renode 1.17.0 platforms/cpus/stm32l552.repl (Cortex-M33). Peripheral models used: STM32_GPIOPort,
 * STM32F7_USART, STM32_Timer (10 MHz kernel clock, fixed in the .repl), STM32LDMA + STM32_DMAMUX. */
#ifndef PLAT_H
#define PLAT_H

#include "stm32.h"

#define PLAT_NAME "renode-l552"

#define RCC_BASE 0x40021000u /* RM0438 (STM32L552) RCC: AHB1ENR 0x48, AHB2ENR 0x4C, APB1ENR1 0x58, APB2ENR 0x60 */

#define PLAT_HAS_TIMERS 1
#define PLAT_TIMER_CLK_HZ 10000000u /* stm32l552.repl: timer2..4 frequency: 10000000 */
#define PLAT_TIM0_HANDLER IRQ45_Handler /* TIM2 */
#define PLAT_TIM1_HANDLER IRQ46_Handler /* TIM3 */
#define PLAT_TIM2_HANDLER IRQ47_Handler /* TIM4 */

/* DMA1 channel 1, IRQ 29 (stm32l552.repl: dma1 [0-7] -> nvic@[29-36]). */
#define PLAT_HAS_DMA 1
#define PLAT_DMA_MAX_WORDS 65535u
#define DMA1_BASE 0x40020000u
#define PLAT_DMA_HANDLER IRQ29_Handler
#define PLAT_DMA_ACK() (*REG(DMA1_BASE + 0x04u) = 0xFu) /* IFCR: clear channel 1 flags */

/* Timer-triggered DMA: N/A (Renode STM32_Timer: UDE/CCxDE are unimplemented tags, no DMA request output). */
#define PLAT_HAS_TIMDMA 0

void plat_timer_start(unsigned idx, uint32_t hz);
void plat_timer_stop(unsigned idx);
void plat_dma_m2m_start(const uint32_t *src, uint32_t *dst, uint32_t words);

#endif
