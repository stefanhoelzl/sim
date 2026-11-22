# RCC requirements, acceptance-boot amendment

Model: `sim_periph_stm32::rcc::Rcc`
Sources: RM0456 Rev 7 ch. 11 (§11.4.4 p.492, §11.4.6 pp.493-496, §11.4.7 pp.496-497, §11.4.9 p.498, §11.8.1
pp.512-515, §11.8.6 pp.520-522, §11.8.9 pp.525-527, §11.8.12 pp.530-531, §11.8.30 pp.556-559, §11.8.32 p.562,
§11.8.33 p.563, §11.8.46 p.591, §11.8.49 pp.597-600) and ch. 10 (§10.4.7 "Backup domain access" p.409, §10.10.11
p.458); SVD Keil STM32U5xx_DFP 3.2.0 `RCC_BDCR`, `RCC_PLL1CFGR`, `RCC_PLL1DIVR`, `RCC_CFGR1`, `RCC_AHB2ENR1`,
`RCC_AHB3ENR`, `RCC_APB1ENR1`; ES0499 r12. Second opinion: STM32CubeU5 HAL d88042d `stm32u5xx_hal_rcc.c` and the
Zephyr hello_world image of the corpus (84d3e30f…, `stm32_clock_control_init` 0x08000ebc-0x08001114,
disassembled). Printed page = PDF page.
Instances: RCC, one instance.
Read first: [RCC requirements](spec.md),
[timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md)

