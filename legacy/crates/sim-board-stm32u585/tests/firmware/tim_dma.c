/* TIM2..TIM4 and GPDMA1 in the U585 bench machine (tests/tim_dma.rs): one source, one case per image
 * (gen.py: -DCASE_<name>). The cases print key=value lines through semihosting (what the board wiring decides) or
 * leave memory for the test to sample at exact instants (the host runs the machine in half-cycle steps; the core
 * sleeps in WFI while the DMA and the timer run). Built with the benchmark firmware's startup, output and u585
 * platform layer (bench/firmware) by gen.py; the platform layer's plat_init is not used (the cases enable the clocks
 * they need themselves, so the gated half of a case sees the bus clocks off).
 *
 * Shared memory: SRAM4 (0x2800_0000, outside the linker's RAM, not cleared by a reset). */
#include "bench.h"

#undef RCC_AHB1ENR /* plat.h defines the offset; the cases use the register */
#define RCC_AHB1ENR REG(RCC_BASE + 0x088u)
#define RCC_AHB2ENR1 REG(RCC_BASE + 0x08Cu)
#define RCC_APB1ENR1 REG(RCC_BASE + 0x09Cu)
#define RCC_APB2ENR REG(RCC_BASE + 0x0A4u)
#define GPDMA1EN (1u << 0)
#define TIM234EN 7u /* TIM2EN | TIM3EN | TIM4EN */
#define USART1EN (1u << 14)

#define NVIC_ISPR(n) REG(0xE000E200u + 4u * (n))
#define NVIC_ICPR(n) REG(0xE000E280u + 4u * (n))
#define SCB_AIRCR REG(0xE000ED0Cu)

#define CH_SR 0x10u
#define SR_IDLEF (1u << 0)
#define SR_TCF (1u << 8)
#define SR_DTEF (1u << 10)
#define CR_EN (1u << 0)
#define CR_TCIE (1u << 8)
#define FCR_ALL 0x7F00u

#define SRAM4 0x28000000u
#define MARKER REG(SRAM4 + 0x3FF0u)
#define MARKER_RESET 0x7143D4A1u

#define USART_CR3 0x08u
#define USART_TDR 0x28u

/* The timers' kernel clock in these cases: the 4 MHz reset clock (MSIS range 4), because no case calls plat_init
 * (which would switch to 48 MHz, PLAT_TIMER_CLK_HZ): a local constant, so ARR + 1 = 40 cycles is 100 kHz. */
#define TIM_KERNEL_HZ 4000000u

#define SPIN 400000u /* polls before a wait gives up (the case then prints what it has) */

/* Turns bus clocks on and waits the 2 cycles of the enable (the HAL's dummy read). */
__attribute__((unused)) static void clocks(uint32_t ahb1, uint32_t apb1) {
    *RCC_AHB1ENR |= ahb1;
    *RCC_APB1ENR1 |= apb1;
    (void)*RCC_AHB1ENR;
    (void)*RCC_APB1ENR1;
}

__attribute__((unused)) static void irqs_clear(void) {
    for (unsigned n = 0; n < 3; n++) *NVIC_ICPR(n) = 0xFFFFFFFFu;
}

/* Memory-to-memory (SWREQ) transfer on channel `x` of `bytes` bytes with TR1 `tr1`, waits until it ends (TCF or
 * DTEF) and returns the CxSR of that moment; the flags are cleared again. */
__attribute__((unused)) static uint32_t dma(unsigned x, uint32_t tr1, uintptr_t src, uintptr_t dst, uint32_t bytes, uint32_t cr) {
    uint32_t ch = GPDMA_CH(x);
    *REG(ch + CH_TR1) = tr1;
    *REG(ch + CH_TR2) = 1u << 9; /* SWREQ */
    *REG(ch + CH_BR1) = bytes;
    *REG(ch + CH_SAR) = (uint32_t)src;
    *REG(ch + CH_DAR) = (uint32_t)dst;
    *REG(ch + CH_LLR) = 0u;
    *REG(ch + CH_CR) = cr | CR_EN;
    uint32_t sr = 0;
    for (uint32_t n = 0; n < SPIN; n++) {
        sr = *REG(ch + CH_SR);
        if (sr & (SR_TCF | SR_DTEF)) break;
    }
    return sr;
}

