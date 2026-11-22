/* QEMU mps2-an505 (Cortex-M33, Arm AN505 / IoT Kit). Secure state after reset: every peripheral is used through
 * its Secure alias (address | 0x10000000); the PPCs/MPCs keep their reset configuration (all Secure).
 * Addresses and IRQs: QEMU 11.1.2 hw/arm/mps2-tz.c (an505_ppcs) and hw/arm/armsse.c. */
#ifndef PLAT_H
#define PLAT_H

#include <stdint.h>

#define PLAT_NAME "qemu-an505"
#define REG(a) ((volatile uint32_t *)(a))

/* S2: no GPIO model (gpio0..3 are unimplemented devices in QEMU), so the FPGAIO LED register stands in for the
 * GPIO output register (set/clear/output writes); the CMSDK UART0 STATE/CTRL registers are polled/RMW'd. */
#define FPGAIO_LED REG(0x50302000u)
#define UART0_BASE 0x50200000u
#define PLAT_GPIO_SET FPGAIO_LED
#define PLAT_GPIO_SET_VAL 1u
#define PLAT_GPIO_CLR FPGAIO_LED
#define PLAT_GPIO_CLR_VAL 0u
#define PLAT_GPIO_OUT FPGAIO_LED
#define PLAT_GPIO_OUT_MASK 3u
#define PLAT_UART_STATUS REG(UART0_BASE + 0x04u) /* STATE */
#define PLAT_UART_CTRL REG(UART0_BASE + 0x08u)   /* CTRL */
#define PLAT_CTRL_BIT (1u << 3)                  /* RX interrupt enable (RX is never used) */

/* S3 timers: CMSDK APB timer0 (IRQ 3), timer1 (IRQ 4), dual timer counter 1 (IRQ 5); all on MAINCLK 20 MHz. */
#define PLAT_HAS_TIMERS 1
#define PLAT_TIMER_CLK_HZ 20000000u
#define TIMER0_BASE 0x50000000u
#define TIMER1_BASE 0x50001000u
#define DUALTIMER_BASE 0x50002000u
#define PLAT_TIM0_HANDLER IRQ3_Handler
#define PLAT_TIM1_HANDLER IRQ4_Handler
#define PLAT_TIM2_HANDLER IRQ5_Handler
#define PLAT_TIM0_ACK() (*REG(TIMER0_BASE + 0x0Cu) = 1u)    /* INTCLEAR */
#define PLAT_TIM1_ACK() (*REG(TIMER1_BASE + 0x0Cu) = 1u)    /* INTCLEAR */
#define PLAT_TIM2_ACK() (*REG(DUALTIMER_BASE + 0x0Cu) = 1u) /* Timer1IntClr */

/* S3 DMA: PL081 DMA0 (Secure alias 0x50110000), DMACINTTC = IRQ 57. Max 4095 transfers per block. */
#define PLAT_HAS_DMA 1
#define PLAT_DMA_MAX_WORDS 4095u
#define DMA0_BASE 0x50110000u
#define PLAT_DMA_HANDLER IRQ57_Handler
#define PLAT_DMA_ACK() (*REG(DMA0_BASE + 0x008u) = 1u) /* DMACIntTCClear, channel 0 */

/* Timer-triggered DMA: N/A (CMSDK timers have no DMA request output; no PL081 request line is connected). */
#define PLAT_HAS_TIMDMA 0

void plat_timer_start(unsigned idx, uint32_t hz);
void plat_timer_stop(unsigned idx);
void plat_dma_m2m_start(const uint32_t *src, uint32_t *dst, uint32_t words);

#endif
