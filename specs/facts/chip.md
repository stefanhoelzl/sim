# Fact base: the chip as it works (step 1 of 5)

Hardware facts only, no design. Target STM32U585 (Cortex-M33); scope tags say how far each fact reaches:
- **G**: general to MCU-class SoCs (any core's architecture). The tag is a judgment from the recurring pattern across
  the eight specs and the bus facts, not a vendor statement.
- **A**: Arm (Armv8-M / Cortex-M33 / AMBA AHB-APB). **ST**: STM32U585 or ST-specific.
- **MD**: a model decision recorded in the repo where the documents are silent (not hardware truth).
- **UNCLEAR**: sources disagree or are silent.

Short names for citations:
- HF: `specs/planned/reactive-state/hardware-facts.md:<line>`.
- MM: `crates/sim-board-stm32u585/spec/ref/memory-map.md:<line>`.
- TC: `crates/sim-board-stm32u585/spec/ref/timing-convention.md:<line>`.
- TN: `crates/sim-cortex-m/spec/ref/timing-notes.md:<line>`.
- EX: `crates/sim-cortex-m/spec/ref/exception-model.md` §n. SR: `crates/sim-cortex-m/spec/ref/system-registers.md` §n.
  CC: `crates/sim-cortex-m/spec/ref/u585-core-config.md` §n.
- Requirement IDs (`TIM-033`, `RCC-051`) live in `crates/sim-periph-stm32/spec/<p>/spec.md`. RCC-090 and later live in
  `rcc/spec-acceptance-boot.md`. Each requirement carries its RM0456 r7 page.

The time convention behind most instants (MD, approved by the human):
- An effect of the access itself (W1C, a data-register pop, TXE clear on a TDR write) acts in the access instant.
- Peripheral logic acts at the next kernel-clock cycle (the write crosses clock domains), unless the RM documents a
  delay.
- Flag to IRQ or DMA line: same cycle. Protocol events act at the RM sample point. Timeouts count from the end of the
  trigger. TC:67-86.

## 1. Peripheral state taxonomy

### 1.1 Per peripheral

Columns: (a) a register access; (b) time on which clock; (c) another peripheral or a pin; (d) reset or power.

**RCC** (ST; the clock and reset tree)
- State: oscillator on and ready bits (MSIS/K, HSI16, HSI48, HSE, LSE, PLL1-3), the SW/SWS switch, the HPRE/PPRE
  dividers, kernel-clock muxes, ENR gates, RSTR bits, reset-source flags (CSR), the CIFR ready flags.
- (a):
  - Plain storage for most bits (RCC-009). Set-only bits (RCC-006). Read-only RDY/SWS bits ignore writes (RCC-004).
  - CICR is write-1-to-clear for CIFR (RCC-076). RMVF clears the reset flags (RCC-073).
  - PLL config is locked while PLL1ON or PLL1RDY = 1 (RCC-104, RCC-105). PLL1ON and PLL1REN are held while PLL1 is
    sysclk (RCC-109, RCC-110).
  - MSIRGSEL gates the CSR range writes (RCC-007).
- (b):
  - Ready flags follow ON bits after a start-up time. The RM gives no instant; the datasheet gives typ/max bands. MD:
    `t_w` + 1 hclk (RCC-AB "Timing rule").
  - The ready flags clear 6 oscillator cycles after OFF (RCC-064..066). The LSESYSRDY rules count LSE cycles
    (RCC-095, RCC-096).
  - A clock line turns on at the start of the 2nd cycle of the peripheral's bus clock after the ENR write (RM0456
    §11.4.24 p.503; RCC-051) and off at the next hclk cycle (RCC-052, MD).
- (c):
  - PWR `dbp` gates BDCR writes (RCC-090). PLL1 locks only while its input oscillator is ready (RCC-100).
  - The switch to a source that is not ready waits until the source becomes ready (RCC-107, RM §11.4.9 p.498).
  - The HSE CSS fails over to another clock and raises the NMI (RCC-083).
  - Reset sources (NRST pin, IWDG, WWDG, BOR, SYSRESETREQ) set the CSR flags (RCC-074, RCC-075).
