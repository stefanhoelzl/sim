/* Spike: the bench peripherals on Unicorn at bench-board.md's own addresses (Unicorn maps nothing there). Unicorn has
 * no SysTick: the runner maps only the flash, the SRAM, and the callbacks. */
#define BENCH_FIFO 0x40003000u
#define BENCH_PORT 0x40004000u
#define BENCH_HAS_SYSTICK 0
