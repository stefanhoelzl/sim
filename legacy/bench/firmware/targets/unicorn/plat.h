/* Unicorn (CPU only). The runner (crates/oracle-unicorn, bin bench-unicorn) maps the U585 memory layout and backs
 * the GPIOA and USART1 windows with hook callbacks (GPIO register file with BSRR semantics; USART ISR always
 * TXE|TC, TDR to stdout). No timers, no DMA, no interrupts: S3 is N/A. */
#ifndef PLAT_H
#define PLAT_H

#include "stm32.h"

#define PLAT_NAME "unicorn"
#define PLAT_HAS_TIMERS 0
#define PLAT_HAS_DMA 0
#define PLAT_HAS_TIMDMA 0

#endif