- (d):
  - A system reset restores everything except the CSR reset flags and the backup domain (RCC_BDCR).
  - The backup-domain reset (BDRST, or VBAT+VDD off) resets LSE, RTC, TAMP, the backup registers, RCC_BDCR, and
    PWR_BDCR1 (MM:41-46).
- Outputs: every clock line (frequency or off) and every peripheral reset, which is the system reset OR its RSTR bit
  (RCC-077, RCC-088).

**PWR** (ST)
- State: REGSEL with REGS, VOS with VOSRDY/ACTVOS, BOOSTEN with BOOSTRDY, DBP, SVM storage.
- (a): storage; read-only status ignores writes (PWR-017, PWR-029).
- (b): REGS, ACTVOS, and BOOSTRDY change after the regulator transition time. The datasheet bands are not instants
  (DS13086 Table 76). MD: `t_w` + 1 hclk (PWR-015, PWR-019, PWR-021, PWR-023).
- (c): the `dbp` output feeds the RCC (BDCR) and other backup-domain targets (PWR-026). VOS and boost limit the legal
  clock ranges (RM §11.8.9 p.526; PWR-026 notes no boost line to the RCC: HW-CHECK).
- (d):
  - A transition started before the bus clock stops completes while the bus clock is off (PWR-005).
  - The backup-domain registers survive a system reset (PWR-035).
  - Register access costs +14 AHB cycles (HF:192).

**FLASH** (ST)
- State: ACR (LATENCY 0..15, PRFTEN, LPM, SLEEP_PD), keys, locks, status flags, program/erase engine, option bytes.
- (a):
  - ACR is storage, readable in the write instant (FLASH-005).
  - A wrong key sequence gives a bus error, a HardFault, and a lock until reset. Program errors only set flags
    (HF:151-152).
  - A write to NSCR while BSY stalls the bus (HF:185).
- (b): program and erase run for real time: a quad-word takes 118 us, a page erase 1.5-2.4 ms. Reads of a busy bank
  stall (HF:184).
- (c): LATENCY must suit HCLK and VCORE (RM Table 54/55). Too few wait states read wrong data, and no check exists
  (HF:181, FLASH-006).
- (d): system reset (FLASH-009). Bank power-down wake-up takes at least 5 us (HF:186).

**ICACHE** (ST)
- State: EN, WAYSEL, the invalidate engine (BUSYF, BSYENDF), IER, the hit/miss monitors, 4 remap regions (CRRx), and
  the tag and data arrays (8 KB, 2-way, 16 B lines).
- (a):
  - CACHEINV and EN 1->0 start an invalidate. FCR is write-1-to-clear for BSYENDF.
  - CRRx address fields and WAYSEL are locked while EN = 1 (ICACHE-007, ICACHE-012..015, ICACHE-022).
- (b): the invalidate lasts an unstated time (UNCLEAR); while it runs every access is noncacheable (HF:203). MD: 0.
- (c): every C-AHB fetch and code-region load passes it. Hit, miss, bypass, and remap depend on the MPU attribute and
  the content (HF:121).
- (d): reset launches an automatic invalidate: SR = 0x1, then 0x2 (ICACHE-011). It has no RCC enable bit and is
  clocked by the C-AHB bus clock.
- IRQ: BSYENDF and BSYENDIE drive NVIC 107 (ICACHE-019).

**GPIO** (G pattern, ST layout)
- State per pin: MODER, OTYPER, OSPEEDR, PUPDR, AFR, ODR, the LCKR lock state machine, and IDR (sampled pin level).
- (a):
  - BSRR and BRR are write-only set/reset strobes (BSRR set wins) that change ODR (GPIO-031..037).
  - LCKR is a 3-write key sequence; the lock lasts until reset and needs word accesses (GPIO-062..065).
  - DMA writes to BSRR act as CPU writes do (GPIO-039).
- (b): a drive change appears at `t_w` + 1 AHB cycle (GPIO-042, MD). IDR is sampled every AHB cycle, so a pin change
  at t_e is visible from t_e + 1 c (GPIO-047).
