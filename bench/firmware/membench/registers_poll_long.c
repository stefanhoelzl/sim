/* R1 `poll-long` (membench-registers): registers_poll.h's flag poll with a DELAY of 17 352 bench cycles. */
#define POLL_KERNEL(entry) registers_poll_long_##entry
#define DELAY_CYCLES 17352u /* bench cycles from START to F, 108 us: 2170 reads of the poll on sim */
#include "registers_poll.h"
