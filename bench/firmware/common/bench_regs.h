/* The bench peripherals' registers (specs/architecture/bench-board.md, "Concepts"; their behavior:
 * specs/architecture/bench-peripherals.md, bench-dma.md): BenchFlag, three BenchCounters, two wired BenchFifos, two
 * BenchPorts, four timers, a converter, a clock block, BenchDma, two UARTs, and a GPIO port, in the slots 0 to 17, 4 KB
 * each, of the bench window.
 *
 * The only address a kernel depends on is BENCH_PERIPHERALS, the window's base, the same constant on every platform;
 * every peripheral sits at its slot's offset from it. So a kernel is the same instructions on every platform.
 *
 * Their clock is the bench clock, 160 MHz, of the guest's time: an access happens at its cycles since reset. Every
 * other clock is an exact ratio of it, anchored at reset: 32.768 kHz, 48 MHz, 120 MHz, and the clock block's bus
 * clock.
 *
 * Every register is a 32-bit word, reached through a volatile uint32_t field of its peripheral's struct, so each access
 * in the source is one LDR or STR of a word; a kernel makes no narrower access to a register. */
#ifndef BENCH_REGS_H
#define BENCH_REGS_H

#include <stddef.h>
#include <stdint.h>

#define BENCH_PERIPHERALS 0x40400000u

/* BenchFlag (+0x0000): START clears F and AUX and sets all nine DELAY bench cycles later; STATUS is W1C. */
struct bench_flag_regs {
    volatile uint32_t CTRL;
    volatile uint32_t START;
    volatile uint32_t DELAY;
    volatile uint32_t STATUS;
    volatile uint32_t DATA;
};
#define FLAG_F (1u << 0)
#define FLAG_AUX_SHIFT 8u
#define FLAG_AUX (0xFFu << FLAG_AUX_SHIFT)

/* BenchCounter (+0x1000, the second +0xD000, the third +0xE000): while EN, VALUE counts down from RELOAD to 0 and
 * reloads, a request to BenchDma; STATUS.WRAP sets at a reload and the read that returns it clears it; UP counts bench
 * cycles since reset, modulo 2^32. */
struct bench_counter_regs {
    volatile uint32_t CTRL;
    volatile uint32_t RELOAD;
    volatile uint32_t VALUE;
    volatile uint32_t STATUS;
    volatile uint32_t UP;
};
#define COUNTER_EN (1u << 0)
#define COUNTER_WRAP (1u << 0)

/* BenchFifo (+0x2000, the second +0xC000): while CTRL.READY, each RX read pops the next item of a counting sequence and
 * STATUS reads NE with level 1. Else it holds 8 items, which its source or, with WIRE, the other BenchFifo's TX brings,
 * one each PERIOD cycles; TX has 8 places; IDLE sets two PERIODs after the last item, the second's raises line 9. */
struct bench_fifo_regs {
    volatile uint32_t CTRL;
    volatile uint32_t PERIOD;
    volatile uint32_t RX;
    volatile uint32_t STATUS;
    volatile uint32_t TX;
};
#define FIFO_SRC (1u << 0)
#define FIFO_IE (1u << 1)
#define FIFO_DMAEN (1u << 2)
#define FIFO_WIRE (1u << 3)
#define FIFO_READY (1u << 4)
#define FIFO_NE (1u << 0)
#define FIFO_OVR (1u << 1)
#define FIFO_IDLE (1u << 2)
#define FIFO_TXOVR (1u << 3)
#define FIFO_ITEMS(status) ((status) >> 8 & 0xFu)    /* held */
#define FIFO_SENDING(status) ((status) >> 12 & 0xFu) /* not yet sent */
#define FIFO_FLAGS (FIFO_NE | FIFO_OVR) /* STATUS without the level */

/* BenchPort (+0x3000, the second +0x4000): OUT the 16 output pins; SETCLR sets pins with bits 0-15, then clears them
 * with bits 16-31, and reads 0; CFG0 to CFG5 plain storage. */
