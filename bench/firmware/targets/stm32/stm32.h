/* Register offsets shared by the STM32L5 and STM32U5 targets (and the Unicorn target, which uses the U5
 * memory map): GPIOA, USART1, general-purpose timers TIM2..TIM4 (same addresses on L552 and U585, RM0456
 * Rev 7 memory map / SVD STM32U585 from Keil.STM32U5xx_DFP 3.2.0). Non-secure aliases (TrustZone disabled). */
#ifndef STM32_H
#define STM32_H

#include <stdint.h>

#define REG(a) ((volatile uint32_t *)(a))

#define GPIOA_BASE 0x42020000u
#define GPIO_MODER 0x00u
#define GPIO_ODR 0x14u
#define GPIO_BSRR 0x18u

#define USART1_BASE 0x40013800u
#define USART_CR1 0x00u
#define USART_BRR 0x0Cu
#define USART_ISR 0x1Cu

#define TIM2_BASE 0x40000000u
#define TIM3_BASE 0x40000400u
#define TIM4_BASE 0x40000800u
#define TIM_CR1 0x00u
#define TIM_DIER 0x0Cu
#define TIM_SR 0x10u
#define TIM_EGR 0x14u
#define TIM_PSC 0x28u
#define TIM_ARR 0x2Cu

/* S2 register set: PA5 via BSRR / ODR, USART1 ISR polling, RMW of USART1 CR1.RXNEIE (RX is never used). */
#define PLAT_GPIO_SET REG(GPIOA_BASE + GPIO_BSRR)
#define PLAT_GPIO_SET_VAL (1u << 5)
#define PLAT_GPIO_CLR REG(GPIOA_BASE + GPIO_BSRR)
#define PLAT_GPIO_CLR_VAL (1u << (5 + 16))
#define PLAT_GPIO_OUT REG(GPIOA_BASE + GPIO_ODR)
#define PLAT_GPIO_OUT_MASK (1u << 5)
#define PLAT_UART_STATUS REG(USART1_BASE + USART_ISR)
#define PLAT_UART_CTRL REG(USART1_BASE + USART_CR1)
#define PLAT_CTRL_BIT (1u << 5)

#define PLAT_TIM0_ACK() (*REG(TIM2_BASE + TIM_SR) = ~1u) /* clear UIF (rc_w0) */
#define PLAT_TIM1_ACK() (*REG(TIM3_BASE + TIM_SR) = ~1u)
#define PLAT_TIM2_ACK() (*REG(TIM4_BASE + TIM_SR) = ~1u)

/* GPIOA PA5 output, USART1 TX enabled. */
static inline void stm32_gpio_uart_init(void) {
    *REG(GPIOA_BASE + GPIO_MODER) = (*REG(GPIOA_BASE + GPIO_MODER) & ~(3u << 10)) | (1u << 10);
    *REG(USART1_BASE + USART_BRR) = 0x100u;
    *REG(USART1_BASE + USART_CR1) = (1u << 3) | 1u; /* TE | UE */
}

/* Periodic update interrupt (and optionally update DMA request) at hz from a timer kernel clock of clk_hz. */
static inline void stm32_timer_start(uint32_t base, uint32_t clk_hz, uint32_t hz, uint32_t dier) {
    *REG(base + TIM_CR1) = 0u;
    *REG(base + TIM_PSC) = 0u;
    *REG(base + TIM_ARR) = clk_hz / hz - 1u;
    *REG(base + TIM_EGR) = 1u;  /* UG: load PSC/ARR */
    *REG(base + TIM_SR) = 0u;   /* drop the UIF raised by UG */
    *REG(base + TIM_DIER) = dier;
    *REG(base + TIM_CR1) = 1u;  /* CEN */
}

#endif