#define WORDS_TR1 ((1u << 19) | (2u << 16) | (1u << 3) | 2u) /* DINC | DDW 32 | SINC | SDW 32 */
#define FIXED_WORD_TR1 ((2u << 16) | 2u)                        /* both addresses fixed, 32 bit */

#if defined(CASE_GATED)
/* TIM-071-bus-clock-off, GPDMA-012-hclk-gating: the bus clocks (RCC enables) off at boot: reads 0, writes ignored; on after the enable. */
int main(void) {
    bench_printf("gated tim2_arr=%08x tim3_arr=%08x tim4_arr=%08x gpdma_c0sr=%08x\n",
                 (unsigned)*REG(TIM2_BASE + TIM_ARR), (unsigned)*REG(TIM3_BASE + TIM_ARR),
                 (unsigned)*REG(TIM4_BASE + TIM_ARR), (unsigned)*REG(GPDMA_CH(0) + CH_SR));
    *REG(TIM2_BASE + TIM_ARR) = 5u;
    *REG(TIM3_BASE + TIM_ARR) = 5u;
    *REG(TIM4_BASE + TIM_ARR) = 5u;
    *REG(GPDMA_CH(0) + CH_SAR) = 0x20001234u;
    clocks(GPDMA1EN, TIM234EN);
    bench_printf("enabled tim2_arr=%08x tim3_arr=%08x tim4_arr=%08x gpdma_c0sr=%08x gpdma_c0sar=%08x\n",
                 (unsigned)*REG(TIM2_BASE + TIM_ARR), (unsigned)*REG(TIM3_BASE + TIM_ARR),
                 (unsigned)*REG(TIM4_BASE + TIM_ARR), (unsigned)*REG(GPDMA_CH(0) + CH_SR),
                 (unsigned)*REG(GPDMA_CH(0) + CH_SAR));
    return 0;
}

#elif defined(CASE_BASES)
/* TIM-001-register-windows, GPDMA-001-register-window: the windows at their nonsecure and secure addresses. */
int main(void) {
    clocks(GPDMA1EN, TIM234EN);
    bench_printf("ns arr2=%08x arr3=%08x arr4=%08x\n", (unsigned)*REG(0x4000002Cu), (unsigned)*REG(0x4000042Cu),
                 (unsigned)*REG(0x4000082Cu));
    bench_printf("sec arr2=%08x arr3=%08x arr4=%08x\n", (unsigned)*REG(0x5000002Cu), (unsigned)*REG(0x5000042Cu),
                 (unsigned)*REG(0x5000082Cu));
    *REG(0x4000042Cu) = 0x1234u; /* TIM3 ARR through its nonsecure window */
    bench_printf("after_tim3_write arr2=%08x arr3=%08x arr4=%08x sec_arr3=%08x\n", (unsigned)*REG(0x4000002Cu),
                 (unsigned)*REG(0x4000042Cu), (unsigned)*REG(0x4000082Cu), (unsigned)*REG(0x5000042Cu));
    bench_printf("gpdma c0sr_ns=%08x c0sr_sec=%08x\n", (unsigned)*REG(0x40020060u), (unsigned)*REG(0x50020060u));
    *REG(0x5002009Cu) = 0x20001234u; /* C0SAR through the secure alias */
    bench_printf("gpdma c0sar_ns=%08x c0sar_sec=%08x\n", (unsigned)*REG(0x4002009Cu), (unsigned)*REG(0x5002009Cu));
    return 0;
}

#elif defined(CASE_IRQS)
/* TIM-002-interrupt-lines, GPDMA-002-channel-interrupts: NVIC pending bits (ISPR0..2) of an update interrupt per timer and of a transfer complete per
 * channel. */
static uint32_t wsrc[1] = {0x600DF00Du};
static uint32_t wdst[1];

