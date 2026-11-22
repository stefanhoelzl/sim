/* STM32U585 (our simulator, TrustZone disabled; plat_init switches SYSCLK to 160 MHz through PLL1, VOS1 + BOOST, flash latency 4, all bus prescalers 1).
 * Addresses: SVD STM32U585 (Keil.STM32U5xx_DFP 3.2.0); GPDMA request numbers: RM0456 Rev 7 Table 137. */
#ifndef PLAT_H
#define PLAT_H

#include "stm32.h"

#define PLAT_NAME "u585"

#define RCC_BASE 0x46020C00u /* CR 0x000, CFGR1 0x01C, PLL1CFGR 0x028, PLL1DIVR 0x034, AHB1ENR 0x088, AHB2ENR1 0x08C, AHB3ENR 0x094, APB1ENR1 0x09C, APB2ENR 0x0A4 */
#define RCC_CR 0x000u
#define RCC_CFGR1 0x01Cu
#define RCC_PLL1CFGR 0x028u
#define RCC_PLL1DIVR 0x034u
#define RCC_AHB1ENR 0x088u
#define RCC_AHB3ENR 0x094u
#define RCC_CR_PLL1ON (1u << 24)
#define RCC_CR_PLL1RDY (1u << 25)
#define RCC_CFGR1_SW_PLL1 (3u << 0)
#define RCC_CFGR1_SWS (3u << 2)
#define RCC_AHB1ENR_FLASHEN (1u << 8)
#define RCC_AHB3ENR_PWREN (1u << 2)
/* PLL1SRC = MSIS (01), PLL1RGE = 00 (4 to 8 MHz reference), PLL1M = 1 (code 0), PLL1REN. */
#define RCC_PLL1CFGR_MSIS_M1_REN 0x00040001u
/* PLL1N = 80 (code 79), PLL1R = 2 (code 1), PLL1P = PLL1Q = 2: VCO 4 MHz x 80 = 320 MHz, R output 160 MHz. */
#define RCC_PLL1DIVR_N80_R2 0x0101024Fu

#define PWR_BASE 0x46020800u
#define PWR_VOSR 0x00Cu
#define PWR_VOSR_BOOSTRDY (1u << 14)
#define PWR_VOSR_VOSRDY (1u << 15)
#define PWR_VOSR_VOS_RANGE1 (3u << 16)
#define PWR_VOSR_BOOSTEN (1u << 18)

#define FLASH_BASE 0x40022000u
#define FLASH_ACR 0x000u
#define FLASH_ACR_LATENCY 0xFu
#define PLAT_FLASH_LATENCY 4u /* 4 wait states: 160 MHz at voltage range 1 (RM0456 Rev 7 Table "Number of wait states") */

#define PLAT_HAS_TIMERS 1
#define PLAT_TIMER_CLK_HZ 160000000u /* PLL1 R 160 MHz after plat_init, APB1 prescaler 1 */
#define PLAT_TIM0_HANDLER IRQ45_Handler /* TIM2 */
#define PLAT_TIM1_HANDLER IRQ46_Handler /* TIM3 */
#define PLAT_TIM2_HANDLER IRQ47_Handler /* TIM4 */

/* GPDMA1 channel 0 (IRQ 29) for memory-to-memory, channel 1 (IRQ 30) for timer-triggered transfers. */
#define GPDMA1_BASE 0x40020000u
#define GPDMA_CH(n) (GPDMA1_BASE + 0x50u + 0x80u * (n))
#define CH_FCR 0x0Cu
#define CH_CR 0x14u
#define CH_TR1 0x40u
#define CH_TR2 0x44u
#define CH_BR1 0x48u
#define CH_SAR 0x4Cu
#define CH_DAR 0x50u
#define CH_LLR 0x7Cu

#define PLAT_HAS_DMA 1
#define PLAT_DMA_MAX_WORDS 16383u /* BNDT is 16 bits of bytes */
#define PLAT_DMA_HANDLER IRQ29_Handler
#define PLAT_DMA_ACK() (*REG(GPDMA_CH(0) + CH_FCR) = 1u << 8) /* clear TCF */

#define PLAT_HAS_TIMDMA 1
#define PLAT_TIMDMA_HANDLER IRQ30_Handler
#define PLAT_TIMDMA_ACK() (*REG(GPDMA_CH(1) + CH_FCR) = 1u << 8)
#define GPDMA_REQ_TIM2_UPD 60u /* RM0456 Rev 7 Table 137 (p. 689): tim2_upd_dma */

void plat_timer_start(unsigned idx, uint32_t hz);
void plat_timer_stop(unsigned idx);
void plat_dma_m2m_start(const uint32_t *src, uint32_t *dst, uint32_t words);
/* TIM2 update at hz requests one 32-bit transfer src[i] -> *dst (fixed) per update; TC interrupt after n. */
void plat_timdma_start(const uint32_t *src, volatile uint32_t *dst, uint32_t n, uint32_t hz);
void plat_timdma_rearm(const uint32_t *src, uint32_t n);
void plat_timdma_stop(void);

#endif
