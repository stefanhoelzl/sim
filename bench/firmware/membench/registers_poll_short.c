/* R1 `poll-short` (membench-registers): registers_poll.h's flag poll with a DELAY of 248 bench cycles. */
#define POLL_KERNEL(entry) registers_poll_short_##entry
#define DELAY_CYCLES 248u /* bench cycles from START to F, 32 reads of the poll on sim: R1 of the mix */
#include "registers_poll.h"