static void tim_irq(const char *name, uint32_t base) {
    *REG(base + TIM_DIER) = 1u; /* UIE */
    *REG(base + TIM_EGR) = 1u;  /* UG: UIF = 1, the line rises */
    uint32_t p0 = *NVIC_ISPR(0), p1 = *NVIC_ISPR(1), p2 = *NVIC_ISPR(2);
    *REG(base + TIM_SR) = 0u;
    *REG(base + TIM_DIER) = 0u;
    irqs_clear();
    bench_printf("%s ispr=%08x,%08x,%08x after=%08x,%08x,%08x\n", name, (unsigned)p0, (unsigned)p1, (unsigned)p2,
                 (unsigned)*NVIC_ISPR(0), (unsigned)*NVIC_ISPR(1), (unsigned)*NVIC_ISPR(2));
}

static void dma_irq(unsigned x) {
    uint32_t sr = dma(x, WORDS_TR1, (uintptr_t)wsrc, (uintptr_t)wdst, 4u, CR_TCIE);
    uint32_t p0 = *NVIC_ISPR(0), p1 = *NVIC_ISPR(1), p2 = *NVIC_ISPR(2);
    *REG(GPDMA_CH(x) + CH_FCR) = FCR_ALL;
    irqs_clear();
    bench_printf("ch%u sr=%08x ispr=%08x,%08x,%08x after=%08x,%08x,%08x\n", x, (unsigned)sr, (unsigned)p0,
                 (unsigned)p1, (unsigned)p2, (unsigned)*NVIC_ISPR(0), (unsigned)*NVIC_ISPR(1),
                 (unsigned)*NVIC_ISPR(2));
}

int main(void) {
    clocks(GPDMA1EN, TIM234EN);
    tim_irq("tim2", TIM2_BASE);
    tim_irq("tim3", TIM3_BASE);
    tim_irq("tim4", TIM4_BASE);
    dma_irq(0);
    dma_irq(7);
    dma_irq(8);
    dma_irq(15);
    return 0;
}

#elif defined(CASE_RESET)
/* TIM-070-board-mapping, GPDMA-120-board-mapping: a system reset request resets the timers and GPDMA1 (their registers and a running
 * transfer). First boot: set registers, start a long transfer, request the reset. Second boot (marker in SRAM4):
 * enable the clocks again (the RCC was reset too), print the registers and the transfer's progress twice. */
#define SRC REG(SRAM4)
#define DST REG(SRAM4 + 0x1000u)
#define WORDS 1024u

static uint32_t copied(void) {
    uint32_t n = 0;
    for (uint32_t i = 0; i < WORDS; i++) n += DST[i] != 0u;
    return n;
}

int main(void) {
    if (*MARKER != MARKER_RESET) {
        clocks(GPDMA1EN, TIM234EN);
        *REG(TIM2_BASE + TIM_ARR) = 0x1234u;
        *REG(TIM2_BASE + TIM_PSC) = 7u;
        *REG(TIM2_BASE + TIM_DIER) = 0x101u;
        *REG(TIM3_BASE + TIM_ARR) = 0x4321u;
        *REG(TIM2_BASE + TIM_CR1) = 1u;
        for (uint32_t i = 0; i < WORDS; i++) {
            SRC[i] = i + 1u;
            DST[i] = 0u;
        }
        *MARKER = MARKER_RESET;
        *REG(GPDMA_CH(0) + CH_TR1) = WORDS_TR1;
        *REG(GPDMA_CH(0) + CH_TR2) = 1u << 9;
        *REG(GPDMA_CH(0) + CH_BR1) = WORDS * 4u;
        *REG(GPDMA_CH(0) + CH_SAR) = SRAM4;
        *REG(GPDMA_CH(0) + CH_DAR) = SRAM4 + 0x1000u;
        *REG(GPDMA_CH(0) + CH_LLR) = 0u;
        *REG(GPDMA_CH(0) + CH_CR) = CR_EN;
        /* Wait until the transfer has visibly started (the first word is copied), whatever the CPU's timing. */
        for (uint32_t n = 0; n < SPIN && DST[0] == 0u; n++) {
        }
        *SCB_AIRCR = 0x05FA0004u; /* VECTKEY | SYSRESETREQ */
        for (;;) {
        }
    }
    *MARKER = 0;
    clocks(GPDMA1EN, TIM234EN);
    uint32_t first = copied();
    bench_printf("reset tim2_cr1=%08x tim2_dier=%08x tim2_psc=%08x tim2_arr=%08x tim3_arr=%08x\n",
                 (unsigned)*REG(TIM2_BASE + TIM_CR1), (unsigned)*REG(TIM2_BASE + TIM_DIER),
                 (unsigned)*REG(TIM2_BASE + TIM_PSC), (unsigned)*REG(TIM2_BASE + TIM_ARR),
                 (unsigned)*REG(TIM3_BASE + TIM_ARR));
    bench_printf("reset gpdma_c0sr=%08x gpdma_c0cr=%08x gpdma_c0br1=%08x gpdma_c0sar=%08x\n",
                 (unsigned)*REG(GPDMA_CH(0) + CH_SR), (unsigned)*REG(GPDMA_CH(0) + CH_CR),
                 (unsigned)*REG(GPDMA_CH(0) + CH_BR1), (unsigned)*REG(GPDMA_CH(0) + CH_SAR));
    /* A transfer of 1024 words takes 2048 cycles: wait 3000 cycles (a loop of volatile reads), count again. */
    for (uint32_t i = 0; i < 400u; i++) (void)*REG(GPDMA_CH(0) + CH_SR);
    uint32_t second = copied();
    bench_printf("reset started=%u partial=%u unchanged=%u cnt=%08x\n", (unsigned)(first >= 1u),
                 (unsigned)(first < WORDS), (unsigned)(first == second),
                 (unsigned)*REG(TIM2_BASE + 0x24u));
    return 0;
}

