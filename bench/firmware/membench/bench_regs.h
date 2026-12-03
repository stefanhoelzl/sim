/* The bench peripherals that membench-registers' kernels touch (specs/planned/memory-access/bench-board.md, "In the
 * memory-access milestone"; their shared behavior: bench-board.md, "The behavior the models share"):
 * BenchFlag, BenchCounter, BenchFifo with READY and without wires, and the two BenchPort instances.
 *
 * The only address a kernel depends on is BENCH_PERIPHERALS, the base of the bench peripherals' window, the same
 * constant on every platform; every peripheral sits at bench-board.md's offset from it. So a kernel is the same
 * instructions on every platform.
 *
 * Their clock, PCLK, is their own count of accesses: one cycle per access to any of the five, whatever the
 * simulator's time.
 *
 * Every register is a 32-bit word, reached through a volatile uint32_t field of its peripheral's struct, so each access
 * in the source is one LDR or STR of a word; a kernel makes no narrower access to a register. */
#ifndef BENCH_REGS_H
#define BENCH_REGS_H

#include <stdint.h>

#define BENCH_PERIPHERALS 0x40400000u

/* BenchFlag (+0x1000): START clears F and AUX and sets all nine DELAY PCLK cycles later; STATUS is W1C. */
struct bench_flag_regs {
    volatile uint32_t CTRL;
    volatile uint32_t START;
    volatile uint32_t DELAY;
    volatile uint32_t STATUS;
    volatile uint32_t DATA;
};
#define FLAG_F (1u << 0)
#define FLAG_AUX_SHIFT 8u
#define FLAG_AUX (0xFFu << FLAG_AUX_SHIFT)

/* BenchCounter (+0x2000): while EN, VALUE counts down from RELOAD to 0 and reloads; STATUS.WRAP sets at a reload and
 * the read that returns it clears it; UP counts PCLK cycles since reset, modulo 2^32. */
struct bench_counter_regs {
    volatile uint32_t CTRL;
    volatile uint32_t RELOAD;
    volatile uint32_t VALUE;
    volatile uint32_t STATUS;
    volatile uint32_t UP;
};
#define COUNTER_EN (1u << 0)
#define COUNTER_WRAP (1u << 0)

/* BenchFifo (+0x3000): while CTRL.READY, each RX read pops the next item of a counting sequence and STATUS reads NE
 * with level 1; TX is ignored (no wire). */
struct bench_fifo_regs {
    volatile uint32_t CTRL;
    volatile uint32_t PERIOD;
    volatile uint32_t RX;
    volatile uint32_t STATUS;
    volatile uint32_t TX;
};
#define FIFO_READY (1u << 4)
#define FIFO_NE (1u << 0)
#define FIFO_OVR (1u << 1)
#define FIFO_FLAGS (FIFO_NE | FIFO_OVR) /* STATUS without the level */

/* BenchPort (+0x4000, the second +0xD000): OUT the 16 output pins; SETCLR sets pins with bits 0-15, then clears them
 * with bits 16-31, and reads 0; CFG0 to CFG5 plain storage. */
struct bench_port_regs {
    volatile uint32_t OUT;
    volatile uint32_t SETCLR;
    volatile uint32_t CFG[6];
};

#define BFLAG ((struct bench_flag_regs *)(BENCH_PERIPHERALS + 0x1000u))
#define BCOUNTER ((struct bench_counter_regs *)(BENCH_PERIPHERALS + 0x2000u))
#define BFIFO ((struct bench_fifo_regs *)(BENCH_PERIPHERALS + 0x3000u))
#define BPORT0 ((struct bench_port_regs *)(BENCH_PERIPHERALS + 0x4000u))
#define BPORT1 ((struct bench_port_regs *)(BENCH_PERIPHERALS + 0xD000u))

#endif