struct bench_port_regs {
    volatile uint32_t OUT;
    volatile uint32_t SETCLR;
    volatile uint32_t CFG[6];
};

/* A BenchPort's burst register at +0x40: a write of BURST goes to CFG0 to CFG3 in turn, BINDEX is the next one's index.
 * Apart from bench_port_regs, of which a kernel of membench-registers keeps copies in RAM. */
struct bench_port_burst_regs {
    volatile uint32_t BURST;
    volatile uint32_t BINDEX;
};

/* TIM0 to TIM3 (+0x5000 to +0x8000). The count rises by one every PSC + 1 ticks of the source from the start; at
 * ARR + 1 an update: CNT back to 0, UIF set. An ARR write while EN is set takes effect at the next update, while clear
 * at once; EGR bit 0 forces an update now without UIF. A match is CNT reaching CCR at a tick: CCIF set; a CCR write at
 * or below CNT matches after the next update; a CCR write sets CMPOK at the third tick of the source after it. SR reads
 * and clears UIF, CCIF, CMPOK, and OVR. CAPT pops the oldest of a 32-entry capture FIFO, CAPN is its count. BURST
 * n > 0 loads CCR from TABLE[i] at the start and at each update, then stops after n updates until the next start. The
 * output is high from each period's start to its match, low after and while stopped. TIM0's update starts TIM1 (with
 * TRGEN) and the converter (in MODE 1); TIM1's output is TIM2's input; TIM3's update is the clock block's switch
 * instant. */
