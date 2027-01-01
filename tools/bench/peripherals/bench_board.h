/* The bench board: every bench peripheral as one C model without dependencies, which QEMU's device
 * (qemu-bench-peripherals.c) and Renode's peripheral (BenchPeripherals.cs, through the library
 * libbench_peripherals.so) share (specs/architecture/bench-competitors.md, "The competitors' model"; the peripherals'
 * behavior: specs/architecture/bench-peripherals.md). It fills the bench window, BENCH_BOARD_SIZE bytes from
 * BENCH_BOARD_BASE.
 *
 * A host passes in each access's instant as the guest instructions since reset, and the board turns it into bench
 * cycles at its rate, cycles per instruction (bench_board_rate; one each without a call). Each access first fires the
 * peripherals' events up to its bench cycle, then acts. No function reads a simulator's clock.
 *
 * The board also acts between accesses: BenchDma moves the machine's memory, and ten interrupt lines rise. A host that
 * gives it a bus (bench_board_connect) calls bench_board_advance at bench_board_next's instant, and after that and each
 * access sets its interrupt inputs to bench_board_lines and its timer to the new bench_board_next.
 *
 * An offset is a word's offset from BENCH_BOARD_BASE. bench_board_read and bench_board_write return 0;
 * BENCH_BOARD_UNMAPPED for an offset that isn't a word's, lies in an empty slot, or is one of the port's registers that
 * this model leaves out; BENCH_BOARD_TIME for an instant in
 * an earlier bench cycle than the previous access's, to any slot, or the previous bench_board_advance's. Either is a
 * bus error for the host, and neither changes the state. An offset inside a slot that names no register reads 0 and
 * ignores a write.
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
 * block, a byte into a UART's receive FIFO; BenchDma's beats and their bytes, the 2D unit's pixels and their output's bytes, the channels' blocks, halves,
 * and marks; the idle events of both BenchFifos; and BenchDma's beats of the channel n alone, whose sum is
 * BENCH_BOARD_BEATS. */
#define BENCH_BOARD_WRAP(n) (n)
#define BENCH_BOARD_MATCH(n) (4 + (n))
#define BENCH_BOARD_CAPTURE(n) (8 + (n))
#define BENCH_BOARD_CODE 12
#define BENCH_BOARD_SWITCH 13
#define BENCH_BOARD_BYTE(n) (14 + (n))
#define BENCH_BOARD_BEATS 16
#define BENCH_BOARD_BEAT_BYTES 17
#define BENCH_BOARD_PIXELS 18
#define BENCH_BOARD_PIXEL_BYTES 19
#define BENCH_BOARD_BLOCKS 20
#define BENCH_BOARD_HALVES 21
#define BENCH_BOARD_MARKS 22
#define BENCH_BOARD_IDLES 23
#define BENCH_BOARD_CHANNEL_BEATS(n) (24 + (n))
#define BENCH_BOARD_KINDS 32

/* The interrupt lines: BenchDma's channel n is line n, its 2D unit line 8, the second BenchFifo's idle event line 9.
 * Line n is the interrupt BENCH_BOARD_IRQ + n on every machine. */
#define BENCH_BOARD_LINES 10
#define BENCH_BOARD_IRQ 100

struct bench_board;

/* The board at reset, from the heap; NULL when there is no memory. */
struct bench_board *bench_board_create(void);
/* B back at reset in place, its time at 0, its rate and its bus kept: a simulator's reset of the machine. */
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
/* The count of the events of KIND (BENCH_BOARD_WRAP ... BENCH_BOARD_CHANNEL_BEATS) up to the last access; 0 for another
 * KIND. */
uint64_t bench_board_events(const struct bench_board *b, int kind);

/* The machine's bus beside the window, as a master of it: SIZE bytes, 1, 2, or 4, at ADDRESS, a multiple of SIZE, from
 * or to DATA; 0, or another value where the bus refuses it. */
typedef int (*bench_board_bus)(void *host, uint32_t address, void *data, uint32_t size, int write);
/* How many of the SIZE bytes from ADDRESS on such an access would reach, asked without one. */
typedef uint32_t (*bench_board_reach)(void *host, uint32_t address, uint32_t size, int write);
/* The board's bus from now on, HOST passed to each call. Without one, every address beside the window is an error.
 * Neither function calls the board. */
void bench_board_connect(struct bench_board *b, bench_board_bus bus, bench_board_reach reach, void *host);
/* Every event up to the instant INSTANT, in instructions, without an access: 0 or BENCH_BOARD_TIME. */
int bench_board_advance(struct bench_board *b, uint64_t instant);
/* The interrupt lines' levels, bit n line n, after the last access or bench_board_advance. */
uint32_t bench_board_lines(const struct bench_board *b);
/* The instant, in instructions, of the next bench_board_advance: past the last one, and no later than the first at
 * which a low line can be high; UINT64_MAX while only an access can raise one. */
uint64_t bench_board_next(const struct bench_board *b);

#endif