#elif defined(CASE_TIMDMA)
/* TIM-003-update-dma-requests, TIM-070-board-mapping: timer TIMDMA_T (0..2 = TIM2..TIM4) with UDE and its update request: three channels wait on
 * REQSEL 60, 65 and 71 (one per timer), each moving a 600-word table into its own SRAM4 buffer with a request per
 * item (destination paced, as the bench's S3-timdma). The core then sleeps; the test samples the buffers.
 * Buffer t: SRAM4 + 0x1000 t, item k = 0x1000 + k; the test presets the buffers to 0xFFFF_FFFF before the run. */
#ifndef TIMDMA_T
#error "TIMDMA_T"
#endif
#define ITEMS 600u

static uint32_t wave[ITEMS];

int main(void) {
    static const uint32_t reqsel[3] = {60u, 65u, 71u};
    static const uint32_t base[3] = {TIM2_BASE, TIM3_BASE, TIM4_BASE};
    clocks(GPDMA1EN, TIM234EN);
    for (uint32_t i = 0; i < ITEMS; i++) wave[i] = 0x1000u + i;
    for (uint32_t t = 0; t < 3; t++) {
        uint32_t ch = GPDMA_CH(1u + t);
        *REG(ch + CH_TR1) = WORDS_TR1;
        *REG(ch + CH_TR2) = (1u << 10) | reqsel[t]; /* DREQ | REQSEL */
        *REG(ch + CH_BR1) = ITEMS * 4u;
        *REG(ch + CH_SAR) = (uint32_t)(uintptr_t)wave;
        *REG(ch + CH_DAR) = SRAM4 + 0x1000u * t;
        *REG(ch + CH_LLR) = 0u;
        *REG(ch + CH_CR) = CR_EN;
    }
    stm32_timer_start(base[TIMDMA_T], TIM_KERNEL_HZ, 100000u, 1u << 8 /* UDE */);
    for (;;) bench_wfi();
}

#elif defined(CASE_REARM)
/* GPDMA-122-s3-configurations: the S3-timdma configuration (TIM2 update at 100 kHz, channel 1 on REQSEL 60 with a request per item,
 * the transfer-complete interrupt re-arms the channel with the bench's plat_timdma_rearm) into a RAM buffer that
 * the destination address runs through (DINC; DAR keeps its running value across the re-arm): 3 blocks of 1000
 * items, item k = 0x1000 + k of its block, in SRAM4 from its start (preset to 0xFFFF_FFFF by the test). The core sleeps after the
 * last block; the test samples the buffer. */
#define BLOCK 1000u
#define BLOCKS 3u

static uint32_t wave[BLOCK];
static volatile uint32_t blocks;

void PLAT_TIMDMA_HANDLER(void) {
    PLAT_TIMDMA_ACK();
    if (++blocks < BLOCKS) plat_timdma_rearm(wave, BLOCK);
}

