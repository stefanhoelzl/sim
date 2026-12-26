/* BenchFlag (specs/architecture/bench-peripherals.md, "BenchFlag"). It has no event: STATUS is a function of the
 * access's cycle. */
#include "bench_board_internal.h"

#define FLAG_BITS 0xFF01u /* F and the eight AUX flags */
#define DELAY_BITS 0x01FFFFFFu

static void flag_reset(void *self) { *(struct flag *)self = (struct flag){0}; }

/* The nine flags set once t reaches the moment START armed. */
static void flag_settle(struct flag *f, uint64_t t) {
    if (f->armed && t >= f->set_at) {
        f->status |= FLAG_BITS;
        f->armed = 0;
    }
}

static uint32_t flag_read(struct bench_board *b, void *self, uint32_t reg, uint64_t t) {
    struct flag *f = self;
    (void)b;
    switch (reg) {
    case 0x00: return f->ctrl;
    case 0x08: return f->delay;
    case 0x0C: flag_settle(f, t); return f->status;
    case 0x10: return f->data;
    default: return 0; /* START reads 0 */
    }
}

static void flag_write(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t) {
    struct flag *f = self;
    (void)b;
    switch (reg) {
    case 0x00: f->ctrl = value & 1u; break;
    case 0x04: /* START: F and AUX clear, and set at t + DELAY, the DELAY of now, at once for DELAY 0; a START while
                * pending moves it */
        f->status = 0;
        f->armed = 1;
        f->set_at = t + f->delay;
        break;
    case 0x08: f->delay = value & DELAY_BITS; break;
    case 0x0C: /* W1C of the bits set; a pending bit stays pending */
        flag_settle(f, t);
        f->status &= ~value;
        break;
    case 0x10: f->data = value; break;
    default: break;
    }
}

const struct peripheral bench_board_flag = {.reset = flag_reset, .read = flag_read, .write = flag_write};
