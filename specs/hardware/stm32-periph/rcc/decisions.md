# RCC decisions

The reconciler's decisions for the [RCC requirements](spec.md), from item A-u585-periph-S4, attempts 1 and 2.
Decisions settled by the sources or by decided architecture. They are not human items. The orchestrator's guidance
(2026-10-20) is that the RM's per-device statement wins over the U5-family-superset SVD where the RM is explicit for the
U585. Items the sources cannot settle are in [conflicts.md](conflicts.md).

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
  turns on 2 bus cycles after the write"; ports.md "Clock ports": such latencies are the producer's own
  timers). The citation check found no explicit 2-cycle sentence in ports.md itself. A `ClockTimer` on that
  bus clock with `start_after(2)` gives exactly this.
- D-RCC-11 Access while a bus clock is off (RCC-054-board-clock-wiring) follows decided architecture
  ([memory access](../../../../legacy/specs/architecture/memory-access.md)): the RCC's gate, memory access middleware, sits
  in front of each gated peripheral and answers while the line is off, reads 0 and writes ignored, with no trace
  warning (RCC-119-gated-access-answer). Revised 2026-11-20
  ([decisions](#the-gate-in-place-of-the-bus-clock-inputs-2026-11-20)); before it, the model's `#[bus_clock]` input
  gated the model and the RCC only produced the lines.

## Ports
The ports, bound to the [model API](../../../../legacy/specs/architecture/ports.md).

Clock outputs are `#[continuous] fn name(&self) -> Clock` methods of the `#[model]` module; `Clock::OFF` means off.
Value outputs are `fn name(&self) -> Level` or `-> Reset` methods. Names follow the builder example
(`hclk`, `usart1_pclk`, `usart1_ker_ck`): `<periph>_hclk` / `<periph>_pclk` for gated bus clocks and `<periph>_ker_ck`
for kernel/timer clocks.

| Port | Kind | v1 | Value | Wired to (U585 board) |
|---|---|---|---|---|
| `reset` | `Sampled<Reset>` | in | system reset (asserted: RCC-010-system-reset) | `ResetController` system reset line |
| `sysclk` | output `Clock` | in | MSIS 4 MHz (RCC-040-sysclk-reset) | clock-tree view only |
| `hclk` | output `Clock` | in | sysclk / HPRE (RCC-041-hclk-divider) | core `.clock(rcc.hclk)`; RCC itself; flash/SRAM timing |
| `pclk1`, `pclk2`, `pclk3` | output `Clock` | in | hclk / PPREx (RCC-042-pclk-dividers) | clock-tree view |
| `systick_ref_ck` | output `Clock` | in | hclk / 8 (RCC-044-systick-ref-clock) | core `reference_clock` |
| `gpdma1_hclk` | output `Clock` | in | hclk gated by GPDMA1EN (RCC-050-bus-clock-gating..RCC-052-clock-disable-latency) | GPDMA1 its `clock` input (its slots); the gate `rcc.gpdma1_bus()` follows the line |
| `gpioa_hclk` | output `Clock` | in | hclk gated by GPIOAEN | GPIOA its `clock` input (its drive lag); the gate `rcc.gpioa_bus()` follows the line |
| `tim2_pclk`, `tim3_pclk`, `tim4_pclk` | output `Clock` | in | pclk1 gated by TIMxEN | no input (TIMx has no bus-clock input); the gates `rcc.tim2_bus()`..`rcc.tim4_bus()` follow the lines |
| `tim2_ker_ck`, `tim3_ker_ck`, `tim4_ker_ck` | output `Clock` | in | APB1 timer clock (x1, RCC-043-timer-clock-x1) gated by TIMxEN | TIMx counter clock input |
| `usart1_pclk` | output `Clock` | in | pclk2 gated by USART1EN | no input (USART1 has no bus-clock input); the gate `rcc.usart1_bus()` follows the line |
| `usart1_ker_ck` | output `Clock` | in | pclk2 (USART1SEL = 00) gated by USART1EN (RCC-053-usart1-kernel-gate; decision 2026-10-20, CONFLICT-RCC-08) | USART1 `kernel_clock` |
| warnings | `fx.warn(..)` (`RccWarning`, register-access warnings) | in | register-DSL policies | trace |
| `irq` | value output `Level` | stub (RCC-076-ready-interrupts) | `Level::Low` | NVIC line 9 |
| `gpioa_rst`, `gpdma1_rst`, `tim2_rst`..`tim4_rst`, `usart1_rst` | value output `Reset` | in (RCC-077-rstr-assert, RCC-087-rstr-release, RCC-088-system-reset-or; wiring RCC-089-reset-wiring; human 2026-10-31 "(a)") | system reset OR RSTR bit | replaces the direct system-reset wiring of those blocks |
| `lse` | `Polled<Clock>` from the board crystal | in (RCC-092-lserdy-set..RCC-096-lsesysrdy-clear) | — | board LSE crystal device |
| `dbp` | `Polled<Level>` | in (RCC-090-bdcr-dbp-gate) | `PWR_DBPR.DBP` | PWR `dbp` |

The inputs of stub requirements are not ports: `nrst`, `sysresetreq`, `iwdg_reset`, and `wwdg_reset`
(RCC-074-reset-source-flags, RCC-075-sysresetreq-flag; sources the NRST pin, the core, IWDG, and WWDG) and `hse`
(RCC-066-hse-oscillator; the board HSE crystal) get their ports when their requirement is promoted (spec.md "Ports").

Rules for the implementer:
- Each gated line is one `#[continuous]` clock output that reads a "line on" state cell. A due reaction on the line's
  bus clock sets the cell 2 cycles after the enabling write (RCC-051-clock-enable-latency). A disabling write clears
  it through a due reaction 1 `hclk` cycle later (RCC-052-clock-disable-latency). The register value alone must not
  drive the output.
- Use `Clock` arithmetic (`/`, `.when(enabled)`). Write field decoding (HPRE etc.) as methods on the generated register
  enums. Do not add shared helpers (ports.md "Clock ports").
- The reset reaction calls the generated `self.reset(Reset::System)` while the input is asserted. The CSR reset flags,
  `CR.HSEBYP`, `CR.HSEEXT`, and BDCR survive through the `survives` marks of the register list and of the BDCR cells,
  citing RM §11.8.50 p.600, §11.8.1 p.512, and §11.8.49 p.597.

## Requirement promotion log
The promotion notes, moved here from the spec headings.

- RCC-117-lsesysen-before-lserdy: HW-CHECK (OPEN-RCC-S5, CONFLICT-RCC-18 decided 2026-10-29 by the unclear-source rule)
- RCC-118-lseon-clear-sysrdy: HW-CHECK (OPEN-RCC-S11, CONFLICT-RCC-18 decided 2026-10-29 by the unclear-source rule)
- RCC-053-usart1-kernel-gate: decided (CONFLICT-RCC-08, orchestrator decision 2026-10-20)
- RCC-063-msi-range: promoted (human decision 2026-10-21: the u585 S3 timer benchmarks run at 48 MHz)
- RCC-077-rstr-assert: promoted 2026-10-31 (human "(a)", item A-rcc-periph-reset)

## Later behavior questions
### Input sampling of the reactive model (2026-11-13)
Question: when does each input take a change, once a reaction across models lands at least one instant later
(spec.md "Ports", [input sampling](../README.md#input-sampling))?
- RCC-088-system-reset-or. Old: "The assertion happens in the instant the input asserts and the release in the
  instant it releases (no extra delay, convention item 2: wire)". New: "The assertion and the release happen at the
  input's delivery, 1 ps after the line changes (Ports; no further delay, convention item 2: wire)". Source: the reset
  path has no clock [RM0456 r7 §11.3.2 Fig. 37 p.484]; an asynchronous path is sampled on the root clock with `k = 1`
  (`specs/planned/reactive-state/promises.md`, "Inputs and streams"). RCC-010-system-reset needs a reaction, so the
  input can't be polled. Tests it moves: `rcc_periph_reset.rs`, the two tests that read the outputs in the drive's
  instant.

### System reset keeps CR.HSEBYP and CR.HSEEXT (2026-11-14)
Question: RCC-010-system-reset restores every register except the CSR reset flags and BDCR; RM0456 r7 §11.8.1 p.512
says "HSEBYP and HSEEXT are cleared upon power-on reset. They are not affected upon other types of reset". Do the two
fields survive a system reset?
- Decision: they survive. The register's own statement in §11.8.1 p.512 is an exception to the general rule of
  §11.3.2 p.484 ("A system reset sets all registers to their reset values except the reset flags in RCC_CSR, and the
  registers in the backup domain"), as the header of §11.8.50 p.600 is for the CSR reset flags. No source contradicts
  it: the field texts (§11.8.1 bits 20 and 18, p.513) say nothing about reset. Cube's `HAL_RCC_DeInit` clears both
  with a separate `CLEAR_BIT(RCC->CR, RCC_CR_HSEBYP | RCC_CR_HSEEXT)` after clearing HSEON (STM32CubeU5 d88042df,
  `stm32u5xx_hal_rcc.c` l.410-411), as software must when a reset does not clear them. The power-on value stays the
  reset value 0x0000_0035 (RCC-011-cr-reset).
- The rest of §11.8 (pp.512-604) has this kind of statement only for BDCR (§11.8.49 p.597, already kept whole) and the
  CSR reset flags (§11.8.50 p.600, already kept). The MSISSRANGE and MSIKSRANGE texts (§11.8.50 bits 15:8: "After a
  NRST pin or a power-on reset or when exiting Shutdown mode, the range is always 4 MHz") describe the range the MSI
  starts at, not the field's reset; the CSR header puts those fields under "Reset by system reset".
- RCC-010-system-reset. Old: "When the system reset input is asserted, the RCC shall return every register to its
  reset value, except the CSR reset flags (bits 31:25), which keep their value, and BDCR, which keeps its value; the
  clock lines shall follow the reset register values." New: "When the system reset input is asserted, the RCC shall
  return every register to its reset value, except the CSR reset flags (bits 31:25), CR.HSEBYP (bit 18), CR.HSEEXT
  (bit 20), and BDCR, which keep their value; the clock lines shall follow the reset register values." The citation
  adds §11.8.1 p.512.
- Override: `survives = ["System"]` for `RCC_CR` fields `HSEBYP` and `HSEEXT` in `regs/rcc.overrides.toml`.
- Test: `rcc_010_system_reset_keeps_hse_bypass` in `tests/rcc/reset.rs`, new; plan in tests.md "Reset".

### The tests on `Harness` and the reset instant (2026-11-14)
Question: the RCC tests move from `PeripheralHarness<Rcc>` to `sim_machine::Harness` with port handles of the
description `Rcc::default()`. Is each change an API move, and which test reads in the reset's own instant?
- Decision: every change of `tests/rcc/` (the fixture's handle struct `Ports`, `|p| &p.x` for `|p| p.x`,
  `Reply::into_result()` on an access), of `rcc_boot_clocks.rs`, `rcc_msi_range.rs`, `rcc_read_size.rs`, and of the
  handles in `rcc_periph_reset.rs` is an API move: the same accesses by privileged software, drives, and expectations.
  Three changes needed a check:
  - `rcc_009_plain_storage`: `Harness::output` of a clock handle gives its frequency (`Option<Freq>`), where
    `PeripheralHarness::output` wrapped it in a second `Option` that was `Some` for every `#[output]` clock (its
    committed clock). The `if let Some` was taken for every line, so checking every line checks the same thing.
  - `rcc_005_subword_access` dropped the instants before the move; `rcc_read_size.rs` expected every warning at
    t = 0, where all of its accesses run. Both compare the same list without instants.
  - `rcc_102_pll1_follows_reference_change_while_locked`: "one warning at `t_chg`" becomes the same list plus the
    count after a run to 1 ps before `t_chg` (0) and to `t_chg` (1). A run ends its last instant before it returns, so
    the two counts pin the warning to `t_chg` as the instant did.
- The instant moves: the two RCC-088-system-reset-or tests of `rcc_periph_reset.rs` read the outputs 1 ps after each
  drive of `reset` (at hc(10), hc(13), and hc(9)), as the "Input sampling" entry above names them. No other test
  moves. No requirement text changes.
- spec.md "Ports" and the table above drop the inputs of stub requirements (`nrst`, `sysresetreq`, `iwdg_reset`,
  `wwdg_reset`, `hse`): no modeled behavior reads them, so they get their ports at promotion (the human's rule for
  stub ports). The stub outputs `hsi16`, `pll1_p_ck`, `pll1_q_ck`, `mco`, and `irq` stay, each driving its stated
  constant.

### The `hclk` cycles after a system reset (2026-11-14)
Question: after `reset` asserts at hc(10) and releases at hc(13), a write that sets `APB1RSTR1.TIM2RST` at hc(14)
asserts `tim2_rst` at hc(14) + 1 ps, not at hc(15): the `hclk` edges then lie at hc(n) + 1 ps. Does that break the
one-cycle rule of RCC-077-rstr-assert?
- Decision: the spec holds; nothing changes. RCC-077-rstr-assert counts from the `hclk` cycle running at `t_w`, not
  from a fixed grid: "at the start of the next `hclk` cycle after the one running at `t_w`" (timing convention
  item 1b). The system reset returns `sysclk` to MSIS at 4 MHz (RCC-040-sysclk-reset, "after every system reset";
  RM0456 r7 §11.3.2 p.484, §11.4 p.485), and the model restarts the clock lines at the reset's delivery, 1 ps after
  the line asserts (spec.md "Ports", RCC-088-system-reset-or). So the cycles after the reset start at hc(10) + 1 ps,
  the write at hc(14) falls in the cycle from hc(13) + 1 ps, and the next cycle starts at hc(14) + 1 ps.
- RM0456 r7 gives no phase of `hclk` against the time before a reset (§11.3.2 p.484 states which registers a system
  reset sets, §11.4 p.485 the clock source after it), and firmware cannot see one: the core runs on `hclk`, so its
  accesses after the reset fall on the restarted edges, where RCC-077-rstr-assert gives exactly `t_w` + 1 hc. A write
  between edges, as at hc(14) here, comes only from a test's stimulus. No hardware capture is needed.
- The old model did the same: in `PeripheralHarness`, a reset asserted at hc(10) + 100 ns restarted `hclk` there, and
  a TIM2RST write at hc(14) asserted `tim2_rst` at hc(14) + 100 ns (run on the tree before the `#[model]` RCC). The
  1 ps of the input sampling is the only difference. No test pins the phase, since no requirement states it.

### A system reset during the LSE ready latency (2026-11-16)
Question: a `BDCR` write starts a change of LSERDY or LSESYSRDY (RCC-092-lserdy-set, RCC-094-lserdy-clear,
RCC-095-lsesysrdy-set, RCC-096-lsesysrdy-clear), and a system reset asserts before the change lands. BDCR keeps its
value (RCC-010-system-reset). Does the change still land, and when?
- Decision: the spec holds; no requirement text changes. Each change lands at the instant its requirement gives from
  the write, as without the reset: LSERDY rises at `t_w` + 1 hc and falls at the start of the sixth `lse` cycle after
  the cycle running at `t_x`; LSESYSRDY rises at the start of the second `lse` cycle after the cycle running at `t_w`
  and falls at `t_x` + 1 hc. The `hc` is the `hclk` cycle grid at the write: the restart of `hclk` at the reset (entry
  "The `hclk` cycles after a system reset") restarts the core-domain logic, not the backup-domain logic, so it does
  not move these instants.
- Sources: "These register bits are outside of the core domain ... Any internal or external reset does not have any
  effect on these bits" [RM0456 r7 §11.8.49 p.597]; its header: "LSESYSEN and LSESYSRDY that are reset by power-on
  reset" [p.597]; "A system reset sets all registers to their reset values except the reset flags in RCC_CSR, and the
  registers in the backup domain" [§11.3.2 p.484]. The LSE oscillator and RCC_BDCR are in the backup domain [§10.4
  Figure 32 p.404], supplied by VSW [§10.4.7 p.408]. LSERDY and LSESYSRDY are "set and cleared by hardware to
  indicate when" the oscillator and the LSE system clock are stable [§11.8.49 bit 1 p.599, bit 11 p.598]: they follow
  the oscillator, and LSEON and LSESYSEN, which drive it, survive the reset. So the reset cuts neither the
  oscillator's start or stop nor its ready logic, and each flag ends at the value its control bits imply.
- The `t_w` + 1 hc instants are the timing convention's placeholder for an instant the RM does not give
  (OPEN-T-RCC-1); the RM ties no backup-domain latency to `hclk`, so the placeholder stays fixed at the write. A
  hardware capture of the start-up time overrides it (convention item 6), with or without a reset. No HW-CHECK: the
  sources state that the reset has no effect on these bits.
- Tests: `tests/rcc_lse_reset.rs`, new, one per requirement: `rcc_092_lserdy_rises_through_a_system_reset`,
  `rcc_094_lserdy_falls_through_a_system_reset`, `rcc_095_lsesysrdy_rises_through_a_system_reset`, and
  `rcc_096_lsesysrdy_falls_through_a_system_reset`; plan in tests-acceptance-boot.md "Backup domain". All four fail
  on the model of 3a354a950, which drops the pending changes at the reset.

### The reset placement in the LSE reset tests (2026-11-16)
Question: `rcc_092_lserdy_rises_through_a_system_reset` and `rcc_096_lsesysrdy_falls_through_a_system_reset` fail
on a model that keeps the pending flag changes through the reset. Is the model or the test wrong?
- Decision: the tests are wrong; the requirements and the decision "A system reset during the LSE ready latency" hold.
  The reset asserted at `t_w` + 100 ns and released 1 hc later, at `t_w` + 1 hc + 100 ns, past the latency instant
  `t_w` + 1 hc. The next check names the instant one ps before `t_w` + 1 hc, but the harness only runs forward, so it
  read at `t_w` + 1 hc + 100 ns, where RCC-092-lserdy-set gives LSERDY = 1 and RCC-096-lsesysrdy-clear gives
  LSESYSRDY = 0. The failure showed the test's own read instant (1 250 000 ps in RCC-092's message), not the one it
  read at. The model is right at the named instants once a check reads at them.
- Old form: `sysreset(t)` asserts at `t` and releases at `t` + 1 hc; rcc_092 calls `sysreset(t_w + 100 ns)` and
  rcc_096 `sysreset(t_x + 100 ns)`.
- New form: `sysreset(t, len)` asserts at `t` and releases `len` later; rcc_092 calls `sysreset(t_w + 50 ns, 100 ns)`
  and rcc_096 `sysreset(t_x + 50 ns, 100 ns)`, so the reset falls between the write and the latency instant and each
  check reads after the release, at the instant it names. rcc_094 and rcc_095 keep their 1 hc pulse inside their
  `lse` latency. Every step of a test now asserts that the harness has not yet passed its instant, so a step out of
  order fails with its requirement ID instead of reading later. The checks and their expected values are unchanged.
- Sources: as in "A system reset during the LSE ready latency" [RM0456 r7 §11.8.49 p.597, §11.3.2 p.484]. The RM
  gives no length of the reset that matters here: BDCR and the LSE ready logic ignore any system reset, so any pulse
  inside the latency tests the same requirement.
- Check: all four tests pass on the model of 5495f9b64 and fail on its parent, each at the instant it names.

### A byte access to a fractional register without a warning (2026-11-16)
Question (FX2-ATTR): no model warns on a sub-word access any more (human rule: a narrow access acts on its byte
lanes, or with a bus error where the vendor documents name one). RCC-005-access-widths promised a trace warning for a
byte access to PLL1FRACR, PLL2FRACR, and PLL3FRACR. What does such an access do: a bus error, an action on the
addressed lane, or does the RM leave it open?
- Decision: the RM leaves it open, so a byte access to these registers acts on its byte lane, without a bus error and
  without a warning, as on every other RCC register. The ID and its slug stay.
  - RM0456 r7 §11.8.13 p.531, §11.8.15 p.533, and §11.8.17 p.535 give "Access: no wait state; word and half-word
    access" and state no consequence of a byte access. Every other RCC register header gives "word, half-word, and
    byte access" (§11.8.1 p.512). Chapter 11 names no bus error for a register access; its only illegal-access
    events are the TrustZone ones of §11.5.1 p.506, which TZEN = 0 does not raise here.
  - RM0456 r7 §2.1.12 p.133 turns an 8- or 16-bit access into a 32-bit one only on an APB register; the RCC is on
    AHB3 (Table 6 p.145), so that rule does not apply. ES0499 r12 lists no RCC register-access erratum.
  - The answer of the silicon is a hardware check: hardware-capture queue entry 36.
- Old text: "The RCC shall accept word, half-word and byte accesses to every register; a sub-word write shall change
  only the addressed byte lanes. PLL1FRACR, PLL2FRACR and PLL3FRACR allow only word and half-word access in the RM; a
  byte access to them acts per byte lane with a trace warning (policy P8)."
- New text: "The RCC shall accept word, half-word and byte accesses to every register, without a bus error and
  without a trace warning; a sub-word write shall change only the addressed byte lanes, and a sub-word read shall
  return them. This includes a byte access to PLL1FRACR, PLL2FRACR and PLL3FRACR, for which the RM lists only word
  and half-word access."
- Tests: `rcc_005_subword_access` expects no warning instead of one for `w8(0x038, 0xF8)` and adds `w8(0x039, 0x12)`
  → 0x12F8, the lane-1 write. `rcc_005_byte_read_warns` becomes `rcc_005_byte_read_lanes`: the same reads and values,
  no warning instead of two. The fixture's accessors fail on a bus error, so both tests also pin that none occurs.
  Both failed on the model before the change, each at its warning check only.
- Model: the six FRACR views of `src/rcc.rs` and their helpers go; the three registers are plain storage, whose
  sub-word accesses the register window decodes on their lanes.
- Also changed, as consequences: the P8 line under the terms, and tests.md's two RCC-005 rows.

### RCC-005 in one sentence with one "shall" (2026-11-16)
Question (PR-10 2): the text of RCC-005-access-widths has three "shall"s in one sentence; the writing style allows
one per sentence. Does the behavior change with the wording?
- Decision: no behavior changes. The sentence takes the event form with one "shall"; the write and read effects
  become the clause after the colon. The citation, the tests, and the model stay as they are.
- Old text: "The RCC shall accept word, half-word and byte accesses to every register, without a bus error and
  without a trace warning; a sub-word write shall change only the addressed byte lanes, and a sub-word read shall
  return them."
- New text: "When the bus makes a word, half-word or byte access to an RCC register, the RCC shall act on the
  addressed byte lanes only, without a bus error and without a trace warning: a write changes those lanes, and a
  read returns them."
- Source: as in "A byte access to a fractional register without a warning" [RM0456 r7 §11.8.1 p.512].
- Also changed: the "Check" line of "The reset placement in the LSE reset tests" names 5495f9b64, the commit on the
  branch; 09b412ee0 was its copy before a rebase, with the same patch (PR-07 5).

### The answer of an access while a bus clock is off (2026-11-18)
Question (part 4.13a): the RCC clock gate is memory access middleware in front of each bus-gated peripheral and
answers an access while that peripheral's bus clock is off. What does it answer: read 0 and ignore the write, a bus
error (an AHB or APB error response), or a stall until the clock runs?
- Decision: a read returns 0 and a write is ignored, without a bus error, without a trace warning, and without
  waiting for the line to turn on; the access does not reach the peripheral. New requirement
  RCC-119-gated-access-answer, HW-CHECK (hardware-capture queue entry 38). No requirement's text changes.
  - RM0456 r7 §11.4.24 p.503 says only that such accesses "are not supported", and the caution after it tells
    software to wait the two enable cycles; the note under each enable register repeats it (§11.8.29 p.553,
    §11.8.30 p.556, §11.8.31 p.560, §11.8.32 p.561, §11.8.33 p.562, §11.8.34 p.564, §11.8.35 p.566). No page of
    RM0456 r7 names a bus error, an AHB error, or a wait for a gated peripheral clock: its error answers are for
    flash security and keys (§7.3.5, §7.5), OCTOSPI (§28.4.11), FMC (§27.4), OTFDEC (§52.6.2), and TrustZone
    fetches (§5.4.2). ES0499 r12 lists no erratum on it.
  - Where the RM states the answer of a refused register access without a fetch, it's the silent fail: "returning
    all zero data for read and ignoring any write. No bus error is generated" (§5.4.2 p.201, unprivileged access);
    the same for LPGPIO (§14.3.5 p.644). The gate takes that answer.
  - Firmware never relies on the answer: the Cube HAL's `__HAL_RCC_<periph>_CLK_ENABLE` sets the bit and reads it
    back as the delay before the first access (`stm32u5xx_hal_rcc.h`, as in the Zephyr hal_stm32 module), so a
    gated access is a firmware bug. Reads 0 and writes ignored keep such firmware running, as on the documented
    silent fail; a stall would hang it for good while the bit stays 0.
  - It agrees with the decisions before it: D-RCC-11 and RCC-054-board-clock-wiring (reads 0, writes ignored, no
    trace warning), the PWR decision "PWR-003 as a behavioral test" (no bus error, values kept), and the STM32
    off-rule `bus::GATE_OFF` (`crates/sim-periph-stm32/src/bus.rs`). No spec of the repository states another answer.
- Test: `the_rcc_gate_answers_by_its_requirement` (tests.md "Peripheral clock gating").

### The gate in place of the bus-clock inputs (2026-11-20)
Question (part 4.13b2): the models' own bus-clock gate (`#[bus_clock]`, `sim_periph::GateOff`, `bus::GATE_OFF`) is
gone; the RCC's gate of RCC-119-gated-access-answer, memory access middleware in front of each peripheral its enable
bits gate, is the one gate (specs/architecture/memory-access.md; specs/planned/reactive-state/promises.md "An access
to a target whose bus clock is gated never reaches it"). USART, TIM and FLASH lose the inputs that only gated their
windows. RCC-054-board-clock-wiring maps each peripheral "with the bus-clock input of each on" its line and states
the answer itself. What does it say now, and what do the reads at the instant a line changes see?
- Decision: RCC-054 keeps its ID and intent (the board connects each gated peripheral to the line of its enable bit,
  so that its accesses are refused while the line is off) and states the placement behind the gate; the answer is
  RCC-119's alone (one fact in one place). Source: RM0456 r7 §11.4.24 p.503 ("When the peripheral clock is not
  active, read or write accesses to the peripheral registers are not supported"); the board's placement
  (`crates/sim-board-stm32u585/src/lib.rs` `gated`).
- Old text of RCC-054: "The SoC shall map GPDMA1, FLASH, GPIOA, TIM2, TIM3, TIM4 and USART1 with the bus-clock input
  of each on `gpdma1_hclk`, `flash_hclk`, `gpioa_hclk`, `tim2_pclk`, `tim3_pclk`, `tim4_pclk` and `usart1_pclk`. While
  that line is off (including the two cycles of RCC-051-clock-enable-latency), bus reads of the peripheral shall
  return 0 and bus writes shall be ignored, without a trace warning."
- New text: "The SoC shall place GPDMA1, FLASH, GPIOA, TIM2, TIM3, TIM4 and USART1, at every window it maps each at,
  behind the RCC's gate of the peripheral's enable bit (`rcc.gpdma1_bus()`, `rcc.flash_bus()`, `rcc.gpioa_bus()`,
  `rcc.tim2_bus()`, `rcc.tim3_bus()`, `rcc.tim4_bus()` and `rcc.usart1_bus()`, the lines `gpdma1_hclk`,
  `flash_hclk`, `gpioa_hclk`, `tim2_pclk`, `tim3_pclk`, `tim4_pclk` and `usart1_pclk`), so that while that line is
  off every bus access to the peripheral gets the gate's answer of RCC-119-gated-access-answer."
- The instant a line changes: RCC-051-clock-enable-latency turns the line on "at the start of the second cycle" and
  says "Before that instant the line stays off"; RCC-052-clock-disable-latency turns it off "at the start of the next
  `hclk` cycle". An access at that start runs in the cycle the line already runs (or no longer runs) in, so a read at
  exactly the on instant passes the gate and one at exactly the off instant gets the gate's answer. The board test
  `tim2en_gating` (`crates/sim-board-stm32u585/tests/tim2en_gating.rs`) expects that since this part, and
  `the_rcc_gate_answers_by_its_requirement` already read at the on instant (`plus_hc(t_w, 2)` gives V). Before, the
  old gate read the model's clock input, whose change takes effect at the commit of its instant (timelines.md), so a
  read at the change instant saw the old state: a framework order, not a requirement. No requirement text changes for
  it. (Corrected by "The answer at the instant a line changes, per master" below.)
- Tests: RCC-054's `rcc_054_gated_bus_access` stays planned and unwritten for GPIOA alone (`tests/DEFERRED.md`); the
  board tests `usart1_gated_by_usart1en` (`full_wiring.rs`), `tim_071_bus_off` and `gpdma_012_bus_clock_off`
  (`tim_dma.rs`), and `the_flash_registers_follow_flashen` (`flash_gating.rs`) check the placement of USART1,
  TIM2..TIM4, GPDMA1 and FLASH.
- Also changed: D-RCC-11, the Ports rows of `gpdma1_hclk`, `gpioa_hclk`, `timN_pclk` and `usart1_pclk`, tests.md's
  `[machine]` tag and the `rcc_054_gated_bus_access` row, `tests/DEFERRED.md`; and the specs that named the old gate:
  PWR-003-bus-clock-gate (PWR decisions "PWR-003 behind the RCC's gate"), TIM-070-board-mapping and
  TIM-071-bus-clock-off, GPDMA-012-hclk-gating and GPDMA-121-machine-decoding, the Ports sections of FLASH, TIM,
  USART and GPDMA, and the GPIO port table (each in its decisions).

### The answer at the instant a line changes, per master (2026-11-20)
Question (part 4.13b2 part review): the gate follows the cell its `*_on_due` and `*_off_due` triggers write at the
change instant (`crates/sim-periph-stm32/src/rcc.rs`). A probe's wakeup at that instant runs after the triggers, so
`tim2en_gating` sees the new state; a core access at that instant runs before the hardware actions due then
(specs/architecture/instants.md "The order of actions in one instant"). Which state does each master see at exactly
the on and the off instant?
- Decision: every bus master's access at exactly the change instant sees the line as it was before that instant: a
  core access or a GPDMA beat at the on instant gets the gate's answer of RCC-119-gated-access-answer, and one at the
  off instant passes the gate. A probe's access at that instant, and a `Harness` access after `advance_to` of that
  instant, run after the instant's hardware actions and see the new state. No requirement text changes, and no code
  changes: the triggers and the framework's order give this today.
  - RM0456 r7 §11.4.24 p.503 fixes the line per bus cycle ("the clock is active after 2 cycles of the peripheral bus
    clock"), not the order of accesses inside one instant. RCC-051-clock-enable-latency and
    RCC-052-clock-disable-latency name the instant; the framework's order decides who sees which side of it.
  - That order is the same for every hardware change: the core's accesses at an instant come before the hardware
    actions due then, and among those the bus masters come before the other models (instants.md "The order of actions
    in one instant"); the RCC's triggers are actions of a model that masters no bus. So a load at the on instant
    reads 0 as a load of a flag that hardware sets at that instant reads it clear. A gate that answered the core
    differently from every other model's state change would be a second order.
  - Firmware never depends on the edge: §11.4.24 tells software to wait the two cycles, and the Cube HAL's
    `__HAL_RCC_<periph>_CLK_ENABLE` reads the enable register back before the first access. The old gate (the
    clock input, applied at the commit) gave every master the old state at the change instant too, so no firmware
    run changes.
- Old text (in "The gate in place of the bus-clock inputs"): "An access at that start runs in the cycle the line
  already runs (or no longer runs) in, so a read at exactly the on instant passes the gate and one at exactly the off
  instant gets the gate's answer."
- New text: that holds for a probe's access and a `Harness` access, which run after the instant's hardware actions;
  a bus master's access at the change instant sees the state before it, as above.
- Tests: the board tests `rcc_051_a_core_load_at_the_on_instant_gets_the_gate_s_answer` and
  `rcc_052_a_core_load_at_the_off_instant_still_passes_the_gate`
  (`crates/sim-board-stm32u585/tests/tim2en_cpu_edge.rs`): a core load of TIM2 `ARR` and `CNT` at exactly the on
  and the off instant, each with a control 1 cycle earlier. `tim2en_gating` keeps its probe's values.
