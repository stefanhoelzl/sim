# On-chip signals of the STM32U585

How the chip carries signals between its blocks: clocks and resets from the RCC, interrupt lines into the NVIC, GPIO and
EXTI inputs, DMA requests, and timer triggers. Facts only, each cited; the
[connections milestone](../../../planned/connections/README.md) designs from them.

Sources (ids from `sources/manifest.toml`): RM = rm0456-r7, PM = pm0264-r8, DDI = ddi0553-bz, TRM = trm100230-r1p0-08,
ES = es0499-r12, DS = ds13086-r10, read in page-tagged text conversions (RM Rev 7, PM Rev 8, ES Rev 12 checked).
Already in the repo and not repeated in full: [chip.md](../../../facts/chip.md) §3, §5;
[exception-model.md](../../cortex-m33/ref/exception-model.md) §14;
[u585-core-config.md](../../cortex-m33/ref/u585-core-config.md) §9; [timing-convention.md](timing-convention.md).
"Silent" means no statement found in any of the six. Diagram readings come from extracted text; confirm them on the
PDF page before relying on them.

## 1. RCC: clocks and resets to peripherals

**Clock enable (ENR)**
- The enable bit passes through a synchronizer that gives the peripheral a glitch-free clock. The clock runs
  2 cycles of the peripheral's bus clock after the bit is set. Software must wait those 2 cycles before it accesses
  the peripheral [RM §11.4.24 p.503].
- A register access while the peripheral clock is off is "not supported". The result is silent [RM §11.4.24 p.503].
- The delay from clearing an ENR bit to the clock stopping is silent.
- The bus-disable bits APBxDIS/AHBxDIS stop every clock on that bus. ST says to set them only when the bus's
  peripheral ENR bits are already 0 [RM §11.8.7 pp.522-523].

**System clock switch (SW/SWS)**
- The switch happens only when the target source is ready. If the source is not ready, the switch waits for it.
  SWS shows the source in use [RM §11.4.9 p.498; §11.8.6 pp.521-522].
- An RCC_CFGR1 access during a switch takes 1 or 2 wait states [RM §11.8.6 p.520].
- Silent: the switch duration in cycles, any glitch-free mux on SYSCLK, and what the peripherals see during the switch.
- The only statement about a mux output during a switch is for MCO: it "may have some truncated cycles" at startup or
  when MCO changes source [RM §11.8.6 MCOSEL p.521].

**Prescalers (HPRE/PPRE)**
- An RCC_CFGR2 or CFGR3 access takes 0 to 15 wait states while "the APB or AHB prescalers values update is on going"
  [RM §11.8.7 p.522; §11.8.8 p.524]. So the update takes time after the write.
- After an HPRE write, software must read the register back before it lowers the voltage range, "to be sure that the
  new value is taken into account" [RM §11.8.7 HPRE p.524].
- The update length in cycles is silent. The repo's `t_w` + 1 old hclk is a model decision (chip.md §3).
- The timer clock is pclk when PPRE = 1, otherwise 2 x pclk [RM §11.4.15 p.500]. So the timer clock comes from the same
  source as the bus clock.

**Kernel clock muxes (CCIPR)**
- These peripherals take a kernel clock selected by CCIPR1-3: U(S)ART1-6, LPUART1, I2C1-6, SPI1-3, LPTIM1-4, ADC, DAC,
  SAI, MDF, ADF, FDCAN, OCTOSPI, SDMMC, RNG and others. Every other peripheral runs on its bus clock
  [RM §11.4 p.486].
- Switch timing and glitch behavior: silent for every CCIPR field.
- One hint exists. For SAI1SEL/SAI2SEL: "If the selected clock is the external clock and this clock is stopped, a switch
  to another clock is impossible" [RM §11.8.47 RCC_CCIPR2 pp.594-595].
  - Inference, not stated: the mux needs the old clock running to switch, which is how a glitch-free mux behaves.
- TIM: the slave timer's or ADC's clock "must not be changed on-the-fly while triggers are received from the master"
  [RM §55.5.2 MMS note p.2316].

