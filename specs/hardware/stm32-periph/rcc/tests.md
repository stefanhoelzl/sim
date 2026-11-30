# RCC model test plan

The model tests of the [RCC requirements](spec.md): each test maps 1:1 onto `sim_machine::Harness` calls
(`crates/sim-machine/src/harness/mod.rs`: `access` with `Request::write`/`Request::read`, narrow by `with_size`, `advance_to`, `drive`, `clock`, `output`,
`history`, `same_instant`) on the handles of the model's ports, taken from the description before the build, as in
the USART test plan. Warnings are read without instants: a test that pins a warning's instant compares the count
just before that instant with the count at it. The plan merges the two planners' test plans
(`archive/extractions/rcc/` at `922dd838`), aligned to the reconciled IDs, with
tests fixed where they contradicted a resolution and gaps filled. Expected values come from RM0456 r7 and the SVD
only. Origin: [A] / [B] / [A+B] / [R] (new from the reconciler). Target: [`tests/rcc/`](../../../../legacy/crates/sim-periph-stm32/tests/rcc/).
Tags: `[stub]` = v1: stub (policy P5: planned only, written as code on promotion). `[machine]` = needs the machine
builder (the board's placement of RCC-054-board-clock-wiring), not the single-model harness. `bounded(T)` = only for stub
tests whose instant is an OPEN-T item.

## Fixture
- RCC at 0x4602_0C00, privileged, non-secure, TZEN = 0. `poweron()` = a fresh model at t = 0 (`Rcc::default()`).
  `sysreset()` = the `reset` input asserted for 1 hc, then released; the RCC takes each change 1 ps after it
  (spec.md "Ports"). No HSE/LSE crystal unless stated.
- `w(R, v)` / `r(R)`: 32-bit accesses (register name or offset); `w8/w16/r8/r16`: sub-word. `adv(n)`: advance n hc.
- `hc` = 250 ns (`hclk` at reset). `f(line)@t`: value of the RCC `Clock` output `line` at time t (exact `Freq`, or
  off). Line names: decisions.md "Ports". `warn()`: recorded trace warnings.
- Fail on the unimplemented model: every test asserts at least one non-zero read, an existing clock output with a
  frequency, or an edge. Tests of values that are 0 carry a precondition "a dirty value was stored", or an anchor read
  of a non-zero reset value, so a model that stores nothing or reads 0 everywhere fails them.
- Dirty values (inside the U585 masks of RCC-003-reserved-writable-bits): CR 0x0000_0037 (MSIKERON), ICSCR1 0x4440_0000, ICSCR2 0x0008_4211,
  ICSCR3 0x0011_0000, CFGR1 0x10, CFGR2 0x0004_0000, CFGR3 0x40, PLL1CFGR 0x0007_FF1F, PLL2/3CFGR 0x0007_0F1F, PLLxDIVR
  0x0101_0281, PLLxFRACR 0x0000_FFF8, CIER 0x19FF, AHB1RSTR 0x2, AHB2RSTR1 0x2, AHB2RSTR2 0x1, AHB3RSTR 0x1, APB1RSTR1 0x8,
  APB1RSTR2 0x2, APB2RSTR 0x800, APB3RSTR 0x2, AHB1ENR 0xD000_0102, AHB2ENR1 0xC000_0002, AHB2ENR2 0x1, AHB3ENR 0x8000_0004,
  APB1ENR1 0x8, APB1ENR2 0x2, APB2ENR 0x800, APB3ENR 0x2, xxSMENR 0x0, SRDAMR 0xE0, CCIPR1 0x0555_5555, CCIPR2 0x21,
  CCIPR3 0x41, PRIVCFGR 0x3.
- `rst_check(R, expect, mask)`: `poweron(); w(R, dirty); assert r(R) == dirty (precondition, named in the message);
  sysreset(); assert r(R) & mask == expect`.

## Instances, layout, access
- rcc_001_base_and_alias [A+B]: `w(0x4602_0CE0, 1)` (CCIPR1); `r(0x4602_0CE0)` = 1 and `r(0x5602_0CE0)` = 1;
  `w(0x5602_0C9C, 0x8)` (APB1ENR1 via the alias); `r(0x4602_0C9C)` = 0x8.
- rcc_002_register_offsets [B, masks R]: for each register write its dirty value at base + offset and read it back at
  that offset (values above; RO/WO registers: CRRCR read unchanged, CIFR reads 0 after writing 0x1DFF, CICR covered by
  rcc_004; CSR: `w(ICSCR1, 0x4480_0000)` first (ranges stay 4), then
  `w(CSR, 0x0000_5800)`: `r(CSR) & 0xFF00` = 0x5800; BDCR and
  SECCFGR: rcc_027, rcc_008). Plus the non-zero reset reads at their offsets: CR 0x000 = 0x35, ICSCR2 0x00C = 0x0008_4210,
  PLL1DIVR 0x034 = 0x0101_0280, AHB1ENR 0x088 = 0xD000_0100, AHB3ENR 0x094 = 0x8000_0000, CSR 0x0F4 = 0x0C00_4400.
- rcc_003_reserved_bits [A+B, R masks]: `w(R, 0xFFFF_FFFF)` then `r(R)` == mask for: AHB1ENR 0xD107_110F, AHB2ENR1
  0xD9BF_55FF, APB1ENR1 0x017E_483F, APB2ENR 0x0067_7800, CFGR3 0x0003_0070, CIER 0x0000_19FF, CFGR2 0x001F_077F (DPRE
  absent). Then `w(R, 0)`: AHB1ENR, AHB2ENR1, APB2ENR read 0; APB1ENR1 reads 0x0000_0800 (WWDGEN set-only, RCC-006-set-only-bits).
  Absent-device bits individually: AHB1ENR bit 21 (DCACHE2EN), APB1ENR1 bit 25 (USART6EN), APB2ENR bit 24 (USBEN) written
  1 read 0.
- rcc_004_read_only_fields [B+R]: (a) `w(CFGR1, 0x0000_001C)`: `r(CFGR1)` = 0x10 (SWS stays 00, STOPWUCK taken).
  (b) `w(CR, 0x0000_2437 )` (RDY bits 2, 5, 10, 13 written 1, HSI48ON etc. 0): `r(CR) & 0x2A02_A424` = 0x24 (only the
  reset MSISRDY/MSIKRDY), `r(CR) & 0x2` = 0x2 (MSIKERON taken). (c) `w(ICSCR1, 0x4480_0000 | 0x000F_FFFF)` (ranges stay
  4): `r(ICSCR1)` = 0x4480_0000 (bits 19:0 read 0, bit 23 reads 1). (d) `w(CSR, 0xFE00_0000)`:
  `r(CSR) & 0xFE00_0000` = 0x0C00_0000. (e) `w(CICR, 0x1DFF)`:
  `r(CICR)` = 0 and anchor `r(CR)` = 0x37.
- rcc_005_subword_access [A+B, A's WWDGEN step fixed]: `w(APB1ENR1, 0x0100_0001)`; `w8(0x09D, 0x40)` → `r(APB1ENR1)` =
  0x0100_4001; `w16(0x09E, 0x0020)` → 0x0020_4001; `w8(0x09C, 0x00)` → 0x0020_4000; `r16(0x09E)` = 0x0020; `r8(0x09D)` =
  0x40, no warning. `w8(0x038, 0xF8)` (PLL1FRACR, the RM lists no byte access) → `r(PLL1FRACR)` = 0xF8;
  `w8(0x039, 0x12)` → 0x12F8; no bus error and no warning.
- rcc_005_byte_read_lanes [R, read side of RCC-005-access-widths]: `w(PLL1FRACR, 0x0000_FFF8)`; `r8(0x038)` = 0xF8;
  `r8(0x039)` = 0xFF; `r16(0x038)` = 0xFFF8; `r(PLL1FRACR)` = 0x0000_FFF8; no bus error and no warning.
- rcc_006_set_only_bits [B, A]: `w(ICSCR1, 0x4480_0000)`: bit 23 = 1; `w(ICSCR1, 0x4400_0000)`: bit 23 still 1;
  `w(APB1ENR1, 0x800)`: 0x800; `w(APB1ENR1, 0)`: still 0x800; `w(CR, 0x0008_0035)`: CR bit 19 = 1; `w(CR, 0x35)`: bit 19
  still 1; `sysreset()`: ICSCR1 bit 23 = 0, APB1ENR1 = 0, CR = 0x35.
- rcc_007_csr_range_write_rule [B]: with MSIRGSEL = 0: `w(CSR, 0x0000_5500)`: `r(CSR) & 0xFF00` = 0x4400. Then
  `w(ICSCR1, 0x4480_0000)`; `w(CSR, 0x0000_8500)`: `r(CSR) & 0xFF00` = 0x8500 and `f(sysclk)` = 4_000_000 from then on
  for `adv(10)`.
- rcc_008_seccfgr_raz_wi [A+B]: anchor `r(CR)` = 0x35; `r(SECCFGR)` = 0; `w(SECCFGR, 0x1FFF)`; `r(SECCFGR)` = 0 and
  `r(CR)` = 0x35.
- rcc_009_plain_storage [A+B]: `w(CR, 0x37)`: `r(CR)` = 0x37 and `f(sysclk)` stays 4_000_000; `w(CFGR1, 0x30)`: 0x30,
  `f(sysclk)` unchanged; `w(CCIPR2, 0x21)`, `w(CCIPR3, 0x41)`, `w(SRDAMR, 0xE0)`, `w(PRIVCFGR, 3)`, `w(CIER, 0x19FF)`,
  `w(AHB1SMENR, 0)`: each reads back; `w(PLL1DIVR, 0x0101_0281)`: reads back and no clock output changes.

## Reset
- rcc_010_system_reset_restores [B, R; attempt 2]: `w(ICSCR1, 0x4480_0000)` (MSIRGSEL = 1, MSISRANGE = MSIKRANGE = 4:
  MSIS stays 4 MHz, so the test does not depend on stub RCC-063-msi-range), `w(CSR, 0x0000_5500)` (standby ranges, used only
  after Standby), `w(AHB2ENR1, 0xC000_0001)`, `w(APB2ENR, 0x4000)`; `adv(4)`; preconditions `f(gpioa_hclk)` = 4_000_000
  and `f(usart1_ker_ck)` = 4_000_000 (USART1SEL = 00, RCC-045-usart1-kernel-clock); then `w(CCIPR1, 1)`, `w(CFGR3, 0x40)`,
  `w(APB1ENR1, 0x807)` (no clock asserted after these: their effects are stub); `sysreset()`; then `r(ICSCR1)` =
  0x4400_0000, `r(CSR)` = 0x0C00_4400, `r(AHB2ENR1)` = 0xC000_0000, `r(APB2ENR)` = 0, `r(CCIPR1)` = 0, `r(CFGR3)` = 0,
  `r(APB1ENR1)` = 0, `f(gpioa_hclk)` = off, `f(usart1_ker_ck)` = off (USART1EN = 0 after the reset, RCC-053-usart1-kernel-gate),
  `f(hclk)` = 4_000_000, `f(pclk2)` = 4_000_000.
- rcc_010_system_reset_keeps_hse_bypass [R; later behavior question, decisions.md "System reset keeps CR.HSEBYP and
  CR.HSEEXT"]: `w(CR, 0x0014_0037)` (HSEBYP, HSEEXT, and MSIKERON set; HSEON = 0, so the HSE bits are writable);
  precondition `r(CR)` = 0x0014_0037; `sysreset()`; then `r(CR)` = 0x0014_0035 (HSEBYP and HSEEXT kept, MSIKERON
  restored).
- rcc_011_reset_cr [A+B]: `rst_check(CR, 0x35, 0xFFFF_FFFF)`.
- rcc_012_reset_icscr1 [A+B]: `rst_check(ICSCR1, 0x4400_0000, 0xFFFF_FFFF)`.
- rcc_013_reset_icscr2 [A+B]: `rst_check(ICSCR2, 0x0008_4210, 0xFFFF_FFFF)`.
- rcc_014_reset_icscr3_crrcr [A+B]: `rst_check(ICSCR3, 0x0010_0000, 0xFFFF_FFFF)`; `r(CRRCR)` = 0 with anchor
  `r(ICSCR3)` = 0x0010_0000.
- rcc_015_reset_cfgr1_cfgr3 [A+B]: `rst_check(CFGR1, 0, ~0)`, `rst_check(CFGR3, 0, ~0)`.
- rcc_016_reset_cfgr2 [A+B]: `rst_check(CFGR2, 0, ~0)` (not 0x6000).
- rcc_017_reset_pll [A+B]: `rst_check` PLL1/2/3CFGR = 0, PLL1/2/3FRACR = 0, PLL1/2/3DIVR = 0x0101_0280.
- rcc_018_reset_cier_cifr [A+B]: `rst_check(CIER, 0, ~0)`; `r(CIFR)` = 0 with anchor `r(CR)` = 0x35.
- rcc_019_reset_rstr [A+B]: `rst_check` on the eight RSTR registers, expect 0.
- rcc_020_reset_ahb1enr [A+B]: `rst_check(AHB1ENR, 0xD000_0100, ~0)` (not 0xD020_0100).
- rcc_021_reset_ahb2enr1 [A+B]: `rst_check(AHB2ENR1, 0xC000_0000, ~0)`.
- rcc_022_reset_ahb2enr2 [A+B]: `rst_check(AHB2ENR2, 0, ~0)` (not 0x8000_0000).
- rcc_023_reset_ahb3_apb_enr [A+B]: `rst_check(AHB3ENR, 0x8000_0000, ~0)`; APB1ENR1, APB1ENR2, APB2ENR, APB3ENR → 0.
- rcc_024_reset_smenr [A+B, R masks]: `rst_check(R, mask, mask)` with masks AHB1 0xF107_110F, AHB2_1 0xD9BF_55FF, AHB2_2
  0x0000_0111, AHB3 0x8000_1665, APB1_1 0x017E_483F, APB1_2 0x0080_0222, APB2 0x0067_7800, APB3 0x0030_F8E2 (dirty 0
  reads `r & mask` = 0 as the precondition).
- rcc_025_reset_ccipr_srdamr [A+B]: `rst_check` SRDAMR, CCIPR1, CCIPR2, CCIPR3 → 0.
- rcc_026_reset_csr [A+B]: `poweron()`: `r(CSR)` = 0x0C00_4400; `w(ICSCR1, 0x4480_0000)`, `w(CSR, 0x0000_5500)`;
  `sysreset()`: `r(CSR)` = 0x0C00_4400 (ranges back to 4, BORRSTF/PINRSTF kept). Which flags a reset adds: rcc_074.
- rcc_027_bdcr_privcfgr [A+B+R]: anchor `r(CR)` = 0x35; `r(BDCR)` = 0; `w(BDCR, 0x0000_0001)` (LSEON, DBP = 0):
  `r(BDCR)` = 0 and `r(CR)` = 0x35; `rst_check(PRIVCFGR, 0, ~0)`.

## Enable registers
- rcc_030_enr_bits_rw [A+B]: for (reg, bit) in (AHB1ENR, 0), (AHB2ENR1, 0), (APB1ENR1, 0), (APB1ENR1, 1), (APB1ENR1, 2),
  (APB2ENR, 14): `v = r(reg)`; `w(reg, v | 1<<bit)`: `r` = v | 1<<bit; `w(reg, v)`: `r` = v. Also boundary bits of the
  same registers: AHB1ENR bit 31, AHB2ENR1 bit 31, APB2ENR bit 22.
- rcc_031_plat_init_sequence [A+B]: replay from reset: `v = r(0x088)` = 0xD000_0100, `w(0x088, v|1)`; `v = r(0x08C)` =
  0xC000_0000, `w(0x08C, v|1)`; `v = r(0x09C)` = 0, `w(0x09C, v|7)`; `v = r(0x0A4)` = 0, `w(0x0A4, v|0x4000)` (one hc
  apart); then reads 0xD000_0101, 0xC000_0001, 0x0000_0007, 0x0000_4000; each gated line of RCC-050-bus-clock-gating is on 2 hc after its
  write; `f(usart1_ker_ck)` = 4_000_000.

## Clock tree after reset
- rcc_040_sysclk_reset [A+B]: `f(sysclk)@0` = 4_000_000; still at `adv(1000)`; `r(CR) & 0x4` = 0x4; `r(CFGR1) & 0xF` = 0;
  `r(ICSCR1) & 0x0080_0000` = 0; `(r(CSR) >> 12) & 0xF` = 4. After `sysreset()` again 4_000_000.
- rcc_041_hclk_reset [A+B]: `f(hclk)@0` = 4_000_000 and after `adv(1000)`.
- rcc_042_pclk_reset [A+B]: `f(pclk1)`, `f(pclk2)`, `f(pclk3)` = 4_000_000 at t = 0 and after `adv(1000)`.
- rcc_043_timer_clock_x1 [A+B]: `w(APB1ENR1, 0x7)`; `adv(2)`: `f(tim2_ker_ck)`, `f(tim3_ker_ck)`, `f(tim4_ker_ck)` =
  4_000_000 (= pclk1, not 2×).
- rcc_044_systick_ref [B]: `f(systick_ref_ck)@0` = 500_000.
- rcc_045_usart1_kernel_pclk2 [A+B]: `w(APB2ENR, 0x4000)`; `adv(2)`: `f(usart1_ker_ck)` = 4_000_000 = `f(pclk2)`.

## Peripheral clock gating
- rcc_050_lines_off_at_reset [A+B]: at t = 0 and after `adv(100)`: `gpdma1_hclk`, `gpioa_hclk`, `tim2_pclk`, `tim3_pclk`,
  `tim4_pclk`, `tim2_ker_ck`, `tim3_ker_ck`, `tim4_ker_ck`, `usart1_pclk` are off; anchor `f(hclk)` = 4_000_000. Then each
  enable bit alone (fresh model): only its own lines turn on (others stay off), at 4_000_000; USART1EN also turns on
  `usart1_ker_ck` (RCC-053-usart1-kernel-gate, decided), which is not an "other" line here.
- rcc_051_enable_latency [A+B]: per (reg, bit, lines) from RCC-050-bus-clock-gating, fresh model, `adv(10)`, write at `t_w`:
  `f(line)@(t_w)` = off, `@(t_w + 1 hc)` = off, `@(t_w + 2 hc)` = 4_000_000 (exact; `history` has one change at t_w + 2 hc).
- rcc_052_disable_next_cycle [A+B]: per line, enabled and `adv(10)`; clearing write at `t_w`: `f@(t_w)` = 4_000_000,
  `f@(t_w + 1 hc)` = off (history change exactly at t_w + 1 hc).
- rcc_051_a_core_load_at_the_on_instant_gets_the_gate_s_answer, rcc_052_a_core_load_at_the_off_instant_still_passes_the_gate
  [R] [machine] (decisions "The answer at the instant a line changes, per master";
  `crates/sim-board-stm32u585/tests/tim2en_cpu_edge.rs`): the core, the RCC and TIM2 behind `rcc.tim2_bus()` at reset
  clocks; a core load of TIM2 `ARR` (and of a counting `CNT`) at exactly the instant the line turns on reads 0, and at
  exactly the instant it turns off reads the register (`0xFFFF_FFFF`, the count); with the change 1 hc earlier, the
  other answer.
- rcc_053_usart1_kernel_gated [A+B] (decision 2026-10-20, CONFLICT-RCC-08): from reset `f(usart1_ker_ck)` = off;
  `w(APB2ENR, 0x4000)` at
  `t_w`: off at t_w + 1 hc, 4_000_000 at t_w + 2 hc; clearing write at `t_x`: off at t_x + 1 hc.
- rcc_054_gated_bus_access [R] [machine]: U585 machine, `Gpio` A mapped behind `rcc.gpioa_bus()` as the board places it. From reset:
  `w(GPIOA_ODR, 0x20)` then `r(GPIOA_MODER)` = 0 and `r(GPIOA_ODR)` = 0 (clock off: writes ignored, reads 0), no warning
  recorded. `w(AHB2ENR1, 0xC000_0001)` at t_w; a GPIOA_ODR write at t_w + 1 hc is ignored (reads 0 later); at t_w + 2 hc
  `r(GPIOA_MODER)` = 0xABFF_FFFF and `w(GPIOA_ODR, 0x20)` reads back 0x20. Same pattern for USART1 (`r(USART1_ISR)` =
  0x0280_00C0 once `usart1_pclk` is on, 0 before).
- the_rcc_gate_answers_by_its_requirement [R] (RCC-119-gated-access-answer): `Harness` with the RCC and a test model
  `M` with one read-write register at offset 0 that resets to a non-zero value `V`, placed behind the gate with
  `.with(range, rcc.usart1_bus())`. Every access below on the cycle grid, each checked for no bus error and, at the
  end, no warning recorded.
  - From reset (USART1EN = 0, nothing enables it yet): `r(M+0)` = 0, and `w(M+0, W)` with `W` ≠ `V`, both complete
    while `usart1_pclk` stays off (the gate does not wait for the line).
  - `w(APB2ENR, 0x4000)` at `t_w`: at `t_w + 1 hc` `r(M+0)` = 0 (the two cycles of RCC-051-clock-enable-latency); at
    `t_w + 2 hc` `r(M+0)` = `V` (the gated write did not reach `M`); then `w(M+0, W)` and `r(M+0)` = `W`.
  - Clearing write of APB2ENR at `t_x`: at `t_x + 1 hc` `r(M+0)` = 0 and `w(M+0, V)`; after `w(APB2ENR, 0x4000)`
    and 2 hc, `r(M+0)` = `W` (the second gated write did not reach `M` either).

## Stub behavior
All tests of this section are `[stub]`.

- rcc_060_hpre_codes [stub][B]: per code 0..15, fresh model: `w(CFGR2, code)` at t_w: `f(hclk)@t_w` = 4_000_000,
  `@(t_w + 1 hc)` = 4_000_000 / {1×8, 2, 4, 8, 16, 64, 128, 256, 512}[code] (code 15: 15625/2 Hz); `f(sysclk)` unchanged.
- rcc_061_ppre_codes [stub][A+B]: `w(CFGR2, 0x0000_0540)` (PPRE1 = 100, PPRE2 = 101): pclk1 2_000_000, pclk2 1_000_000 from
  t_w + 1 hc; `w(CFGR3, 0x70)`: pclk3 250_000; hclk 4_000_000. With PPRE2 = /2: `w(APB2ENR, 0x4000)` at t_x: `usart1_pclk`
  on at t_x + 2 cycles of pclk2 = t_x + 1000 ns (RCC-051-clock-enable-latency with a slower bus clock).
- rcc_062_timer_clock_x2 [stub][A+B]: `w(APB1ENR1, 1)`; `w(CFGR2, 0x40)`: pclk1 2_000_000, `tim2_ker_ck` 4_000_000;
  PPRE1 = 101: 1_000_000 / 2_000_000; PPRE1 = 111: 250_000 / 500_000.
- rcc_063_msi_ranges [A+B; promoted 2026-10-21, code: tests/rcc_msi_range.rs]: per range r, fresh model:
  `w(ICSCR1, 0x0080_0000 | r<<28 | 4<<24)` at t_w: `f(sysclk)@(t_w + 1 hc)` = {48e6, 24e6, 16e6, 12e6, 4e6, 2e6,
  4e6/3, 1e6, 3.072e6, 1.536e6, 1.024e6, 768e3, 400e3, 200e3, 400e3/3, 100e3}[r] (ranges 6, 14: exact fractions,
  OPEN-RCC-S1 decided); `f(sysclk)` = 4_000_000 before t_w + 1 hc (exactly one change, at t_w + 1 hc, for r != 4);
  `hclk`, `pclk1`, `pclk2` follow `sysclk`. MSIRGSEL selection [R]: `w(ICSCR1, r<<28 | 4<<24)` (MSIRGSEL = 0) leaves
  `f(sysclk)` = 4_000_000 (the CSR range); then `w(ICSCR1, 0x0080_0000 | r<<28 | 4<<24)` switches to range r at its
  t_w + 1 hc; then `w(CSR, 0x0000_8400)` (MSISSRANGE = 8, stored per RCC-007-csr-range-write-gate) leaves `f(sysclk)` at range r.
- rcc_064_hsi16 [stub][A+B]: `w(CR, 0x135)` at t_w: HSIRDY (bit 10) = 0 at t_w, = 1 by t_w + 3.6 us (bounded(OPEN-T-RCC-1),
  DS13086 tsu max); `f(hsi16)` = 16_000_000; `w(CR, 0x35)` at t_x: HSIRDY = 1 at t_x + 374 ns, 0 at t_x + 375 ns.
- rcc_065_msi_ready_and_forced_on [stub][A+B]: `w(CR, 0x05)` (MSIKON = 0) at t_w: MSIKRDY clears at t_w + 6 MSIK cycles
  (1.5 us); `w(CR, r(CR) & ~1)` while MSIS is SYSCLK: MSISON and MSISRDY stay 1.
- rcc_066_hse [stub][A+B]: board HSE crystal 16 MHz: `w(CR, r|1<<16)`: HSERDY = 1 by t_w + 10 ms (bounded); with HSEON = 1
  `w(CR, r|1<<18)` leaves HSEBYP 0; with HSEON = 0 HSEBYP and HSEEXT are taken.
- rcc_067_pll_lock [stub][A+B]: `w(PLL1CFGR, 0x0004_0001)`, `w(PLL1DIVR, 0x0101_0227)`, PLL1ON: PLL1RDY by t_w + 50 us
  (bounded); then a write changing PLL1N is ignored.
- rcc_068_pll_formula [stub][B]: as rcc_067: `f(pll1_r_ck)` = 80_000_000; with PLL1FRACR = 0x1000<<3 and PLL1FRACEN = 1:
  81_000_000; DIVR 0x0104_0631 (PLL off when written): P 50_000_000, Q 40_000_000, R 100_000_000.
- rcc_069_sw_switch [stub][A+B]: HSION, HSIRDY = 1; `w(CFGR1, 1)`: SWS = 01 by t_w + 10 us (bounded(OPEN-T-RCC-2)),
  `f(sysclk)` = 16_000_000; `w(CFGR1, 2)` without HSE: SWS stays 01 after `adv(1000)`.
- rcc_070_source_in_use [stub][B]: with SYSCLK = HSI16: `w(CR, r & ~(1<<8))`: HSION stays 1; same for HSE (HSEON).
- rcc_071_usart_kernel_select [stub][A+B]: HSI16 on; `w(APB2ENR, 0x4000)`; `w(CCIPR1, s)` for s = 1, 2, 3 (board LSE):
  `f(usart1_ker_ck)` = 4_000_000 (SYSCLK), 16_000_000, 32_768 from t_w + 1 hc.
- rcc_072_systick_lsi_lse [stub][R]: board LSE; `w(CCIPR1, 2<<22)`: `f(systick_ref_ck)` = 32_768.
- rcc_073_rmvf [stub][A+B]: `r(CSR) & 0xFE00_0000` = 0x0C00_0000; `w(CSR, 0x0080_4400)`; `adv(1)`: flags = 0.
- rcc_074_reset_flags [stub][B]: after RMVF, per reset source input (NRST, IWDG, WWDG, BOR, OBL, low-power) one reset:
  the matching flag (26, 29, 30, 27, 25, 31) is set; it survives a following `sysreset()`.
- rcc_075_sftrstf [stub][B]: after RMVF, a SYSRESETREQ reset: `r(CSR) & 0x1000_0000` = 0x1000_0000.
- rcc_076_clock_interrupts [stub][A+B]: `w(CIER, 1<<3)`; HSION: when HSIRDYF (CIFR bit 3) sets, the `irq` output is high in
  the same instant (convention item 2); `w(CICR, 1<<3)`: flag and `irq` low in the write instant (convention item 1a, human 2026-10-21). With CIER = 0 the flag does
  not set (it is set only while HSIRDYIE = 1, RM0456 r7 §11.8.19 p.538) and `irq` stays low.
- rcc_077_*, rcc_087_*, rcc_088_* (crates/sim-periph-stm32/tests/rcc_periph_reset.rs) and rcc_089_* (crates/sim-board-stm32u585/tests/rcc_089_periph_reset_wiring.rs): per (reg, bit, line) (AHB2RSTR1 0 `gpioa_rst`, AHB1RSTR 0 `gpdma1_rst`,
  APB1RSTR1 0..2 `tim2..4_rst`, APB2RSTR 14 `usart1_rst`): set at t_w → asserted at t_w + 1 hc; `adv(400)` still asserted
  and reads 1; clear at t_x → released at t_x + 1 hc; other lines unaffected.
- rcc_078_msitrim [stub][A]: `c = (r(ICSCR1) >> 10) & 0x1F`; `w(ICSCR2, (0x0008_4210 & ~(0x1F<<10)) | 3<<10)`;
  `adv(1)`: `(r(ICSCR1) >> 10) & 0x1F` = c + 3.
- rcc_079_privilege [stub][A+B]: `w(PRIVCFGR, 2)`: unprivileged `r(CR)` = 0 (privileged 0x35); unprivileged
  `w(AHB2ENR1, 0xC000_0001)` ignored.
- rcc_080_trustzone [stub][B]: board TZEN = 1: secure `w(SECCFGR, 0x20)` reads 0x20; non-secure `w(CFGR1, 1)` ignored,
  non-secure `r(CFGR1)` = 0; non-secure `w(SECCFGR, 0)` ignored and an illegal-access event recorded.
- rcc_081_dis_bits [stub][B]: GPIOAEN, USART1EN, TIM2EN, GPDMA1EN set; `w(CFGR2, 1<<17)`: `gpioa_hclk` off at +1 hc;
  `1<<20`: `usart1_pclk` off; `1<<19`: `tim2_pclk` off; `1<<16`: `gpdma1_hclk` off.
- rcc_082_mco [stub][B]: `w(CFGR1, 0x1100_0000)`: `f(mco)` = 2_000_000; `w(CFGR1, 0x4200_0000)`: 250_000.
- rcc_083_css [stub][B]: HSE as SYSCLK, CSSON; the board crystal stops: CSSF = 1, HSEON = 0, SWS = 00, `f(sysclk)` =
  4_000_000, NMI request raised (bounded 10 us); `w(CICR, 1<<10)` clears CSSF.
- rcc_084_msi_pll_mode [stub][B]: without LSE ready `w(CR, r|1<<3)`: MSIPLLEN reads 0.
- rcc_085_hsi48 [stub][B]: `w(CR, r|1<<12)`: HSI48RDY by t_w + 6 us (bounded).
- rcc_086_bdcr_with_dbp [stub][A]: PWR fixture DBP = 1: `w(BDCR, 1)` (LSEON): `r(BDCR) & 1` = 1; `poweron()`: 0.

## Coverage
Requirements: 68 (RCC-001-register-window..RCC-009-plain-storage, RCC-010-system-reset..RCC-027-bdcr-privcfgr-power-on, RCC-030-enable-bits-storage..RCC-031-bench-plat-init, RCC-040-sysclk-reset..RCC-045-usart1-kernel-clock, RCC-050-bus-clock-gating..RCC-054-board-clock-wiring, RCC-060-hpre-decode..RCC-086-bdcr-controls, RCC-119-gated-access-answer). `in`: 41 (none UNRESOLVED;
one `[machine]`: 054); `stub`: 27. Every requirement has one named test above (`rcc_NNN_*`, and
`the_rcc_gate_answers_by_its_requirement` for RCC-119-gated-access-answer), RCC-010-system-reset two, RCC-051-clock-enable-latency and
RCC-052-clock-disable-latency one board test each: 71 tests, none
without a requirement. Every test fails on the unimplemented model (reasons in the fixture; rcc_008/018/027 use anchor reads).
