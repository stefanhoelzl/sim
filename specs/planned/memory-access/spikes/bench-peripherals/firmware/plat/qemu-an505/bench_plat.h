/* Spike: the bench peripherals on QEMU's mps2-an505 (bench-board.md's offsets from 0x4040_0000; the SSE-200 and the
 * FPGA have their own peripherals from 0x4000_0000, none at 0x4040_0000). */
#define BENCH_FIFO 0x40403000u
#define BENCH_PORT 0x40404000u
#define BENCH_HAS_SYSTICK 1
