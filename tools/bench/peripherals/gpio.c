/* Port A of the bench GPIO, PORTA (specs/architecture/bench-peripherals.md, "The GPIO port"): of its registers MODE
 * alone, which keeps its value and does nothing, since each UART's transmit line is always the other's receive line. */
#include "bench_board_internal.h"

static void gpio_reset(void *self) { *(struct gpio *)self = (struct gpio){0}; }

static uint32_t gpio_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    (void)b, (void)reg, (void)t;
    return ((const struct gpio *)self)->mode;
}

static void gpio_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    (void)b, (void)reg, (void)t;
    ((struct gpio *)self)->mode = value;
}

const struct peripheral bench_board_gpio = {.reset = gpio_reset, .read = gpio_read, .write = gpio_write};