- (c):
  - The pin drive is resolved with external parties (Strong, Weak, Released; pull-ups).
  - In AF mode the peripheral drives the pin and gets the input (GPIO-060, GPIO-061, stub). Analog mode reads 0
    (GPIO-046). An EXTI tap exists.
- (d): reset values are not zero (debug pins pulled). IDR at reset = 0x0000_A000 on port A (GPIO-048).

**TIM2-4** (G pattern, ST detail)
- State: CNT (32-bit), the prescaler counter, PSC and PSC_buf (shadow), ARR and ARR_act (shadow), the CR1 enables
  (CEN, ARPE, UDIS, URS), SR flags, DIER, and the held DMA request; in stub, CCR channels, triggers, encoder.
- (a):
  - A CNT read returns the count at the read instant; a CNT write applies at once (TIM-028, TIM-029).
  - SR is rc_w0 (write 0 to clear); a read does not clear it (TIM-018, TIM-053).
  - EGR.UG clears CNT and the prescaler, loads the shadows, and sets UIF unless URS or UDIS (TIM-044..048).
  - CEN acts 1 kernel cycle late, as the RM documents (TIM-022, TIM-030).
  - An ARR write with ARPE = 0 applies at `t_w` + 1 k; with ARPE = 1 at the next UEV (TIM-041, TIM-042).
- (b):
  - CNT += 1 every (PSC_buf+1) kernel cycles. The overflow at ARR_act is the update event (UEV). It reloads the
    shadows and sets UIF (TIM-023..025, TIM-043, TIM-050).
  - ARR = 0 blocks the counter (TIM-027). With the kernel clock off it holds (TIM-032).
  - A frequency change keeps the elapsed cycles and rescales the rest (TIM-033).
- (c): the kernel clock comes from the RCC (x2 when the APB prescaler is not 1, RCC-062). The UEV raises `upd_dma`,
  held until the GPDMA acknowledges (MD, ESC-1; TIM-060..064). Triggers, ITR, ETR, and channels are stub.
- (d): the reset input restores everything and drops the held request (TIM-011).

**USART1/3, UART4** (G pattern, ST detail)
- State:
  - CR1-3 (UE-protected fields), BRR, PRESC, RTOR.
  - The transmitter: TDR or the 8-entry TXFIFO, the shift register, idle/break state.
  - The receiver: sampling state, the shift register, RDR or the 8+1 RXFIFO with per-character error status.
  - ISR flags; the timeout counter; DMA request lines.
- (a):
  - A TDR write clears TXE/TC. An RDR read pops and clears RXNE. ICR is write-1-to-clear (USART-014, USART-044,
    USART-066).
  - RQR holds request strobes (USART-016). Writes to UE-protected fields are ignored while UE = 1 (USART-012).
  - A UE clear stops at once and resets ISR (USART-017, USART-018). Error flags are sticky (USART-015).
  - The APB bridge turns 8/16-bit accesses into 32-bit; any lane of an RDR read pops (USART-118).
- (b):
  - On `usart_ker_ck` / PRESC: Tbit = BRR kc (OVER8 = 0) (USART-021..023, USART-126).
  - TXE sets when TDR moves to the shifter. TC sets at the end of the last stop bit (USART-045..047).
  - RXNE sets at the stop-bit center sample (USART-065). IDLE sets after one idle frame (USART-074). RTOF sets after
    RTO bit times (USART-077).
  - A clock change or stop mid-character corrupts that character. The RM is silent; MD (USART-127..143).
- (c):
  - The RX line from a partner. The kernel-clock mux sits in the RCC.
  - `dma_tx` is the level TXE·DMAT; `dma_rx` is RXNE·DMAR. The DMA data access clears them; no acknowledge is needed
    (USART-087..089). DDRE masks the request on errors (USART-090).
- (d): reset input (USART-117). The registers stay accessible without the kernel clock (USART-020).

**GPDMA1** (G pattern, ST detail)
- State per channel (16):
  - Configuration: CR, TR1, TR2, BR1, SAR, DAR, LLR.
  - Running values: BNDT, SAR, DAR, the FIFO (8 B on ch 0-11, 32 B on ch 12-15).
  - Lifecycle EN/SUSP/IDLE; sticky flags (TCF, HTF, DTEF, USEF, SUSPF, ULEF, TOF).