**Bus clock and kernel clock domains: what the RM says about synchronization**
- USART: two fully independent domains, usart_pclk (registers) and usart_ker_ck. There is no constraint between them;
  the kernel clock can be faster or slower [RM §66.5.3 p.2762].
  - In Figure 809 [RM §66.5.1 p.2759] the "usart_pclk clock domain" label sits beside the IRQ and DMA interfaces and the
    registers. The COM controller is in the usart_ker_ck domain (diagram reading).
  - The crossing delay is silent.
- SPI: three domains (pclk, ker_ck, serial). "All the control and status signals between these domains are strictly
  synchronized." There is no frequency-ratio constraint [RM §68.4.1 p.2904].
  - The delay of the crossings is "some" or "a few": SCK stops "a few bits" late "due to internal synchronization delays"
    [RM §68.4.12 p.2923]. MISO high-Z takes an additional 2-4 periods of internal resynchronization [RM §68.5.1 p.2928].
- LPTIM: the counter runs in the kernel domain, the registers in the APB domain.
  - COUNTRST takes effect after 3 kernel-clock cycles of synchronization [RM §58.4.14 p.2487; §58.7.11 p.2515].
  - A write to RCR takes 4 APB cycles + 3 kernel cycles, and REPOK flags it [RM §58.4.16 p.2490].
  - ARR, CMP and DIER writes have OK flags (ARROK, CMPxOK, DIEROK) [RM §58.4.11 p.2485; §58.7 p.2499].
- TIM: the kernel clock "must be synchronous with tim_pclk (derived from the same source)", with ratio
  ker/pclk an integer from 1 to 16. This is stated for TIM15/16/17 [RM §56.4.2 p.2353] and TIM6/7 [RM §57.3.2
  Table 593 p.2455]. For TIM6/7 the counter clock is the pclk input [RM §57.3.3 p.2456].
  - TIM2-5 Table 558 only says "Timer kernel clock" [RM §55.4.2 p.2238].
  - So TIM has no asynchronous crossing between bus and kernel clock.
- RCC: "the other clock sources are asynchronous to TIMx timers therefore an uncertainty of the trigger instant is added
  by the resynchronization between the two clock domains. LPTIMx timers are also asynchronous." To trigger the ADC or DAC
  from TIMx with no uncertainty, HCLK must be their kernel clock [RM §11.4.13 pp.499-500].
- ADC4: the latency from trigger to conversion start "is not deterministic (jitter)" when the ADC clock differs from the
  bus clock. It is a deterministic 3.75 to 4 ADC cycles for bus clock /1, /2 and /4 [RM §34.4.6 Table 330 pp.1388-1389].
  ADC1/2 say the same in prose [RM §33.4.3 p.1273].
- ADC4: ADC_AWDx_OUT comes from the ADC_CLK domain, 2 ADC_CLK cycles after the comparison. The AWD flag comes from the bus
  clock domain, so "the rising edges of these signals are not synchronized" [RM §34.4.25 p.1411].
- ES 2.17.2: in one-shot mode with APB clock < kernel clock and an odd REP, the LPTIM ARRM/CMPM flags may never be set.
  The workaround is ARR, CMP ≥ KER_CLK / (2 x APB_CLK) [ES §2.17.2 p.29].
  - A kernel-domain event narrower than the APB-side capture can be lost.
  - This is the only crossing loss the documents describe.

**Resets**
- System reset: every register goes to its reset value except the RCC_CSR flags and the backup domain. Each internal
  source gets a pulse of at least 20 µs on NRST. An external reset lasts as long as NRST is low
  [RM §11.3.2 p.484, Fig. 37].
- Peripheral reset (RSTR): "set and cleared by software. 0: No effect, 1: Reset the X" (for example
  [RM §11.8.27 USART1RST p.551]).
  - The bit is a level. That the peripheral stays in reset while the bit is 1 is implied, not stated.
  - The cycles to enter or leave reset, and whether a clock is needed, are silent.
- ES 2.17.1 uses the RSTR bit, set and then cleared, as the safe way to stop an LPTIM [ES §2.17.1 p.29].
  ES 2.2.15: OTGRST also resets the OTG_FS through the DCMI_PSSIRST bit (a crossed reset line) [ES §2.2.15 p.12].

