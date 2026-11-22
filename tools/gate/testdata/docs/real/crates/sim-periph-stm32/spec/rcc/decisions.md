# RCC decisions (reconciler, A-u585-periph-S4 attempts 1-2)

Decisions settled by the sources or by decided architecture. They are not human items. The orchestrator's guidance
(2026-10-20) is that the RM's per-device statement wins over the U5-family-superset SVD where the RM is explicit for the
U585. Items the sources cannot settle are in conflicts.md.

## Source decisions (RM over SVD), each with evidence
- D-RCC-1 CFGR2 reset = 0x0000_0000 (RCC-016-cfgr2-reset). The RM gives "0x0000 0000 (for STM32U535/545/575/585), 0x0000 6000 (for
  STM32U59x/5Ax/5Fx/5Gx)" [RM0456 r7 §11.8.7 p.522]. The SVD gives 0x0000_6000, which is the DPRE reset of the DSI-PHY
  prescaler. DSI is absent on the U585 [RM0456 r7 Table 6 p.148; DS13086 r10 has no DSI].
- D-RCC-2 AHB1ENR reset = 0xD000_0100 (RCC-020-ahb1enr-reset). The RM gives "0xD000 0100 (for STM32U535/545/575/585), 0xD020 0100
  (for U59x/5Ax/5Fx/5Gx)" [§11.8.29 p.553]. The SVD gives 0xD020_0100: its extra bit 21 is DCACHE2EN, and DCACHE2 is
  "-" for U575/585 [Table 6 p.147].
- D-RCC-3 AHB2ENR2 reset = 0 (RCC-022-ahb2enr2-reset). The RM gives "0x0000 0000 (for STM32U535/545/575/585)" [§11.8.31 pp.559-560].
  The SVD gives 0x8000_0000 (SRAM5EN). SRAM5 is absent on the U575/585 [RM0456 r7 Table 7 p.149].
- D-RCC-4 APB1ENR1.WWDGEN, ICSCR1.MSIRGSEL and CR.CSSON are set-only (RCC-006-set-only-bits). The RM marks all three "rs"
  [§11.8.33 p.562 and bit 11 text p.564; §11.8.2 p.516 and bit 23 text p.517; §11.8.1 bit 19 p.513]. The SVD says
  read-write. The register DSL needs a set-only access override for these three fields.
- D-RCC-5 MSISSRANGE and MSIKSRANGE can be written only while MSIRGSEL = 1 (RCC-007-csr-range-write-gate) [§11.8.50 p.601]. The SVD has no
  such condition. Implement it as a write hook.
- D-RCC-6 Factory-programmed fields: MSICAL0..3, HSICAL and HSI48CAL reset to 0, the SVD value (RCC-012-icscr1-reset, RCC-014-icscr3-crrcr-reset). The RM
  says "X is factory-programmed" [§11.8.2 p.516, §11.8.4 p.519, §11.8.5 p.520] and gives no number. The SVD's 0 is the
  only numeric source. The value is not observable in v1 (MSI trimming is a stub), so 0 loses no fidelity. Both
  planners recommended this.
