/* The bench blocks that sigbench's kernels touch (specs/planned/connections/sigbench-competitors.md, "Behavior the
 * models share"): four timers, two UARTs wired to each other, a converter, a key matrix, and a clock block, in a
 * window of nine 4 KB blocks.
 *
 * The only address a kernel depends on is SIG_PERIPHERALS, the base of the window, the same constant on every
 * platform; every block sits at its offset from it. So a kernel is the same instructions on every platform.
 *
 * Their clock is the bench clock, 160 MHz: an instant is its cycles since reset. Every other clock is an exact ratio of
 * it, anchored at reset: 32.768 kHz, 48 MHz, 120 MHz, and the clock block's bus clock.
 *
 * Every register is a 32-bit word, reached through a volatile uint32_t field of its block's struct, so each access in
 * the source is one LDR or STR of a word; a kernel makes no narrower access to a register. */
#ifndef SIG_REGS_H
#define SIG_REGS_H

#include <stddef.h>
#include <stdint.h>

#define SIG_PERIPHERALS 0x40410000u

/* The bench clock's rate, in cycles per second: the unit of every instant. */
#define SIG_BENCH_HZ 160000000u

/* TIM0 to TIM3 (+0x0000 to +0x3000). The count rises by one every PSC + 1 ticks of the source from the start; at
 * ARR + 1 an update: CNT back to 0, UIF set. An ARR write while EN is set takes effect at the next update, while clear
 * at once; EGR bit 0 forces an update now without UIF. A match is CNT reaching CCR at a tick: CCIF set; a CCR write at
 * or below CNT matches after the next update; a CCR write sets CMPOK at the third tick of the source after it. SR reads
 * and clears UIF, CCIF, CMPOK, and OVR. CAPT pops the oldest of a 32-entry capture FIFO, CAPN is its count. BURST
 * n > 0 loads CCR from TABLE[i] at the start and at each update, then stops after n updates until the next start. The
 * output is high from each period's start to its match, low after and while stopped. TIM0's update starts TIM1 (with
 * TRGEN) and the converter (in MODE 1); TIM1's output is TIM2's input; TIM3's update is the clock block's switch
 * instant and the matrix's scan. */
struct sig_tim_regs {
    volatile uint32_t CTRL;
    volatile uint32_t PSC;
    volatile uint32_t ARR;   /* reset 0xFFFF_FFFF */
    volatile uint32_t CNT;   /* read-only */
    volatile uint32_t SR;
    volatile uint32_t EGR;
    volatile uint32_t CCR;
    volatile uint32_t CAPT;
    volatile uint32_t CAPN;
    volatile uint32_t BURST;
    uint32_t reserved[6];
    volatile uint32_t TABLE[16];
};
#define TIM_CTRL_EN (1u << 0)
#define TIM_CTRL_CKSEL_BENCH (0u << 1) /* the 160 MHz bench clock */
#define TIM_CTRL_CKSEL_32K (1u << 1)   /* 32.768 kHz */
#define TIM_CTRL_CKSEL_48M (2u << 1)   /* 48 MHz */
#define TIM_CTRL_CKSEL_BUS (3u << 1)   /* the clock block's bus clock */
#define TIM_CTRL_TRGEN (1u << 3)       /* start at the previous timer's update instead of at EN */
#define TIM_CTRL_CAPSEL_MATCH (1u << 4) /* capture CNT at each match */
#define TIM_CTRL_CAPSEL_EDGE (2u << 4)  /* capture CNT at each edge of the previous timer's output */
#define TIM_SR_UIF (1u << 0)
#define TIM_SR_CCIF (1u << 1)
#define TIM_SR_CMPOK (1u << 2)
#define TIM_SR_OVR (1u << 8)
#define TIM_EGR_UG (1u << 0)
#define TIM_CAPT_DEPTH 32u
#define TIM_TABLE_SIZE 16u

/* UART0 (+0x4000) and UART1 (+0x5000): UART0's transmit line is UART1's receive line, and the other way round. A
 * frame is a start bit, 8 data bits LSB first, the even parity bit with PCE, and a stop bit, each BRR cycles (below 16
 * acts as 16). TDR pushes into a 16-entry transmit FIFO; RDR pops the 16-entry receive FIFO (0 when empty), each word
 * the byte with FE and PE. SR reads and clears IDLE and OVR; TXE and TC are states. */
struct sig_uart_regs {
    volatile uint32_t CR;
    volatile uint32_t BRR;
    volatile uint32_t TDR;
    volatile uint32_t RDR;
    volatile uint32_t SR; /* reset 0x3 */
    volatile uint32_t RXCNT;
    volatile uint32_t TXCNT;
};
#define UART_CR_EN (1u << 0)
#define UART_CR_PCE (1u << 1) /* even parity */
#define UART_SR_TXE (1u << 0)  /* the transmit FIFO not full */
#define UART_SR_TC (1u << 1)   /* the transmit FIFO empty and the transmitter idle */
#define UART_SR_IDLE (1u << 2) /* the line high for one frame of the receiver after a frame was received */
#define UART_SR_OVR (1u << 8)
#define UART_RDR_DATA 0xFFu
#define UART_RDR_FE (1u << 8)
#define UART_RDR_PE (1u << 9)
#define UART_FIFO_DEPTH 16u

