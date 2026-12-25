/* The bench peripherals of membench-registers as one C model without dependencies, which QEMU's device
 * (qemu-bench-peripherals.c) and Renode's peripheral (BenchPeripherals.cs, through the library
 * libbench_peripherals.so) share: BenchFlag, BenchCounter, BenchFifo with READY and without wires, and two BenchPorts,
 * BP_SIZE bytes from BP_BASE, slots 0 to 4 of the bench peripherals' window
 * (specs/architecture/bench-board.md, "The competitors"; the behavior: specs/architecture/bench-board.md,
 * "membench's bench peripherals").
 *
 * The model's time is in cycles of the bench clock, 160 MHz, since reset. The adapter passes in each access's cycle,
 * sp_cycle's of its instant (sig_peripherals.h); accesses at one cycle act in their order. No function reads a
 * simulator's clock, and none schedules an event: a value that depends on time is a function of the cycle.
 *
 * An offset is a word's offset from BP_BASE. bp_read and bp_write find the peripheral from the offset's 4 KB block and
 * return 0; BP_UNMAPPED for an offset that isn't a word's or lies outside the five blocks; BP_TIME for an earlier cycle
 * than the previous access's. Either is a bus error for the caller, and neither changes the state. An offset inside a
 * block that names no register reads 0 and ignores a write. */
#ifndef BENCH_PERIPHERALS_H
#define BENCH_PERIPHERALS_H

#include <stdint.h>

#define BP_BASE 0x40400000u
#define BP_SIZE 0x5000u
#define BP_UNMAPPED 1
#define BP_TIME 2

struct bp;

/* The state at reset, from the heap; NULL when there is no memory. */
struct bp *bp_create(void);
/* BP back at reset in place, its time at 0: a simulator's reset of the machine. */
void bp_reset(struct bp *bp);
/* The word at OFFSET at the bench cycle CYCLE into *VALUE: 0, or BP_UNMAPPED or BP_TIME with *VALUE untouched. */
int bp_read(struct bp *bp, uint32_t offset, uint64_t cycle, uint32_t *value);
/* VALUE written to the word at OFFSET at the bench cycle CYCLE: 0, BP_UNMAPPED, or BP_TIME. */
int bp_write(struct bp *bp, uint32_t offset, uint64_t cycle, uint32_t value);

#endif
