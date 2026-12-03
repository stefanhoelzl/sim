/* Run 1's timer-driven periodic task (../../README.md, "Run 1"): a k_timer with a 10 ms period, the board's tick,
 * wakes the main thread, which toggles an LED through the GPIO driver and folds a synthetic sample into a filter, as
 * a control or blink loop does each period. The window (run1_start to run1_stop) holds PERIODS periods after
 * WARMUP. */
#include <zephyr/drivers/gpio.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/printk.h>

#include "run1.h"

#define WARMUP 20
#define PERIODS 200

static const struct gpio_dt_spec led = GPIO_DT_SPEC_GET(DT_ALIAS(led0), gpios);
K_TIMER_DEFINE(period, NULL, NULL);

int main(void) {
    int32_t filtered = 0;
    uint32_t sample = 1;

    if (!gpio_is_ready_dt(&led) || gpio_pin_configure_dt(&led, GPIO_OUTPUT_INACTIVE) < 0) {
        printk("run1 periodic: no LED\n");
        run1_exit();
    }
    k_timer_start(&period, K_MSEC(10), K_MSEC(10));
    for (int i = 0; i < WARMUP + PERIODS; i++) {
        if (i == WARMUP) {
            run1_start();
        }
        k_timer_status_sync(&period);
        gpio_pin_toggle_dt(&led);
        sample = sample * 1103515245u + 12345u;
        filtered += ((int32_t)(sample >> 20) - filtered) / 8;
    }
    run1_stop();
    k_timer_stop(&period);
    printk("run1 periodic: %d periods, filtered %d\n", WARMUP + PERIODS, (int)filtered);
    run1_exit();
}
