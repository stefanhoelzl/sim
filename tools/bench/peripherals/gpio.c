/* Port A of the bench GPIO, PORTA (specs/architecture/bench-peripherals.md, "The GPIO port"), of whose registers it has
 * MODE, SETCLR, and IDR alone, and the keyboard behind it ("The keyboard"). MODE keeps its value and does nothing, since
 * each UART's transmit line is always the other's receive line, and the keyboard's pins are always outputs. */
#include <stddef.h>

#include "bench_board_internal.h"

#define GPIO_MODE 0x00u
#define GPIO_SETCLR 0x10u
#define GPIO_IDR 0x14u
#define GPIO_ROWS 0xF0u   /* the pins of the keyboard's rows, row r at 4 + r */
#define GPIO_PLAY 0x4000u /* the pin of its play line; column c's is 8 + c */

enum { KEY_ROWS = 4, HALF_MS = 80000 };

/* The keyboard's list: the key of ROW and COLUMN goes down or up half a millisecond before the millisecond SCAN after
 * play's rise, where K5 scans. */
static const struct {
    uint8_t scan, row, column, down;
} GPIO_KEYS[] = {
    {2, 1, 3, 1}, {4, 1, 3, 0}, {5, 0, 5, 1}, {6, 1, 1, 1}, {6, 1, 4, 1}, {6, 2, 0, 1},
    {7, 3, 4, 1}, {8, 0, 5, 0}, {8, 1, 1, 0}, {8, 1, 4, 0}, {8, 2, 0, 0}, {8, 3, 4, 0},
};

/* IDR at t: the rows and play as SETCLR left them, also at its own instant, and each column high where a key that is
 * down joins it with a high row. A read at the instant of a change of the list comes before it. */
static uint32_t gpio_levels(const struct gpio *gpio, uint64_t t) {
    uint32_t down[KEY_ROWS] = {0}, columns = 0;
    for (size_t k = 0; gpio->driven & GPIO_PLAY && k < sizeof GPIO_KEYS / sizeof GPIO_KEYS[0]; k++) {
        if (t - gpio->start <= (2u * GPIO_KEYS[k].scan - 1u) * (uint64_t)HALF_MS) break;
        uint32_t key = 1u << GPIO_KEYS[k].column, *row = &down[GPIO_KEYS[k].row];
        *row = GPIO_KEYS[k].down ? *row | key : *row & ~key;
    }
    for (int r = 0; r < KEY_ROWS; r++)
        if (gpio->driven >> (4 + r) & 1u) columns |= down[r];
    return gpio->driven | columns << 8;
}

static void gpio_reset(void *self) { *(struct gpio *)self = (struct gpio){0}; }

static uint32_t gpio_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    (void)b;
    const struct gpio *gpio = self;
    return reg == GPIO_MODE ? gpio->mode : reg == GPIO_IDR ? gpio_levels(gpio, t) : 0;
}

static void gpio_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    (void)b;
    struct gpio *gpio = self;
    if (reg == GPIO_MODE) gpio->mode = value;
    if (reg != GPIO_SETCLR) return;
    uint32_t driven = (gpio->driven | (value & (GPIO_ROWS | GPIO_PLAY))) & ~(value >> 16);
    if (driven & ~gpio->driven & GPIO_PLAY) gpio->start = t;
    gpio->driven = driven;
}

const struct peripheral bench_board_gpio = {.reset = gpio_reset, .read = gpio_read, .write = gpio_write};
