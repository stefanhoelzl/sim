/* Spike: the bench peripherals on Renode's STM32L552 (bench-board.md's offsets from 0x4040_0000; the L552's own
 * peripherals use 0x4000_3000, its independent watchdog, and others below 0x4040_0000). */
#define BENCH_FIFO 0x40403000u
#define BENCH_PORT 0x40404000u
#define BENCH_HAS_SYSTICK 1
