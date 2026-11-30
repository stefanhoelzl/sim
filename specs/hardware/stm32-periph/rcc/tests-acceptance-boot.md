# RCC model test plan, acceptance-boot amendment

The model tests of the [acceptance-boot amendment](spec-acceptance-boot.md), written by its single planner.
Requirements: [spec-acceptance-boot.md](spec-acceptance-boot.md) (RCC-090-bdcr-dbp-gate..RCC-118-lseon-clear-sysrdy, plus RCC-027-bdcr-privcfgr-power-on amended and one new test of RCC-010-system-reset). Fixture,
notation, and rules as [tests.md](tests.md#fixture) (`Fx`, `w`/`r`, `adv(n)` in `hc` = 250 ns at reset, `f(line)@t`,
`sysreset()`). Expected values from RM0456 r7 and the SVD; instants from the amendment's timing rule.
Tags: `[code]` = written in [`tests/rcc_boot_clocks.rs`](../../../../legacy/crates/sim-periph-stm32/tests/rcc_boot_clocks.rs) (existing ports only). `[skeleton]` =
needs a port the model does not have yet (`dbp` input, the new gated outputs; both accepted,
CONFLICT-RCC-20/-21); written as code by the test writer against the interface skeleton
([flow per item](../../../../.claude/agents/reconciler.md)), 1:1 from this plan. Not blocked on any human decision.
`HW-CHECK` = expected values follow a decided deviation (unclear-source rule) to be confirmed on hardware.
Extra fixture for `[skeleton]`: `dbp(level)` drives the proposed `dbp: Input<Level>` (unconnected = low);
`lse(f)` drives the existing `lse` clock input. LSE edges with `lse` driven at t = 0 at 32 768 Hz:
`edge(k)` = ceil(k x 10^12 / 32 768) ps (the framework's cycle grid rounds up), for example edge(10) = 305 175 782 ps,
edge(12) = 366 210 938 ps, edge(16) = 488 281 250 ps.
Zephyr PLL1 values: PLL1CFGR = 0x0006_0001 (SRC = MSIS, QEN, REN), PLL1DIVR = 0x0101_024F (N 80, R /2):
4 MHz x 80 / 2 = 160 MHz. `pll1_locked()`: these values, PLL1ON at hc(10), PLL1RDY precondition at hc(11).
`pll1_sysclk()`: then SW = 11 at hc(20), SWS = 11 precondition at hc(21).

## Backup domain
- rcc_027_dbp_gates_bdcr [skeleton] (RCC-027-bdcr-privcfgr-power-on amended): `w(BDCR, 0x10)` with `dbp` unconnected: `r(BDCR)` = 0;
  `dbp(High)` at hc(2); `w(BDCR, 0x10)` at hc(4): `r` = 0x10; `dbp(Low)` at hc(6); `w(BDCR, 0)` at hc(8): `r` = 0x10.
- rcc_090_bdcr_write_mask [skeleton]: `dbp(High)`; `w(BDCR, 0x1300_933C | 0x842)` (LSEBYP, LSEDRV = 11, LSECSSON,
  RTCSEL = 11, LSEGFON, RTCEN, LSCOEN, LSCOSEL, LSIPREDIV; plus read-only bits 1, 6, 11): `r(BDCR)` = 0x1300_933C.
  LSEON, LSESYSEN, LSION and BDRST are not written (their behavior is other requirements or stub).
  `sysreset()`: `r(BDCR)` = 0x1300_933C (RCC-010-system-reset keeps BDCR).
  HW-CHECK leg (LSIRDY read-only, CONFLICT-RCC-17): fresh model, `dbp(High)`; `w(BDCR, 0x0800_0000)` (bit 27 only):
  `r(BDCR)` = 0 (LSI stub, LSIRDY reads 0); then `w(BDCR, 0x1300_933C | 0x0800_0000)`: `r(BDCR)` = 0x1300_933C.
- rcc_091_lse_config_locked [skeleton]: `lse(32 768)`, `dbp(High)`, `w(BDCR, 0x08)` (LSEDRV = 01); `w(BDCR, 0x09)`
  (LSEON) at hc(4); at hc(5) LSERDY = 1; `w(BDCR, 0x1015)` (LSEDRV = 10, LSEBYP, LSEGFON, LSEON): `r & 0x101D` =
  0x0009. Second model without `lse`: `w(BDCR, 0x1)` (LSEON, LSERDY stays 0); `w(BDCR, 0x1015)`: `r & 0x101D` = 0x1.
  Anchor (second model): `w(BDCR, 0)` (LSEON = 0, LSERDY = 0), then `w(BDCR, 0x14)`: `r` = 0x14.
  [R] LSERDY-only leg (third model, `lse(32 768)`, `dbp(High)`): `w(BDCR, 0x09)` at hc(4) (LSERDY = 1 at hc(5));
  `w(BDCR, 0x08)` (LSEON cleared, LSEDRV kept) at t_x = edge(10) + 1 ps; at t_x + 1 hc (LSERDY still 1, RCC-094-lserdy-clear)
  `w(BDCR, 0x14)`: `r & 0x101D` = 0x08; at edge(16) (LSERDY = 0) `w(BDCR, 0x14)`: `r & 0x101D` = 0x14.
  [R] Same-write leg (fresh model, `lse(32 768)`, `dbp(High)`): `w(BDCR, 0x11)` (LSEDRV = 10 with LSEON, from
  LSEON = 0, LSERDY = 0): `r & 0x1D` = 0x11.
- rcc_092_lserdy_sets [skeleton]: `lse(32 768)`, `dbp(High)`; `w(BDCR, 1)` at hc(4): LSERDY 0 at hc(4) and
  before(hc(5)), 1 at hc(5) and at hc(4000).
- rcc_093_lserdy_needs_lse [skeleton]: `dbp(High)`, no `lse`; `w(BDCR, 1)` at hc(4): `r(BDCR)` = 0x1 at hc(4000)
  (LSERDY 0). Anchor in a second model with `lse(32 768)`: LSERDY = 1 at hc(5).
- rcc_094_lserdy_clears_after_six_lse_cycles [skeleton]: as rcc_092; `w(BDCR, 0)` at t_x = edge(10) + 1 ps:
  LSERDY 1 at before(edge(16)), 0 at edge(16). Boundary: in a fresh run the write at t_x = edge(10) exactly also
  clears at edge(16).
- rcc_095_lsesysrdy_two_lse_cycles [skeleton]: as rcc_092, LSERDY = 1; `w(BDCR, 0x81)` at t_w = edge(10) + 1 ps:
  LSESYSRDY 0 at before(edge(12)), 1 at edge(12); `r(BDCR)` = 0x883.
- rcc_096_lsesysrdy_clears [skeleton]: after rcc_095, `w(BDCR, 0x01)` at t_x (on the hc grid): LSESYSRDY 1 at
  before(t_x + 1 hc), 0 at t_x + 1 hc.
- rcc_117_lsesysrdy_waits_for_lserdy [skeleton] HW-CHECK (CONFLICT-RCC-18 S5): `lse(32 768)`, `dbp(High)`;
  `w(BDCR, 0x81)` (LSEON and LSESYSEN in one write, from LSERDY = 0) at hc(4): LSERDY 1 at hc(5) (RCC-092-lserdy-set);
  LSESYSRDY 0 at hc(5) and at before(edge(2)), 1 at edge(2) = 61 035 157 ps (second `lse` cycle after the cycle
  running at hc(5)); `r(BDCR)` = 0x883. Warnings: exactly one `Warning::from(RccWarning::LsesysenBeforeLseReady)`, at hc(4) (the LSESYSEN write).
- rcc_118_lsesysrdy_clears_with_lserdy [skeleton] HW-CHECK (CONFLICT-RCC-18 S11): as rcc_095 (LSESYSRDY = 1 at
  edge(12)); `w(BDCR, 0x80)` (LSEON cleared, LSESYSEN kept) at t_x = edge(20) + 1 ps: LSERDY and LSESYSRDY 1 at
  before(edge(26)), both 0 at edge(26) = 793 457 032 ps; `r(BDCR)` = 0x80 at edge(26). Warnings: exactly
  one `Warning::from(RccWarning::LseonClearedWhileSysReady)`, at t_x (the LSEON write); none before it (the rcc_095 steps do not warn).
- System reset during the latency (decisions.md "A system reset during the LSE ready latency"), in
  [`tests/rcc_lse_reset.rs`](../../../../legacy/crates/sim-periph-stm32/tests/rcc_lse_reset.rs): `lse(32 768)`, `dbp(High)` at zero; `sysreset(t, len)`
  asserts `reset` at t and releases it at t + len; each step fails unless it lies at or after the previous one; each
  flag changes at the instant of its requirement, as without the reset.
  - rcc_092_lserdy_rises_through_a_system_reset: `w(BDCR, 1)` at t_w = hc(4), `sysreset(hc(4) + 50 ns, 100 ns)`:
    LSERDY 0 at before(hc(5)), 1 at hc(5) and at hc(4000).
  - rcc_094_lserdy_falls_through_a_system_reset: LSERDY = 1 as in rcc_092 without the reset; `w(BDCR, 0)` at
    t_x = edge(10) + 1 ps, `sysreset(t_x + 1 hc, 1 hc)`: LSERDY 1 at before(edge(16)), 0 at edge(16) and 4000 hc later.
  - rcc_095_lsesysrdy_rises_through_a_system_reset: LSERDY = 1; `w(BDCR, 0x81)` at t_w = edge(10) + 1 ps,
    `sysreset(t_w + 1 hc, 1 hc)`: `r & 0x883` = 0x83 at before(edge(12)), 0x883 at edge(12) and 4000 hc later.
  - rcc_096_lsesysrdy_falls_through_a_system_reset: LSESYSRDY = 1 at edge(12); `w(BDCR, 1)` at t_x = hc(1500),
    `sysreset(hc(1500) + 50 ns, 100 ns)`: `r & 0x883` = 0x803 at before(hc(1501)), 0x3 at hc(1501) and at hc(6000).

## HSI48 [code]
- rcc_097_hsi48rdy_sets_one_cycle_after_hsi48on: `w(CR, 0x35 | 1<<12)` at hc(4): HSI48RDY 0 at hc(4) and
  before(hc(5)), 1 at hc(5) and hc(400).
- rcc_098_hsi48rdy_clears_one_cycle_after_hsi48on_cleared: HSI48 on, RDY = 1 at hc(10) (precondition);
  `w(CR, 0x35)` at hc(10): RDY 1 at hc(10) and before(hc(11)), 0 at hc(11).

## PLL1 [code]
- rcc_099_pll1rdy_sets_one_cycle_after_pll1on: Zephyr values, PLL1ON at hc(10): PLL1RDY 0 at hc(10) and before(hc(11)),
  1 at hc(11) and hc(500).
- rcc_100_no_entry_clock_no_lock: PLL1SRC = 00, PLL1ON: PLL1RDY 0 and `pll1_r_ck` off at hc(500); anchor: PLL1ON
  cleared, PLL1CFGR = Zephyr at hc(501) reads back, PLL1ON: RDY at hc(502). Second model PLL1SRC = 10 with HSION = 0:
  RDY and HSIRDY 0 at hc(500), line off.
- rcc_101_pll1rdy_clears_one_cycle_after_pll1on_cleared: `pll1_locked()`, `w(CR, 0x35)` at hc(20): RDY 1 at hc(20)
  and before(hc(21)), 0 at hc(21); `pll1_r_ck` 160 MHz at before(hc(21)), off at hc(21).
- rcc_102_pll1_r_frequency: per case, `f(pll1_r_ck)` 400 hc after PLL1ON: Zephyr 160 MHz; R = 0: 320 MHz; R = 3:
  80 MHz; R = 127: 2.5 MHz; N field 31 (VCO 128 MHz), R = 0: 128 MHz; N field 135 (VCO 544 MHz), R = 1: 272 MHz;
  MSIS range 0 (48 MHz), M = 5, RGE = 11, N field 39, R = 1: 160 MHz; MSIS 48 MHz, M = 11, Zephyr DIVR: 160 MHz.
- rcc_102_pll1_follows_reference_change_while_locked HW-CHECK (CONFLICT-RCC-19): `w(ICSCR1, MSISRANGE 2 |
  MSIKRANGE 4 | MSIRGSEL)` (16 MHz, Table 113 p.490) at t = 0; it takes effect at hc(1) (RCC-063-msi-range), so `hclk` runs
  at 16 MHz (62 500 ps cycles) from hc(1) and RCC-099-pll1rdy-set / RCC-063-msi-range count their + 1 hclk cycle in those cycles. At hc(5)
  PLL1CFGR = Zephyr | M 3 (/4: reference 4 MHz, RGE 00 = 4..8 MHz), PLL1DIVR N field 39, R = 1; PLL1ON at hc(10) =
  2 500 000 ps: PLL1RDY and `pll1_r_ck` 80 MHz at 2 562 500 ps; `w(ICSCR1, MSISRANGE 1 | MSIKRANGE 4 | MSIRGSEL)`
  (24 MHz: reference 6 MHz, VCO 240 MHz) at hc(20) = 5 000 000 ps: 80 MHz at 5 062 499 ps, 120 MHz at 5 062 500 ps
  (RCC-063-msi-range instant); PLL1ON and PLL1RDY 1 at 5 062 500 ps and hc(500); `pll1_r_ck` changes from hc(1): exactly
  (2 562 500 ps, 80 MHz), (5 062 500 ps, 120 MHz). Warnings: exactly one `Warning::Model { .. }`, at 5 062 500 ps. All settings stay inside the RM limits, so no out-of-range warning of RCC-102-pll1-r-output can add to the count.
- rcc_103_pll1_r_off_until_locked_and_enabled: `pll1_locked()`: line off at hc(10) and before(hc(11)), 160 MHz at
  hc(11). PLL1CFGR = SRC MSIS | QEN (no REN), PLL1ON: RDY 1 and line off at hc(500); REN written at hc(500)
  (accepted, reads back): line off at before(hc(501)), 160 MHz at hc(501).
- rcc_104_pll1cfgr_locked_while_on_or_ready: `pll1_locked()`; at hc(20) `w(PLL1CFGR, SRC 10 | RGE 11 | M 3 | MBOOST 1 |
  PEN | QEN | REN)`: reads 0x0007_0001; at hc(30) PLL1ON cleared and the same write without PEN: reads 0x0006_0001
  (RDY still 1); at hc(31): taken.
- rcc_105_pll1divr_locked_while_on_or_ready: `pll1_locked()`; `w(PLL1DIVR, 0x0303_0627)` at hc(20): reads
  0x0101_024F, line still 160 MHz; at hc(40) PLL1ON cleared and the write again: ignored; at hc(41): taken.

## System clock switch [code]
- rcc_106_sw_pll1_switches_sysclk: `pll1_locked()`, `w(CFGR1, 3)` at hc(20): SWS 00 at hc(20) and before(hc(21));
  `r(CFGR1)` = 0xF at hc(21); `sysclk`, `hclk`, `pclk1..3` 4 MHz at before(hc(21)), 160 MHz at hc(21);
  `systick_ref_ck` 500 kHz -> 20 MHz; `sysclk` has exactly one change from hc(1): (hc(21), 160 MHz).
- rcc_107_sw_waits_for_pll1: Zephyr values, `w(CFGR1, 3)` at hc(4) with PLL1 off: at hc(20) CFGR1 = 0x3, `sysclk`
  4 MHz; PLL1ON at hc(20): SWS 00 at before(hc(21)); at hc(21) PLL1RDY, CFGR1 = 0xF, `sysclk` 160 MHz; one change.
- rcc_108_sw_back_to_msis: `pll1_sysclk()`; `w(CFGR1, 0)` at t_x = hc(21) + 16 x 6 250 ps (160 MHz grid): SWS 11 until
  before(t_x + 6 250 ps); at t_x + 6 250 ps CFGR1 = 0, `sysclk` and `hclk` 4 MHz, `pll1_r_ck` still 160 MHz.
- rcc_109_pll1on_kept_while_sysclk: `pll1_sysclk()`; `w(CR, 0x35 | HSI48ON)` at hc(30): PLL1ON and HSI48ON read 1;
  at hc(60) PLL1ON, PLL1RDY 1, `pll1_r_ck` and `sysclk` 160 MHz.
- rcc_110_pll1ren_kept_while_sysclk: `pll1_sysclk()`; `w(PLL1CFGR, 0x0003_0001)` (REN cleared, PEN set) at hc(30):
  reads 0x0007_0001; at hc(60) `pll1_r_ck` and `sysclk` 160 MHz.
- rcc_010_system_reset_from_pll1_sysclk (RCC-010-system-reset, new test): `pll1_sysclk()`, HSI48ON; `sysreset()` at hc(30); one hc
  later: CR = 0x35, CFGR1 = 0, PLL1CFGR = 0, PLL1DIVR = 0x0101_0280, `sysclk` and `hclk` 4 MHz, `pll1_r_ck` off.

## Gated lines [skeleton]
Lines of RCC-111-extra-clock-gating: (AHB3ENR bit 2 `pwr_hclk`), (AHB2ENR1 bits 1..8 `gpiob_hclk`..`gpioi_hclk`), (AHB2ENR1 bit 16
`aes_hclk`), (APB1ENR1 bit 18 `usart3_pclk` + `usart3_ker_ck`), (APB1ENR1 bit 19 `uart4_pclk` + `uart4_ker_ck`).
- rcc_111_new_lines_off_at_reset: all lines listed above (not `flash_hclk`) off at t = 0 and hc(100) (anchor `f(hclk)` = 4 MHz); per bit alone (fresh
  model, written at hc(4)): its lines 4 MHz at hc(100), every other line of RCC-111-extra-clock-gating and RCC-050-bus-clock-gating off.
- rcc_111_flash_hclk_runs_from_power_on (RCC-111-extra-clock-gating; existing test `flash_hclk_runs_from_power_on_and_follows_flashen` in crates/sim-periph-stm32/src/rcc.rs; board test `flash_gating::the_flash_registers_follow_flashen`): `flash_hclk` runs at `f(hclk)` from t = 0 (FLASHEN resets to 1, no latency) and follows FLASHEN after a clear (RCC-112-extra-enable-latency, RCC-113-extra-disable-latency).
- rcc_054_flash_wiring (RCC-054-board-clock-wiring; board test `flash_gating::the_flash_registers_follow_flashen`): the FLASH registers sit on `flash_hclk` and follow FLASHEN (reads 0, writes ignored while the line is off).
- rcc_112_new_enable_latency: per bit, write at t_w = hc(10): off at t_w and t_w + 1 hc, 4 MHz at t_w + 2 hc; one
  history change. With PLL1 as sysclk (`pll1_sysclk()`): GPIOCEN at t_w on the 160 MHz grid: on at t_w + 12 500 ps.
- rcc_113_new_disable_next_cycle: per bit, enabled, then cleared at t_x: 4 MHz at t_x, off at t_x + 1 hc.
- rcc_114_usart3_uart4_kernel_pclk1: USART3EN at t_w: `usart3_ker_ck` off at t_w + 1 hc, 4 MHz (= `pclk1`) at
  t_w + 2 hc, off 1 hc after the clearing write; same for UART4EN / `uart4_ker_ck`; with `pll1_sysclk()` both run at
  160 MHz.

## Boot sequences
- rcc_115_zephyr_backup_domain_sequence [skeleton]: `lse(32 768)` at t = 0; replay one access per hc: AHB3ENR |= 4;
  `dbp(High)`; BDCR = (BDCR & !0x18) | 0x10; BDCR |= 1; poll LSERDY (set at the read 1 hc later); BDCR |= 0x80; poll
  LSESYSRDY (set at the start of the second `lse` cycle after the write, edge-based); `dbp(Low)`: `r(BDCR)` = 0x893,
  `f(pwr_hclk)` = 4 MHz.
- rcc_116_zephyr_clock_sequence [code]: replay of 0x08000f58-0x080010fe with one hc between polled writes and
  their reads: MSISRDY, HSI48RDY, PLL1RDY and SWS = 11 are each set at the first read; PLL1CFGR = 0x0006_0001,
  PLL1DIVR = 0x0101_024F; at the end `sysclk`, `hclk`, `pclk1..3` 160 MHz, `systick_ref_ck` 20 MHz; `sysclk` has one
  change, at the SW write + 1 hc (the range-4 step changes nothing).
  HW-CHECK (CONFLICT-RCC-15, decided: nominal 4 MHz): the replay sets MSIPLLEN without an LSE; the 160 MHz values
  use the nominal MSIS 4 MHz (RCC-084-msi-pll-mode stub, RCC-116-zephyr-clock-sequence deviation note).

## Decisions touching tests
The human's decisions on the conflicts of the amendment.

- CONFLICT-RCC-15 (MSI PLL-mode frequency, nominal 4 MHz): rcc_116. HW-CHECK.
- CONFLICT-RCC-17 (LSIRDY read-only): rcc_090 HW-CHECK leg. HW-CHECK.
- CONFLICT-RCC-18 (LSESYSRDY edge cases): rcc_117, rcc_118. HW-CHECK.
- CONFLICT-RCC-19 (reference change while locked): rcc_102_pll1_follows_reference_change_while_locked. HW-CHECK.
- CONFLICT-RCC-20/-21 (`dbp` input, new port names accepted): the 15 `[skeleton]` tests use these names.

## Coverage
Requirements 29 (RCC-090-bdcr-dbp-gate..RCC-118-lseon-clear-sysrdy) + RCC-027-bdcr-privcfgr-power-on (amended) + RCC-010-system-reset (new test). Tests 32: 17 `[code]` (all fail on the
current model: 17 of 17 checked, `cargo test --test rcc_boot_clocks`, re-run after the FIXUP), 15 `[skeleton]` (do
not compile without the new ports). Every requirement has >= 1 test; no test without a requirement. Reconciler
additions: two cases in rcc_091 (the LSERDY-only leg and the same-write leg of RCC-091-lse-config-lock); after the FIXUP: the
rcc_090 bit-27 leg, rcc_102_pll1_follows_reference_change_while_locked ([code]), rcc_117, rcc_118 ([skeleton]).
Reconciler review of the `[code]` tests: expected values recomputed from RM0456 r7 (PLL1N field + 1, PLL1M field + 1,
PLL1R field + 1, MSIS ranges per RCC-063-msi-range, Table 113 p.490), instants from the timing rule; no change needed.
