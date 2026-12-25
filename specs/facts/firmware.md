# Facts: how firmware accesses peripherals and memory, and what it observes

Step 1 fact base for the ground-up redesign. Describes firmware, not mechanisms. Every fact has its source.
Marks: **[M]** measured (a count or Ir from a run), **[S]** from source code or a document, **[E]** estimate by
this file's author (derivation given).

Short names for sources:
- `HF` = `specs/planned/reactive-state/hardware-facts.md` (repo)
- `BR` = `4aadb1006:legacy/tools/bench/README.md`, `PB` = `tools/gate/perf-baseline.json`, `BM` = `docs/benchmarks.md` (repo)
- `PS` = `specs/planned/reactive-state/promises.md`, `RS` = `specs/planned/reactive-state/README.md` (repo)
- `PAT` = the analysis behind HF's catalog, not in the repo, from the reactive-state session's scratchpad:
  `<reactive-state session scratchpad>/periph-tree/patterns.md`
  (15 open-source projects, 579 access sites; 7 running scenarios, 218 sites). Same directory: `sites_report.txt` (`SR`).
- `RL` = `.../a44438ed-5cd3-41b9-88ed-7fd626bb1217/scratchpad/real-load.md`: corpus images run 100 ms simulated on the
  sim (study branch, 2026-11), with per-register counters.