- Global state: arbitration pointers and the request synchronizers.
- (a):
  - The EN write validates the configuration (USEF, no transfer) and starts the channel (GPDMA-040..044).
  - Configuration is locked while EN = 1 (GPDMA-023). FCR is write-1-to-clear (GPDMA-031).
  - SUSP takes effect at the next slot. RESET aborts only in a steady state (GPDMA-100..103).
  - BNDT, SAR, and DAR read the running values at every instant (GPDMA-056).
- (b): beats only on edges of `gpdma1_hclk`. MD: one access per slot over the whole GPDMA; a beat is one read slot
  and one write slot (GPDMA-050..052, HF:207). Clock off keeps the state; a frequency change rescales (GPDMA-010).
- (c):
  - 126 request lines, selected by REQSEL (GPDMA-011, GPDMA-070). A rise at t is seen from the next slot; there is no
    edge memory (GPDMA-072).
  - An acknowledge goes back per destination write (MD, GPDMA-075).
  - It is a bus master on two ports (SAP, DAP) with channel privilege and security (GPDMA-084, GPDMA-018). A bus
    error stops the channel with DTEF (GPDMA-095..097).
- (d): reset makes every channel idle without flags (GPDMA-009).

### 1.2 Recurring classes of state and change (G)

| Class | Examples | What changes it |
|---|---|---|
| Configuration storage | MODER, CR1 fields, CxTR1, ACR, BRR, VOSR | bus write; sometimes locked by a state (UE, EN, PLLON, LCKR, EN of ICACHE) |
| Shadow / preload pair | PSC to PSC_buf, ARR to ARR_act | write to the preload; copy at an event (UEV, UG) or after a delay |
| Write-strobe (no storage) | BSRR, BRR, EGR.UG, RQR, ICR, FCR, CICR, CACHEINV, STIR, ICSR SET/CLR | bus write acts at once, reads 0 |
| Sticky event flag | UIF, TCF, IDLE, ORE, CIFR.*RDYF, BSYENDF, COUNTFLAG | set by a hardware event; cleared by W1C, rc_w0, a data access, or a read (COUNTFLAG) |
| Derived status (mirror) | TEACK = TE, REACK = RE, ACTVOS = VOS, SWS = SW, MISR = OR of the IRQ terms | a function of other state, maybe delayed |
| Ready-after-delay flag | MSISRDY, PLL1RDY, HSI48RDY, LSERDY, VOSRDY, BOOSTRDY, REGS | an ON bit plus a physical settle time |
| Free-running counter | TIM CNT, SysTick CVR, DWT CYCCNT, RTC | a clock; its value is a function of time between writes |
| Protocol engine (FSM + queue) | USART TX/RX, GPDMA channel, flash program/erase, the ICACHE invalidate | starts on a write or a request; steps on its clock; ends with a flag |
| Data FIFO with read side effect | RDR/RXFIFO, TDR/TXFIFO, GPDMA FIFO | push or pop by a bus access or by the engine |
| Output line (level) | IRQ = OR(flag AND enable), DMA request, pin drive, clock line, reset line, `dbp` | a pure function of state, or a held request until ack |
| Input line | pin level, RX line, DMA ack, request lines, kernel clock, reset | another block; sampled on the receiver's clock |
| Power or backup domain | BDCR, backup registers, reset flags | survive the system reset; reset only by the domain reset |

The same sources recur in every peripheral (G):
- One bus clock gates register access, and a separate kernel clock times the logic. They differ for TIM (x2) and USART
  (mux), and the kernel clock can be off while the registers stay accessible (USART-020, TIM-032).
- One reset input, from the reset controller as system reset OR the per-peripheral reset bit (RCC-088).
- IRQ lines are levels and DMA requests are levels or held requests.

## 2. Register values against time