int main(void) {
    clocks(GPDMA1EN, TIM234EN);
    for (uint32_t i = 0; i < BLOCK; i++) wave[i] = 0x1000u + i;
    uint32_t ch = GPDMA_CH(1);
    bench_irq_enable(30u);
    *REG(ch + CH_TR1) = WORDS_TR1;
    *REG(ch + CH_TR2) = (1u << 10) | GPDMA_REQ_TIM2_UPD;
    *REG(ch + CH_DAR) = SRAM4;
    *REG(ch + CH_LLR) = 0u;
    plat_timdma_rearm(wave, BLOCK);
    stm32_timer_start(TIM2_BASE, TIM_KERNEL_HZ, 100000u, 1u << 8 /* UDE */);
    BENCH_WAIT_UNTIL(blocks >= BLOCKS);
    plat_timdma_stop();
    for (;;) bench_wfi();
}

#elif defined(CASE_USART)
/* GPDMA-120-board-mapping: USART1 tx_dma on request 25, rx_dma on 24. Channel 2 (REQSEL 25, byte items into TDR, destination
 * paced) moves 3 bytes as the transmitter asks for them; channel 3 (REQSEL 24) waits for a receive request that
 * never comes. */
static const uint8_t text[4] = {'a', 'b', 'c', 0};
static uint8_t sink[4];

int main(void) {
    clocks(GPDMA1EN, 0);
    *RCC_APB2ENR |= USART1EN;
    (void)*RCC_APB2ENR;
    *REG(USART1_BASE + USART_BRR) = 0x100u;
    *REG(USART1_BASE + USART_CR3) = 1u << 7; /* DMAT */
    *REG(USART1_BASE + USART_CR1) = (1u << 3) | 1u; /* TE | UE */
    uint32_t ch = GPDMA_CH(3);
    *REG(ch + CH_TR1) = (1u << 19) | (1u << 3); /* byte items, DINC | SINC */
    *REG(ch + CH_TR2) = 24u;                    /* REQSEL 24, source paced */
    *REG(ch + CH_BR1) = 3u;
    *REG(ch + CH_SAR) = USART1_BASE + 0x24u; /* RDR */
    *REG(ch + CH_DAR) = (uint32_t)(uintptr_t)sink;
    *REG(ch + CH_LLR) = 0u;
    *REG(ch + CH_CR) = CR_EN;
    ch = GPDMA_CH(2);
    *REG(ch + CH_TR1) = 1u << 3; /* byte items, SINC, DAR fixed */
    *REG(ch + CH_TR2) = (1u << 10) | 25u; /* DREQ | REQSEL 25 */
    *REG(ch + CH_BR1) = 3u;
    *REG(ch + CH_SAR) = (uint32_t)(uintptr_t)text;
    *REG(ch + CH_DAR) = USART1_BASE + USART_TDR;
    *REG(ch + CH_LLR) = 0u;
    *REG(ch + CH_CR) = CR_EN;
    uint32_t sr = 0;
    for (uint32_t n = 0; n < 4u * SPIN && !(sr & (SR_TCF | SR_DTEF)); n++) sr = *REG(ch + CH_SR);
    bench_printf("usart_tx ch2_sr=%08x ch2_br1=%u ch2_sar_advance=%u\n", (unsigned)sr,
                 (unsigned)*REG(ch + CH_BR1), (unsigned)(*REG(ch + CH_SAR) - (uint32_t)(uintptr_t)text));
    bench_printf("usart_rx ch3_br1=%u ch3_sr=%08x ch3_en=%u\n", (unsigned)*REG(GPDMA_CH(3) + CH_BR1),
                 (unsigned)*REG(GPDMA_CH(3) + CH_SR), (unsigned)(*REG(GPDMA_CH(3) + CH_CR) & CR_EN));
    return 0;
}

#elif defined(CASE_BUS)
/* GPDMA-121-machine-decoding: a channel's accesses go through the machine's address decoding. */
static volatile uint32_t word_src = 0x00001234u;
static volatile uint32_t byte_src = 0x0000005Au;
static volatile uint32_t half_src = 0x00001234u;
static volatile uint32_t patch = 0x47702002u; /* movs r0, #2 ; bx lr */
static uint16_t ram_fn[2] __attribute__((aligned(4))) = {0x2001u, 0x4770u}; /* movs r0, #1 ; bx lr */