- D-RCC-7 Bits of peripherals absent on the U585 are reserved: they read 0 and writes are ignored (P2) (RCC-003-reserved-writable-bits). The RM
  bit note says "only available on some devices ... If not present, consider this bit as reserved"; for USB it says
  "only available on STM32U535/545 devices, it is reserved on other devices". Absence is decided by RM Table 6
  per-device columns (pp.145-148), RM Table 7 (p.149) and DS13086 r10 (feature table pp.18-20).
  - Absent: CFGR2.DPRE; GPU2D, GFXMMU, JPEG (AHB1 RSTR/ENR/SMENR); DCACHE2 (AHB1 ENR/SMENR); OTGHSPHY and GPIOJ (AHB2_1);
    HSPI1, SRAM5, SRAM6 (AHB2_2); USART6 (APB1_1); I2C5, I2C6 (APB1_2); DSI, LTDC, GFXTIM, USB (APB2); CCIPR2.OTGHSSEL,
    I2C6SEL, I2C5SEL, HSPI1SEL, LTDCSEL, USART6SEL, DSISEL.
  - Present (kept): DMA2D, SRAM3, SDMMC2, OTFDEC1/2, OCTOSPIM, OCTOSPI2, SAES, PKA, AES, OTG (FS), GPIOI, GPIOF, FSMC,
    USART2, UCPD1, FDCAN1, SAI2, CCIPR1.USART2SEL, CCIPR2.SAESSEL/SAI2SEL.
  - Resulting U585 masks: CFGR2 0x001F_077F; AHB1RSTR 0x0007_100F; AHB2RSTR1 0x19BF_55FF; AHB2RSTR2 0x0000_0111;
    APB1RSTR1 0x017E_403F; APB1RSTR2 0x0080_0222; APB2RSTR 0x0067_7800; AHB1ENR 0xD107_110F; AHB2ENR1 0xD9BF_55FF;
    AHB2ENR2 0x0000_0111; APB1ENR1 0x017E_483F; APB1ENR2 0x0080_0222; APB2ENR 0x0067_7800; AHB1SMENR 0xF107_110F;
    AHB2SMENR1 0xD9BF_55FF; AHB2SMENR2 0x0000_0111; APB1SMENR1 0x017E_483F; APB1SMENR2 0x0080_0222; APB2SMENR
    0x0067_7800; CCIPR2 0x0030_7FE7. Every other register uses its SVD field mask.
  - Field names, positions and widths of all 52 SVD RCC registers match RM §11.8. The RM has no field that is missing
    from the SVD.
- D-RCC-8 SMENR reserved bits: the RM reset value 0xFFFF_FFFF covers the whole register. Accepted policy P2 (reserved
  bits read 0) applies, so the registers read their U585 masks at reset (RCC-024-smenr-reset). Tests assert only the defined bits.
- D-RCC-9 BDCR is write-protected while PWR DBP = 0 [§11.8.49 p.597 note]. v1 has no PWR model, so BDCR keeps its
  power-on value 0 and ignores writes (RCC-027-bdcr-privcfgr-power-on). Add a DBP input when PWR is modeled (RCC-086-bdcr-controls).
- D-RCC-10 Enable latency (RCC-051-clock-enable-latency): exactly 2 cycles of the peripheral's bus clock, counted from the write instant.
  This follows the RM [§11.4.24 p.503] and the orchestrator's architecture guidance of 2026-10-20 ("the clock line
  turns on 2 bus cycles after the write"; builder-and-ports.md "Clocks" item 5: such latencies are the producer's own
  timers). The citation check found no explicit 2-cycle sentence in builder-and-ports.md itself. A `ClockTimer` on that
  bus clock with `start_after(2)` gives exactly this.
- D-RCC-11 Access while a bus clock is off (RCC-054-board-clock-wiring) follows decided architecture
  (specs/architecture/memory-access.md §2.4): the model's `#[bus_clock]` input is wired to the line; reads return 0 and writes are ignored, with no trace warning. The RCC model only produces the
  lines.

## Ports (bound to the model API, specs/architecture/builder-and-ports.md)
State outputs are `#[output] fn name(&self) -> Clock` methods; `Clock::OFF` means off. Names follow the builder example
(`hclk`, `usart1_pclk`, `usart1_ker_ck`): `<periph>_hclk` / `<periph>_pclk` for gated bus clocks and `<periph>_ker_ck`
for kernel/timer clocks.