| Kind | Examples | Fact |
|---|---|---|
| Pure function of time between events | TIM CNT (`CNT = f(t)` from the last write, UG, or UEV; TIM-028); SysTick CVR (24-bit down-count, reload at 0; SR §4); DWT CYCCNT (+1 per core cycle; SR §7); GPDMA BNDT/SAR/DAR (one step per beat at known slots, SWREQ; GPDMA-052, GPDMA-056) | piecewise linear in the cycles of one clock; breaks at writes, clock changes, and events |
| Status bit flipping at a computable instant | UIF at the overflow; TXE and TC at frame boundaries; RXNE at the sample point; IDLE and RTOF after N bit times; RDY flags at `t_w` + delay; GPDMA TCF/HTF at the last or half beat | computable once the inputs are fixed; RX flags also depend on partner input |
| Pure storage | most configuration fields; FLASH_ACR (FLASH-004); ICACHE CRRx (ICACHE-021); PWR UCPDR/SVMCR | the value is the last write, masked |
| Read with side effect | USART RDR (pops and clears RXNE; USART-066); SysTick CSR (a read returning COUNTFLAG = 1 clears it, a debugger read does not; SR §4); DHCSR.S_RESET_ST (clear on read; `debug.md:53`); FDCAN PSR (HF:228) | a read changes state, so it is never free to repeat |
| Read that stalls | FLASH while it programs or erases; NSCR while BSY; HASH, AES, CORDIC data; OCTOSPI memory-mapped (HF:184-205) | the access completes at a later event |
| Value from an external input | GPIO IDR (sampled pin, +1 cycle; GPIO-047), ISR.CTS | a function of another block's output |

A firmware fact bears on this split: firmware reads far more than it writes, 500:1 (Zephyr) to 7,000:1 (embassy)
(HF:237-240).
- Pattern A, flag polls: about 2,400 reads per character at 115,200 baud (HF:225).
- Pattern B, progress counters: about 95 % of the corpus MMIO (HF:226).
- Some timeouts count loop iterations, not time, so a flag that is late breaks firmware (HF:237-238).

## 3. Clock tree and reset

- **Clock tree (ST).** MSIS 4 MHz at reset is sysclk (RCC-040). sysclk / HPRE gives hclk, the clock of the core, AHB,
  memories, and DMA (RCC-041). hclk / PPRE1..3 gives pclk1..3 (RCC-042).
  - Timer clocks are pclk while PPRE = 1, else 2 x pclk (RCC-043, RCC-062).
  - The SysTick reference is hclk/8, LSI, or LSE (RCC-044, RCC-072). Kernel clocks are muxed per peripheral by CCIPR
    (RCC-045, RCC-071).
  - PLL1: F = Fin / (M+1) x (N+1) / (R+1) (RCC-102).
- **Gating (G).** Every peripheral clock has an ENR bit. Accessing a peripheral whose clock is off is "not supported";
  the answer is unstated (UNCLEAR; MD: RAZ/WI without bus error, RCC-119; HW-CHECK).
  - The clock is active 2 bus-clock cycles after the enable (RM0456 §11.4.24 p.503).
  - Some blocks have no enable and run on the bus clock: ICACHE (ICACHE terms) and the core-private blocks.
  - The bus-disable bits switch off a whole bus (RCC-081).
- **Clock switch (ST).**
  - The switch to a source that is not ready waits until it is ready (RCC-107).
  - The clock in use cannot be stopped: clearing HSION/HSEON/PLL1ON is ignored (RCC-070, RCC-109).
  - HPRE/PPRE writes apply at `t_w` + 1 old hclk (RCC-060, RCC-061, MD).
  - RCC_CFGR1-3 accesses take 0-2 wait states during a switch and 0-15 during a prescaler update (HF:194).
- **What a clock change does to running blocks (G):**
  - Counters keep their elapsed cycles and run on at the new rate (TIM-033, GPDMA-010).
  - Clock off freezes the count; resume continues (TIM-032).
  - A serial character in flight is undefined in the RM. MD: it ends corrupted (USART-127..143).
  - A PLL whose reference changes while locked has no documented unlock behavior (UNCLEAR; RCC-102 HW-CHECK).
  - SysTick on hclk/8 changes rate with hclk (RCC-044).
  - Flash wait states and VOS must be raised before a higher clock. Hardware does not check this; it gives wrong data
    (HF:181).
