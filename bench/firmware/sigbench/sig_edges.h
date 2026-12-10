/* The key matrix's edge list (specs/planned/connections/sigbench-competitors.md, "The matrix"), once: K5 `chain.c`
 * replays it for the keys it must see, and the bench models' C model (tools/bench/peripherals/sig_peripherals.c)
 * applies it at its scans, so the two can't drift. Sorted by scan: the key of ROW and COL goes down or up at the scan
 * SCAN, from 1. Its first entries are row 1, column 3 down at scan 2 and up at scan 4. */
#ifndef SIG_EDGES_H
#define SIG_EDGES_H

#include <stdint.h>

struct sig_edge {
    uint8_t scan, row, col, down;
};

#define SIG_EDGE_COUNT 12u
static const struct sig_edge sig_edges[SIG_EDGE_COUNT] = {
    {2, 1, 3, 1}, {4, 1, 3, 0}, {5, 0, 5, 1}, {6, 1, 1, 1}, {6, 1, 4, 1}, {6, 2, 0, 1},
    {7, 3, 4, 1}, {8, 0, 5, 0}, {8, 1, 1, 0}, {8, 1, 4, 0}, {8, 2, 0, 0}, {8, 3, 4, 0},
};

#endif
