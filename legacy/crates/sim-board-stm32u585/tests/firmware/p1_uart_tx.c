/* Pattern P1, UART transmit poll (tools/bench/README.md "The gate's speed check"): the polled transmit loop of printk
 * back ends, HAL_UART_Transmit and REPL consoles. After plat_init, its own USART1 set-up as HAL_UART_Init does it:
 * CR1 = 0 (UE clear, so BRR is writable: USART-012-ue-protected-fields; 8N1, OVER8 = 0, FIFO off), BRR = 1389 for
 * 115 200 baud from the 160 MHz kernel clock, then TE and UE. Then forever: wait for ISR.TXE, write TDR, through a
 * fixed byte sequence. A character takes 10 bit times, 86.8 us, so 1 ms sends about 11.5 of them. */
#include "bench.h"

#define USART_TDR 0x28u
#define CR1_UE (1u << 0)
#define CR1_TE (1u << 3)
#define ISR_TXE (1u << 7)
#define BRR_115200 1389u /* 160 MHz / 115 200 Bd, OVER8 = 0 (RM0456 Rev 7 section "USART baud rate generation") */

#define U(off) REG(USART1_BASE + (off))

static const char text[] = "P1 uart tx: the quick brown fox jumps over the lazy dog\r\n";

int main(void) {
    plat_init();
    *U(USART_CR1) = 0u;
    *U(USART_BRR) = BRR_115200;
    *U(USART_CR1) = CR1_TE | CR1_UE;
    for (;;) {
        for (const char *p = text; *p; p++) {
            while (!(*U(USART_ISR) & ISR_TXE)) {
            }
            *U(USART_TDR) = (uint8_t)*p;
        }
    }
}