- **Reset (G, ST detail):**
  - A system reset restores every register except the RCC_CSR reset flags and the backup domain (MM:41-46).
  - A per-peripheral reset is the RSTR bit OR the system reset (RCC-077, RCC-088). It acts whether ENR is 0 or 1
    (MD: the RM is silent).
  - Reset sources are the NRST pin, IWDG, WWDG, BOR, SYSRESETREQ, option-byte load, and illegal low-power entry
    (RCC-074).
  - The core reset loads SP from vector 0 and PC from vector 1 (EX §13).
  - After reset the ICACHE runs an automatic invalidate (ICACHE-011).

## 4. Memory access path

**Masters and ports (ST; G pattern: several masters with different reach)** (HF:29-43):
- Core:
  - C-AHB (code region < 0x2000_0000) goes through ICACHE. Its fast 128-bit master1 reaches FLASH over a private path
    and SRAM1-3 via the code aliases. Its slow 32-bit master2 reaches OCTOSPI and FSMC remaps.
  - S-AHB (0x2000_0000 and up) has 3 matrix ports and DCACHE1 for external memory.
  - The PPB is internal, not on the matrix (A; TN:131-133).
- DMA masters:
  - GPDMA1 has two ports reaching every slave. LPDMA1 reaches only the SRD domain (SRAM4, AHB3, APB3).
  - DMA2D and the SDMMC IDMAs reach memory only.
- The debugger enters through the core's D-AHB: no MPU, its own attributes (HF:36).
- DMA never passes ICACHE or DCACHE1 (HF:109). DWT watches core accesses only (HF:109-110).
- The core has at most one access in flight per port. Exception entry fetches the vector on C-AHB in parallel with
  stacking on S-AHB (HF:51-52).

**Interconnect (ST; G pattern):**
- The bus matrix has round-robin per slave row. Different rows run in parallel. A fast multiplexer gives 0 cycles,
  other rows at least 1 cycle per access (HF:73-91).
- The SRD matrix is a second interconnect. Cycle costs of arbitration are unstated (UNCLEAR, HF:89-90).
- AHB to APB bridges (3) are synchronous at PCLK = HCLK/1..16. The latency in PCLK cycles is unstated (UNCLEAR,
  HF:191).
- The bridge turns an 8/16-bit access into a 32-bit one with the data duplicated on all lanes, so the peripheral
  always sees a word (MM:49-51; HF:132).

**Middleware in path order** (HF:98-107):
- C-AHB: IDAU+SAU, MPU, ICACHE, then FLASH (security, LATENCY, read buffer, prefetch, ECC) or SRAM (MPCBB, RAMCFG wait
  states and ECC).
- S-AHB: IDAU+SAU, MPU, the demux, the matrix, then MPCBB/RAMCFG for SRAM, or for peripherals the RCC clock gate,
  the TZSC firewall, and the APB bridge.
- DMA: channel attributes, the matrix, the target guard, the clock gate, the bridge. No SAU, MPU, or cache.
- Core-side guards (IDAU, SAU, MPU, default-map XN) are A; MPCBB, MPCWM, TZSC, flash security, and RAMCFG are ST.

**Latencies (cycles)** (HF:179-209):

| Target | Latency |
|---|---|
| flash read | `LATENCY`+1 HCLK per 128-bit line; prefetch only with >= 1 WS |
| ICACHE | hit 0 WS; a miss costs one word from the target, critical word first |
| SRAM | `WSC` WS (0 up to 160 MHz in range 1); SRAM3 ECC sub-word write = `WSC`+2 |
| SRAM erase | stalls N = words cycles |
| PWR registers | +14 AHB |
| RCC_BDCR | 0-3 WS |
| OTFDEC | up to 11 AHB per keystream |
| OCTOSPI memory-mapped | external phases; stalls until the data arrives |

- Unaligned accesses split into 2 or more aligned AHB transfers; the cost is unpublished (TN:129-130).
- The M33 has no published cycle table (TN:95-111).
- Exception timing is taken from the M4 interim: 12 cycles entry, 10 return, 6 tail chain, 29/27 with FP
  (`approx:m4`, TN:167-175).

**Error responses** (HF:143-172):

