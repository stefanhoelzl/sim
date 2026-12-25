/* The bench blocks of sigbench as one C model without dependencies, which QEMU's device (qemu-bench-peripherals.c) and
 * Renode's peripheral (BenchPeripherals.cs, through the library libbench_peripherals.so) share: four timers, a
 * converter, and a clock block, SP_SIZE bytes from SP_BASE, slots 5 to 10 of the bench peripherals' window
 * (specs/architecture/bench-board.md, "`sigbench`'s bench blocks").
 *
 * The model's time is in cycles of the bench clock, 160 MHz, since reset. The adapter passes in each access's instant
 * as the guest instructions since reset, and the model turns it into bench cycles at its rate, cycles per instruction
 * (sp_rate; one cycle each without a call). Each access first brings the model up to its instant, then acts; the model
 * computes every counter, flag, capture, and code from the bench cycle and its own state. No function reads a
 * simulator's clock, and none schedules an event.
 *
 * An offset is a word's offset from SP_BASE. sp_read and sp_write return 0; SP_UNMAPPED for an offset that isn't a
 * word's or lies outside the six blocks; SP_TIME for an instant in an earlier bench cycle than the previous access's.
 * Either is a bus error for the caller, and neither changes the state. An offset inside a block that names no register
 * reads 0 and ignores a write. */
#ifndef SIG_PERIPHERALS_H
#define SIG_PERIPHERALS_H

#include <stdint.h>

#define SP_BASE 0x40405000u
#define SP_SIZE 0x6000u
#define SP_UNMAPPED 1
#define SP_TIME 2
#define SP_RATE 3

/* The kinds of event sp_events counts (specs/architecture/bench-board.md, "Events"): a timer's update (not a forced
 * one), a match, a capture into a timer's FIFO, a code into the converter's ring, a switch of the clock block. */
#define SP_WRAP(n) (n)
#define SP_MATCH(n) (4 + (n))
#define SP_CAPTURE(n) (8 + (n))
#define SP_CODE 12
#define SP_SWITCH 13
#define SP_KINDS 14

struct sp;

/* The state at reset, from the heap; NULL when there is no memory. */
struct sp *sp_create(void);
/* SP back at reset in place, its time at 0, its rate kept: a simulator's reset of the machine. */
void sp_reset(struct sp *sp);
/* The rate from the next access on: CYCLES bench cycles per INSTRUCTIONS instructions, so that the instant n is the
 * bench cycle floor(n x CYCLES / INSTRUCTIONS), held at the largest 64-bit value. 0, or SP_RATE where either is 0, the
 * rate then unchanged. */
int sp_rate(struct sp *sp, uint64_t cycles, uint64_t instructions);
/* The bench cycle of the instant INSTANT, in instructions, at the rate: what an adapter passes to membench's model
 * (bench_peripherals.h). */
uint64_t sp_cycle(const struct sp *sp, uint64_t instant);
/* The word at OFFSET at the instant INSTANT, in instructions, into *VALUE: 0, or SP_UNMAPPED or SP_TIME with *VALUE
 * untouched. */
int sp_read(struct sp *sp, uint32_t offset, uint64_t instant, uint32_t *value);
/* VALUE written to the word at OFFSET at the instant INSTANT: 0, SP_UNMAPPED, or SP_TIME. */
int sp_write(struct sp *sp, uint32_t offset, uint64_t instant, uint32_t value);
/* The count of the events of KIND (SP_WRAP ... SP_SWITCH) up to the last access; 0 for another KIND. */
uint64_t sp_events(const struct sp *sp, int kind);

#endif