This amendment widens the [RCC requirements](spec.md) to what the acceptance boot needs. The traced boot
(boot trace (`archive/reviews/2026-10-29-acceptance-boot-s0.md` at `922dd838`)) hangs in five
RCC polls, in this order: BDCR.LSERDY, BDCR.LSESYSRDY, CR.HSI48RDY, CR.PLL1RDY, CFGR1.SWS = 11; and it enables the
clocks of PWR, GPIOC/D, USART3, and UART4 (plan: also GPIOB..I and AES). The scope is exactly these behaviors. New
requirements get new IDs (RCC-090-bdcr-dbp-gate onward); changes to accepted requirements are in
[Amendments](#amendments-to-accepted-requirements) (old text -> new text, with the citation). The
amendments are approved; [spec.md](spec.md) still holds the old texts. One planner wrote the amendment, and the
reconciler checked it in verification and omission-hunter mode; the conflict list is
[conflicts-acceptance-boot.md](conflicts-acceptance-boot.md), the ID mapping and the reconciliation figures are in
[Reconciliation](#reconciliation).

In scope: BDCR writes gated by the PWR `dbp` signal; LSE ready flags; HSI48 ready flag; PLL1 lock, integer-mode
`pll1_r_ck`, PLL1 configuration lock; the SW/SWS switch between MSIS and PLL1; the gated clocks of PWR, GPIOB..I,
AES, USART3, UART4 (and the USART3/UART4 kernel clocks at USARTxSEL = 00).
Excluded (stay `v1: stub` under their old IDs): PLL2/PLL3; PLL1 fractional mode, P and Q outputs and the
PLL1SRC = 10/11 entries (HSI16, HSE: RCC-064-hsi16-oscillator, RCC-066-hse-oscillator stub); SW = 01/10; SHSI
(RCC-085-hsi48-shsi-stub part); LSI, RTC clock, LSCO, BDRST, CSS on LSE, RTCSEL lock (RCC-086-bdcr-controls part); MSI
PLL mode (RCC-084-msi-pll-mode); EPOD boost (PWR, S3); peripheral reset outputs of the new peripherals
(RCC-077-rstr-assert list unchanged; S7 decides); board wiring of the new lines (RCC-054-board-clock-wiring, S7).

```text
 lse ──► LSEON ──► LSERDY ──► LSESYSEN ──► LSESYSRDY        (BDCR writes only while dbp is high)
 HSI48ON ──► HSI48RDY
 MSIS ──► PLL1 (PLL1CFGR, PLL1DIVR) ──► PLL1ON ──► PLL1RDY ──► pll1_r_ck
 SW = 11 ──► sysclk = pll1_r_ck ──► SWS = 11
```

## Terms
- Policies and terms as in [spec.md](spec.md#terms): P2, P5, P7, P8, `hc`, `t_w`, clock lines, and the timing
  convention.
- `dbp: Input<Level>`: the backup-domain write protection, driven by PWR.
- HW-CHECK: where the sources are silent or contradict each other, the requirement takes the most conservative reading
  firmware relies on, documented as a deviation with evidence, with a model trace warning where firmware could hit
  it; HW-CHECK marks it as to be confirmed on hardware.

## Timing rule of this amendment
OPEN-T-RCC-1 and -2, decided by timing convention item 1b (CONFLICT-RCC-13).
The RM gives no instant for oscillator start-up, PLL lock, ready-flag clear (except where it counts LSE cycles) or
the SWS update. Datasheet start-up times are typ/max ranges (DS13086 r10), not instants. Proposed rule, by timing
convention item 1b as already applied in RCC-052-clock-disable-latency, RCC-063-msi-range and RCC-077-rstr-assert (the RCC logic in the `hclk` domain): such an effect
takes place at the start of the next `hclk` cycle after the one running at the write (`t_w` + 1 hc on the grid). Where
the RM counts LSE cycles (RCC-095-lsesysrdy-set, RCC-096-lsesysrdy-clear) that count is used. Alternative (rejected here, for the reconciler/human):
datasheet typical start-up times (LSE ~2 s would cost 8 M polling cycles at 4 MHz). Hardware capture overrides
(convention item 6). Reconciler: the convention decides this, because the
RM gives no instant and DS13086 r10 gives typ/max ranges, not instants; precedents RCC-052-clock-disable-latency, RCC-063-msi-range (CONFLICT-RCC-13).

## Backup domain (BDCR)

## RCC-090-bdcr-dbp-gate BDCR writes gated by dbp
Status: in (v1)
While the `dbp` input is high (PWR_DBPR.DBP = 1), the RCC shall store bus writes to the writable BDCR fields (SVD
read-write: LSEON, LSEBYP, LSEDRV, LSECSSON, LSESYSEN, RTCSEL, LSEGFON, RTCEN, BDRST, LSCOEN, LSCOSEL, LSION,
LSIPREDIV) and ignore writes to the read-only fields LSERDY, LSECSSD, LSESYSRDY and LSIRDY (bits 1, 6, 11, 27).
HW-CHECK (LSIRDY, CONFLICT-RCC-17 decided 2026-10-29, OPEN-RCC-S6 closed): the SVD and the RM bit table give LSIRDY
read-write, the RM bit text "set and cleared by hardware" [§11.8.49 p.598]. Deviation from the SVD: bit 27 is a
read-only status flag (writes ignored; it reads 0 while LSI is stub), the reading firmware relies on (HAL and Zephyr
only poll it). No trace warning: a write to a status bit has no effect firmware could depend on.
Cite: [RM0456 r7 §11.8.49 p.597 (note: "DBP must be set ... before these can be modified"; bit table r/rw);
§10.10.11 p.458 (DBP = 1: write access enabled); §10.4.7 p.409]  SVD: RCC.BDCR fields, read-only bits 1, 6, 11
Timing: the write instant (convention 1a: storage).
Source note: the RM text at p.597 says "DBP must be set in PWR_BDCR1", but DBP is in PWR_DBPR [§10.10.11 p.458]; this
spec cites DBPR (the correct register).
Reconciler note: RCC-090-bdcr-dbp-gate is storage only. The RM's other write conditions on BDCR stay `stub` with RCC-086-bdcr-controls: the
RTCSEL lock after the first selection [§11.8.49 bits 9:8 p.599], LSECSSON set-once [bit 5 p.599], and LSIPREDIV
writable only while LSION = 0 and LSIRDY = 0 [bit 28 p.597]. Tests write these fields once from their reset state.

## RCC-091-lse-config-lock LSE configuration locked
Status: in (v1)
While LSEON = 1 or LSERDY = 1 (the register state before the write), bus writes to BDCR.LSEDRV, LSEBYP and LSEGFON
shall be ignored; the other fields of the same write are taken. This includes the six `lse` cycles after LSEON is
cleared, while LSERDY is still 1 (RCC-094-lserdy-clear). A write that sets LSEON together with these fields from LSEON = 0 and
LSERDY = 0 takes them (reconciler: the condition is on the state before the write).
Cite: [RM0456 r7 §11.8.49 bits 4:3, 2 p.599, bit 12 p.598 ("can be written only when ... LSEON = 0 and LSERDY = 0")]
SVD: BDCR.LSEDRV, LSEBYP, LSEGFON  Timing: write instant. Same reading as D-RCC-5 (RCC-007-csr-range-write-gate).

## RCC-092-lserdy-set LSERDY set after LSEON
Status: in (v1)
When BDCR.LSEON is set at `t_w` while the `lse` input runs, the RCC shall set BDCR.LSERDY at `t_w` + 1 hc.
Cite: [RM0456 r7 §11.4.7 p.497 ("LSERDY ... indicates whether the LSE crystal is stable"); §11.8.49 bit 1 p.599]
SVD: BDCR.LSEON, LSERDY  Timing: rule above (OPEN-T-RCC-1). HAL: OscConfig LSE poll (hal_rcc.c:936).

## RCC-093-lserdy-no-source LSERDY without LSE source
Status: in (v1)
If the `lse` input is off (no crystal or external clock on the board), then LSERDY shall stay 0 while LSEON = 1.
Cite: [RM0456 r7 §11.4.7 p.497 ("output clock signal is not released until this bit is set"); §11.8.49 bit 1 p.599]
SVD: BDCR.LSERDY  Timing: none.

## RCC-094-lserdy-clear LSERDY clear after LSEON clear
Status: in (v1)
When LSEON is cleared at `t_x`, LSERDY shall clear at the start of the sixth `lse` cycle after the cycle running at
`t_x`, and stay 1 until then.
Cite: [RM0456 r7 §11.8.49 bit 1 p.599 ("After LSEON is cleared, this LSERDY bit goes low after six external low-speed
oscillator clock cycles")]  SVD: BDCR.LSERDY  Timing: `lse` domain, counted as RCC-051-clock-enable-latency counts bus cycles.

## RCC-095-lsesysrdy-set LSESYSRDY set after LSESYSEN
Status: in (v1)
When LSESYSEN is set at `t_w` while LSERDY = 1, the RCC shall set LSESYSRDY at the start of the second `lse` cycle
after the cycle running at `t_w`.
Cite: [RM0456 r7 §11.8.49 bit 11 p.598 ("When LSESYSEN is set, this LSESYSRDY flag is set after two LSE clock
cycles. The LSE clock must be already enabled and stable"); §11.4.7 p.497 (sequence steps 1-3)]
SVD: BDCR.LSESYSEN, LSESYSRDY  Timing: `lse` domain. LSESYSEN set before LSERDY: RCC-117-lsesysen-before-lserdy.

## RCC-096-lsesysrdy-clear LSESYSRDY clear after LSESYSEN clear
Status: in (v1)
When LSESYSEN is cleared at `t_x`, LSESYSRDY shall clear at `t_x` + 1 hc.
Cite: [RM0456 r7 §11.8.49 bit 11 p.598 ("set and cleared by hardware"); HAL hal_rcc.c:961-964 waits for the clear]
SVD: BDCR.LSESYSRDY  Timing: rule above (OPEN-T-RCC-1). LSEON cleared while LSESYSEN = 1: RCC-118-lseon-clear-sysrdy.

## RCC-117-lsesysen-before-lserdy LSESYSEN set before LSERDY
Status: in (v1); Conflicts: OPEN-RCC-S5, CONFLICT-RCC-18; Notes: HW-CHECK
If LSESYSEN is set while LSERDY = 0 (also in the same write as LSEON), then LSESYSRDY shall stay 0 until LSERDY sets and shall set at
the start of the second `lse` cycle after the cycle running at the instant LSERDY sets; the RCC shall emit one trace
warning at the LSESYSEN write (the software precondition of the RM is violated).
Deviation note: the RM states only a software precondition ("The LSE clock must be already enabled and stable"
[§11.8.49 bit 11 p.598]) and no behavior when it is violated. Conservative reading: LSESYS is derived from a running,
stable LSE, so it never becomes ready before LSERDY; HAL OscConfig and Zephyr set LSESYSEN only after LSERDY = 1
(hal_rcc.c:936-964; Zephyr image 0x08000efc-0x08000f54), so firmware that relies on the flag sees the same order.
Firmware can hit the case: the HAL macro `__HAL_RCC_LSE_CONFIG(RCC_LSE_ON)` sets LSEON and LSESYSEN in one write
(stm32u5xx_hal_rcc.h:4280-4282).
Cite: [RM0456 r7 §11.8.49 bit 11 p.598, bit 1 p.599; §11.4.7 p.497 (sequence steps 1-3)]  SVD: BDCR.LSESYSEN,
LSESYSRDY, LSERDY  Timing: `lse` domain, counted from the LSERDY instant (RCC-092-lserdy-set).

## RCC-118-lseon-clear-sysrdy LSEON clear with LSESYSRDY
Status: in (v1); Conflicts: OPEN-RCC-S11, CONFLICT-RCC-18; Notes: HW-CHECK
When LSEON is cleared at `t_x` while LSESYSEN = 1 and LSESYSRDY = 1, LSESYSRDY shall clear in the same instant as
LSERDY (RCC-094-lserdy-clear: the start of the sixth `lse` cycle after the cycle running at `t_x`), and LSESYSEN shall keep its
value; the RCC shall emit one trace warning at the LSEON write.
Deviation note: the LSESYSRDY bit text ends "When the LSEON bit is cleared, LSERDY goes low after six ... cycles"
[§11.8.49 bit 11 p.598] and does not say what LSESYSRDY does. Conservative reading: LSESYS is derived from the LSE, so
its ready flag cannot outlive LSERDY; firmware never sees a ready LSESYS without a running LSE. HAL hits this case:
OscConfig with LSE off clears LSEON with LSESYSEN still 1, polls LSERDY = 0, then clears LSESYSEN and polls
LSESYSRDY = 0 (hal_rcc.c:925-926, 978-992); both readings pass that flow, so the warning marks the uncertain part.
Cite: [RM0456 r7 §11.8.49 bit 11 p.598, bit 1 p.599]  SVD: BDCR.LSESYSRDY, LSESYSEN  Timing: `lse` domain, as RCC-094-lserdy-clear.

## HSI48

## RCC-097-hsi48rdy-set HSI48RDY set after HSI48ON
Status: in (v1)
When CR.HSI48ON is set at `t_w`, the RCC shall set CR.HSI48RDY at `t_w` + 1 hc.
Cite: [RM0456 r7 §11.4.4 p.492; §11.8.1 bits 13, 12 p.514]  SVD: CR.HSI48ON, HSI48RDY  Timing: OPEN-T-RCC-1 rule.

## RCC-098-hsi48rdy-clear HSI48RDY clear after HSI48ON clear
Status: in (v1)
When HSI48ON is cleared at `t_x`, HSI48RDY shall clear at `t_x` + 1 hc.
Cite: [RM0456 r7 §11.8.1 bit 13 p.514 ("set only when HSI48 is enabled"); HAL hal_rcc.c:1039 waits for the clear]
SVD: CR.HSI48RDY  Timing: OPEN-T-RCC-1 rule (the RM gives six cycles for HSI16/MSI/HSE/SHSI, none for HSI48).

## PLL1

## RCC-099-pll1rdy-set PLL1RDY set after PLL1ON
Status: in (v1)
When CR.PLL1ON is set at `t_w` while PLL1CFGR.PLL1SRC = 01 (MSIS, running), the RCC shall set CR.PLL1RDY at `t_w` + 1 hc.
Cite: [RM0456 r7 §11.4.6 p.494 ("PLLxRDY bit indicates that the PLL is ready (meaning locked)"); §11.8.1 bits 25, 24
pp.512-513; §11.8.9 bits 1:0 p.527]  SVD: CR.PLL1ON, PLL1RDY, PLL1CFGR.PLL1SRC  Timing: OPEN-T-RCC-1 rule.

## RCC-100-pll1-no-input PLL1 without input clock
Status: in (v1)
If PLL1ON = 1 while the PLL1 entry clock is absent (PLL1SRC = 00, or the selected oscillator is not ready: MSIS with
MSISRDY = 0, HSI16 with HSIRDY = 0, HSE with HSERDY = 0), then PLL1RDY shall stay 0. (Reconciler: MSIS added; in v1
HSI16 and HSE never become ready, RCC-064-hsi16-oscillator, RCC-066-hse-oscillator stub, so PLL1 locks only on MSIS.)
Cite: [RM0456 r7 §11.8.9 bits 1:0 p.527 ("00: No clock sent to PLL1"); §11.4.6 p.494 note ("make sure that the
reference frequency ... is stable")]  SVD: PLL1CFGR.PLL1SRC  Timing: none.

## RCC-101-pll1rdy-clear PLL1RDY clear after PLL1ON clear
Status: in (v1)
When PLL1ON is cleared at `t_x` while PLL1 is not the system clock, PLL1RDY shall clear at `t_x` + 1 hc.
Cite: [RM0456 r7 §11.8.1 bit 25 p.512; HAL hal_rcc.c:1161-1166 polls PLL1RDY = 0 after the disable]
SVD: CR.PLL1RDY  Timing: OPEN-T-RCC-1 rule.

## RCC-102-pll1-r-output PLL1 R output frequency
Status: in (v1)
While PLL1RDY = 1, PLL1REN = 1 and PLL1FRACEN = 0, the `pll1_r_ck` line shall run at
F(MSIS) / (PLL1M + 1) × (PLL1N + 1) / (PLL1R + 1), where PLL1M, PLL1N and PLL1R are the field values.
Cite: [RM0456 r7 §11.4.6 pp.494-495 (F_VCO = F_ref × PLLxN; F_pll_y = F_VCO / (PLLxy + 1)); §11.8.9 bits 11:8 p.526
("0000: division by 1"); §11.8.12 bits 8:0 p.531 ("0x003: PLL1N = 4"), bits 30:24 p.530]
SVD: PLL1CFGR.PLL1M, PLL1REN, PLL1FRACEN; PLL1DIVR.PLL1N, PLL1R  Timing: the line changes with PLL1RDY (same
instant). Reserved codes and out-of-range settings (PLL1R even codes >= 2, PLL1N codes 0..2, reference outside
4..16 MHz, VCO outside 128..544 MHz, RGE not matching the reference): the formula as given plus one trace warning
(OPEN-RCC-S8/S9 decided by the pattern of accepted policy P9, CONFLICT-RCC-16; tests assert only the formula). PLL
outputs above the Table 115 limit (208 MHz in Range 1, p.498) are a voltage-range operating limit, not a lock
condition: formula, no requirement.
HW-CHECK (reference change or loss while locked; OPEN-RCC-S7 closed, CONFLICT-RCC-19 decided 2026-10-29 by the
unclear-source rule): while PLL1RDY = 1, the PLL1 output follows its reference: when F(MSIS) changes (RCC-063-msi-range), the
`pll1_r_ck` line takes the formula value with the new reference in the same instant, and when the reference stops the
line is off; PLL1RDY stays 1 in both cases. The RCC emits one trace warning at that instant. Deviation note: the RM
only requires a stable reference before PLL1 is enabled [§11.4.6 p.494 note] and documents no unlock behavior for
PLL1; firmware polls PLL1RDY only after PLL1ON, so a model that keeps PLL1RDY and follows the reference cannot hang a
poll firmware relies on.

## RCC-103-pll1-r-off PLL1 R output off
Status: in (v1)
While PLL1RDY = 0 or PLL1REN = 0, the `pll1_r_ck` line shall be off.
Cite: [RM0456 r7 §11.8.9 bit 18 p.525 ("0: pll1_r_ck output disabled"); §11.4.6 p.494]  SVD: PLL1CFGR.PLL1REN
Timing: the line follows PLL1RDY in the same instant; a PLL1REN write at `t_w` acts at `t_w` + 1 hc (rule above).

## RCC-104-pll1cfgr-lock PLL1CFGR locked while on
Status: in (v1)
While PLL1ON = 1 or PLL1RDY = 1, bus writes to PLL1CFGR.PLL1SRC, PLL1RGE, PLL1M and PLL1MBOOST shall be ignored; the
other fields of the same write are taken.
Cite: [RM0456 r7 §11.8.9 bits 1:0 p.527, bits 11:8 and 15:12 p.526 ("can be written only when the PLL1 is disabled
(PLL1ON = 0 and PLL1RDY = 0)"); §11.4.6 p.494 note (PLLxSRC, PLLxRGE "cannot be changed once the PLLx is enabled")]
SVD: PLL1CFGR fields  Timing: write instant. MBOOST's EPOD-boost condition (PWR): OPEN-RCC-S10.

## RCC-105-pll1divr-lock PLL1DIVR locked while on
Status: in (v1)
While PLL1ON = 1 or PLL1RDY = 1, bus writes to PLL1DIVR (PLL1N, PLL1P, PLL1Q, PLL1R) shall be ignored.
Cite: [RM0456 r7 §11.8.12 pp.530-531 (each field: "can be written only when the PLL1 is disabled (PLL1ON = 0 and
PLL1RDY = 0)")]  SVD: PLL1DIVR  Timing: write instant.

## System clock switch

## RCC-106-switch-to-pll1 Switch sysclk to PLL1
Status: in (v1)
When CFGR1.SW is written with 11 at `t_w` while `pll1_r_ck` runs, the RCC shall make `sysclk` the `pll1_r_ck` line
and set CFGR1.SWS = 11, both at `t_w` + 1 hc; `hclk`, `pclk1..3` and `systick_ref_ck` follow (RCC-041-hclk-divider, RCC-042-pclk-dividers, RCC-044-systick-ref-clock).
Cite: [RM0456 r7 §11.4.9 p.498; §11.8.6 bits 3:2 p.521, bits 1:0 p.522]  SVD: CFGR1.SW, SWS
Timing: OPEN-T-RCC-2, rule above.

## RCC-107-switch-pll1-not-running Switch to PLL1 not running
Status: in (v1)
If SW selects PLL1 while `pll1_r_ck` is not running, then `sysclk` and SWS shall keep the previous source; when
`pll1_r_ck` starts later (RCC-099-pll1rdy-set, RCC-102-pll1-r-output), the switch of RCC-106-switch-to-pll1 shall take place in that instant.
Cite: [RM0456 r7 §11.4.9 p.498 ("If a clock source that is not yet ready is selected, the switch occurs when the clock
source becomes ready")]  SVD: CFGR1.SW, SWS  Timing: the instant `pll1_r_ck` starts.

## RCC-108-switch-to-msis Switch sysclk back to MSIS
Status: in (v1)
When SW is written with 00 at `t_w` while SWS = 11, the RCC shall make `sysclk` the MSIS line and set SWS = 00, both
at `t_w` + 1 hc (`hclk` cycle of the old, PLL1 clock).
Cite: [RM0456 r7 §11.4.9 p.498; §11.8.6 pp.521-522; §11.8.1 bit 0 p.515 (MSIS is forced on while it is the system
clock)]  SVD: CFGR1.SW, SWS  Timing: OPEN-T-RCC-2 rule.

## RCC-109-pll1on-held PLL1ON held while system clock
Status: in (v1)
While SWS = 11, a bus write that clears CR.PLL1ON shall leave PLL1ON = 1 (PLL1RDY and `pll1_r_ck` unchanged); the
other bits of the write are taken.
Cite: [RM0456 r7 §11.8.1 bit 24 p.513 ("cannot be reset if the PLL1 clock is used as the system clock"); §11.4.6
p.494 ("The hardware prevents writing PLL1ON to 0")]  SVD: CR.PLL1ON  Timing: write instant.

## RCC-110-pll1ren-held PLL1REN held while system clock
Status: in (v1)
While SWS = 11, a bus write that clears PLL1CFGR.PLL1REN shall leave PLL1REN = 1.
Cite: [RM0456 r7 §11.8.9 bit 18 p.525 ("can be cleared only when the PLL1 is not used as SYSCLK")]
SVD: PLL1CFGR.PLL1REN  Timing: write instant.

## Peripheral clock gating, widened list

## RCC-111-extra-clock-gating Gating of boot peripheral clocks
Status: in (v1)
While its enable bit is 0, the RCC shall hold each of these lines off; while it is 1 (after the latency of RCC-112-extra-enable-latency)
the line shall run at its source: `pwr_hclk` (AHB3ENR.PWREN bit 2, from `hclk`), `gpiob_hclk` .. `gpioi_hclk`
(AHB2ENR1.GPIOBEN .. GPIOIEN bits 1..8, from `hclk`), `aes_hclk` (AHB2ENR1.AESEN bit 16, from `hclk`),
`usart3_pclk` (APB1ENR1.USART3EN bit 18, from `pclk1`), `uart4_pclk` (APB1ENR1.UART4EN bit 19, from `pclk1`),
`flash_hclk` (AHB1ENR.FLASHEN bit 8, from `hclk`; resets to 1, so it runs from power-on and RCC-112-extra-enable-latency applies only after a clear). After
reset all are off except `flash_hclk`.
Cite: [RM0456 r7 §11.4.24 p.503; §11.8.29 reset value p.553, bit 8 p.555 (cf. RCC-020-ahb1enr-reset); §11.8.30 bit 16 p.558, bits 8..1 pp.558-559; §11.8.32 bit 2 p.562; §11.8.33
bits 19, 18 p.563]  SVD: AHB1ENR.FLASHEN, AHB3ENR.PWREN, AHB2ENR1.GPIOBEN..GPIOIEN, AESEN, APB1ENR1.USART3EN, UART4EN  Timing: RCC-112-extra-enable-latency, RCC-113-extra-disable-latency.

## RCC-112-extra-enable-latency Boot clock turn-on latency
Status: in (v1)
When software sets one of the enable bits of RCC-111-extra-clock-gating at `t_w`, the line shall turn on at the start of the second
cycle of that peripheral's bus clock (`hclk` for AHB2/AHB3, `pclk1` for APB1) after the cycle running at `t_w`.
Cite: [RM0456 r7 §11.4.24 p.503 ("active after 2 cycles of the peripheral bus clock")]  Timing: as RCC-051-clock-enable-latency.

## RCC-113-extra-disable-latency Boot clock turn-off latency
Status: in (v1)
When software clears one of the enable bits of RCC-111-extra-clock-gating at `t_w`, the line shall turn off at `t_w` + 1 hc.
Cite: [RM0456 r7 §11.4.24 p.503; timing convention item 1]  Timing: as RCC-052-clock-disable-latency.

## RCC-114-usart3-uart4-kernel USART3 and UART4 kernel clocks
Status: in (v1); Conflicts: CONFLICT-RCC-08, CONFLICT-RCC-14; Notes: decided by extension of CONFLICT-RCC-08 (reconciler: confirmed, CONFLICT-RCC-14)
While CCIPR1.USART3SEL = 00 (UART4SEL = 00), the `usart3_ker_ck` (`uart4_ker_ck`) line shall be `pclk1`, gated by
USART3EN (UART4EN) with the instants of RCC-112-extra-enable-latency, RCC-113-extra-disable-latency. UNCLEAR in the RM, as RCC-053-usart1-kernel-gate: this extends the orchestrator
decision of 2026-10-20 to these instances. The RM text that left RCC-053-usart1-kernel-gate open (§11.4.24 p.503, §11.4 p.486) is the
same for every U(S)ART instance; no source distinguishes the instances, so the decision applies unchanged.
Cite: [RM0456 r7 §11.8.46 bits 5:4, 7:6 p.591 ("00: PCLK1 selected"); §11.4.24 p.503]  SVD: CCIPR1.USART3SEL, UART4SEL

## Boot sequences (`derived:`)

## RCC-115-zephyr-backup-sequence Zephyr backup-domain sequence
Status: in (v1); Notes: derived
`derived:` From reset with the `lse` input at 32.768 kHz, the Zephyr backup-domain sequence (AHB3ENR |= PWREN; `dbp`
high; BDCR LSEDRV = 10; LSEON; poll LSERDY; LSESYSEN; poll LSESYSRDY; `dbp` low) shall end with BDCR = 0x0000_0893
(LSESYSRDY, LSESYSEN, LSEDRV = 10, LSERDY, LSEON) and `pwr_hclk` running.
Premise: RCC-090-bdcr-dbp-gate, RCC-092-lserdy-set, RCC-095-lsesysrdy-set, RCC-111-extra-clock-gating, RCC-112-extra-enable-latency.  Cite: [Zephyr image 0x08000efc-0x08000f54; RM0456 r7 §11.4.7 p.497]

## RCC-116-zephyr-clock-sequence Zephyr clock sequence
Status: in (v1); Notes: derived
`derived:` From reset, the Zephyr clock sequence after the backup domain (ICSCR1 |= MSIRGSEL, MSISRANGE = 4; CR |=
MSIPLLSEL, MSIPLLEN, MSISON; poll MSISRDY; HSI48ON; poll HSI48RDY; PLL1ON cleared; PLL1CFGR = SRC 01, RGE 00, M 0,
MBOOST 0, FRACEN 0, QEN, REN; PLL1DIVR = 0x0101_024F; PLL1ON; poll PLL1RDY; prescalers 1; SW = 11; poll SWS = 11)
shall end with `sysclk` = `hclk` = `pclk1..3` = 160 MHz, `systick_ref_ck` = 20 MHz and SWS = 11. The MSIS range-4
step changes nothing (RCC-063-msi-range: 4 MHz before and after). MSIPLLEN = 1 does not change the MSIS frequency in v1
(RCC-084-msi-pll-mode stays `stub`). HW-CHECK (CONFLICT-RCC-15, decided 2026-10-29: nominal 4 MHz): the silicon runs MSIS locked
to the LSE at 3.998 MHz typ [DS13086 r10 Table 83 p.221], a typ value the RM does not give as an instant or
multiplier; the model keeps the nominal 4 MHz the firmware assumes (CONFIG_SYS_CLOCK_HW_CYCLES_PER_SEC = 160 MHz).
Deviation: sub-0.1 % frequency offset against the silicon, to be confirmed by a hardware capture.
Premise: RCC-063-msi-range, RCC-097-hsi48rdy-set, RCC-099-pll1rdy-set, RCC-102-pll1-r-output, RCC-106-switch-to-pll1.  Cite: [Zephyr image 0x08000f58-0x08001100; RM0456 r7 §11.4.6 pp.494-495]

## Amendments to accepted requirements
Old text -> new text, approved; [spec.md](spec.md) still holds the old texts.

- RCC-027-bdcr-privcfgr-power-on old: "While the PWR backup-domain write protection is active (PWR_DBPR.DBP = 0; always in v1, PWR is not
  modeled), bus writes to BDCR shall be ignored." -> new: "While the `dbp` input is low (PWR_DBPR.DBP = 0; an
  unconnected input is low), bus writes to BDCR shall be ignored." [RM0456 r7 §11.8.49 p.597 note; §10.10.11 p.458].
  decisions.md D-RCC-9 is superseded by the `dbp` input (Ports below). Reconciler: the level at the write instant
  decides (convention 1a); mechanism decided 2026-10-29: the RCC input `dbp: Input<Level>`, driven by PWR
  (CONFLICT-RCC-20).
- RCC-050-bus-clock-gating old list (GPDMA1, GPIOA, TIM2..4, USART1) -> new: that list plus the lines of RCC-111-extra-clock-gating; RCC-051-clock-enable-latency, RCC-052-clock-disable-latency apply to
  them through RCC-112-extra-enable-latency, RCC-113-extra-disable-latency [§11.4.24 p.503].
- RCC-054-board-clock-wiring old "GPDMA1, GPIOA, TIM2, TIM3, TIM4 and USART1" -> new: also PWR, GPIOB..I, AES, USART3, UART4, FLASH on the lines
  of RCC-111-extra-clock-gating (machine level; to be written by board item S7, Assembly Full) [§11.8.30 note p.556].
- RCC-067-pll-lock stub -> PLL1 part `in` (RCC-099-pll1rdy-set..RCC-101-pll1rdy-clear, RCC-104-pll1cfgr-lock, RCC-105-pll1divr-lock); PLL2/PLL3 stay stub.
- RCC-068-pll-vco-frequency stub -> PLL1 integer R output `in` (RCC-102-pll1-r-output, RCC-103-pll1-r-off); P, Q, FRACN, PLL2/3 stay stub.
- RCC-069-sysclk-switch stub -> SW = 00 and 11 `in` (RCC-106-switch-to-pll1..RCC-108-switch-to-msis); SW = 01/10 stay stub (HSI16/HSE stub).
- RCC-070-clear-in-use-oscillator stub -> the PLL1ON part `in` (RCC-109-pll1on-held); HSION/HSEON parts stay stub. RCC-110-pll1ren-held is new (PLL1REN).
- RCC-085-hsi48-shsi-stub stub -> HSI48 part `in` (RCC-097-hsi48rdy-set, RCC-098-hsi48rdy-clear); SHSI stays stub.
- RCC-086-bdcr-controls stub -> storage with DBP and the LSE flags `in` (RCC-090-bdcr-dbp-gate..RCC-096-lsesysrdy-clear, RCC-117-lsesysen-before-lserdy, RCC-118-lseon-clear-sysrdy); LSI, RTC clock, LSCO, BDRST, CSS on LSE stub.
- RCC-063-msi-range: no change. The boot writes MSIRGSEL = 1 with MSISRANGE = 4 (no frequency change, already `in`);
  covered by rcc_063 and RCC-116-zephyr-clock-sequence.
- RCC-009-plain-storage: BDCR is plain storage under RCC-090-bdcr-dbp-gate (not "keeps its power-on value").
- RCC-084-msi-pll-mode (reconciler, no change proposed): stays `stub`. With the `lse` input now used, its register-visible parts
  become implementable: MSIPLLEN cannot be set while LSERDY = 0 and is cleared by hardware when LSEON = 0 [§11.8.1
  bit 3 p.515]. The boot sets MSIPLLEN after LSERDY = 1, so storage gives the same read-back. The MSIS frequency in
  PLL mode is CONFLICT-RCC-15.
- Ports (decisions.md table; accepted 2026-10-29, CONFLICT-RCC-21) new rows: `dbp` input `Input<Level>` (High = DBP 1; from the PWR model, S3);
  outputs `pwr_hclk`, `gpiob_hclk`..`gpioi_hclk`, `aes_hclk`, `usart3_pclk`, `uart4_pclk`, `usart3_ker_ck`,
  `uart4_ker_ck`; `pll1_r_ck` now driven (RCC-102-pll1-r-output); `lse` input now used (RCC-092-lserdy-set..RCC-096-lsesysrdy-clear).

## Errata
ES0499 r12, re-checked for the promoted features.

- 2.2.1 LSE disturbed by PC13: excluded (analog, not register-visible).
- 2.2.5 Hang-up entering Stop 2/3 with HSI48/PLL2/PLL3 on: excluded (low-power modes not in v1).
- 2.2.13 PWR_BDCR1 not write-protected by DBP (N/N/N): excluded: a PWR register (PWR spec, S3); RCC_BDCR is not
  affected. Reconciler correction: N/N/N means "applicable on all revisions, no workaround" (ES0499 r12 p.2 legend),
  so it IS present on rev U; the planner's "not on rev U" was wrong. The PWR spec must reflect it.
- 2.2.27 Spurious MSI PLL unlock: excluded (MSI PLL mode stays stub).
- 2.18.2 IWDG stopped by BDRST: excluded (BDRST stays stub).
- Added by the reconciler (BDCR features promoted here): 2.2.3 LSE low drive mode not functional (N/-/-) and 2.2.16
  LSE medium-low drive not available (N/-/-): excluded, not on rev U, and LSEDRV is storage only (RCC-090-bdcr-dbp-gate, RCC-091-lse-config-lock);
  2.2.10 backup-domain reset with VBAT/VDD from different sources (A/A/A): excluded, analog supply behavior, VBAT not
  modeled; 2.2.12 LSI stays on in VBAT mode (N/-/-) and 2.2.24 SRAM2/PKA/ICACHE erased on BDRST (N/-/-): excluded,
  not on rev U.
No erratum touches PLL1 lock, SW/SWS, HSI48RDY (2.2.5 only in Stop entry) or the enable bits. Counts: 0 reflected,
10 excluded.

## HAL / firmware flag sequences
| Flow | Steps | Requirements |
|---|---|---|
| Zephyr backup domain | PWREN; DBP; BDCR RMW LSEDRV, LSEON; poll LSERDY; LSESYSEN; poll LSESYSRDY | 090, 092, 095, 111, 112, 115 |
| HAL OscConfig LSE | DBP; LSEBYP?; LSEON; poll LSERDY; LSESYSEN, poll LSESYSRDY, or clear and poll 0; off: LSEON = 0, poll LSERDY = 0, LSESYSEN = 0, poll LSESYSRDY = 0 | 090..096, 117, 118 |
| HSI48 (Zephyr, HAL) | HSI48ON; poll HSI48RDY (HAL off: clear, poll 0) | 097, 098 |
| PLL1 (Zephyr, HAL) | PLL1ON = 0, poll PLL1RDY = 0; PLL1CFGR, PLL1DIVR; PLL1ON; poll PLL1RDY | 099..105 |
| Clock switch | SW = 11; poll SWS = 11; HAL back-switch SW = 00 | 106..110 |
| Clock enables | `SET_BIT(ENR)`; read-back as delay | 111..114 |

## Open questions
The reconciler status is in brackets; details and recommendations are in
[conflicts-acceptance-boot.md](conflicts-acceptance-boot.md).

- OPEN-T-RCC-1 / -2 [decided, CONFLICT-RCC-13]: start-up, lock, flag-clear and SWS instants; rule above (+1 hc).
- OPEN-RCC-S5 [decided (a), RCC-117-lsesysen-before-lserdy, HW-CHECK, CONFLICT-RCC-18], S6 [decided: read-only, RCC-090-bdcr-dbp-gate, HW-CHECK,
  CONFLICT-RCC-17], S7 [decided: follows the reference plus a trace warning, RCC-102-pll1-r-output, HW-CHECK, CONFLICT-RCC-19],
  S8 and S9 [decided, CONFLICT-RCC-16], S10 [deferred to the PWR spec S3; the boost signal waits for S3,
  CONFLICT-RCC-20].
- OPEN-RCC-S11 (new, reconciler): LSESYSRDY when LSEON is cleared while LSESYSEN = 1. The LSESYSRDY bit text
  [§11.8.49 bit 11 p.598] ends "When the LSEON bit is cleared, LSERDY goes low after six ... cycles" (it names LSERDY
  inside the LSESYSRDY description). (a) LSESYSRDY clears with LSERDY, six `lse` cycles after the write; (b) it stays
  1 until LSESYSEN is cleared. HAL clears LSEON first, then clears LSESYSEN and waits for LSESYSRDY = 0 only after
  LSERDY = 0 (hal_rcc.c:925-926, 978-992), so the flow does not tell. [decided (a), RCC-118-lseon-clear-sysrdy, HW-CHECK, CONFLICT-RCC-18]
- OPEN-RCC-S12 (new, reconciler): MSIS frequency with MSIPLLEN = 1 [decided: nominal 4 MHz, RCC-116-zephyr-clock-sequence, HW-CHECK,
  CONFLICT-RCC-15].
Planner text of the questions:
- OPEN-RCC-S5: LSESYSEN set while LSERDY = 0: (a) LSESYSRDY sets two LSE cycles after LSERDY sets, (b) never (until
  LSESYSEN is rewritten). RM §11.8.49 p.598 only says the LSE "must be already enabled and stable".
- OPEN-RCC-S6: BDCR.LSIRDY (bit 27): SVD read-write, RM bit table "rw", bit text "set and cleared by hardware"
  [§11.8.49 p.598]. LSI is stub; tests do not write bit 27. (Superseded by the decision: rcc_090 writes bit 27.)
- OPEN-RCC-S7: MSIS range change while PLL1 is locked on MSIS: (a) `pll1_r_ck` follows the new reference at once,
  (b) PLL1RDY drops. RM silent.
- OPEN-RCC-S8: reserved PLL1R codes (even values other than 0 give an odd divider; "only division by one and even
  division factors are allowed" §11.8.12 p.530): (a) formula plus trace warning, (b) formula silently.
- OPEN-RCC-S9: reference outside 4..16 MHz or VCO outside 128..544 MHz [§11.4.6 p.493, §11.8.12 p.531]: "output
  frequency is not guaranteed" (p.494): (a) formula plus trace warning, (b) PLL1RDY stays 0.
- OPEN-RCC-S10: PLL1MBOOST also needs EPOD boost off (PWR) [§11.8.9 p.526]; the PWR condition waits for S3.

## Reconciliation
Single planner, reconciled in verification and omission-hunter mode.

- ID mapping: planner A IDs are the final IDs (RCC-090-bdcr-dbp-gate..RCC-116-zephyr-clock-sequence, no renumbering); there is no planner B. The reconciler
  added no requirement; it added OPEN-RCC-S11, -S12 and the reconciler notes in RCC-090-bdcr-dbp-gate, RCC-091-lse-config-lock, RCC-100-pll1-no-input, RCC-102-pll1-r-output, RCC-114-usart3-uart4-kernel, RCC-116-zephyr-clock-sequence
  and in the Amendments. After the FIXUP (human decisions): RCC-117-lsesysen-before-lserdy (OPEN-RCC-S5) and RCC-118-lseon-clear-sysrdy (OPEN-RCC-S11) added;
  RCC-090-bdcr-dbp-gate (LSIRDY), RCC-102-pll1-r-output (reference change) and RCC-116-zephyr-clock-sequence (nominal MSIS) carry the HW-CHECK decisions.
- Figures: 29 requirements + 10 amendments. One-sided kept 27, dropped 0; reconciler-added 2 (RCC-117-lsesysen-before-lserdy, RCC-118-lseon-clear-sysrdy).
  Resolved 11 (CONFLICT-RCC-13..-23; -15, -17, -18, -19 by the unclear-source rule, tagged HW-CHECK), unresolved 0.
- Citations: every RM0456 r7 citation of the 27 requirements and the amendments was opened (pp.408-409, 458, 490-498,
  503, 512-515, 521-522, 525-527, 530-531, 556-563, 591, 597-600) plus the HAL lines (hal_rcc.c:936, 961-964, 1039,
  1161-1166): 0 failed. Errata: one status misread corrected (2.2.13), five errata added.
- SVD (Keil DFP 3.2.0 STM32U585.svd): BDCR (16 fields), PLL1CFGR (8), PLL1DIVR (4), CFGR1 SW/SWS, CR PLL1ON/RDY and
  HSI48ON/RDY, AHB2ENR1 GPIOB..IEN/AESEN, AHB3ENR.PWREN, APB1ENR1 USART3EN/UART4EN, CCIPR1 USART3SEL/UART4SEL: offsets,
  reset values (BDCR 0, PLL1CFGR 0, PLL1DIVR 0x0101_0280, CFGR1 0) and access match the requirements. The only
  mismatch is BDCR.LSIRDY: read-write in the SVD and in the RM bit table, "set and cleared by hardware" in the RM text
  (S6; decided: read-only, a documented SVD deviation, HW-CHECK). Every in-scope field is covered by a requirement or excluded above (PLL1FRACEN, PEN/QEN, P/Q: stub; RGE: lock
  only, no frequency effect; MBOOST: lock only, S10).
- HAL/LL/Zephyr flag sequences: every flag the Zephyr path polls (LSERDY, LSESYSRDY, MSISRDY, HSI48RDY, PLL1RDY, SWS)
  and every HAL OscConfig/ClockConfig step on LSE, HSI48, PLL1 and SW is covered (table above). HAL sets PLL1REN after
  PLL1RDY (`__HAL_RCC_PLLCLKOUT_ENABLE`, hal_rcc.c:1240): RCC-103-pll1-r-off. Zephyr writes PLL1CFGR right after clearing PLL1ON,
  without polling PLL1RDY = 0 (clock_stm32_ll_u5.c:582-590): harmless from reset (PLL1 never locked); on a warm
  re-init with PLL1 locked, RCC-104-pll1cfgr-lock ignores those writes, as the RM says (a note for S7 triage).
- Omissions checked against the traced boot
  (`archive/reviews/2026-10-29-acceptance-boot-s0.md` at `922dd838`): all five polls are covered
  (RCC-092-lserdy-set, RCC-095-lsesysrdy-set, RCC-097-hsi48rdy-set, RCC-099-pll1rdy-set, RCC-106-switch-to-pll1). MSIPLLEN, set after LSERDY = 1: RCC-084-msi-pll-mode stays stub (Amendments note); frequency:
  CONFLICT-RCC-15. The PWR VOSR.BOOSTRDY and DBPR.DBP polls are PWR (S3). MSIS kept on while it feeds PLL1 as the
  system clock (p.498 "it is not possible to stop it") stays with RCC-065-msi-ready (stub; the boot never clears MSISON).