| Cause | Answer |
|---|---|
| SAU/IDAU | SecureFault, no bus transfer |
| MPU or default XN | MemManage (MMFAR) |
| TZSC/MPCBB/MPCWM data | silent RAZ/WI plus a TZIC event, no bus error |
| fetch from a secure or blocked area | bus error |
| flash security | fetch bus error, read RAZ, write ignored plus WRPERR |
| OCTOSPI/FMC misconfig | AHB error |

- The core takes a precise BusFault (BFAR) on load/store. On a fetch it faults only when the instruction issues. The
  M33 has no imprecise bus error (HF:165-166).
- Stacking faults are STKERR/UNSTKERR/LSPERR. A vector-fetch fault is HardFault VECTTBL (HF:167-168).
- DMA stops the channel with DTEF. The debugger gets STICKYERR, with no core fault (HF:169-172).
- UNCLEAR answers (HF:245-251): a reserved address or no crosspoint; clock off; peripheral in reset; SRAM powered
  down.

**Static vs run-time properties:**
- Static per address region:
  - The route (which slave, which bridge or bus, which master can reach it at all) and the bus width conversion.
  - The default-map memory type and XN. Whether ICACHE or DCACHE lies on the path. The secure/nonsecure alias split
    (IDAU).
  - (HF:80-87, 117-120; MM:52-58)
- Run-time, register-configured: the MPU and SAU regions, ICACHE EN and remap, flash LATENCY and PRFTEN, SRAM WSC,
  the RCC clock gates, the TZSC/MPCBB/GTZC security config, PCLK dividers (APB latency), and flash bank power-down.
- Run-time, by history or content: cache hit or miss, the flash prefetch and read buffer, a busy target (program,
  erase, invalidate, crypto busy), the bus-matrix last-master fast path, arbitration against other masters
  (HF:190-205).

## 5. Interrupts and DMA

- **Peripheral to NVIC (G pattern; A rules):**
  - Each peripheral drives level lines: IRQ = OR(flag AND enable), changing with the flag (TIM-054, USART-086,
    GPDMA-091).
  - Line numbers: USART1..UART5 61-65, TIM2-4 45-47, GPDMA ch 29-36/80-87, RCC 9, ICACHE 107. Line 133 is the
    highest SVD value; 4 priority bits (SR §2).
- **NVIC rule (A):**
  - A line pends while HIGH and the interrupt is inactive, or on a LOW to HIGH change while active. Pending is sticky
    until entry or ICPR.
  - A disabled interrupt still pends. Return re-samples a level that is still high.
  - A pulse needs at least one processor-clock edge to latch. The U585 has no WIC (EX §14).
- **Priority (A):**
  - Group priority from PRIGROUP. Preemption needs a strictly lower group value. Ties go by subpriority, then
    exception number.
  - BASEPRI, PRIMASK, and FAULTMASK boost the execution priority (EX §2, EX §11).
  - Interrupts are taken at instruction boundaries. Multi-cycle LDM/STM/DIV are interruptible unless DISMCYCINT
    (TN:123-124).
  - Sleep: WFI wakes on an interrupt that would preempt with PRIMASK treated as 0; WFE wakes on an event or SEVONPEND
    (EX §12).
- **Peripheral to DMA (G pattern, ST numbering):**
  - 126 request lines, one per source, selected by the channel's REQSEL (usart1_rx 24, tx 25; tim2/3/4_upd 60/65/71;
    GPDMA-011).
  - Level requesters (USART) drop the request when the DMA's data access clears the flag (USART-089).
  - Event requesters (TIM UEV) hold it until an acknowledge (MD ESC-1; the RM gives no handshake detail;
    TIM-060..064).
  - The GPDMA sees a rise at t from the next slot, with no edge memory (GPDMA-072).
  - With a source request, each request moves one item. With a destination request, the first read waits for the
    request and later reads prefetch up to half the FIFO (GPDMA-073, GPDMA-074).