static uint32_t (*volatile ram_call)(void);

int main(void) {
    uint32_t tr1_word = FIXED_WORD_TR1, tr1_byte = 0u, tr1_half = (1u << 16) | 1u;
    clocks(GPDMA1EN, 0); /* TIM2EN = 0 */

    /* A write into a gated window: ignored, the transfer completes without DTEF. */
    uint32_t sr = dma(0, tr1_word, (uintptr_t)&word_src, TIM2_BASE + TIM_ARR, 4u, 0u);
    *REG(GPDMA_CH(0) + CH_FCR) = FCR_ALL;
    clocks(0, 1u);
    bench_printf("gated_write sr=%08x tim2_arr=%08x\n", (unsigned)sr, (unsigned)*REG(TIM2_BASE + TIM_ARR));

    /* A byte / half-word write to an APB register arrives as a 32-bit write with the data duplicated. */
    sr = dma(0, tr1_byte, (uintptr_t)&byte_src, TIM2_BASE + TIM_ARR, 1u, 0u);
    *REG(GPDMA_CH(0) + CH_FCR) = FCR_ALL;
    bench_printf("byte_write sr=%08x tim2_arr=%08x\n", (unsigned)sr, (unsigned)*REG(TIM2_BASE + TIM_ARR));
    sr = dma(0, tr1_half, (uintptr_t)&half_src, TIM2_BASE + TIM_ARR, 2u, 0u);
    *REG(GPDMA_CH(0) + CH_FCR) = FCR_ALL;
    bench_printf("half_write sr=%08x tim2_arr=%08x\n", (unsigned)sr, (unsigned)*REG(TIM2_BASE + TIM_ARR));

    /* The same byte write into USART1 TDR (the transmit complete flag clears: the write reached the USART). */
    *RCC_APB2ENR |= USART1EN;
    (void)*RCC_APB2ENR;
    *REG(USART1_BASE + USART_BRR) = 0x100u;
    *REG(USART1_BASE + USART_CR1) = (1u << 3) | 1u;
    uint32_t isr_before = *REG(USART1_BASE + USART_ISR);
    sr = dma(0, tr1_byte, (uintptr_t)&byte_src, USART1_BASE + USART_TDR, 1u, 0u);
    *REG(GPDMA_CH(0) + CH_FCR) = FCR_ALL;
    bench_printf("tdr_write sr=%08x tc_before=%u tc_after=%u\n", (unsigned)sr, (unsigned)((isr_before >> 6) & 1u),
                 (unsigned)((*REG(USART1_BASE + USART_ISR) >> 6) & 1u));

    /* Addresses with no memory or model: a bus error (DTEF) on the destination and on the source. */
    sr = dma(0, tr1_word, (uintptr_t)&word_src, 0x60000000u, 4u, 0u);
    bench_printf("unmapped_dst sr=%08x en=%u\n", (unsigned)sr, (unsigned)(*REG(GPDMA_CH(0) + CH_CR) & CR_EN));
    *REG(GPDMA_CH(0) + CH_FCR) = FCR_ALL;
    sr = dma(0, tr1_word, 0x60000000u, (uintptr_t)&word_src, 4u, 0u);
    bench_printf("unmapped_src sr=%08x en=%u\n", (unsigned)sr, (unsigned)(*REG(GPDMA_CH(0) + CH_CR) & CR_EN));
    *REG(GPDMA_CH(0) + CH_FCR) = FCR_ALL;

    /* A write into translated code invalidates the block: call, patch by DMA, call again. */
    ram_call = (uint32_t (*)(void))((uintptr_t)ram_fn | 1u);
    uint32_t before = ram_call();
    sr = dma(0, WORDS_TR1, (uintptr_t)&patch, (uintptr_t)ram_fn, 4u, 0u);
    *REG(GPDMA_CH(0) + CH_FCR) = FCR_ALL;
    __asm volatile("dsb\n isb" ::: "memory");
    uint32_t after = ram_call();
    bench_printf("code sr=%08x before=%u after=%u\n", (unsigned)sr, (unsigned)before, (unsigned)after);
    return 0;
}

#else
#error "no case"
#endif
