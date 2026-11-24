#include "bench.h"

const struct plat_mmio plat_mmio = {
    .gpio_set = PLAT_GPIO_SET, .gpio_clr = PLAT_GPIO_CLR, .gpio_out = PLAT_GPIO_OUT,
    .uart_status = PLAT_UART_STATUS, .uart_ctrl = PLAT_UART_CTRL,
    .gpio_set_val = PLAT_GPIO_SET_VAL, .gpio_clr_val = PLAT_GPIO_CLR_VAL, .gpio_out_mask = PLAT_GPIO_OUT_MASK,
    .ctrl_bit = PLAT_CTRL_BIT,
};

void plat_init(void) { stm32_gpio_uart_init(); }