struct bench_timer_regs {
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

/* ADC (+0x9000): a conversion samples the input at its start and pushes its code into a 32-entry ring 3 721 cycles
 * later; DR pops (0 when empty), COUNT is the ring's count. The input is a 64-entry table in uV, 50 000 x j up to j 31
 * and 50 000 x (64 - j) after, one entry per 160 000 cycles and linear between, from TIM0's start in MODE 1 and from
 * the EN write otherwise; with LEVEL it is LVL. A code is floor(uV x 4 096 / 3 300 000), at most 4 095. SR reads and
 * clears its flags. */
struct bench_converter_regs {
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

/* CLK (+0xA000): the bus clock is every (DIV + 1)-th tick of the source, counted from reset. A SRC or DIV write takes
 * effect at TIM3's next update, the switch, which sets SWF. ENR bit n gates TIMn's register interface: clear, its
 * registers read 0 and ignore writes, and it keeps counting. A write to EVENTS, which only a debug build makes after
 * its window, prints the model's event counts in a debug build of the model. */
struct bench_clock_block_regs {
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

/* BenchDma (+0xB000): channel n at +0x20 x n, its interrupt BENCH_IRQ_CHANNEL(n), and the 2D unit at +0x100, its
 * interrupt BENCH_IRQ_2D. A beat takes 4 cycles. STATUS and STATUS2D are W1C, each flag's enable one bit higher in
 * CTRL. A descriptor is the five words SRC, DST, COUNT, NEXT, and a status with DMA_OWN. */
struct bench_dma_channel_regs {
    volatile uint32_t CTRL;
    volatile uint32_t SRC;
    volatile uint32_t DST;
    volatile uint32_t COUNT;
    volatile uint32_t STATUS;
    volatile uint32_t NEXT;
    volatile uint32_t MARK;
    uint32_t reserved;
};
struct bench_dma_2d_regs {
    volatile uint32_t CTRL2D;
    volatile uint32_t STATUS2D;
    volatile uint32_t AREA; /* the pixels of a line << 16 | the lines */
    volatile uint32_t FGADDR;
    volatile uint32_t FGOFF;
    volatile uint32_t BGADDR;
    volatile uint32_t BGOFF;
    volatile uint32_t OUTADDR;
    volatile uint32_t OUTOFF;
    volatile uint32_t COLOR;
    volatile uint32_t ALPHA; /* reset 0xFF */
};
#define DMA_EN (1u << 0)
#define DMA_DONEIE (1u << 1)
#define DMA_HALFIE (1u << 2)
#define DMA_ERRIE (1u << 3)
#define DMA_MARKIE (1u << 4)
#define DMA_CIRC (1u << 5)
#define DMA_LIST (1u << 6)
#define DMA_SINC (1u << 7)
#define DMA_DINC (1u << 8)
#define DMA_BYTE (0u << 9)
#define DMA_HALFWORD (1u << 9)
#define DMA_WORD (2u << 9)
#define DMA_REQ_RX(n) ((1u + (n)) << 12)      /* BenchFifo n holds an item */
#define DMA_REQ_TX(n) ((3u + (n)) << 12)      /* BenchFifo n has a free place */
#define DMA_REQ_COUNTER(n) ((5u + (n)) << 12) /* BenchCounter n wraps */
#define DMA_BURST(beats) (((beats) - 1u) << 16)
#define DMA_DONE (1u << 0)
#define DMA_HALF (1u << 1)
#define DMA_ERR (1u << 2)
#define DMA_MARK (1u << 3)
#define DMA_OVR (1u << 4)
#define DMA_OWN (1u << 31)
#define DMA2D_START (1u << 0)
#define DMA2D_DONEIE (1u << 1)
#define DMA2D_ERRIE (1u << 2)
#define DMA2D_FILL (0u << 4)
#define DMA2D_COPY (1u << 4)
#define DMA2D_BLEND (2u << 4)
#define DMA2D_BLEND_CONSTANT (3u << 4)
#define DMA2D_FG_RGB565 (1u << 8)
#define DMA2D_BG_RGB565 (1u << 9)
#define DMA2D_OUT_RGB565 (1u << 10)
#define DMA2D_DONE (1u << 0)
#define DMA2D_ERR (1u << 1)

/* UART0 (+0xF000) and UART1 (+0x10000): through port A's pins, UART0's transmit line is UART1's receive line, and the
 * other way round. A frame is a start bit, 8 data bits LSB first, the even parity bit with PCE, and a stop bit, each
 * BRR cycles (below 16 acts as 16). TDR pushes into a 16-entry transmit FIFO; RDR pops the 16-entry receive FIFO (0
 * when empty), each word the byte with FE and PE. SR reads and clears IDLE and OVR; TXE and TC are states. */
struct bench_uart_regs {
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

/* PORTA (+0x11000), of a GPIO of which the kernels use three registers. MODE holds two bits a pin: 0 an input, 1 an
 * output, 2 its alternate function. A SETCLR write sets the pins of its lower half and clears those of its upper half,
 * which wins. IDR holds the pins' levels. Two kernels use the port, so each changes its own pins' bits of MODE alone.
 * - The UARTs, K3: the alternate function of PA0 is UART0's transmit line, of PA1 UART1's, of PA2 UART0's receive
 *   line, of PA3 UART1's; outside the chip, a net joins PA0 with PA3, and one PA1 with PA2.
 * - The keyboard, K5: 4 rows by 6 columns. PA4 to PA7 drive its rows, and PA8 to PA13 read its columns, which are low
 *   but where a key that is down passes on its row's high. PA14 drives its play line, whose rise starts the list of the
 *   keys' changes with every key up. */
struct bench_gpio_regs {
    volatile uint32_t MODE;
    uint32_t reserved[3];
    volatile uint32_t SETCLR;
    volatile uint32_t IDR;
};
#define PORTA_MODE_UARTS 0xAAu
#define PORTA_MODE_UARTS_MASK 0xFFu
#define PORTA_MODE_KEYS 0x10005500u
#define PORTA_MODE_KEYS_MASK 0x3FFFFF00u
#define PORTA_CLEAR(pins) ((uint32_t)(pins) << 16) /* in SETCLR */
#define KEYS_ROWS 4u
#define KEYS_ROW(n) (0x10u << (n))
#define KEYS_ROW_PINS 0xF0u
#define KEYS_COLUMNS(idr) (((idr) >> 8) & 0x3Fu)
#define KEYS_PLAY 0x4000u

/* The board's interrupts, on every platform; their handlers are in vectors_lines.c. */
#define BENCH_IRQ_CHANNEL(n) (100u + (n))
#define BENCH_IRQ_2D 108u
#define BENCH_IRQ_IDLE 109u /* the second BenchFifo's */

#define BFLAG ((struct bench_flag_regs *)(BENCH_PERIPHERALS + 0x0000u))
#define BCOUNTER ((struct bench_counter_regs *)(BENCH_PERIPHERALS + 0x1000u))
#define BFIFO ((struct bench_fifo_regs *)(BENCH_PERIPHERALS + 0x2000u))
#define BPORT0 ((struct bench_port_regs *)(BENCH_PERIPHERALS + 0x3000u))
#define BPORT1 ((struct bench_port_regs *)(BENCH_PERIPHERALS + 0x4000u))
#define BPORT_BURST(n) ((struct bench_port_burst_regs *)(BENCH_PERIPHERALS + 0x3040u + 0x1000u * (n)))
#define BENCH_TIMER(n) ((struct bench_timer_regs *)(BENCH_PERIPHERALS + 0x5000u + 0x1000u * (n)))
#define TIM0 BENCH_TIMER(0u)
#define TIM1 BENCH_TIMER(1u)
#define TIM2 BENCH_TIMER(2u)
#define TIM3 BENCH_TIMER(3u)
#define BCOUNTER1 ((struct bench_counter_regs *)(BENCH_PERIPHERALS + 0xD000u))
#define BCOUNTER2 ((struct bench_counter_regs *)(BENCH_PERIPHERALS + 0xE000u))
#define BFIFO1 ((struct bench_fifo_regs *)(BENCH_PERIPHERALS + 0xC000u))
#define BDMA(n) ((struct bench_dma_channel_regs *)(BENCH_PERIPHERALS + 0xB000u + 0x20u * (n)))
#define BDMA2D ((struct bench_dma_2d_regs *)(BENCH_PERIPHERALS + 0xB100u))
#define ADC ((struct bench_converter_regs *)(BENCH_PERIPHERALS + 0x9000u))
#define CLK ((struct bench_clock_block_regs *)(BENCH_PERIPHERALS + 0xA000u))
#define UART0 ((struct bench_uart_regs *)(BENCH_PERIPHERALS + 0xF000u))
#define UART1 ((struct bench_uart_regs *)(BENCH_PERIPHERALS + 0x10000u))
#define PORTA ((struct bench_gpio_regs *)(BENCH_PERIPHERALS + 0x11000u))

_Static_assert(offsetof(struct bench_timer_regs, BURST) == 0x24, "TIM BURST at +0x24");
_Static_assert(offsetof(struct bench_timer_regs, TABLE) == 0x40, "TIM TABLE at +0x40");
_Static_assert(sizeof(struct bench_timer_regs) == 0x80, "TIM TABLE ends at +0x7C");
_Static_assert(offsetof(struct bench_converter_regs, LVL) == 0x14, "ADC LVL at +0x14");
_Static_assert(sizeof(struct bench_dma_channel_regs) == 0x20, "a channel's registers, 0x20 bytes");
_Static_assert(offsetof(struct bench_dma_2d_regs, ALPHA) == 0x28, "ALPHA at +0x128");
_Static_assert(offsetof(struct bench_clock_block_regs, EVENTS) == 0xFFC, "CLK EVENTS at +0xFFC");
_Static_assert(offsetof(struct bench_uart_regs, TXCNT) == 0x18, "UART TXCNT at +0x18");
_Static_assert(offsetof(struct bench_gpio_regs, IDR) == 0x14, "PORTA IDR at +0x14");

#endif