- **Beat structure (ST; numbers MD):**
  - A beat is a read at SAR (sw bytes), then the FIFO, then a write at DAR (dw bytes) with width conversion. BNDT
    counts down per read (GPDMA-051..056).
  - Arbitration: PRIO 3 is fixed priority with round-robin inside; PRIO 0-2 use weighted round-robin (1/4, 3/4 and
    similar shares). Re-arbitration after every single or burst (GPDMA-080..083, HF:211-213).
  - Ports are arbitrated separately (GPDMA-085).
  - TCF at the last write, HTF at half the block (GPDMA-057, GPDMA-058).
- **DMA to peripheral timing (G):** a DMA access to TDR, RDR, or BSRR has the same side effects as a CPU access
  (USART-089, GPIO-039). It goes through the clock gate and the bridge but not the MPU (HF:105).

## 6. The core's own memory traffic (A, with U585 placement)

- **Exception entry:**
  - Pushes 8 words (R0-R3, R12, LR, return address, RETPSR; 0x20 B) at SP-0x20, aligned down to 8. RETPSR bit 9
    records the realignment (EX §4-5). With FPCA it pushes S0-S15 and FPSCR (0x68 B), lazily (space only, FPCAR set)
    when LSPEN = 1 (EX §6).
  - The store order is not architected (EX §5). A stacking fault may abandon the rest (EX §9). Stacking runs on S-AHB
    (SRAM).
  - Vector read at VTOR + 4n (privileged, default map; EX §4, SR §5). On the U585, VTOR resets to 0x0800_0000 (flash,
    C-AHB) (MM:9-13). The vector fetch overlaps stacking (TRM §2.7.1; HF:51).
- **Tail chain:** no pop or push, only a vector fetch (EX §9). Late arrival reuses the started stacking (EX §9).
- **Return:** pops the frame (8 or 26 words). A lazy FP save occurs on the first FP instruction in the handler (EX §6,
  §8).
- **Stack limits:** MSPLIM and PSPLIM give STKOF; stores below the limit are skipped (EX §10).
- **PPB / SCS** (0xE000_0000-0xE00F_FFFF): inside the core, never on the matrix, always the default map; a fetch from
  it is IACCVIOL (SR §1, SR §5).
  - Side effects act when the access completes. A DSB waits for completion; an ISB makes the effect visible (SR §1).
  - Most registers are word-only. SHPR, IPR, and CFSR allow bytes (SR §1).
  - An unprivileged access faults unless allowed (STIR with USERSETMPEND). The NS alias 0xE002xxxx is RAZ/WI without
    TZ (SR §1).
  - Blocks: NVIC (ISER/ICER/ISPR/ICPR are write-1 set/clear, IABR, IPR), SCB (CPUID, ICSR, VTOR, AIRCR, SHPR, CFSR),
    SysTick, the MPU (8 regions, 32 B granularity; CC §5), the FPU (CPACR, FPCCR reset 0xC000_0000), DWT, and debug
    (DHCSR) (SR §2-7).
- **Time-based core state:**
  - SysTick is a 24-bit down-counter on the core clock or the reference clock (U585: HCLK/8 at reset, CLKSOURCE = 0;
    CC §2). It stops in debug halt and in Stop modes.
  - CYCCNT counts core cycles.
- **Exclusive monitor:** local only, granule = the whole address space (TN:134-135). UNCLEAR: whether a DMA write
  clears it, and whether a global monitor exists (HF:281-282).
- **TZEN = 0 (ST):** the core behaves as having no Security Extension (`tzen0.md` Conclusion), so there is one MPU
  bank and every address is nonsecure.

## Open points most relevant to a design (all UNCLEAR in the sources)

- The answer to an access with the clock off, in reset, to a reserved address, or without a crosspoint (HF:245-251).
- APB, matrix, and SRD cycle counts; the M33 pipeline, fetch width, and exception cycles (HF:265-268; TN:177-179).
- Oscillator, PLL, and regulator settle times are typ/max bands, not instants. The repo uses `t_w` + 1 hclk (RCC-AB).
- Cache invalidate duration; TrustZone in the cache tags (HF:272-276).
- A clock change mid-character or mid-transfer, and a PLL reference change while locked (USART-127 and later;
  RCC-102).
- The DMA acknowledge for event requesters is not described in RM0456 (HF:209; TIM-060).
