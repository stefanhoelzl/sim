/* Benchmark firmware: interface between the scenarios (identical on every target) and the thin platform
 * layer (targets/<target>/plat.h + plat.c). legacy/tools/bench/README.md. */
#ifndef BENCH_H
#define BENCH_H

#include <stdint.h>

#include "plat.h"

/* ---- provided by common/ */
void bench_printf(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
void bench_puts(const char *s);
/* Report the end of a scenario and leave via semihosting SYS_EXIT. ok != 0: ADP_Stopped_ApplicationExit. */
void bench_exit(int ok) __attribute__((noreturn));

static inline void bench_irq_enable(unsigned irq) {
    volatile uint32_t *iser = (volatile uint32_t *)0xE000E100u;
    iser[irq >> 5] = 1u << (irq & 31u);
}

static inline void bench_wfi(void) { __asm volatile("wfi" ::: "memory"); }
static inline void bench_cpsie(void) { __asm volatile("cpsie i" ::: "memory"); }
static inline void bench_cpsid(void) { __asm volatile("cpsid i" ::: "memory"); }

/* Sleep until cond holds. The check runs with interrupts masked so a wake-up between check and WFI is not
 * lost (WFI still wakes on a pending interrupt while PRIMASK is set). */
#define BENCH_WAIT_UNTIL(cond)                                                                                  \
    do {                                                                                                        \
        for (;;) {                                                                                              \
            bench_cpsid();                                                                                      \
            if (cond) {                                                                                         \
                bench_cpsie();                                                                                  \
                break;                                                                                          \
            }                                                                                                   \
            bench_wfi();                                                                                        \
            bench_cpsie();                                                                                      \
        }                                                                                                       \
    } while (0)

/* ---- provided by the platform layer (plat.c) */
void plat_init(void);

/* S2: register set used by the pointer-based variant (same registers as the PLAT_* macros of plat.h). */
struct plat_mmio {
    volatile uint32_t *gpio_set;    /* write gpio_set_val: drive the pin high (BSRR / LED register) */
    volatile uint32_t *gpio_clr;    /* write gpio_clr_val: drive the pin low */
    volatile uint32_t *gpio_out;    /* full output data register write (ODR / LED register) */
    volatile uint32_t *uart_status; /* polled status register (USART ISR / CMSDK UART STATE) */
    volatile uint32_t *uart_ctrl;   /* control register, read-modify-write of ctrl_bit */
    uint32_t gpio_set_val, gpio_clr_val, gpio_out_mask, ctrl_bit;
};
extern const struct plat_mmio plat_mmio;

#endif
