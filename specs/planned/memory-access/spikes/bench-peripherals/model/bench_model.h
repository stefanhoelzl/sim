/* Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never built by ./x: the BenchFifo with
 * its READY bit and one BenchPort of specs/planned/memory-access/bench-board.md, as plain C without dependencies, so
 * that the QEMU device (qemu/bench-spike.c) and the Unicorn runner (unicorn/run.c) share one model. All registers
 * are 32-bit words; an access is taken at its word (offset & ~3).
 *
 * The model counts every access per block, word, and direction. A write to FIFO + BM_REPORT (spike only, not a
 * register of the bench board) prints the counts that are not zero, one line each, "count BLOCK OFFSET r|w N", and
 * is not counted itself. */
#ifndef BENCH_MODEL_H
#define BENCH_MODEL_H

#include <stdint.h>
#include <stdio.h>

enum { BM_FIFO, BM_PORT, BM_BLOCKS };
#define BM_BLOCK_SIZE 0x1000u
#define BM_REPORT 0xFFCu
#define BM_FIFO_READY (1u << 4)

struct bench_model {
    uint32_t fifo_ctrl, fifo_period, fifo_next; /* fifo_next: the next item of the counting sequence */
    uint32_t port_out, port_cfg[6];
    uint64_t count[BM_BLOCKS][BM_BLOCK_SIZE / 4][2]; /* [block][word][0 read, 1 write] */
};

static inline void bm_report(const struct bench_model *m, FILE *f) {
    static const char *const names[BM_BLOCKS] = {"fifo", "port"};
    for (int b = 0; b < BM_BLOCKS; b++)
        for (unsigned w = 0; w < BM_BLOCK_SIZE / 4; w++)
            for (int d = 0; d < 2; d++)
                if (m->count[b][w][d])
                    fprintf(f, "count %s 0x%02x %c %llu\n", names[b], w * 4, d ? 'w' : 'r',
                            (unsigned long long)m->count[b][w][d]);
    fflush(f);
}

static inline uint32_t bm_read(struct bench_model *m, int block, uint32_t offset) {
    offset &= BM_BLOCK_SIZE - 4;
    m->count[block][offset / 4][0]++;
    if (block == BM_FIFO) {
        switch (offset) {
        case 0x00: return m->fifo_ctrl;
        case 0x04: return m->fifo_period;
        case 0x08: return m->fifo_ctrl & BM_FIFO_READY ? m->fifo_next++ : 0; /* no source in the spike: empty */
        case 0x0C: return m->fifo_ctrl & BM_FIFO_READY ? 1u : 0u;            /* NE */
        default: return 0;
        }
    }
    if (offset == 0x00) return m->port_out;
    if (offset >= 0x08 && offset <= 0x1C) return m->port_cfg[(offset - 0x08) / 4];
    return 0; /* SETCLR reads 0 */
}

static inline void bm_write(struct bench_model *m, int block, uint32_t offset, uint32_t value, FILE *report) {
    offset &= BM_BLOCK_SIZE - 4;
    if (block == BM_FIFO && offset == BM_REPORT) {
        bm_report(m, report);
        return;
    }
    m->count[block][offset / 4][1]++;
    if (block == BM_FIFO) {
        if (offset == 0x00) m->fifo_ctrl = value & 0x1Fu;
        else if (offset == 0x04) m->fifo_period = value;
        return; /* TX: no wire in the spike */
    }
    if (offset == 0x00) m->port_out = value & 0xFFFFu;
    else if (offset == 0x04) m->port_out = (m->port_out | (value & 0xFFFFu)) & ~(value >> 16);
    else if (offset >= 0x08 && offset <= 0x1C) m->port_cfg[(offset - 0x08) / 4] = value;
}

#endif