## 2. Peripheral IRQ into the NVIC

- Architecture: there is one pend rule for every line. A line pends when the input is HIGH and the interrupt is not
  active, or on a LOW-to-HIGH change while it is active [DDI §B12.2 p.294 RGYCN].
  - So the same NVIC input supports both "level-sensitive" and "pulse-sensitive" signaling [DDI §B12.2 p.294 IWTFS].
  - "For some implementations, pulse-sensitive interrupt signals are held long enough to ensure that the PE can sample
    them reliably" [DDI §B12.2 p.294 IHVQQ].
- PM: a pulse is "sampled synchronously on the rising edge of the processor clock". It must be asserted for at least one
  clock cycle to be latched. A level line held through the ISR return pends again [PM §4.2.10 p.182].
- PM: "See <reference required> for details of which interrupts are level-sensitive and which are pulsed"
  [PM §4.2.10 p.182]. The placeholder is literal: no document says which U585 lines are pulses.
- RM: no level/pulse statement for any NVIC line.
  - The peripheral tables describe level behavior: an interrupt exists while flag AND enable, and the "Interrupt clear
    method" is a flag clear (for example USART Table 683 [RM §66.7 p.2804]).
  - ICACHE: all its sources raise "the same and unique interrupt signal, icache_it" [RM §8.6 p.376].
- TRM: names the NVIC; gives no line sampling or synchronizer [TRM §2.7 p.28] (also exception-model.md §14).
- Synchronizer from the peripheral domains to the core: silent for peripheral IRQs.
  - Only EXTI states its clocking: the CPU event output is synchronous to hclk; the EVG takes it asynchronously and
    makes a pulse synchronous to the CPU clock [RM §23.2 Tables 187-188 p.920].
  - The USART diagram places its IRQ interface in the pclk domain (§1).
- Latency:
  - Architecture: an asynchronous exception is pended "within a finite time", and once pended, taken within finite time
    if it has the priority [DDI §B3.18 p.104 RKLWH].
  - PM, TRM and DS say only "low latency" [DS §3.20.1 p.57; TRM §2.7 p.28]. No cycle count for Run mode.
  - DS: from Sleep (entered by WFE), the event to the first user instruction takes 14 typ / 17 max CPU cycles
    [DS §5.3.7 Table 74 p.210].
- Barriers:
  - A DSB completes System Control Space writes, but their side effects are visible only after a context
    synchronization event, such as an ISB [DDI §B7.2.16 p.222].
  - Pending cleared before entry: the exception may still be taken, but no later than the next context synchronization
    event [DDI §B3.18 p.104 RKFRF].
  - PM gives a DMB between a vector-table write and the enable; DSB+ISB for the MPU and SAU [PM §2.3.6 pp.24-25].
  - Silent: any rule for clearing a peripheral flag before exception return.
- Shared vectors on the U585 (RM Table 186 [RM §22.3 pp.913-918]):
  - TIM1/TIM8: BRK+TERR+IERR on one vector; UP; TRG_COM+DIR; CC.
  - COMP1/COMP2 share vector 72. LSECSS/MSI_PLL_UNLOCK share 125 (reserved on rev X). DCMI/PSSI share 119 [RM §42.4 p.1703].
  - The RCC CSS is linked to NMI.
  - Each "global interrupt" ORs its peripheral's sources. LTDC: "four maskable interrupts logically ORed to two
    interrupt vectors" [RM §43.5 p.1720].

## 3. GPIO and EXTI

- IDR "captures the data present on the I/O pin at every AHB clock cycle" [RM §13.3.1 p.624; §13.3.9-11 pp.627-628].
  - The number of sampling stages (synchronizer depth) is silent. The repo's "+1 cycle" (GPIO-047) is a reconciler
    decision.
- Alternate-function input: Figures 45 and 48 draw "Alternate function input / to on-chip peripheral" as a branch from
  the Schmitt-trigger output, beside the IDR and not through it [RM §13.3 Fig. 45 p.623; §13.3.11 Fig. 48 p.628].
  - Any synchronizer on that path is silent.
  - Each peripheral does its own sampling. USART RX is oversampled by the receiver, and the start-bit logic is in
    usart_ker_ck [RM §66.5.7].
  - TIM inputs go through a "resynchronization circuit" (§5).
