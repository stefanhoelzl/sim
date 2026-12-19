/* The bench peripherals of membench-registers as one C model without dependencies, which QEMU's device
 * (qemu-bench-peripherals.c), Renode's peripheral (BenchPeripherals.cs, through the library libbench_peripherals.so),
 * and the Unicorn runner (../unicorn/run.c) share: BenchFlag, BenchCounter, BenchFifo with READY and without wires,
 * and two BenchPorts in one window of BP_SIZE bytes at BP_BASE
 * (specs/architecture/bench-board.md, "The competitors"; the behavior: specs/architecture/bench-board.md,
 * "membench's bench peripherals").
 *
 * One state holds the five peripherals and their clock, the count of the accesses to them: each word access happens at
 * the count of the accesses before it since reset, then the count rises by one. No function reads a simulator's
 * clock, and none schedules an event.
 *
 * An offset is a word's offset from BP_BASE. bp_read and bp_write find the peripheral from the offset's 4 KB block and
 * return 0; an offset that isn't a word's or lies outside the five blocks returns BP_UNMAPPED, a bus error for the
 * caller, and doesn't count as an access. An offset inside a block that names no register reads 0, ignores a write,
 * and counts. */
#ifndef BENCH_PERIPHERALS_H
#define BENCH_PERIPHERALS_H

#include <stdint.h>

#define BP_BASE 0x40400000u
#define BP_SIZE 0xE000u
#define BP_UNMAPPED 1

struct bp;

/* The state at reset, from the heap; NULL when there is no memory. */
struct bp *bp_create(void);
/* The test seam: the state at reset with the count at COUNT. bp_create calls it with 0. */
struct bp *bp_create_at(uint64_t count);
/* BP back at reset, the count 0, in place: a simulator's reset of the machine. */
void bp_reset(struct bp *bp);
/* The word at OFFSET into *VALUE: 0, or BP_UNMAPPED with *VALUE untouched. */
int bp_read(struct bp *bp, uint32_t offset, uint32_t *value);
/* VALUE written to the word at OFFSET: 0, or BP_UNMAPPED. */
int bp_write(struct bp *bp, uint32_t offset, uint32_t value);

#endif
