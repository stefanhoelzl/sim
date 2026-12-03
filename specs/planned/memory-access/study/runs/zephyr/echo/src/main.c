/* Run 1's UART echo (../../README.md, "Run 1"): lines in through the CMSDK UART, echoed back, in the shape of
 * Zephyr's echo sample. The UART's RX interrupt reads each character with the interrupt-driven API into a line
 * buffer and hands a finished line to the main thread through a message queue; the main thread writes it back with
 * uart_poll_out. QEMU's input is a file of LINES lines (runs.py writes it); the window (run1_start to run1_stop)
 * holds the lines after WARMUP. */
#include <zephyr/device.h>
#include <zephyr/drivers/uart.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/printk.h>

#include "run1.h"

#define WARMUP 8
#define LINES 48
#define LINE_MAX 40

K_MSGQ_DEFINE(lines, LINE_MAX, 4, 4);

static const struct device *const uart = DEVICE_DT_GET(DT_CHOSEN(zephyr_shell_uart));
static char rx_line[LINE_MAX];
static int rx_len;

static void on_uart(const struct device *dev, void *user_data) {
    uint8_t c;
    (void)user_data;
    if (!uart_irq_update(dev) || !uart_irq_rx_ready(dev)) {
        return;
    }
    while (uart_fifo_read(dev, &c, 1) == 1) {
        if (c == '\n') {
            rx_line[rx_len] = '\0';
            k_msgq_put(&lines, rx_line, K_NO_WAIT);
            rx_len = 0;
        } else if (rx_len < LINE_MAX - 1) {
            rx_line[rx_len++] = (char)c;
        }
    }
}

static void write_line(const char *s) {
    while (*s) {
        uart_poll_out(uart, *s++);
    }
    uart_poll_out(uart, '\r');
    uart_poll_out(uart, '\n');
}

int main(void) {
    char line[LINE_MAX];
    uint32_t sum = 0;

    if (!device_is_ready(uart) || uart_irq_callback_user_data_set(uart, on_uart, NULL) < 0) {
        printk("run1 echo: no interrupt-driven UART\n");
        run1_exit();
    }
    uart_irq_rx_enable(uart);
    for (int i = 0; i < LINES; i++) {
        if (i == WARMUP) {
            run1_start();
        }
        k_msgq_get(&lines, line, K_FOREVER);
        for (const char *p = line; *p; p++) {
            sum = sum * 31u + (uint8_t)*p;
        }
        write_line(line);
    }
    run1_stop();
    printk("run1 echo: %d lines, checksum %08x\n", LINES, (unsigned int)sum);
    run1_exit();
}