/* ADC (+0x6000): a conversion samples the input at its start and pushes its code into a 32-entry ring 3 721 cycles
 * later; DR pops (0 when empty), COUNT is the ring's count. The input is a 64-entry table in uV, 50 000 x j up to j 31
 * and 50 000 x (64 - j) after, one entry per 160 000 cycles and linear between, from TIM0's start in MODE 1 and from
 * the EN write otherwise; with LEVEL it is LVL. A code is floor(uV x 4 096 / 3 300 000), at most 4 095. SR reads and
 * clears its flags. */
struct sig_adc_regs {
    volatile uint32_t CTRL;
    volatile uint32_t START;
    volatile uint32_t DR;
    volatile uint32_t COUNT;
    volatile uint32_t SR;
    volatile uint32_t LVL; /* uV */
};
#define ADC_CTRL_EN (1u << 0)
#define ADC_CTRL_MODE_START (0u << 1)   /* a START write */
#define ADC_CTRL_MODE_TRIGGER (1u << 1) /* TIM0's update */
#define ADC_CTRL_MODE_CONT (2u << 1)    /* back to back */
#define ADC_CTRL_LEVEL (1u << 3)        /* the input held at LVL */
#define ADC_SR_EOC (1u << 0)
#define ADC_SR_HALF (1u << 1) /* the count reached 16 */
#define ADC_SR_FULL (1u << 2) /* the count reached 32 */
#define ADC_SR_OVR (1u << 8)
#define ADC_RING_DEPTH 32u
#define ADC_CONVERSION_CYCLES 3721u

/* MX (+0x7000), 4 rows by 6 columns: at each TIM3 update after EN, the scan n (SCANS), the matrix applies every entry
 * of its edge list with a scan index up to n and latches the keys down; COL reads the latched columns of ROW's keys. */
struct sig_mx_regs {
    volatile uint32_t CTRL;
    volatile uint32_t ROW;
    volatile uint32_t COL;
    volatile uint32_t SCANS;
};
#define MX_CTRL_EN (1u << 0)
#define MX_ROWS 4u
#define MX_COLS 6u

/* CLK (+0x8000): the bus clock is every (DIV + 1)-th tick of the source, counted from reset. A SRC or DIV write takes
 * effect at TIM3's next update, the switch, which sets SWF. ENR bit n gates TIMn's register interface: clear, its
 * registers read 0 and ignore writes, and it keeps counting. A write to EVENTS, which only a debug build makes after
 * its window, prints the model's event counts in a debug build of the model. */
struct sig_clk_regs {
    volatile uint32_t SRC;
    volatile uint32_t DIV;
    volatile uint32_t SR;
    volatile uint32_t ENR; /* reset 0xF */
    uint32_t reserved[1019];
    volatile uint32_t EVENTS; /* +0xFFC */
};
#define CLK_SRC_48M 0u
#define CLK_SRC_120M 1u
#define CLK_SR_SWF (1u << 0)
#define CLK_SR_SRC (1u << 1) /* the source in use: 1 the 120 MHz */
#define CLK_SR_OVR (1u << 8)
#define CLK_ENR_ALL 0xFu

#define SIG_TIM(n) ((struct sig_tim_regs *)(SIG_PERIPHERALS + 0x1000u * (n)))
#define TIM0 SIG_TIM(0u)
#define TIM1 SIG_TIM(1u)
#define TIM2 SIG_TIM(2u)
#define TIM3 SIG_TIM(3u)
#define UART0 ((struct sig_uart_regs *)(SIG_PERIPHERALS + 0x4000u))
#define UART1 ((struct sig_uart_regs *)(SIG_PERIPHERALS + 0x5000u))
#define ADC ((struct sig_adc_regs *)(SIG_PERIPHERALS + 0x6000u))
#define MX ((struct sig_mx_regs *)(SIG_PERIPHERALS + 0x7000u))
#define CLK ((struct sig_clk_regs *)(SIG_PERIPHERALS + 0x8000u))

_Static_assert(offsetof(struct sig_tim_regs, BURST) == 0x24, "TIM BURST at +0x24");
_Static_assert(offsetof(struct sig_tim_regs, TABLE) == 0x40, "TIM TABLE at +0x40");
_Static_assert(sizeof(struct sig_tim_regs) == 0x80, "TIM TABLE ends at +0x7C");
_Static_assert(offsetof(struct sig_uart_regs, TXCNT) == 0x18, "UART TXCNT at +0x18");
_Static_assert(offsetof(struct sig_adc_regs, LVL) == 0x14, "ADC LVL at +0x14");
_Static_assert(offsetof(struct sig_mx_regs, SCANS) == 0x0C, "MX SCANS at +0x0C");
_Static_assert(offsetof(struct sig_clk_regs, EVENTS) == 0xFFC, "CLK EVENTS at +0xFFC");

#endif