| Port | Kind | v1 | Value | Wired to (U585 board) |
|---|---|---|---|---|
| `reset` | `Input<Reset>` | in | system reset (asserted: RCC-010-system-reset) | `ResetController` system reset line |
| `sysclk` | output `Clock` | in | MSIS 4 MHz (RCC-040-sysclk-reset) | clock-tree view only |
| `hclk` | output `Clock` | in | sysclk / HPRE (RCC-041-hclk-divider) | core `.clock(rcc.hclk)`; RCC itself; flash/SRAM timing |
| `pclk1`, `pclk2`, `pclk3` | output `Clock` | in | hclk / PPREx (RCC-042-pclk-dividers) | clock-tree view |
| `systick_ref_ck` | output `Clock` | in | hclk / 8 (RCC-044-systick-ref-clock) | core `reference_clock` |
| `gpdma1_hclk` | output `Clock` | in | hclk gated by GPDMA1EN (RCC-050-bus-clock-gating..RCC-052-clock-disable-latency) | GPDMA1 its `clock` input (also its bus clock) |
| `gpioa_hclk` | output `Clock` | in | hclk gated by GPIOAEN | GPIOA its `clock` input (also its bus clock) |
| `tim2_pclk`, `tim3_pclk`, `tim4_pclk` | output `Clock` | in | pclk1 gated by TIMxEN | TIMx `bus_clock` input |
| `tim2_ker_ck`, `tim3_ker_ck`, `tim4_ker_ck` | output `Clock` | in | APB1 timer clock (x1, RCC-043-timer-clock-x1) gated by TIMxEN | TIMx counter clock input |
| `usart1_pclk` | output `Clock` | in | pclk2 gated by USART1EN | USART1 `bus_clock` input |
| `usart1_ker_ck` | output `Clock` | in | pclk2 (USART1SEL = 00) gated by USART1EN (RCC-053-usart1-kernel-gate; decision 2026-10-20, CONFLICT-RCC-08) | USART1 `kernel_clock` |
| `warnings` | `Output<Warning>` | in | register-DSL policies | trace |
| `irq` | `#[output] fn irq(&self) -> Level` | stub (RCC-076-ready-interrupts) | — | NVIC line 9 |
| `gpioa_rst`, `gpdma1_rst`, `tim2_rst`..`tim4_rst`, `usart1_rst` | `#[output] -> Reset` | in (RCC-077-rstr-assert, RCC-087-rstr-release, RCC-088-system-reset-or; wiring RCC-089-reset-wiring; human 2026-10-31 "(a)") | system reset OR RSTR bit | replaces the direct system-reset wiring of those blocks |
| `nrst`, `sysresetreq`, `iwdg_reset`, `wwdg_reset` | reset-source inputs | stub (RCC-074-reset-source-flags, RCC-075-sysresetreq-flag) | — | NRST pin, core, IWDG, WWDG |
| `hse`, `lse` | `ClockIn` from board crystals | stub (RCC-066-hse-oscillator, RCC-071-usartsel-decode) | — | board crystal devices |

Rules for the implementer:
- Each gated line is one `#[output]` method that reads a "line on" state field. A `ClockTimer` on the line's bus clock
  sets the field 2 cycles after the enabling write (RCC-051-clock-enable-latency). A disabling write clears it through a `ClockTimer` 1
  `hclk` cycle later (RCC-052-clock-disable-latency). The register value alone must not drive the output.
- Use `Clock` arithmetic (`/`, `.when(enabled)`). Write field decoding (HPRE etc.) as methods on the generated register
  enums. Do not add shared helpers (builder-and-ports.md "Clocks" item 3).
- The reset reaction is `*self = Self::new()` with the CSR reset flags and BDCR copied back, citing RM §11.8.50 p.600
  and §11.8.49 p.597 (builder-and-ports.md "Power and reset").

## Requirement promotion log (migrated from the spec headings)
- RCC-117-lsesysen-before-lserdy: HW-CHECK (OPEN-RCC-S5, CONFLICT-RCC-18 decided 2026-10-29 by the unclear-source rule)
- RCC-118-lseon-clear-sysrdy: HW-CHECK (OPEN-RCC-S11, CONFLICT-RCC-18 decided 2026-10-29 by the unclear-source rule)
- RCC-053-usart1-kernel-gate: decided (CONFLICT-RCC-08, orchestrator decision 2026-10-20)
- RCC-063-msi-range: promoted (human decision 2026-10-21: the u585 S3 timer benchmarks run at 48 MHz)
- RCC-077-rstr-assert: promoted 2026-10-31 (human "(a)", item A-rcc-periph-reset)
