/* R1 `poll-short` (membench-registers): registers_poll.h's flag poll with a DELAY of 32. */
#define POLL_KERNEL(entry) registers_poll_short_##entry
#define DELAY_CYCLES 32u /* PCLK cycles from START to F: R1 of the mix */
#include "registers_poll.h"
