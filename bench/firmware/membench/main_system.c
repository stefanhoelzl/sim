/* membench-system, version 1 (specs/planned/memory-access/membench-data.md, "The mixes"): S1 to S8 in a fixed
 * sequence, each with its repeat count (membench_mix.h). The counts are frozen: count = the report's proportion x 3 M
 * accesses / the kernel's accesses per call, measured on QEMU, rounded; one sequence is about 3.0 M accesses
 * (specs/planned/memory-access/membench-data-report.md). A change of a count or of a kernel makes version 2. */
#include "membench_mix.h"

#define SEQUENCE(X)                                                                                                    \
    X(system_queue, 15)        /* 6.7 % of 13 078 per call */                                                          \
    X(system_stream, 38)       /* 17.2 % of 13 605 */                                                                  \
    X(system_lists, 17)        /* 6.6 % of 11 987 */                                                                   \
    X(system_alloc, 17)        /* 5.3 % of 9 315 */                                                                    \
    X(system_packets, 27)      /* 13.2 % of 14 716 */                                                                  \
    X(system_calls, 71)        /* 34.3 % of 14 508 */                                                                  \
    X(system_copies, 46)       /* 13.0 % of 8 411 */                                                                   \
    X(system_interpreter, 9)   /* 3.8 % of 12 888 */

MEMBENCH_MIX_MAIN(SEQUENCE)