- Analog mode: Schmitt trigger off, its output forced to 0, IDR reads 0 [RM §13.3.12 p.629].
- EXTI input path (Fig. 102 [RM §23.3.1 p.922]): an asynchronous edge detector, then a hclk-clocked "rising edge detect
  pulse generator", then the pending registers (hclk).
  - The asynchronous detector is reset by "the clocked delay and rising edge detect pulse generator", which ensures hclk
    is awake before the reset [RM p.923].
  - Inputs are edge-triggered; "No glitch must be generated on these inputs" [RM §23.6.1 note p.926].
  - An edge during a register write does not set the pending bit [RM p.926].
- EXTI minimum pulse: PLEC = 20 ns min, "specified by design" [DS §5.3.17 Table 103 p.243].
  - The latency in hclk cycles from pin edge to RPR/IRQ is silent.
- EXTI interrupt to NVIC: RPIF/FPIF stays set until software writes 1, which drops the CPU interrupt, so the line is a
  level [RM §23.4 p.924].
  - Masked CPU events do not set RPR/FPR [RM p.922].
- EXTI to rxev: all CPU events are ORed into one signal. c_evt_exti is a high-level signal synchronous to hclk. The EVG,
  clocked by c_fclk (the CPU free-running clock), makes c_event, a pulse synchronous to the CPU clock, and returns
  c_evt_rst to clear c_evt_exti [RM §23.2 Fig. 101, Tables 187-188 p.920; §23.2.1 p.921].
- EXTI mux outputs exti[15:0] go to other peripherals (GPDMA triggers, USART triggers) "whatever the masking"
  [RM §23.3.2 p.923].

## 4. DMA request and acknowledge (peripheral and GPDMA)

- Signal direction:
  - USART tx/rx_dma, DAC, AES, SAES, HASH, MDF, ADF, SAI and UCPD list their DMA signals as "Input/output" or
    "request/acknowledge" [RM §66.5.2 p.2761; p.1448; p.1922; p.2016; p.3462].
  - TIM lists tim_upd_dma, tim_ccx_dma and tim_trgi_dma as "Output" only [RM §55.4.2 Table 558 p.2239].
- The one stated acknowledge mechanism, for CORDIC: "Each DMA request must be acknowledged, as a result of the DMA
  performing an access to the CORDIC_WDATA or CORDIC_RDATA register". A CPU access to that register asserts the
  acknowledge early and "may block the DMA channel" [RM §25.3 p.958].
  - In this case the acknowledge is the data-register access, not a separate wire.
- Level or pulse requests and handshake timing: silent in RM §17 for peripherals in general.
  - The GPDMA's own text: for a destination request, the first memory read is "gated by the occurrence" of the request
    [RM §17.4.11 p.721].
  - A request must not be assigned to 2 channels at once [RM p.721].
  - LPTIM1/2 update requests must be programmed as block requests (BREQ) [RM §17.3.4 Table 138 p.691].
- GPDMA triggers (TRIGSEL), unlike requests, are edge-detected (rising or falling, TRIGPOL).
  - One hit is memorized while a triggered transfer runs. A further hit is lost and sets TOF [RM §17.4.12 p.725, Fig. 69].
  - Trigger sources include EXTI lines, gpdmaX_chY_tc, tim2/tim15_trgo [RM §17.3.5 Table 139 pp.691-693].
- ES 2.2.4: the GPDMA, LPDMA, SPI, I2C and U(S)ART triggers named "rtc_wut_trg" are wired to the RTC wakeup *interrupt*
  instead, so they behave as a level until software clears the flag [ES §2.2.4 p.8].

## 5. Timer trigger outputs (TRGO) and inter-timer links

- tim_itr[15:0] inputs come from other timers' tim_trgo (and tim16/17_oc1, OTG SOF) [RM §55.4.2 Table 563 p.2240].
  - Used as a clock, an ITR input must be "below 1/4 of the tim_ker_ck clock" [RM Table 558 p.2238].
