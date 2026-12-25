/* membench-registers, version 2, whose waits are on the guest's time (specs/architecture/benchmarks.md, "membench"):
 * R1 to R6 in a fixed sequence, each with its repeat count (membench_mix.h). The proportions count events, not
 * accesses: a poll loop counts once, whatever its reads. count = the proportion x 250 000 events / the kernel's
 * events per call, measured on QEMU, rounded
 * (specs/planned/memory-access/bench-peripherals-competitors-report.md at 53b89502d). The counts freeze once the human
 * has set the proportions on run 1; a change of a count or of a kernel then makes version 3. */
#include "membench_mix.h"

#define SEQUENCE(X)                                                                                                    \
    X(registers_poll_short, 1223) /* 32.3 % of 66 events per call */                                                   \
    X(registers_timebase, 168)   /* 4.9 % of 73 */                                                                     \
    X(registers_status, 315)     /* 28.2 % of 224 */                                                                   \
    X(registers_items, 71)       /* 14.5 % of 513 */                                                                   \
    X(registers_writes, 51)      /* 7.8 % of 385 */                                                                    \
    X(registers_config, 166)     /* 12.2 % of 184 */

MEMBENCH_MIX_MAIN(SEQUENCE)