- `ZE` = `cache/src-aside/zephyr-f319e58b88aec714/zephyr/` of the [tool cache](../../env/README.md#tool-cache), `EM` = `.../embassy-a5f221d6b02271f8/`,
  `CU` = `.../stm32cubeu5-da34904d4fb48a1b/Drivers/STM32U5xx_HAL_Driver/Src/` (pinned corpus sources).

Caveat on cost numbers: HF and RS quote Ir figures from before phase 1b (P1 about 460 Ir, P2 1 180, P3 490, P4 610 per
access; RS:12-16, HF:225-229). The committed baseline `PB` is newer (2026-11-13, commit b9b3060dd; the 2026-11-12
commit says "P1 -53 %"). Both are given below; per-access figures from `PB` are divided by this file's author.

## 1. The catalog of access patterns

Plain memory load, for scale: **[M]** about 9 Ir per JIT word load from RAM: `PB:6-7`
`fast_path_load/loop_with_32_loads` 307 378 minus `loop_with_0_loads` 18 378, over 32 000 loads
(`crates/sim-engine/benches/workloads/mod.rs:68-77,218-233`: 1 000 iterations x 32 `LDW`). Interpreted: about 249 Ir
per load (`PB:9`, 7 964 398 / 32 000). CoreMark costs 5.26 Ir per guest cycle in total **[M]** (PAT:96); `PB:18`
211 297 Ir per 40 000 guest cycles = 5.3 Ir/cycle.

Per-workload figures from `PB` (whole loop per MMIO access, loop overhead included) **[M]/[E derived]**:

| Workload | Ir per iteration (`PB`) | Unit (BR:31-54) | Ir per MMIO access, incl. loop |
|---|---|---|---|
| P1-uart-tx | 6 055 516 | 1 ms, 26 663 MMIO | about 227 (HF/RS older: 460 per poll read) |
| P2-timebase | 18 186 683 | 1 ms, 33 618 MMIO, 10 SysTick exceptions | about 541 (older: 1 180) |
| P3-isr-status | 4 159 215 | 1 ms, 100 IRQs, 1 000 MMIO | (P3 - S3-timer) / 1 000 = about 786 per status read (older: 490) |
| P4-gpio-bitbang | 32 155 924 | 1 ms, 34 287 MMIO writes | about 938 (older: 610) |
| S2-const | 42 490 009 | 1 ms, 49 656 MMIO | about 856 |
| S2-ptr | 31 808 077 | 1 ms, 36 925 MMIO | about 861 |
| S3-timer | 3 373 578 | 1 ms, 100 IRQs | about 33 700 per interrupt with WFI between |
| S3-multitimer | 5 596 311 | 1 ms, 100 + 40 + 16 IRQs | about 35 900 per interrupt |

So one MMIO access today costs **25x to 100x** a plain RAM load (about 227-938 vs 9 Ir) **[E derived]**.

The catalog (HF:225-240, PAT:26-61; "how often" is from the analyzed sources **[S]** unless marked):

| | What firmware does | Address, dir, width | How often | Cost today |
|---|---|---|---|---|
| A flag poll | loops on a status bit hardware sets later: USART TXE/TC/TXFNF, FLASH BSY, ADC ADRDY/EOC, RNG DRDY, PLL RDY, I2C/SPI flags, FDCAN IR.TFE, DMA2D CR.START (LVGL, `lvgl src/draw/dma2d/lv_draw_dma2d.c:467`) or ISR.TCIF (Cube's `HAL_DMA2D_PollForTransfer`, `CU/stm32u5xx_hal_dma2d.c:1415-1530`), GPDMA IDLEF, SPI TXP; also whole repeated transactions (OCTOSPI RDSR) | constant address (one register per loop), read, 32-bit; value constant for long runs then changes once | 2 400 reads per character at 115 200 baud; FDCAN 3 750-5 700 per frame; SPI frame flush about 770 000; OCTOSPI erase 400-475 k reads + 275 k writes per 4 KB sector; DMA2D 1 200 per fill, 6 000 per blend (PAT:27-32) | P1, see table |
| B progress counter | reads a free-running counter: SysTick CVR+CSR, TIM CNT, LPTIM CNT, DWT CYCCNT, DMA BNDT for circular RX | constant address, read, 32-bit; value differs on every read | 95 % of the corpus MMIO (Zephyr `elapsed()`); SysTick CVR 135-197 k reads per 100 ms [M, RL:31-32]; TIM CNT up to 430 k reads/s (ODrive) | P2 |
| C status re-read in ISR | ISR reads status/enable registers once or several times: TIM SR (8 per IRQ in F1/F4 HAL), GPDMA CxSR (7), OTG_FS (34), FDCAN (12), RNG SR (4 per DR) | constant base per handler; read, then often a W1C/rc_w0 write | per interrupt | P3 |
| D data with side effect | one access per data item: USART RDR/TDR, ADC DR, I2C/SPI DR, OCTOSPI DR, OTG FIFO windows, SDMMC FIFO, CAN RAM, FDCAN PSR read-clear | constant address, read pops / write pushes; 8/16/32-bit | OTG 16 accesses per 64-byte packet; CAN 4-66 per frame | about 229 Ir learned route before the model; 600-613 Ir per access in S2 (HF:228) |
| E write stream | writes without reads: GPIO BSRR/BRR bit-bang, CCR updates, IWDG KR in idle, NVIC ICER/ISER per main-loop pass | constant address, write, 32-bit | display bit-bang about 260 k writes per frame; soft SPI about 120 per word; TinyUSB about 1 800 accesses per idle ms | P4 |
| F DMA reprogrammed per op | 12-30 register accesses per transfer | constant base, mixed R/W | Zephyr SAI 27 R + 12 W per block; SPI display about 60 transfers per frame; Zephyr ADC 28 R + 38 W per sequence, one DMA block per sequence, not per sample (`ZE/drivers/adc/adc_stm32.c:1298-1326, 914-968`) | not measured as a pattern |
| G timer-tied control loop | ISR at 8-30 kHz reads TIM SR/CR1.DIR, ADC JDR/DR, encoder CNT or SPI, writes 3-6 CCR and BDTR | B+C+D+E combined | ODrive, VESC, moteus, SimpleFOC | not measured |
| H hardware without CPU | PWM pins 16-70 kHz, encoder counting, timer->ADC per PWM period, circular ADC->DMA, DMA writing peripheral registers, LPBAM chains, bulk DMA, OCTOSPI auto-polling | DMA/peripheral internal | VESC 375 k transfers/s; SD 512 B per block; audio 8 KB per half buffer; display about 300 KB per frame | DMA beat: read 131 Ir, peripheral write 1 075 Ir; memory copy 7 677 Ir per 4 KB (HF:232, PAT:99-100) |
| I edge IRQ at high rate | EXTI per encoder/step edge, about 7 accesses each | constant | about 400 k/s (SimpleFOC) | not measured |
| J level IRQ stays asserted | handler re-enters until hardware event: OCTOSPI FTF one byte per IRQ; SDMMC TXFIFOHE | | 4 097 IRQs per 4 KB; SDMMC about 500 empty entries per block (UNCLEAR) | not measured |
| K memory window | data loads from OCTOSPI memory-mapped; no analyzed source executes from it | run-time address (pointer walk), read, byte or word | 4 096 byte or 1 024 word loads per 4 KB | not measured |

Constant vs run-time address:
- All workload patterns use constant addresses; S2 has both a constant-address and a pointer (HAL-style register-set
  struct through a volatile pointer) variant (`4aadb1006:legacy/bench/firmware/scenarios/s2_mmio.c:1-51`). The HAL reaches registers
  through `huart->Instance->...` (`CU/stm32u5xx_hal_uart.c:3463-3476`): a run-time base register plus a constant
  offset, the same base across a driver call **[S]**.
- Run-time-address MMIO in the strict sense (index computed per access) appears in K (memory windows) and in DMA
  channel arrays (`GPDMA_CnSR` by channel index) **[S, PAT:36-37]**.

Read classes of register words and firmware read sites (PAT:72-84, a reconciled classification of the U585 register
map) **[S]**:
- Words by worst field: storage 91.8 %, step (changes at discrete events) 7.6 %, ramp (changes with time: SysTick CVR,
  DWT CYCCNT, TIM CNT, LPTIM CNT, WWDG CR, OTG HFNUM, FDCAN timestamp) 0.1 % (14 words), read effect 0.6 %.
- Firmware read sites (481): storage 12, step 377, ramp 36, read effect 56. 88 % of sites read a value that only
  hardware events or CPU writes change. Poll loops: 96 of 102, and all 96 timeout polls, read such a value.
- Writes: register words "store only" 12.8 %, "retime" 0.5 %, "acts" 86.7 %; write sites (153): 77 % act (interrupt
  enables count as acts because they gate an output).
- Register fields (graph, PAT:10-12): 59 % storage, 20 % changed only by CPU accesses (W1C, commands), about 19 %
  changed by hardware; 92 fields have a read effect (29 pop, 26 clear, 37 other).

Site contexts (SR:5-15) **[S]**: of 579 sites, 102 sit in poll loops, 88 in timeout polls, 29 in time bases, 166 in
ISRs, 85 in data paths, 46 in periodic code, 72 in hot setup.

## 2. Idle behavior

What the sources do **[S]**:
- Zephyr on Cortex-M: `arch_cpu_idle` masks with PRIMASK and runs `WFI` (`ZE/arch/arm/core/cortex_m/cpu_idle.c:~81-99`);
  `arch_cpu_atomic_idle` runs `WFE` with PRIMASK set, BASEPRI cleared, SEVONPEND set once (same file :119-139). The
  kernel is tickless (`CONFIG_TICKLESS_KERNEL=y`, `CONFIG_SYS_CLOCK_TICKS_PER_SEC=10000` in the corpus's
  `kernel.timer.config:1,107`); `sys_clock_set_timeout` reprograms SysTick LOAD before idle
  (`ZE/drivers/timer/cortex_m_systick.c:412-530`).
- Zephyr `k_busy_wait` spins on `k_cycle_get_32()` (`ZE/kernel/busy_wait.c:29-90`), which reads SysTick through
  `elapsed()` (CVR, CSR, CVR: `cortex_m_systick.c:296-332`). Timer tests use it: `k_busy_wait(250000)` in
  `ZE/tests/kernel/timer/timer_behavior/src/tick_timer_train.c:108`.
- Embassy executor idles with `WFE` (`EM/embassy-executor/src/platform/cortex_m.rs:114`); on RISC-V with `WFI`
  (`.../platform/riscv.rs:82`). Embassy drivers poll without timeouts (`while ...sr().read().busy() {}`:
  `EM/embassy-stm32/src/cryp/mod.rs:365`, `aes/common.rs:549`, `icache.rs:47`) and busy-delay by cycle-count loops
  (`cortex_m::asm::delay`: `EM/embassy-stm32/src/wait.rs:93`, `low_power.rs:164`, `pka/mod.rs:1700`).
- Cube HAL: `HAL_Delay` spins on `HAL_GetTick()` (`CU/stm32u5xx_hal.c:408-422`), a RAM variable `uwTick` that the
  1 kHz SysTick ISR increments (`HAL_IncTick`, `:330-332`). No WFI. Every HAL timeout (`UART_WaitOnFlagUntilTimeout`
  `CU/stm32u5xx_hal_uart.c:3459-3476`, `HAL_DMA_PollForTransfer` `CU/stm32u5xx_hal_dma.c:~730-775`) polls the flag and
  `HAL_GetTick()` per iteration, so it needs the SysTick interrupt to arrive during the poll.
- Benchmarks: S3 idles with a `cpsid; check; wfi; cpsie` loop (`4aadb1006:legacy/bench/firmware/common/bench.h:27-35`; BR:7).
- Low-power: LPBAM runs DMA chains with the CPU in Stop 2, 0 MMIO per unit; OCTOSPI auto-polling with the CPU asleep
  (PAT:52-55). LPDMA1 works in Stop 0-2, GPDMA1 only in Stop 0/1 (PAT:127).

Share of guest time, from the 100 ms corpus runs (RL:27-57, 95) **[M]**, with interpretation **[E]**:

| Image | MMIO reads / writes per 100 ms | Net Ir, boot + 100 ms | Where the time goes |
|---|---|---|---|
| Zephyr hello | 220 / 286 | 30.4 M | **[E]** mostly asleep (few MMIO, low Ir) |
| Zephyr kernel.timer | 203 329 / 405 | 1 570 M | busy time base: SysTick CVR 135 k, CSR 68 k reads |
| Zephyr kernel.scheduler | 296 089 / 295 | 1 542 M | SysTick CVR 197 k, CSR 99 k reads |
| Cube GPIO_IOToggle | 105 / 59 | 343 M | "mostly in HAL_Delay on core SysTick (16 M cycles)": RAM poll of `uwTick`, almost no MMIO |
| Cube RCC_ClockConfig | 142 / 93 | 391 M | same |
| Cube Templates_LL | 37 / 40 | 72 M | empty forever loop after clock set-up |
| embassy usart/timer | about 64.7 k / 9 | 108 M | stalled on an unmodeled PWR_SVMSR ready bit (a sim defect, RL:87-89), so not representative |

- **[E]** Typical shares, from these runs and the sources: an RTOS (Zephyr, Embassy) without work sits in WFI/WFE;
  a Cube HAL superloop never sleeps and spends its idle in a RAM poll of a tick variable; test images that measure
  time (Zephyr timer tests) spend their time in a busy read of the time base. No source in reach measures the share
  of guest time in WFI for a production image.
- Per guest millisecond, the Cube idle loop costs about 3.4 M Ir, 4x CoreMark's 0.85 M Ir/ms (**[E derived]** from
  RL:53 and PB:18); Zephyr kernel.timer about 15.7 M Ir/ms (RL:49), of which the 203 k time-base reads explain about
  110-240 M Ir at 541-1 180 Ir each **[E]**; the rest is not attributed in the sources.

## 3. What firmware observes and depends on

Timing-sensitive observations **[S]**:
- **Counter reads with a race against the wrap.** Zephyr `elapsed()` reads CVR, CSR (COUNTFLAG, cleared by the read),
  CVR and decides a wrap from COUNTFLAG or `val1 < val2`, with the three cases spelled out
  (`ZE/drivers/timer/cortex_m_systick.c:296-332`); a wrap between the reads must be consistent with the flag. Embassy
  TIM time driver composes `period` (an atomic the update ISR advances) with CNT (`EM/embassy-stm32/src/time_driver/tim.rs:370-375`);
  the LPTIM driver takes a critical section and re-reads CNT until two reads agree, citing RM0456
  (`.../time_driver/lptim.rs:381-398`). RISC-V 32-bit `mtime` read is hi, lo, hi-again
  (`ZE/drivers/timer/riscv_machine_timer.c:85-101`). Time must never go backwards (lptim.rs:384-387: a panic otherwise).
- **Timeouts counted in loop iterations, not time:** Cube `HAL_PWREx_ControlVoltageScaling` computes
  `timeout = PWR_FLAG_SETTING_DELAY * SystemCoreClock/1000/1000 + 1` and decrements per poll of `PWR_VOSR.VOSRDY`
  (`CU/stm32u5xx_hal_pwr_ex.c:~379-382`); RIOT I2C with 0xFFFF (HF:237-239). A flag that sets later than on silicon,
  in CPU cycles, makes such firmware fail.
- **Cycle-count delays:** `cortex_m::asm::delay(n)` in Embassy RCC, PKA, low-power code (see section 2); the delay is
  correct only if the simulated CPU spends the real cycles per loop instruction.
- **Tick-based timeouts and delays:** the Cube HAL depends on the SysTick ISR firing at 1 ms while foreground code
  polls (section 2). GPIO_IOToggle's pass criterion is about 100 ms between pin toggles (`corpus/README.md`, Cube table).
- **Rates and ratios:** S3-multitimer self-checks that 40 kHz and 16 kHz timers count 39-41 % and 15-17 % of the
  100 kHz count (`4aadb1006:legacy/bench/firmware/scenarios/s3_multitimer.c:37-38`); Zephyr timer tests measure jitter and drift
  against `k_cycle_get_64()` (`ZE/tests/kernel/timer/timer_behavior/src/jitter_drift.c:43`).
- **Flag vs interrupt order:** ISR handlers read status then clear W1C flags (`CU/stm32u5xx_hal_tim.c:3846-3858`:
  DIER and SR once, then `__HAL_TIM_CLEAR_FLAG`); the S3 idle loop checks a condition with interrupts masked and then
  WFI, relying on a pending interrupt waking WFI even while masked (`bench.h:27-35`); Zephyr relies on the same
  (`cpu_idle.c:119-139`).
- **DMA completion:** firmware learns it from the TC interrupt (GPDMA CxSR.TCF read in ISRs in 7 projects, SR) or by
  polling IDLEF/TCF with a tick timeout (`HAL_DMA_PollForTransfer`); circular RX rings read BNDT to find the write
  position (ODrive 8 kHz; PAT:35), once per event or read call (Embassy, 2 register reads per call,
  `EM/embassy-stm32/src/dma/gpdma/mod.rs:618-624`), per byte only in NuttX's F2/F4/F7 serial driver
  (`arch/arm/src/common/stm32/stm32_serial_m3m4_v1v2v3v4.c:1527-1534, 3003-3020` in the `nuttx` suite), which the U5
  doesn't use. DMA beats that write peripheral registers with
  effects (timer DMAR bursts up to 26 accesses per event, LPTIM, GPIO BSRR) and that read with effects (ADC_DR,
  RDR, CCRx) are firmware-visible (PAT:114-117).
- **Hardware configuration order:** flash with too few wait states reads wrong data (HF:181), so firmware raises
  LATENCY before the clock; registers become usable 2 bus cycles after a peripheral clock enable (HF:195).
- **Clock-dependent constants:** firmware derives baud rates (`USART1_BRR` = 1389 for 115 200 baud at 160 MHz,
  BR:51), SysTick reload (15 999 for 10 kHz, BR:52), and timeouts from `SystemCoreClock`.

Not timing-sensitive **[S]/[E]**:
- Boot configuration: RCC/PWR/FLASH write-read alternation is 37-220 reads per image, 1-3 reads per change (RL:72-73).
- Storage registers (91.8 % of words, PAT:74): a configuration value read back.
- Constant ID registers (TinyUSB GSNPSID, GHWCFG2; PAT:38).
- Unbounded polls (Embassy `while busy {}`) depend only on the flag eventually changing, not on when **[E]**.
- Correctness of computation (S1/S5 checks: CRCs, `verify_benchmark`; BR:143-151).

What firmware never sees **[S]**: unread outputs (16 ODrive ADC channels nobody reads, PAT:51; unread PWM pins) and the
internal sequence of a DMA transfer, other than through BNDT, flags, and effects on targets.

## 4. Access mix

Reads vs writes **[M]**: reads outnumber writes 500:1 (Zephyr kernel) to 7 000:1 (Embassy) on the 100 ms runs
(RL:72); the Cube images are about 1.5:1 to 1:1 but with only 77-235 accesses in total (RL:34-36).

Share of instructions that access memory (static, from the corpus ELFs, `arm-none-eabi-objdump -d`, counted by this
file's author; `ldr*/ldm/pop/vldr/tbb` as loads, `str*/stm/push/vstr` as stores) **[M static]**:
- Cube GPIO_IOToggle (`-O0 -g3`): 3 710 instructions, 35.7 % loads, 11.4 % stores.
- Zephyr kernel.scheduler: 11 039 instructions, 23.7 % loads, 8.1 % stores; kernel.timer: 23.4 % / 7.4 %.
- **[E]** Dynamic share is likely similar: about one in three instructions accesses memory. No dynamic count is in
  reach.

Share of MMIO **[M]/[E]**:
- Zephyr kernel.timer: 203 k MMIO in 100 ms at 160 MHz = 16 M guest cycles, so about 1 MMIO per 80 cycles (**[E]**
  about 1-1.5 % of instructions), almost all time-base reads.
- Cube idle: 164 MMIO in 16 M cycles, about 1 per 100 k cycles; Zephyr hello about 1 per 30 k cycles.
- Workloads by design: S2 9 MMIO per loop iteration of about 15-20 instructions (`s2_mmio.c:1-33`; **[E]** for the
  instruction count); P1/P2/P4 26-34 k MMIO per 160 k cycles, about 1 per 5-6 cycles (BR:51-54).
- MMIO with side effects: 47 of 579 sites are side-effect reads, 176 writes (SR:5-15); 77 % of write sites act
  (PAT:80-81). By volume, on the real loads, the dominant reads are SysTick CVR (ramp) and CSR (read clears COUNTFLAG,
  a side effect only while set) (RL:31-32, PAT:77-79). **[E]** So on the measured RTOS loads about one third of the
  MMIO volume is a read with a potential side effect (CSR), the rest side-effect-free.

Clustering **[S]**:
- Bursts: ISR entries (TIM 2-9 reads plus a write; GPDMA 7; OTG_FS 34; FDCAN 12), DMA reprogramming (12-66 accesses),
  boot configuration (37-220 reads), and data transfers (OTG 16 per packet, CAN 4-66 per frame) (PAT:36-47).
- Long single-register runs: flag polls (thousands to hundreds of thousands of reads of one address with one value),
  time-base reads (Zephyr's CVR/CSR/CVR triple in a loop), bit-bang write streams (BSRR/BRR alternation).
- Spread: storage writes in hot setup (72 sites), IWDG KR and NVIC per main-loop pass (PAT:43-44).
- Value runs on the real loads (RL:30-39) **[M]**: of Zephyr kernel.timer's 203 k reads, 135 580 are in runs of one
  value (CVR) and 67 662 in runs of 16+ (CSR); Embassy's 64.7 k reads are 64 684 in one run of 16+ (one poll).

## 5. Generalization

Universal across MCU firmware **[S]**:
- A free-running time base read in a multi-read, wrap-safe sequence: SysTick on Cortex-M (Zephyr, Cube), TIM/LPTIM
  (Embassy), 64-bit `mtime` hi/lo/hi on RISC-V (`riscv_machine_timer.c:85-101`). The architectural timer is the core
  vendor's (SysTick, RISC-V CLINT `mtime`), not the SoC vendor's.
- Idle by WFI/WFE in RTOSes, on Arm and RISC-V (`cpu_idle.c` for both architectures, Embassy `platform/{cortex_m,riscv}.rs`).
- Flag polls on UART/SPI/I2C/flash status, ISR status read then clear, data registers with pop/push, DMA channel
  set-up per transfer, GPIO bit-bang write streams: these follow from the peripheral types, which every MCU family has
  (PAT:27-47 across 15 projects on several RTOSes) **[E]** for non-STM32 chips: "chips other than STM32" are not
  covered by the data (PAT:69-70).
- Critical sections around time-base composition (Embassy `critical_section::with`, Zephyr `arch_irq_lock` via
  BASEPRI on Armv8-M Mainline, `ZE/include/zephyr/arch/arm/asm_inline_gcc.h:44-57`); on RISC-V via `mstatus.MIE`
  **[E]**.

STM32 HAL specific **[S]**:
- `HAL_Delay`/`HAL_GetTick` on a RAM tick variable and SysTick ISR at 1 kHz, no WFI (`stm32u5xx_hal.c:330-422`).
- Tick-checked timeouts in every blocking HAL call; loop-counted timeouts in `HAL_PWREx_ControlVoltageScaling`.
- UART wait loop reads ISR, CR1, and ISR again per iteration for non-TX flags (`stm32u5xx_hal_uart.c:3463-3476`).
- ISR status-read count differs by HAL generation: F1/F4 HAL reads TIM SR once per flag (8 reads, the shape of P3,
  BR:53); the U5 HAL reads DIER and SR once each (`stm32u5xx_hal_tim.c:3846-3849`).
- Cube examples built `-O0 -g3` (corpus/README.md, Cube section): more loads and stores than optimized code (35.7 % vs
  23.7 % loads above).
- STM32-only hardware shapes: GTZC refusals RAZ/WI with TZIC, OCTOSPI auto-polling, LPBAM chains, GPDMA linked lists
  reloading channel registers (PAT:52-53, 92-93).

Embassy specific **[S]**: no timeouts on polls; time base on TIM or LPTIM with an ISR-advanced period; cycle-count
delays; images linked to RAM (corpus/README.md, Embassy section).

## Gaps

- No dynamic instruction mix (loads, stores, MMIO per executed instruction) for a production image; only static mix
  and MMIO counts per 100 ms.
- No measured share of guest time in WFI/WFE for any production firmware.
- Patterns F-K have no measured cost on the simulator (HF:230-235).
- The 15-project analysis does not weight sites by rate (PAT:84) and covers STM32 only, without XIP (PAT:69-70).
- The Embassy 100 ms runs stall on an unmodeled PWR bit (RL:87-89), so their mix is not representative.
- `tests/drivers/*` of Zephyr is listed in `corpus/suites.toml:14` but not built (corpus/README.md, last line).
