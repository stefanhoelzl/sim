/* R1 `poll-long` (membench-registers): registers_poll.h's flag poll with a DELAY of 2170. */
#define POLL_KERNEL(entry) registers_poll_long_##entry
#define DELAY_CYCLES 2170u /* PCLK cycles from START to F: about one UART byte at 115 200 baud and 25 MHz */
#include "registers_poll.h"
