# PWR conflict list

The reconciler's conflict list for the [PWR requirements](spec.md) (PWR-001-register-window..PWR-034-boost-vos-warning),
written in acceptance-boot step S3 on 2026-10-29. One planner (A) plus this reconciler as omission hunter, so "A" is the
planner's claim and "B" the alternative (planner option, other source, or reconciler finding). Planner open points
keep their old IDs in brackets. Sources as in the spec header; RM0456 r7 page = PDF page. Timing follows the
[global timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md) (rule 1a access effects, 1b
logic effects at t_w + 1 hc).

## Conflicts

CONFLICT-PWR-01  PWR-015-regsel-set-regs, PWR-016-regsel-clear-regs, PWR-019-vos-increase-rdy [OPEN-T-PWR-1] (REGS, VOSRDY transition times)
A: DS13086 typical tSMPS/tLDO/tVOST after t_w + 1 hc; tests bounded (old at t_w + 1 hc, new by the DS maximum)
B: timing convention 1b: the change takes effect at t_w + 1 hc; DS bands not modeled
Evidence: the RM gives no time [§10.5.2 p.409, §10.5.4 pp.410-411, §10.10.4 p.450, §10.10.16 p.463]; DS13086 r10 Table 76
pp.213-214 gives typ/max bands, not instants. The human-approved convention applies wherever the RM leaves an instant
open; documented RM delays only take precedence. Same class and same resolution as S2 CONFLICT-RCC-13 (oscillator and
PLL lock bands, DS13086). Bounded tests are tolerance windows, which the extractor's test rules forbid without a
human-approved tolerance rule. HAL and Zephyr loops pass with either (50 us budget, Zephyr unbounded).
Resolution: B. Hardware capture may override (convention item 6; ops/hw-capture-queue.md). Not a human item. Tests
rewritten to exact instants (old value at t_w + 1 hc - 1 ps, new at t_w + 1 hc). Consequence: VOSRDY and ACTVOSRDY
never read 0 (PWR-019-vos-increase-rdy, PWR-022-actvosrdy-always-one).

CONFLICT-PWR-02  PWR-023-boosten-set-rdy [OPEN-T-PWR-2] (BOOSTRDY after BOOSTEN = 1)
A: t_w + 1 hc (convention)   B: a fixed booster startup time
Evidence: RM "set by hardware when the power booster startup time is reached" [§10.10.4 p.451]; no value in RM0456,
DS13086 or ES0499 (reconciler search). Convention 1b decides.
Resolution: A. Hardware capture may override. Not a human item.

CONFLICT-PWR-03  PWR-021-actvos-follows-vos [OPEN-T-PWR-3] (instant ACTVOS takes the new VOS)
A: regulator target, t_w + 1 hc   B: reached level, when VOSRDY sets
Evidence: with CONFLICT-PWR-01 the level is reached at t_w + 1 hc, so both readings give the same instant.
Resolution: A (= B). Not a human item.

CONFLICT-PWR-04  PWR-022-actvosrdy-always-one [OPEN-PWR-4, OPEN-PWR-10] (ACTVOSRDY after a decrease; a VOS write during a transition)
A: ACTVOSRDY stays 1 after a decrease; a new write restarts from the current state
Evidence: with CONFLICT-PWR-01 no transition lasts beyond t_w + 1 hc; a second write in the same hc takes effect at its
own t_w + 1 hc (last write wins). No source gives a decrease time.
Resolution: A; OPEN-PWR-10 needs no requirement (no transition state outlives 1 hc). Tested in pwr_022.

CONFLICT-PWR-05  PWR-023-boosten-set-rdy [OPEN-PWR-5] (booster prerequisites; ESCALATION E3 EPOD clock line)
A: BOOSTRDY follows BOOSTEN in every range; no EPOD clock input   B: BOOSTRDY needs range 1/2 and a running EPOD clock
(new RCC -> PWR clock line)
Evidence: RM §10.5.4 pp.410-411 tells software to set PLL1MBOOST and enable the PLL1 source before BOOSTEN (software
order, not a hardware condition stated for BOOSTRDY); §10.10.4 p.451 BOOSTEN "must be set in range 1 and range 2"
(software guidance). Every traced boot meets the prerequisites (Zephyr set_epod_booster, HAL OscConfig).
Resolution: A, settled by the standing unclear-source rule (.claude/agents/reconciler.md "Silent or contradicting sources", human 2026-10-29):
the RM is silent on a hardware condition, so the most conservative reading firmware relies on (BOOSTRDY follows BOOSTEN) is taken.
Deviation: BOOSTRDY sets also outside range 1/2 and without a running EPOD clock; no RCC -> PWR clock line (E3, none needed).
Model warning: PWR-034-boost-vos-warning (BOOSTEN set outside range 1/2). No warning for the clock (no state to test it against). HW-CHECK:
BOOSTRDY with BOOSTEN in range 3/4 or with PLL1 off, and the startup time (CONFLICT-PWR-02). Hardware capture may override.

CONFLICT-PWR-06  PWR-005-state-retention (reconciler finding: the 1-hc effect when the bus clock stops before t_w + 1 hc)
A (planner): transitions run in simulated time, not in bus-clock cycles   B: the effect waits for the next bus-clock cycle
Evidence: the PWREN gating concerns register access [RM0456 r7 §11.4.24 p.503]; the regulator and booster logic is
not gated by the interface clock. HAL sets BOOSTEN and switches the PWR clock off a few instructions later
[stm32u5xx_hal_rcc.c:1213-1223], always after t_w + 1 hc at the CPU clock = HCLK, so no traced flow depends on it.
Resolution: A, made exact: `hc` = the bus-clock period at the write instant (PWR-005-state-retention Timing). Not a human item.

