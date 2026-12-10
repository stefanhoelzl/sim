/* The bench blocks of sigbench as one C model without dependencies, which QEMU's device (qemu-bench-peripherals.c) and
 * Renode's peripheral (BenchPeripherals.cs, through the library libbench_peripherals.so) share: four timers, two
 * UARTs wired to each other, a converter, a key matrix, and a clock block, in one window of SP_SIZE bytes at SP_BASE
 * (specs/planned/connections/sigbench-competitors.md; the behavior: its "Behavior the models share").
 *
 * The model's time is the instant of each access, which the adapter passes in: bench-clock cycles since reset, the
 * bench clock 160 MHz. Each access first brings the model up to its instant, then acts; the model computes every
 * counter, flag, capture, and received byte from the instant and its own state. No function reads a simulator's clock,
 * and none schedules an event.
 *
 * An offset is a word's offset from SP_BASE. sp_read and sp_write return 0; SP_UNMAPPED for an offset that isn't a
 * word's or lies outside the nine blocks; SP_TIME for an instant before the previous access's. Either is a bus error
 * for the caller, and neither changes the state. An offset inside a block that names no register reads 0 and ignores
 * a write. */
#ifndef SIG_PERIPHERALS_H
#define SIG_PERIPHERALS_H

#include <stdint.h>

#define SP_BASE 0x40410000u
#define SP_SIZE 0x9000u
#define SP_UNMAPPED 1
#define SP_TIME 2

/* The kinds of event sp_events counts (sigbench-competitors.md, "Events"): a timer's update (not a forced one), a
 * match, a capture into a timer's FIFO, a frame a UART received (N the receiving UART), a code into the converter's
 * ring, a switch of the clock block. */
#define SP_WRAP(n) (n)
#define SP_MATCH(n) (4 + (n))
#define SP_CAPTURE(n) (8 + (n))
#define SP_BYTE(n) (12 + (n))
#define SP_CODE 14
#define SP_SWITCH 15
#define SP_KINDS 16

struct sp;

/* The state at reset, from the heap; NULL when there is no memory. */
struct sp *sp_create(void);
/* SP back at reset in place, its time at 0: a simulator's reset of the machine. */
void sp_reset(struct sp *sp);
/* The word at OFFSET at the instant INSTANT into *VALUE: 0, SP_UNMAPPED, or SP_TIME with *VALUE untouched. */
int sp_read(struct sp *sp, uint32_t offset, uint64_t instant, uint32_t *value);
/* VALUE written to the word at OFFSET at the instant INSTANT: 0, SP_UNMAPPED, or SP_TIME. */
int sp_write(struct sp *sp, uint32_t offset, uint64_t instant, uint32_t value);
/* The count of the events of KIND (SP_WRAP ... SP_SWITCH) up to the last access; 0 for another KIND. */
uint64_t sp_events(const struct sp *sp, int kind);

#endif
