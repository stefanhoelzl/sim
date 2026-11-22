# STM32U585: memories and the clock after reset

Facts the S1 machine (`sim-board-stm32u585`) needs: where flash and SRAM are and how fast the core runs after
reset. Written per `.claude/skills/distill-reference/SKILL.md`. Sources (manifest ids): `rm0456-r7`,
`ds13086-r10`, `stm32u585-svd-dfp-3.2.0`; RM0456 and DS13086 page = printed page = PDF page.
Model assumption (crates/sim-cortex-m/spec/ref/tzen0.md): TZEN = 0, so only the nonsecure aliases are used.

## 1. Memories (STM32U575/585)
- Main flash: 2 Mbytes at 0x0800_0000-0x081F_FFFF in the nonsecure code alias (0x0C00_0000 secure alias)
  [RM0456 Rev 7 §2.3.2 Figure 4 p.142]; with TZEN = 0 and BOOT0 = 0 the boot address is the
  option byte NSBOOTADD0, ST-programmed default 0x0800_0000 [DS13086 Rev 10 §3.7 Table 6 p.31] (the core's
  `VTOR` reset value, `CortexMSpec::CORTEX_M33`). Flash is read and executed by the core; writes need the FLASH
  interface (program/erase), which the S1 machine does not model.
- SRAM sizes: SRAM1 192 Kbytes, SRAM2 64 Kbytes, SRAM3 512 Kbytes, SRAM4 16 Kbytes, BKPSRAM 2 Kbytes (786 Kbytes
  in total) [RM0456 Rev 7 §2.3.3 Table 7 p.149] [DS13086 Rev 10 §3.5 p.28].
- SRAM1, SRAM2 and SRAM3 form one contiguous block on the system bus, 0x2000_0000-0x200B_FFFF (nonsecure alias;
  SRAM1 from 0x2000_0000, SRAM2 from 0x2003_0000, SRAM3 from 0x2004_0000; C-bus alias 0x0A00_0000) [RM0456 Rev 7
  §2.3.2 Figure 4 p.142]. SRAM4 is at 0x2800_0000-0x2800_3FFF and is reachable through the system bus only
  [RM0456 Rev 7 §2.3.2 Figure 4 p.142] [RM0456 Rev 7 §2.3.3 p.149].
- SRAMs are accessible as bytes, half-words and words by the CPU and the DMAs [RM0456 Rev 7 §2.3.3 p.149].

## 2. Clock after reset
- After reset the system clock (SYSCLK) is MSIS at 4 MHz [RM0456 Rev 7 §11.4 p.485]; MSIS and MSIK return to
  their 4 MHz default at every restart from reset [RM0456 Rev 7 §11.4.3 p.491].
- HCLK (the core clock) is SYSCLK divided by the AHB prescaler `RCC_CFGR2.HPRE`; its reset value on the U575/585 is
  0 = SYSCLK not divided [RM0456 Rev 7 §11.8.7 p.522-524]. So the core runs at 4 MHz until firmware reprograms
  the RCC.

## 3. Peripheral windows
- Every peripheral instance has one register window, given in the SVD as `baseAddress` plus one `addressBlock`
  (offset 0); `sim_periph_stm32::u585` holds them as generated `Window` constants. Examples, matching the
  boundary-address table: USART1 0x4001_3800, 1 Kbyte; RCC 0x4602_0C00, 1 Kbyte; GPIOA 0x4202_0000, 1 Kbyte;
  GPDMA1 0x4002_0000, 4 Kbytes; secure aliases at +0x1000_0000 [RM0456 Rev 7 §2.3.2 Table 6 p.145-148]
  [SVD STM32U585 v2.1 `USART1`, `RCC`, `GPIOA`, `GPDMA1`].
- Default Stub windows (`sim-board-stm32u585` `stubs.rs`) cover the whole boundary-address slot, not the SVD block: for PKA,
  OCTOSPIM, ADC1/ADC12, RNG, AES, SAES, HASH, OTFDEC1/2 and OTG_FS the SVD `addressBlock` is only the register span (RNG
  0x14 of a 1-Kbyte slot), so the stub takes the slot size of the table (RNG 1K, PKA 8K, OTG_FS 512K; ADC1 and the
  common ADC12 registers share one 1-Kbyte slot at 0x4202_8000) [RM0456 Rev 7 §2.3.2 Table 6 p.145-149]. Words of a
  stub without a register read 0 and ignore writes (RAZ/WI); the RM does not state this for the reserved space of a
  peripheral slot, so it is a model choice (no bus fault inside a mapped slot).
- Limit of the stubs: they are reset by the system reset like every model. In hardware a system reset sets all
  registers to their reset values except the RCC_CSR reset flags and the registers of the backup domain
  [RM0456 Rev 7 §11.3.2 p.484]; a backup domain reset (RCC_BDCR.BDRST, or VDD/VBAT power-on after both were off) affects
  the LSE, the RTC, the TAMP, the backup registers, RCC_BDCR and PWR_BDCR1 [RM0456 Rev 7 §11.3.3 p.485]. So the RTC
  and TAMP stubs lose their contents over a system reset where hardware keeps them; modeling RTC and TAMP (with a
  backup-domain reset line) lifts the limit.

## 4. AHB and APB buses, the AHB-to-APB bridges
- Three AHB/APB bridges connect the APB buses to the AHB [RM0456 Rev 7 §2.1.12 p.133]. When an 8- or 16-bit access
  is performed on an APB register, the access is transformed into a 32-bit access: the bridge duplicates the 8- or
  16-bit data to feed the 32-bit vector [RM0456 Rev 7 §2.1.12 p.133].
- Bus address ranges of the STM32U575/585, nonsecure (secure alias at +0x1000_0000), reserved gaps included:
  APB1 0x4000_0000-0x4001_2BFF (TIM2 at the start, reserved from 0x4000_E000), APB2 0x4001_2C00-0x4001_FFFF (TIM1 at
  the start, reserved from 0x4001_7C00), APB3 0x4600_0400-0x4601_FFFF (SYSCFG at the start, reserved from
  0x4600_8000); AHB1 0x4002_0000-0x4201_FFFF (GPDMA1 at the start, reserved from 0x4003_6C00), AHB2
  0x4202_0000-0x4600_03FF (GPIOA at the start, reserved from 0x420D_3800), AHB3 0x4602_0000-0x4FFF_FFFF (LPGPIO1 at
  the start, RCC at 0x4602_0C00, reserved from 0x4602_6000) [RM0456 Rev 7 §2.3.2 Table 6 p.145-149] [RM0456 Rev 7
  §2.3.2 Figure 4 p.142].
- When the peripheral clock is not active, read or write accesses to the peripheral registers are not supported
  [RM0456 Rev 7 §11.4.24 p.503] (model consequence: reads 0, writes ignored, crates/sim-periph-stm32/spec/rcc/spec.md RCC-054-board-clock-wiring).
