/* R5 `writes` (membench-registers): facts E, the write stream.
 *
 * The table's items and their code:
 * - an 8-bit bus by set and clear writes: `bus_write` drives pins 0-7 of the first `BenchPort` with one `SETCLR` write
 *   that sets the byte's ones and clears its zeros (GPIO BSRR's form), at a constant address;
 * - data, strobe low, strobe high: then one `SETCLR` write clears the strobe, pin 8, and one sets it (an 8080-style
 *   display's write strobe);
 * - writes without reads: the loop reads no register; the call reads `OUT` once at its end.
 * A call writes the `BYTES` bytes of a RAM frame, set up by init. The checksum folds in every byte written and the
 * pins the call left. */
#include "membench.h"
#include "membench_common.h"
#include "bench_regs.h"

#define BYTES 128u
#define WR (1u << 8) /* the strobe pin */

static uint8_t frame[BYTES];
static uint32_t pins_left; /* OUT at the end of the last call */

static inline void bus_write(uint32_t b) {
    BPORT0->SETCLR = b | ((~b & 0xFFu) << 16); /* data */
    BPORT0->SETCLR = WR << 16;                 /* strobe low */
    BPORT0->SETCLR = WR;                       /* strobe high */
}

void registers_writes_init(void) {
    uint32_t s = 0x5E7u;
    for (uint32_t i = 0; i < BYTES; i++) frame[i] = (uint8_t)mb_rand(&s);
    BPORT0->OUT = WR; /* the strobe idles high */
}

uint32_t registers_writes_call(void) {
    uint32_t h = MB_SEED;
    for (uint32_t i = 0; i < BYTES; i++) {
        uint32_t b = frame[i];
        bus_write(b);
        h = mb_mix(h, b);
    }
    pins_left = BPORT0->OUT;
    return mb_mix(h, pins_left);
}

int registers_writes_verify(void) { return pins_left == (WR | frame[BYTES - 1u]) && BPORT0->OUT == pins_left; }