CONFLICT-PWR-07  PWR-031-other-svd-registers [OPEN-C-PWR-6] (registers outside the boot scope)
A: Default-Stub behavior inside the model: SVD reset-value storage, SVD field modes, one `Unmodeled` warning per
register   B: `RazWi` + `Unmapped` per access, as FLASH-011-unmodeled-offsets / ICACHE
Evidence: S0 trace: every PWR register the boot touches is RMW; Zephyr with CONFIG_STM32_BACKUP_SRAM polls BDCR1.BREN
(soc.c:69-71) and the wake-up/pull code RMWs PUCRx/PDCRx/APCR; under B such a poll hangs and RMW loses bits. B keeps one
rule across FLASH/ICACHE/PWR and needs no stub-in-model facility in the register DSL.
Resolution: A, settled by the unclear-source rule (.claude/agents/reconciler.md "Silent or contradicting sources", human 2026-10-29): storage
keeps a poll such as BREN or a RMW of PUCRx/PDCRx working, B would hang or lose bits; A also matches the Default Stub the
board would give the window anyway (decision Q1 (a)). Deviation: these registers have no behavior (no backup-domain DBP check
on BDCR2, no pull effect, no flag logic). Model warning: the existing `Unmodeled{offset}` on first access (PWR-031-other-svd-registers).
HW-CHECK: behavior of BDCR1/BDCR2, PUCRx/PDCRx, SR, CR1/CR2 once an image uses them. Not a human item.

CONFLICT-PWR-08  PWR-030-svmsr-ready-zero [OPEN-C-PWR-7] (supply-monitor ready bits)
A: VDDA2RDY, VDDA1RDY, VDDIO2RDY, VDDUSBRDY, PVDO read 0 in v1   B: the board supplies are present: each RDY follows its
monitor enable after the monitor wake-up time
Evidence: no traced boot enables a monitor (SVMCR writes set only IO2SV, S0); B needs a supply model and a wake-up time
(DS) that convention 1b would set to t_w + 1 hc. A hangs firmware that enables a monitor and polls its RDY bit.
Resolution: A, settled by the unclear-source rule (.claude/agents/reconciler.md "Silent or contradicting sources", human 2026-10-29): without a
supply model nothing source-backed says when a RDY bit sets, and no traced boot depends on it. Deviation: the five bits
read 0 whatever SVMCR holds; firmware that enables a monitor and polls its RDY bit hangs. Model warning: PWR-033-svmsr-monitor-warning (SVMSR read
with a monitor enabled, once per monitor). HW-CHECK: monitor wake-up time and RDY/PVDO values on the board. B (RDY = enable
at t_w + 1 hc, PVDO 0) is a small change if a target image needs it. Not a human item.

CONFLICT-PWR-09  E4, reconciler finding (EPOD boost state to the RCC, S2 CONFLICT-RCC-20 "waits for S3")
A: no PWR -> RCC boost signal in v1   B: a state output `boosten: Level` for the RCC's PLL1MBOOST write lock
Evidence: RM0456 r7 §11.8.9 p.526: PLL1MBOOST can be written only while the EPOD boost is off. HAL clears BOOSTEN before
writing MBOOST (hal_rcc.c:1181-1190 "Disable EPOD to configure PLL1MBOOST"); Zephyr writes MBOOST with BOOSTEN = 0
(clock_stm32_ll_u5.c:499-503) and the boot value equals the reset value (DIV1). The lock is invisible on every traced path.
Resolution: A, settled by the unclear-source rule (.claude/agents/reconciler.md "Silent or contradicting sources", human 2026-10-29); the output
is add-only later. Deviation: the RCC does not lock PLL1MBOOST while BOOSTEN = 1, so such a write takes effect. Model
warning: none from the PWR (the write is an RCC access); the RCC raises it once the output exists. HW-CHECK: the MBOOST
write with BOOSTEN = 1 (tagged on PWR-026-dbp-output). Not a human item.

## Kept open, no requirement (unchanged from the planner)
- OPEN-C-PWR-8 access sizes: rec. model-wide policy P8 (per byte lane), as OPEN-C-ICACHE-4. Untested.
- OPEN-C-PWR-9 the 14 extra AHB cycles on CR1, CR3, UCPDR, ... [§10.10.1 p.443, §10.10.3 p.449, §10.10.12 p.458]: v1
  deviation (no per-register access latency in the register DSL); the boot touches CR3 and UCPDR, so boot cycle counts
  differ from hardware by 14 cycles per such access. Revisit with the memory-access timing layer. Untested.
- OPEN-PWR-11 MONEN named in PWR_DBPR by RM §10.6.4 p.415, in PWR_BDCR1 by §10.10.9 and the SVD: document error, DBPR
  keeps only DBP (SVD wins on layout). No effect.
- OPEN-PWR-12 reset domain: rec. system reset restores VOSR, SVMCR, DBPR, UCPDR, SVMSR (tests); no source says one of
  them survives a system reset.

## Human list
Empty. CONFLICT-PWR-05, -07, -08, -09 are settled by the unclear-source rule (HW-CHECK deviations, PWR-033-svmsr-monitor-warning, PWR-034-boost-vos-warning warn).
E1 (`dbp: Level` -> RCC `dbp: Input<Level>`, decision s2-rcc-conflicts 2) is PWR-026-dbp-output; E2 (`pwr_hclk` -> `bus_clock`, wired by
the board, m2b-gate: an unwired bus clock is off) is PWR-003-bus-clock-gate.
