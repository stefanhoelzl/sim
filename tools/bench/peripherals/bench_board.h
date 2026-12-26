/* The bench board: every bench peripheral as one C model without dependencies, which QEMU's device
 * (qemu-bench-peripherals.c) and Renode's peripheral (BenchPeripherals.cs, through the library
 * libbench_peripherals.so) share (specs/architecture/bench-board.md, "The competitors' model"; the peripherals'
 * behavior: specs/architecture/bench-peripherals.md). It fills the bench window, BENCH_BOARD_SIZE bytes from
 * BENCH_BOARD_BASE.
 *
 * A host passes in each access's instant as the guest instructions since reset, and the board turns it into bench
 * cycles at its rate, cycles per instruction (bench_board_rate; one each without a call). Each access first fires the
 * peripherals' events up to its bench cycle, then acts. No function reads a simulator's clock.
 *
 * An offset is a word's offset from BENCH_BOARD_BASE. bench_board_read and bench_board_write return 0;
 * BENCH_BOARD_UNMAPPED for an offset that isn't a word's or lies in an empty slot; BENCH_BOARD_TIME for an instant in
 * an earlier bench cycle than the previous access's, to any slot. Either is a bus error for the host, and neither
 * changes the state. An offset inside a slot that names no register reads 0 and ignores a write.
 *
 * Every external name begins bench_board_, since the model links into QEMU. */
#ifndef BENCH_BOARD_H
#define BENCH_BOARD_H

#include <stdint.h>

#define BENCH_BOARD_BASE 0x40400000u
#define BENCH_BOARD_SIZE 0x20000u /* 32 slots of 4 KB */

#define BENCH_BOARD_UNMAPPED 1
#define BENCH_BOARD_TIME 2
#define BENCH_BOARD_RATE 3

/* The kinds of event that bench_board_events counts (specs/architecture/bench-board.md, "Events"): a timer's update
 * (not a forced one), a match, a capture into a timer's FIFO, a code into the converter's ring, a switch of the clock
 * block. */
#define BENCH_BOARD_WRAP(n) (n)
#define BENCH_BOARD_MATCH(n) (4 + (n))
#define BENCH_BOARD_CAPTURE(n) (8 + (n))
#define BENCH_BOARD_CODE 12
#define BENCH_BOARD_SWITCH 13
#define BENCH_BOARD_KINDS 14

struct bench_board;

/* The board at reset, from the heap; NULL when there is no memory. */
struct bench_board *bench_board_create(void);
/* B back at reset in place, its time at 0, its rate kept: a simulator's reset of the machine. */
void bench_board_reset(struct bench_board *b);
/* The rate from the next access on: CYCLES bench cycles per INSTRUCTIONS instructions, so that the instant n is the
 * bench cycle floor(n x CYCLES / INSTRUCTIONS), held at the largest 64-bit value. 0, or BENCH_BOARD_RATE where either
 * is 0, the rate then unchanged. */
int bench_board_rate(struct bench_board *b, uint64_t cycles, uint64_t instructions);
/* The word at OFFSET at the instant INSTANT, in instructions, into *VALUE: 0, or BENCH_BOARD_UNMAPPED or
 * BENCH_BOARD_TIME with *VALUE untouched. */
int bench_board_read(struct bench_board *b, uint32_t offset, uint64_t instant, uint32_t *value);
/* VALUE written to the word at OFFSET at the instant INSTANT: 0, BENCH_BOARD_UNMAPPED, or BENCH_BOARD_TIME. */
int bench_board_write(struct bench_board *b, uint32_t offset, uint64_t instant, uint32_t value);
/* The count of the events of KIND (BENCH_BOARD_WRAP ... BENCH_BOARD_SWITCH) up to the last access; 0 for another
 * KIND. */
uint64_t bench_board_events(const struct bench_board *b, int kind);

#endif