- MMS (what tim_trgo carries) [RM §55.5.2 p.2316]:
  - Reset (UG): delayed when the reset comes from the trigger input.
  - Enable (CNT_EN): delayed when gated by the trigger, unless MSM is set.
  - Update (UEV).
  - Compare Pulse: "a positive pulse when the CC1IF flag is to be set".
  - OCxREFC levels.
  - Encoder clock.
  - The pulse width of the Update and Compare Pulse outputs is silent.
- MMS = 010: "a rising edge is output on tim_trgo each time an update event is generated". The slave in external clock
  mode 1 counts on that rising edge [RM §55.4.23 p.2306].
- Timers with one channel (TIM16/17 oc1 as trigger): the pulse "must be programmed to be at least two clock cycles of the
  destination timer". Example: a destination 4x slower needs 8 cycles [RM §55.4.23 p.2306].
  - This is the consumer-side sampling requirement made explicit.
- Gated slave: "The slave timer counter clock is not synchronized with the master timer counter clock, this mode only
  affects the TIM_slv counter enable signal" [RM §55.4.23 p.2307].
- MSM = 1: "The effect of an event on the trigger input (tim_trgi) is delayed to allow a perfect synchronization between
  the current timer and its slaves (through tim_trgo)" [RM §55.5.3 p.2318].
  - The size of the delay is silent.
- External triggers on TI1, TI2 and ETR: "the delay between the rising edge ... and the actual reset/clock/stop of the
  counter is due to the resynchronization circuit" [RM §55.4.5 p.2258; §55.4.22 pp.2301-2304].
  - The cycle count is not in the text (only the waveform figures).
  - ETR: at most 1/4 of tim_ker_ck after resynchronization [RM p.2259; p.2189].
  - DS: fEXT on CH1-4 is at most fTIMxCLK/2; tres(TIM) is 1 tTIMxCLK [DS Table 125 p.274].
- ES 2.16.1: bidirectional break does not work for break pulses shorter than 2 tim_ker_ck periods [ES §2.16.1 p.28].
- LPTIM is asynchronous to TIMx; triggers across it add uncertainty [RM §11.4.13 p.500].

## What this means for a simulator (facts only)

1. Producer side, stated: the ENR gate (clock 2 bus cycles after the bit), the AWD output (2 ADC_CLK after the
   comparison), the EXTI EVG (a pulse synchronous to the CPU clock), and TRGO as a rising edge on UEV. Pulse widths of
   TRGO and Compare Pulse are unstated.
2. Consumer side, stated: the NVIC latches a pulse only if it spans a processor clock edge. TIM slaves need a trigger of
   at least 2 destination cycles and an ITR clock below ker/4. GPDMA triggers are edge-detected with one memorized hit.
   LPTIM writes cross after 3 kernel cycles (+4 APB for RCR).
3. Asynchronous crossings are named: kernel to bus in USART, SPI, LPTIM, ADC, MDF/ADF; TIM to ADC/DAC/LPTIM when their
   clock is not HCLK. ST describes their delay only as "uncertainty" or "jitter", except LPTIM (3 cycles) and SPI MISO
   (2-4 periods).
4. TIM bus and kernel clocks are one synchronous domain (integer ratio, same source). There is no crossing there.
5. ES 2.17.2 shows a kernel-to-APB crossing that loses an event when the APB clock is slower.
6. Unstated: the IRQ synchronizer from a peripheral to the NVIC; NVIC latency in Run mode; EXTI latency in hclk cycles;
   the IDR synchronizer depth; the AF-input synchronizer; the duration of HPRE/PPRE, SW and CCIPR switches and whether
   their muxes are glitch-free; RSTR entry and exit cycles; DMA ack timing, except CORDIC's "ack = data-register
   access".
7. Which NVIC lines are pulses is unstated. PM literally says "<reference required>". The RM peripheral tables describe
   flag-AND-enable levels cleared by software.
8. On the wire itself: no document assigns delay to a connection; every delay stated belongs to a producer register or
   a consumer synchronizer.
