/* Board probe for the U585 bench machine (tests/bench.rs): reads what the board wiring decides and prints it as
 * key=value lines through semihosting. Built with the benchmark firmware's startup, output and u585 platform
 * layer (bench/firmware) by gen.py.
 *
 * First boot: the peripherals with their bus clocks off, plat_init, the S2 registers, the USART1 interrupt line
 * at the NVIC, then a system reset request (AIRCR.SYSRESETREQ) after writing GPIOA.ODR. Second boot (marker in
 * SRAM4, which neither the reset nor the startup code clears): the RCC enable and GPIOA registers after the
 * reset. */
#include "bench.h"

#define MARKER REG(0x28000000u) /* SRAM4: outside the linker's RAM */
#define MARKER_RESET 0x5E5E7001u
#define RCC_AHB2ENR1 REG(RCC_BASE + 0x08Cu)
#define RCC_APB2ENR REG(RCC_BASE + 0x0A4u)
#define NVIC_ISPR1 REG(0xE000E204u)
#define NVIC_ICPR1 REG(0xE000E284u)
#define NVIC_ISPR0 REG(0xE000E200u)
#define SCB_AIRCR REG(0xE000ED0Cu)
#define USART_CR1_TXEIE (1u << 7)

static void first_boot(void) {
    bench_printf("gated gpioa_moder=0x%08x usart1_isr=0x%08x\n", (unsigned)*REG(GPIOA_BASE + GPIO_MODER),
                 (unsigned)*PLAT_UART_STATUS);
    *PLAT_GPIO_SET = PLAT_GPIO_SET_VAL; /* ignored: GPIOA's bus clock is off */
    plat_init();
    bench_printf("init gpioa_moder=0x%08x gpioa_odr=0x%08x usart1_cr1=0x%08x usart1_isr=0x%08x\n",
                 (unsigned)*REG(GPIOA_BASE + GPIO_MODER), (unsigned)*PLAT_GPIO_OUT, (unsigned)*PLAT_UART_CTRL,
                 (unsigned)*PLAT_UART_STATUS);
    *PLAT_GPIO_SET = PLAT_GPIO_SET_VAL;
    uint32_t set = *PLAT_GPIO_OUT;
    *PLAT_GPIO_CLR = PLAT_GPIO_CLR_VAL;
    bench_printf("bsrr odr_set=0x%08x odr_clr=0x%08x\n", (unsigned)set, (unsigned)*PLAT_GPIO_OUT);
    *PLAT_UART_CTRL |= USART_CR1_TXEIE; /* TXE = 1: the interrupt line goes high */
    uint32_t pending = *NVIC_ISPR1;
    *PLAT_UART_CTRL &= ~USART_CR1_TXEIE;
    *NVIC_ICPR1 = 1u << (61 - 32); /* USART1: sim_board_stm32u585::USART1_IRQ */
    bench_printf("irq ispr0=0x%08x ispr1=0x%08x ispr1_cleared=0x%08x\n", (unsigned)*NVIC_ISPR0,
                 (unsigned)pending, (unsigned)*NVIC_ISPR1);
    *PLAT_GPIO_OUT = PLAT_GPIO_OUT_MASK;
    *MARKER = MARKER_RESET;
    *SCB_AIRCR = 0x05FA0004u; /* VECTKEY | SYSRESETREQ */
    for (;;) {
    }
}

int main(void) {
    if (*MARKER != MARKER_RESET) {
        first_boot();
    }
    *MARKER = 0;
    uint32_t ahb2 = *RCC_AHB2ENR1, apb2 = *RCC_APB2ENR;
    *RCC_AHB2ENR1 |= 1u; /* GPIOAEN */
    (void)*RCC_AHB2ENR1; /* the HAL's delay after enabling a clock (the line turns on 2 cycles after the write) */
    bench_printf("reset rcc_ahb2enr1=0x%08x rcc_apb2enr=0x%08x gpioa_moder=0x%08x gpioa_odr=0x%08x\n",
                 (unsigned)ahb2, (unsigned)apb2, (unsigned)*REG(GPIOA_BASE + GPIO_MODER), (unsigned)*PLAT_GPIO_OUT);
    return 0;
}
