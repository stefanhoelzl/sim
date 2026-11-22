/* USART1 transmit and receive traffic for tests/usart_traffic.rs: the S2 accesses (GPIOA BSRR / ODR writes, USART1 ISR
 * polling, read-modify-write of CR1.RXNEIE) around characters the USART sends and, through the test machine's
 * loopback partner on its line, receives again. All four USART clock timers run: transmitter stages, receiver
 * stages, the idle frame after each character and the receiver timeout (RTOEN, RTOR = 12 bits).
 *
 * The test machine has no RCC: the core and the buses run from fixed clocks, the USART kernel clock at 16 MHz, so
 * BRR = 139 gives 115,107 Bd. Results (characters received, a checksum of every ISR value read) go to the console;
 * the received characters stay in `received` (SRAM). */
#include "bench.h"

#define USART_CR2 0x04u
#define USART_RTOR 0x14u
#define USART_ICR 0x20u
#define USART_RDR 0x24u
#define USART_TDR 0x28u

#define CR1_UE (1u << 0)
#define CR1_RE (1u << 2)
#define CR1_TE (1u << 3)
#define CR1_RXNEIE (1u << 5)
#define CR2_RTOEN (1u << 23)
#define ISR_RXNE (1u << 5)
#define ISR_TC (1u << 6)
#define ISR_TXE (1u << 7)
#define ICR_IDLECF (1u << 4)
#define ICR_RTOCF (1u << 11)

#define CHARS 24u
#define POLLS 400u /* ISR polls per character before giving up (a character takes about 25) */

#define U(off) REG(USART1_BASE + (off))

volatile uint32_t received[CHARS];

int main(void) {
    *REG(GPIOA_BASE + GPIO_MODER) = (*REG(GPIOA_BASE + GPIO_MODER) & ~(3u << 10)) | (1u << 10);
    *U(USART_BRR) = 139u;
    *U(USART_CR2) = CR2_RTOEN;
    *U(USART_RTOR) = 12u;
    *U(USART_CR1) = CR1_TE | CR1_RE | CR1_UE;
    uint32_t acc = 0, got = 0;
    for (uint32_t i = 0; i < CHARS; i++) {
        *PLAT_GPIO_SET = PLAT_GPIO_SET_VAL;
        while (!(*U(USART_ISR) & ISR_TXE)) {
        }
        *U(USART_TDR) = 0x41u + i;
        *PLAT_GPIO_CLR = PLAT_GPIO_CLR_VAL;
        for (uint32_t n = 0; n < POLLS; n++) {
            uint32_t s = *U(USART_ISR);
            acc = (acc + s) ^ (acc << 3);
            *PLAT_GPIO_OUT = n & PLAT_GPIO_OUT_MASK;
            if (s & ISR_RXNE) {
                received[got++] = *U(USART_RDR);
                break;
            }
            *U(USART_CR1) |= CR1_RXNEIE;
            *U(USART_CR1) &= ~CR1_RXNEIE;
        }
        *U(USART_ICR) = ICR_IDLECF | ICR_RTOCF;
    }
    while (!(*U(USART_ISR) & ISR_TC)) {
    }
    bench_printf("usart-traffic chars=%u received=%u acc=0x%08x\n", (unsigned)CHARS, (unsigned)got, (unsigned)acc);
    return got == CHARS ? 0 : 1;
}
