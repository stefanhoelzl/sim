# PWR requirements

Model: `sim_periph_stm32::pwr::Pwr`
Sources: RM0456 r7 ch. 10 pp.401-482 (§10.4.4-§10.4.7 pp.406-409, §10.5.2 p.409, §10.5.4 pp.410-411, §10.6.3
pp.413-414, §10.8 pp.440-442, §10.10.3-§10.10.16 pp.449-463, Table 111 pp.479-482), Table 6 p.145, §11.4.24 p.503,
§11.8.32 pp.561-562 (`RCC_AHB3ENR.PWREN`); DS13086 r10 Table 76 pp.213-214 (regulator transition times); SVD Keil
STM32U5xx_DFP 3.2.0 `PWR` (`STM32U585.svd`; also the generated register list `pwr_regs` in
`crates/sim-periph-stm32/src/regs/pwr.rs`, from the SVD and `regs/pwr.overrides.toml`); ES0499 r12; STM32CubeU5 HAL d88042d and Zephyr dccb095 as the second
opinion. Printed page = PDF page.
Instances: one PWR register block with a secure alias; acceptance-boot scope.
Read first: [global timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md),
[TZEN = 0](../../../sim-cortex-m/spec/ref/tzen0.md), [RCC acceptance-boot requirements](../rcc/spec-acceptance-boot.md),
[conflicts](conflicts.md)

The PWR model holds the power-control registers that the boot path uses: the regulator selection, the voltage scaling
with its ready flags, the EPOD booster, and the backup-domain write access, which it passes to the RCC on its `dbp`
output. The other registers of the PWR window are storage with a warning on first access. One planner wrote this spec
and the reconciler hunted for omissions. What the boot touches comes from the
acceptance-boot trace (`archive/reviews/2026-10-29-acceptance-boot-s0.md` at `922dd838`) (UCPDR, CR3, VOSR with VOSRDY and
BOOSTRDY polls, DBPR with a DBP poll, SVMCR) and the
RCC boot-scope review (`archive/reviews/2026-10-21-rcc-boot-scope.md` at `922dd838`) (HAL:
SVMSR.REGS after CR3.REGSEL). [Scope](#scope) lists what the model leaves out.

```text
 bus ──► RCC gate (rcc.pwr_bus(), AHB3ENR.PWREN) ──► the PWR's registers
             ┌─ PWR ─────────────────────────────────┐
 RCC ────────► bus_clock (pwr_hclk, AHB3ENR.PWREN)   │
 reset ──────► reset                                 │
 (unwired) ──► backup_reset                          │
             │ CR3, VOSR, SVMCR, DBPR, UCPDR, SVMSR  ├── dbp ──► RCC (RCC_BDCR write access)
             │ other SVD registers: stub storage     │
             └───────────────────────────────────────┘
```

## Terms
- `hc`: one cycle of the PWR bus clock (`bus_clock`, the RCC line gated by `AHB3ENR.PWREN`; 250 ns at reset clocks).
- `t_w`: the write instant.
- Timing: the [global timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md); "rule 1a" is
  its access-effect rule, "rule 1b" its logic-effect rule (at t_w + 1 hc).
- P2: reserved bits read 0 and ignore writes ([USART policies](../usart/decisions.md#policies)).
- TrustZone: TZEN = 0 ([TZEN = 0](../../../sim-cortex-m/spec/ref/tzen0.md)).
- REGSEL: modeled as functional (packages with SMPS; reserved without, §10.10.3 p.449 note); the board's package was
  not checked against a cached source (the HAL images poll REGS after REGSEL, RCC boot-scope review).

## Scope
In scope: `PWR_CR3` (REGSEL, FSTEN), `PWR_VOSR` (VOS, BOOSTEN, VOSRDY, BOOSTRDY), `PWR_SVMCR` (storage), `PWR_DBPR`
(DBP and the `dbp` output to the RCC), `PWR_UCPDR` (storage), `PWR_SVMSR` (REGS, ACTVOS, ACTVOSRDY), the bus-clock
input, system reset, the backup domain reset input, the other SVD registers as Default-Stub storage, unmapped
offsets. The backup-domain registers (`BDCR1`, `BDCR2`, `BDSR`) and `SR.SBF` are in scope for what each reset kind
keeps of them (PWR-035-system-reset-keeps, PWR-036-backup-domain-reset), not for their function.

### Out of scope (reasons)
Low-power modes (Sleep, Stop 0-3, Standby, Shutdown; `CR1`, `CR2`, `SR` flags, wake-up `WUCRx`/`WUSR`/`WUSCR`, I/O pull
`APCR`/`PUCRx`/`PDCRx`, SRAM retention): no acceptance image enters a low-power mode
([v1 scope](../../../../specs/planned/scope.md)). BOOSTEN/USBBOOSTEN clearing on Stop entry (§10.10.4 p.450):
no Stop. Backup-domain registers of the PWR (`BDCR1`, `BDCR2`, `BDSR`), VBAT charging and monitoring, BOR, PVD, and PVM
(no supply model; `SVMSR` monitor bits: PWR-030-svmsr-ready-zero), supply isolation effects of `SVMCR.ASV/IO2SV/USV`
(no analog, PG[15:2], or USB model in v1), UCPD dead-battery pull-downs (no UCPD, no CC pins), fast start `FSTEN`
timing (wake-up only), TrustZone (`SECCFGR`) and privilege protection (`PRIVCFGR`; NSPRIV and SPRIV stay 0 in every
boot image), PWR interrupts (Table 110 p.442, via EXTI), the 14-AHB-cycle access latency of some registers
(OPEN-C-PWR-9), the system-frequency limits per range (software guidance, §10.5.4 p.410), OTG_HS fields (not on U585).

## Ports
Inputs `bus_clock`, `reset`, and `backup_reset`, output `dbp`. Each input takes a change of its source as the
[input sampling](../README.md#input-sampling) rule says:

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `bus_clock` | polled (clock) | the clock of `hc` (rule 1b, PWR-005-state-retention); the SoC wires it to `pwr_hclk` (PWR-003-bus-clock-gate) | none |
| `reset` | framework-sampled, root clock, `k = 1` | model decision ([input sampling](../README.md#input-sampling)); PWR-012-system-reset | later by 1 ps: the reset instant (the registers and `dbp`) is 1 ps after the line asserts. Tests it moves: `pwr_012_system_reset_values` (the fall of `dbp`, 1 ps after the line asserts); the other tests of `tests/pwr/` read after the reset. |
| `backup_reset` | framework-sampled, root clock, `k = 1` | as `reset`: the backup domain reset has no clock either [RM0456 r7 §11.3.3 p.485]; PWR-036-backup-domain-reset | later by 1 ps, as `reset`. |

## Window, access, clock

## PWR-001-register-window PWR register window
Status: in (v1.1)  Conflicts: none  Test: `pwr_001_window`
The PWR shall occupy a 1 KB register block at 0x4602_0800 (nonsecure) with a secure alias at 0x5602_0800.
Cite: [RM0456 r7 §2.3.2 Table 6 p.145]  SVD: PWR baseAddress 0x46020800, addressBlock size 0x400  Timing: none

## PWR-002-register-offsets Register offsets
Status: in (v1.1)  Conflicts: none  Test: `pwr_002_register_offsets`
The PWR shall place `CR3` at 0x08, `VOSR` at 0x0C, `SVMCR` at 0x10, `DBPR` at 0x28, `UCPDR` at 0x2C, and `SVMSR` at
0x3C, with the field layout of the SVD. The PWR shall raise no trace warning for accesses to them.
Cite: [RM0456 r7 Table 111 pp.479-482; §10.10.3-§10.10.5, §10.10.11, §10.10.12, §10.10.16]
SVD: PWR.PWR_{CR3,VOSR,SVMCR,DBPR,UCPDR,SVMSR} addressOffset  Timing: none

## PWR-003-bus-clock-gate Bus clock gates the register window
Status: in (v1.1)  Conflicts: none  Test: `pwr_003_bus_clock_gate`
While the RCC line `pwr_hclk` is off (`AHB3ENR.PWREN` = 0, RCC-111-extra-clock-gating, including the two cycles of
RCC-112-extra-enable-latency), a bus access to the PWR's registers shall read 0 and leave every register and the
`dbp` output unchanged, without a bus error and without a trace warning. The SoC places both PWR windows behind the
RCC's gate of `PWREN` (`rcc.pwr_bus()`), which answers such an access itself (RCC-119-gated-access-answer), and wires
the PWR's `bus_clock` input, the clock of `hc`, to `pwr_hclk`.
Cite: [RM0456 r7 §10.4.7 p.409 (step 1: "Enable the power interface clock by setting the PWREN bits in RCC_AHB3ENR");
§11.8.32 pp.561-562 (PWREN bit 2); §11.4.24 p.503 ("When the peripheral clock is not active, read or write accesses
to the peripheral registers are not supported"); the answer: RCC-119-gated-access-answer, HW-CHECK]
SVD: RCC.RCC_AHB3ENR.PWREN  Timing: gating instants are RCC-112-extra-enable-latency, RCC-113-extra-disable-latency.
Revised in [decisions](decisions.md#pwr-003-behind-the-rccs-gate-2026-11-20).

## PWR-004-privilege-access Privileged and unprivileged access
Status: in (v1.1)  Conflicts: none  Test: `pwr_004_unprivileged_access`
The PWR shall accept privileged and unprivileged reads and writes of every in-scope register (TZEN = 0, `NSPRIV` = 0).
Cite: [RM0456 r7 §10.8.1 p.440 (with TZEN = 0 all registers other than SECCFGR are nonsecure); §10.8.2 p.441 (after reset
all PWR registers accept privileged and unprivileged accesses)]  SVD: none  Timing: none

## PWR-005-state-retention Values and outputs kept in stop
Status: in (v1.1)  Conflicts: CONFLICT-PWR-06  Test: `pwr_005_state_kept_while_bus_clock_off`
While its bus clock is off, the PWR shall keep its register values and its `dbp` output. While its bus clock is off,
the PWR shall complete a started VOS, booster, or regulator transition; only bus accesses are gated.
Cite: [RM0456 r7 §11.4.24 p.503 (the gating concerns register accesses); HAL `HAL_RCC_OscConfig` stm32u5xx_hal_rcc.c
:1213-1223 (sets BOOSTEN, then switches the PWR clock off) and `HAL_RCC_ClockConfig` :1431-1448 (switches it on again and
polls BOOSTRDY)]  SVD: none
Timing: a change started by a write takes effect at t_w + 1 hc with `hc` = the bus-clock period at the write instant,
also when the bus clock stops before that instant (CONFLICT-PWR-06).

## Reset values and system reset

## PWR-006-cr3-power-on CR3 power-on value
Status: in (v1.1)  Conflicts: none  Test: `pwr_006_cr3_reset`
When the PWR powers on, the PWR shall reset `CR3` to 0x0000_0000.
Cite: [RM0456 r7 §10.10.3 p.449 ("Power-on reset value: 0x0000 0000")]  SVD: PWR.PWR_CR3 resetValue 0  Timing: none

## PWR-007-vosr-power-on VOSR power-on value
Status: in (v1.1)  Conflicts: none  Test: `pwr_007_vosr_reset`
When the PWR powers on, the PWR shall reset `VOSR` to 0x0000_8000 (range 4, VOSRDY = 1, booster off).
Cite: [RM0456 r7 §10.10.4 p.449; §10.5.2 p.409 ("After reset, the regulator is the LDO, in range 4")]
SVD: PWR.PWR_VOSR resetValue 0x00008000  Timing: none

## PWR-008-svmcr-power-on SVMCR power-on value
Status: in (v1.1)  Conflicts: none  Test: `pwr_008_svmcr_reset`
When the PWR powers on, the PWR shall reset `SVMCR` to 0x0000_0000.
Cite: [RM0456 r7 §10.10.5 p.451]  SVD: PWR.PWR_SVMCR resetValue 0  Timing: none

## PWR-009-dbpr-power-on DBPR power-on value
Status: in (v1.1)  Conflicts: none  Test: `pwr_009_dbpr_reset`
When the PWR powers on, the PWR shall reset `DBPR` to 0x0000_0000 (backup domain write-protected).
Cite: [RM0456 r7 §10.10.11 p.458; §10.4.7 p.409]  SVD: PWR.PWR_DBPR resetValue 0  Timing: none

## PWR-010-ucpdr-power-on UCPDR power-on value
Status: in (v1.1)  Conflicts: none  Test: `pwr_010_ucpdr_reset`
When the PWR powers on, the PWR shall reset `UCPDR` to 0x0000_0000.
Cite: [RM0456 r7 §10.10.12 p.458]  SVD: PWR.PWR_UCPDR resetValue 0  Timing: none

## PWR-011-svmsr-power-on SVMSR power-on value
Status: in (v1.1)  Conflicts: none  Test: `pwr_011_svmsr_reset`, `pwr_022_hal_voltage_scaling_flow`
When the PWR powers on, the PWR shall reset `SVMSR` to 0x0000_8000 (ACTVOS = range 4, ACTVOSRDY = 1, REGS = LDO).
Cite: [RM0456 r7 §10.10.16 p.462 ("Reset value: 0x0000 8000")]  SVD: PWR.PWR_SVMSR resetValue 0x00008000  Timing: none

## PWR-012-system-reset System reset restores registers
Status: in (v1.1)  Conflicts: OPEN-PWR-12  Test: `pwr_012_system_reset_values`, `pwr_012_reset_drops_pending_transition`
When the PWR is reset (system reset, its `reset` input), the PWR shall restore `VOSR`, `SVMCR`, `DBPR`, `UCPDR`, and
`SVMSR` to their reset values, drop `dbp`, and abandon every pending transition (no later flag change from it).
Cite: [RM0456 r7 §10.10.4/5/11/12/16 (one reset value each, not split by reset source); §10.4.7 p.409 (backup domain
protected after a system reset); §10.5.2 p.409 (LDO, range 4 after reset); §11.3.2 p.484 (a system reset sets all
registers to their reset values except the RCC_CSR reset flags and the backup domain)]  SVD: reset values
Timing: reset instant.
Note: which sources drive `reset` is the RCC's and the board's matter (as FLASH-009-system-reset). OPEN-PWR-12 (reset
domain, kept open; §11.3.2 supports the recommendation).

## PWR-013-cr3-reset-fsten Reset clears REGSEL, keeps FSTEN
Status: in (v1.1)  Conflicts: none  Test: `pwr_013_cr3_on_system_reset`
When the PWR is reset (system reset), the PWR shall clear `CR3.REGSEL` and keep `CR3.FSTEN`.
Cite: [RM0456 r7 §10.10.3 p.449 ("System reset: not affected, except REGSEL that is cleared to 0")]
SVD: PWR.PWR_CR3.{REGSEL,FSTEN}  Timing: reset instant.

## PWR-035-system-reset-keeps System reset keeps backup registers
Status: in (v1.1)  Conflicts: none  Test: `pwr_035_system_reset_keeps_backup_registers`
When the PWR is reset (system reset), the PWR shall keep `BDCR1`, `BDCR2`, `BDSR`, and `SR.SBF`.
Cite: [RM0456 r7 §10.10.9 p.456 (BDCR1 "System reset: not affected"); §10.10.10 p.457 (BDCR2 "System reset: not
affected"); §10.10.15 p.462 (SBF "is not cleared by the system reset"); §10.10.17 p.463 (BDSR "System reset: not
affected"); §11.3.2 p.484 (a system reset keeps the backup domain)]  SVD: PWR.PWR_{BDCR1,BDCR2,BDSR}, PWR.PWR_SR.SBF
Timing: reset instant.
Note: only `BDCR1` (BREN, MONEN) and `BDCR2` (VBE, VBRS) can be set by register stimulus; `BDSR` and `SBF` are set by
hardware (VBAT and temperature monitors, Standby entry), which v1 does not model, so they read their reset value 0
either way and the test cannot tell keeping from clearing for them.

## PWR-036-backup-domain-reset Backup domain reset input
Status: in (v1.1)  Conflicts: none  Test: `pwr_036_backup_reset_clears_backup_registers`, `pwr_036_backup_reset_keeps_the_rest`
When the reset input `backup_reset`, the backup domain reset, is asserted, the PWR shall restore `BDCR1` and `BDSR` to
0x0000_0000 and keep every other register, its pending transitions, and `dbp`.
Cite: [RM0456 r7 §11.3.3 p.485 (a backup domain reset is generated by `RCC_BDCR.BDRST` or by a VDD or VBAT power-on
after both were off; it affects the LSE, the RTC, the TAMP, the backup registers, RCC_BDCR, and PWR_BDCR1);
§10.10.9 p.456 (BDCR1 "Backup domain reset value: 0x0000 0000"); §10.10.17 p.463 (BDSR "Backup domain reset value:
0x0000 0000"); §10.10.10 p.457 and §10.10.3 p.449 (BDCR2 and CR3 have power-on reset values only)]
SVD: PWR.PWR_BDCR1, PWR.PWR_BDSR resetValue 0  Timing: reset instant.
Note: a power-on is the model's build, so a field that only a power-on clears (`CR3.FSTEN`, `BDCR2`, `SR.SBF`) survives
both reset kinds. The source of the line is `RCC_BDCR.BDRST`, which the RCC spec keeps as a stub (RCC-086-bdcr-controls):
the RCC drives no backup domain reset output, so the board leaves `backup_reset` unwired and released. Driving it from
BDRST is the backlog item `A-rcc-backup-reset` (`ops/backlog/soc-boot.md`; decisions.md, "Reset kinds").

## PWR-037-two-resets-instant Both resets in one instant
Status: in (v1.1)  Conflicts: none  Test: `pwr_037_both_resets_in_one_instant`, `pwr_037_system_reset_in_the_backup_reset_instant`, `pwr_037_backup_reset_in_the_system_reset_instant`
When `backup_reset` and `reset` assert in the same instant, or one of them in the reset instant of the other, the PWR
shall take both resets.
Cite: [RM0456 r7 §11.3 p.483 (three types of reset: system, power, and backup domain); §11.3.2 p.484 and §11.3.3
p.485 (each type with its own sources and its own effect, with no exception for the other type)]
Timing: reset instant of each line (PWR-012-system-reset, PWR-036-backup-domain-reset).

## Regulator selection (CR3, SVMSR.REGS)

## PWR-014-cr3-storage REGSEL and FSTEN stored
Status: in (v1.1)  Conflicts: none  Test: `pwr_014_cr3_storage`
The PWR shall store `CR3.REGSEL` (bit 1) and `CR3.FSTEN` (bit 2), return them on read in the access instant, and read
the other bits as 0 (writable mask 0x0000_0006). FSTEN has no further effect.
Cite: [RM0456 r7 §10.10.3 p.449; policy P2]  SVD: PWR.PWR_CR3.{REGSEL,FSTEN} read-write  Timing: access instant (rule 1a).

## PWR-015-regsel-set-regs REGSEL 0 to 1 updates REGS
Status: in (v1.1)  Conflicts: CONFLICT-PWR-01  Test: `pwr_015_regs_ldo_to_smps`, `pwr_015_hal_config_supply_flow`
When software changes `CR3.REGSEL` from 0 to 1, the PWR shall read `SVMSR.REGS` as 0 up to t_w + 1 hc and as 1 from
t_w + 1 hc.
Cite: [RM0456 r7 §10.10.16 p.463 (REGS); §10.5.2 p.409; DS13086 r10 Table 76 p.213 (tSMPS "time to REGS change", a
typ/max band, not an instant)]  SVD: PWR.PWR_SVMSR.REGS read-only
Timing: t_w + 1 hc (rule 1b; CONFLICT-PWR-01: the DS band is not modeled).
HAL: `HAL_PWREx_ConfigSupply` stm32u5xx_hal_pwr_ex.c:423-465 (polls REGS, ~50 us loop budget).

## PWR-016-regsel-clear-regs REGSEL 1 to 0 updates REGS
Status: in (v1.1)  Conflicts: CONFLICT-PWR-01  Test: `pwr_015_hal_config_supply_flow`, `pwr_016_regs_smps_to_ldo`
When software changes `CR3.REGSEL` from 1 to 0, the PWR shall read `SVMSR.REGS` as 1 up to t_w + 1 hc and as 0 from
t_w + 1 hc.
Cite: [RM0456 r7 §10.10.16 p.463; DS13086 r10 Table 76 p.213 (tLDO, typ/max band)]  SVD: PWR.PWR_SVMSR.REGS
Timing: as PWR-015-regsel-set-regs (CONFLICT-PWR-01).

## Voltage scaling (VOSR, SVMSR.ACTVOS)

## PWR-017-vosr-storage BOOSTEN and VOS stored
Status: in (v1.1)  Conflicts: none  Test: `pwr_017_vosr_mask`
The PWR shall store `VOSR.BOOSTEN` (bit 18) and `VOSR.VOS` (bits 17:16). The PWR shall ignore writes to VOSRDY (15)
and BOOSTRDY (14). The PWR shall read bits 21:19 (OTG_HS fields, absent on STM32U585) and the other reserved bits as 0
(writable mask 0x0007_0000).
Cite: [RM0456 r7 §10.10.4 pp.449-451 (USB fields "only available on some devices")]  SVD: PWR.PWR_VOSR fields
BOOSTRDY ro, VOSRDY ro, VOS rw, BOOSTEN rw (no bits 19-21)  Timing: none

## PWR-018-vos-readback VOS value read back
Status: in (v1.1)  Conflicts: none  Test: `pwr_018_vos_readback`
The PWR shall return a written `VOS` value (each of 00, 01, 10, 11) on read in the access instant.
Cite: [RM0456 r7 §10.10.4 p.450 (VOS rw)]  SVD: PWR.PWR_VOSR.VOS  Timing: access instant (rule 1a).

## PWR-019-vos-increase-rdy VOS increase drops VOSRDY
Status: in (v1.1)  Conflicts: CONFLICT-PWR-01  Test: `pwr_019_vosrdy_after_increase`, `pwr_019_zephyr_boot_flow`, `pwr_022_hal_voltage_scaling_flow`
When software writes `VOS` with a higher range than the applied one (code increase), the PWR shall apply the new
selection in the regulator logic at t_w + 1 hc, with VCORE reaching it in that instant, so that `VOSRDY` reads 1 at
every instant (before t_w + 1 hc the logic still compares with the old selection), whatever regulator is in use.
Cite: [RM0456 r7 §10.10.4 p.450 (VOSRDY 1: VCORE at or above the selected level); §10.5.4 p.411 (step 3 "Wait until the
VOSRDY flag is set"); DS13086 r10 Table 76 p.214 (tVOST "time to VOSRDY = 1", typ/max bands, not instants)]
SVD: PWR.PWR_VOSR.VOSRDY  Timing: t_w + 1 hc (rule 1b; CONFLICT-PWR-01: tVOST is not modeled; a hardware capture may
override, convention item 6).
HAL: `HAL_PWREx_ControlVoltageScaling` stm32u5xx_hal_pwr_ex.c:369-394; Zephyr `set_regu_voltage` clock_stm32_ll_u5.c:481-483.

## PWR-020-vos-decrease-rdy VOS decrease keeps VOSRDY
Status: in (v1.1)  Conflicts: none  Test: `pwr_020_vosrdy_same_or_lower`
When software writes `VOS` with the applied range or a lower one, the PWR shall keep `VOSRDY` at 1.
Cite: [RM0456 r7 §10.10.4 p.450 (VOSRDY 1: level at or above the selected one); §10.5.4 p.411 (the decrease sequence has
no wait step)]  SVD: PWR.PWR_VOSR.VOSRDY  Timing: no change at any instant.

## PWR-021-actvos-follows-vos ACTVOS follows written VOS
Status: in (v1.1)  Conflicts: CONFLICT-PWR-03  Test: `pwr_021_actvos_follows_vos`, `pwr_022_hal_voltage_scaling_flow`
When software writes `VOS`, the PWR shall report the written range in `SVMSR.ACTVOS` from t_w + 1 hc.
Cite: [RM0456 r7 §10.10.16 p.463 ("VOS currently applied to VCORE (last VOS value)")]  SVD: PWR.PWR_SVMSR.ACTVOS ro
Timing: t_w + 1 hc (rule 1b; CONFLICT-PWR-03: the "target" and "reached" readings coincide by PWR-019-vos-increase-rdy).
HAL: `HAL_PWREx_GetVoltageRange` :409-412.

## PWR-022-actvosrdy-always-one ACTVOSRDY always one
Status: in (v1.1)  Conflicts: CONFLICT-PWR-01, CONFLICT-PWR-04  Test: `pwr_022_actvosrdy_with_vosrdy`, `pwr_022_hal_voltage_scaling_flow`
The PWR shall read `SVMSR.ACTVOSRDY` as 1 at every instant, after a range increase and after a range decrease (VCORE
equals the ACTVOS level from t_w + 1 hc, PWR-019-vos-increase-rdy, PWR-021-actvos-follows-vos).
Cite: [RM0456 r7 §10.10.16 p.463 (ACTVOSRDY 1: VCORE equal to the ACTVOS level); §10.10.4 p.450]
SVD: PWR.PWR_SVMSR.ACTVOSRDY ro  Timing: t_w + 1 hc (CONFLICT-PWR-01, -04).
HAL: `HAL_PWREx_ControlVoltageScaling` :388-394 (polls ACTVOSRDY after VOSRDY).

## EPOD booster

## PWR-023-boosten-set-rdy BOOSTEN set raises BOOSTRDY
Status: in (v1.1)  Conflicts: CONFLICT-PWR-02, CONFLICT-PWR-05  Test: `pwr_019_zephyr_boot_flow`, `pwr_022_hal_voltage_scaling_flow`, `pwr_023_boostrdy_follows_boosten_set`
When software sets `BOOSTEN`, the PWR shall read `BOOSTRDY` as 1 from t_w + 1 hc. While BOOSTEN = 0, the PWR shall read
`BOOSTRDY` as 0.
Cite: [RM0456 r7 §10.10.4 p.451 (BOOSTRDY set by hardware when the booster startup time is reached); §10.5.4 p.411 (step 4)]
SVD: PWR.PWR_VOSR.{BOOSTEN,BOOSTRDY}  Timing: t_w + 1 hc (rule 1b; no source gives the startup time, CONFLICT-PWR-02).
Prerequisites (range, EPOD clock): none checked in v1. Deviation, HW-CHECK (CONFLICT-PWR-05, escalation E3): BOOSTRDY
follows BOOSTEN in every range and without an EPOD clock input; the startup time is t_w + 1 hc (CONFLICT-PWR-02).
PWR-034-boost-vos-warning warns firmware that sets BOOSTEN outside range 1/2.
HAL: `HAL_RCC_ClockConfig` :1437-1448; Zephyr `set_epod_booster` clock_stm32_ll_u5.c:535-537.

## PWR-024-boosten-clear-rdy BOOSTEN clear drops BOOSTRDY
Status: in (v1.1)  Conflicts: none  Test: `pwr_019_zephyr_boot_flow`, `pwr_024_boostrdy_clears`
When software clears `BOOSTEN`, the PWR shall read `BOOSTRDY` as 0 from t_w + 1 hc.
Cite: [RM0456 r7 §10.10.4 p.451 (BOOSTRDY 0: booster not ready)]  SVD: PWR.PWR_VOSR.BOOSTRDY
Timing: t_w + 1 hc (rule 1b; the RM gives no instant). Zephyr `set_epod_booster` :498-500 polls BOOSTRDY = 0.

## Backup domain access (DBPR, `dbp`)

## PWR-025-dbp-storage DBP stored
Status: in (v1.1)  Conflicts: none  Test: `pwr_019_zephyr_boot_flow`, `pwr_025_dbp_storage`
The PWR shall store `DBPR.DBP` (bit 0), return it on read in the access instant, and read bits 31:1 as 0.
Cite: [RM0456 r7 §10.10.11 p.458; §10.4.7 p.409 (step 2)]  SVD: PWR.PWR_DBPR.DBP rw  Timing: access instant (rule 1a).
HAL: `HAL_RCC_OscConfig` stm32u5xx_hal_rcc.c:785-800 (set, poll); Zephyr stm32_backup_domain.c:37-38.

## PWR-026-dbp-output dbp output follows DBP
Status: in (v1.1)  Conflicts: CONFLICT-PWR-09  Test: `pwr_019_zephyr_boot_flow`, `pwr_026_dbp_output_follows_dbp`
The PWR shall drive its output `dbp` high while `DBPR.DBP` = 1 and low while it is 0, changing in the write instant.
The RCC uses it to unprotect `RCC_BDCR` (RCC-027-bdcr-privcfgr-power-on, RCC-086-bdcr-controls).
Cite: [RM0456 r7 §10.10.11 p.458 (DBP enables write access to the backup-domain registers); §10.4.7 p.409 (RCC_BDCR is
part of the protected backup domain)]  SVD: PWR.PWR_DBPR.DBP  Timing: write instant (the bit is the gate).
Seam (escalation E1): a state output `dbp: Level` wired to the RCC input `dbp: Input<Level>` (CONFLICT-RCC-20, same
name on both sides); other DBP-protected targets (RTC, TAMP, BKPSRAM Guard) are not in v1 boot scope.
Deviation, HW-CHECK (CONFLICT-PWR-09, escalation E4): no boost-state output to the RCC, so the RCC does not lock
PLL1MBOOST while BOOSTEN = 1 (RM0456 r7 §11.8.9 p.526); firmware that writes MBOOST with BOOSTEN = 1 sees the write take
effect. No PWR warning is possible (the write is an RCC access); the RCC would warn once the add-only output exists.

## Other in-scope registers

## PWR-027-ucpdr-storage UCPDR bits stored
Status: in (v1.1)  Conflicts: none  Test: `pwr_019_zephyr_boot_flow`, `pwr_027_ucpdr_storage`
The PWR shall store `UCPDR.UCPD_DBDIS` (bit 0) and `UCPD_STBY` (bit 1), return them on read, and read the other bits
as 0. They have no further effect.
Cite: [RM0456 r7 §10.10.12 pp.458-459]  SVD: PWR.PWR_UCPDR.{UCPD_DBDIS,UCPD_STBY} rw  Timing: none.
Zephyr soc.c:55-61 (`LL_PWR_DisableUCPDDeadBattery`, SET_BIT).

## PWR-028-svmcr-storage SVMCR fields stored
Status: in (v1.1)  Conflicts: none  Test: `pwr_019_zephyr_boot_flow`, `pwr_028_svmcr_storage`
The PWR shall store the `SVMCR` fields ASV, IO2SV, USV, AVM2EN, AVM1EN, IO2VMEN, UVMEN, PVDLS, and PVDE (writable mask
0x7F00_00F0), return them on read, and read the other bits as 0. They have no further effect.
Cite: [RM0456 r7 §10.10.5 pp.451-452; §10.4.4-§10.4.6 pp.406-407 (isolation)]  SVD: PWR.PWR_SVMCR  Timing: none.
Zephyr gpioport_mgr.c:257-259 (`LL_PWR_EnableVddIO2`, RMW).

## PWR-029-svmsr-read-only SVMSR writes ignored
Status: in (v1.1)  Conflicts: none  Test: `pwr_029_svmsr_read_only`
The PWR shall ignore writes to `SVMSR` (all its fields are read-only).
Cite: [RM0456 r7 §10.10.16 p.462 (all fields "r")]  SVD: PWR.PWR_SVMSR fields read-only  Timing: none

## PWR-030-svmsr-ready-zero SVMSR ready flags read zero
Status: in (v1.1)  Conflicts: CONFLICT-PWR-08  Test: `pwr_030_monitor_bits_read_zero`
The PWR shall read `SVMSR.VDDA2RDY`, `VDDA1RDY`, `VDDIO2RDY`, `VDDUSBRDY`, and `PVDO` as 0 whatever `SVMCR` holds (no
supply monitor in v1).
Cite: [RM0456 r7 §10.10.16 pp.462-463; §10.6.3 pp.413-414]  SVD: PWR.PWR_SVMSR  Timing: none. v1 deviation, HW-CHECK:
CONFLICT-PWR-08 (firmware that enables a monitor and polls its RDY bit never sees it set; PWR-033-svmsr-monitor-warning
warns).

## PWR-033-svmsr-monitor-warning Monitor read trace warning
Status: in (v1.1)  Conflicts: CONFLICT-PWR-08  Test: `pwr_033_monitor_poll_warns_once_per_monitor`, `pwr_033_each_monitor_warns_with_its_message`, `pwr_033_disabled_monitor_and_reset`
When software reads `SVMSR` while a monitor enable of `SVMCR` is set, the PWR shall record one trace warning `Model(msg)`
for that monitor, at most once per monitor between resets. Monitor (enable) and msg: VDDUSBRDY (UVMEN) "pwr: SVMSR.VDDUSBRDY
not modeled"; VDDIO2RDY (IO2VMEN) "pwr: SVMSR.VDDIO2RDY not modeled"; VDDA1RDY (AVM1EN) "pwr: SVMSR.VDDA1RDY not modeled";
VDDA2RDY (AVM2EN) "pwr: SVMSR.VDDA2RDY not modeled"; PVDO (PVDE) "pwr: SVMSR.PVDO not modeled".
Cite: [[unclear-source rule](../../../../.claude/agents/reconciler.md):
add a model warning where firmware could hit the deviation; RM0456 r7 §10.10.16 pp.462-463 (RDY bits and PVDO are set
by hardware for a valid supply)]
SVD: PWR.PWR_SVMCR.{UVMEN,IO2VMEN,AVM1EN,AVM2EN,PVDE}, PWR.PWR_SVMSR.{VDDUSBRDY,VDDIO2RDY,VDDA1RDY,VDDA2RDY,PVDO}
Timing: the read instant (rule 1a).
Note: a poll loop warns once per monitor. A reset (PWR-012-system-reset) re-arms the warnings.

## Rest of the window

## PWR-031-other-svd-registers Other SVD registers served
Status: in (v1.1)  Conflicts: CONFLICT-PWR-07  Test: `pwr_031_other_registers_stub_storage`, `pwr_031_first_write_to_read_only_register_warns`
The PWR shall serve each other register of the SVD list (offsets 0x00, 0x04, 0x14-0x24, 0x30-0x38, 0x40-0x94) as SVD
reset-value storage under its SVD field modes. When software first accesses such a register, the PWR shall record one
trace warning `Unmodeled{offset}`.
Cite: [Warning::Unmodeled (crates/sim-periph/src/effects.rs, the Default Stub rule,
[peripheral model](../../../../specs/architecture/peripheral-model.md#default-stub) "Default `Stub`");
crates/sim-periph-stm32/src/regs/pwr.rs `pwr_regs` (the registers marked `unmodeled`); RM0456 r7 Table 111 pp.479-482]  Timing: none. Deviation,
HW-CHECK: CONFLICT-PWR-07 (these registers have no behavior in v1; the `Unmodeled` warning marks the first access).
Note: `BDCR1` is then writable whatever DBP, which matches ES0499 §2.2.13; `BDCR2` loses its DBP protection (deviation).

## PWR-032-past-svd-offsets Offsets past last register
Status: in (v1.1)  Conflicts: none  Test: `pwr_032_unmapped_offsets`
If software accesses an offset of the block past the last SVD register (0x98..0x3FC), then the PWR shall read 0, ignore
a write, and record one trace warning `Unmapped{offset}` per access (policy `RazWi`).
Cite: [[register DSL](../../../../specs/architecture/register-dsl.md#access-semantics) "unmapped
offsets: RazWi"; SVD PWR (last register PWR_PDCRI at 0x94)]  Timing: none.
Note: RM Table 111 lists PUCRJ/PDCRJ, CR4, CR5 beyond 0x94 for other U5 devices; the U585 SVD has none.

## PWR-034-boost-vos-warning Boost with low range warning
Status: in (v1.1)  Conflicts: CONFLICT-PWR-05  Test: `pwr_034_boosten_outside_range_1_2_warns`, `pwr_034_boosten_in_range_1_2_is_silent`
When software changes `VOSR.BOOSTEN` from 0 to 1 and the `VOS` field of the written value is range 3 or range 4 (codes
01, 00), the PWR shall record one trace warning `Model("pwr: BOOSTEN set outside range 1/2")`. When a write sets
BOOSTEN in range 1 or range 2 (codes 11, 10), or leaves BOOSTEN at 1, the PWR shall record none. The booster behaves as
in PWR-023-boosten-set-rdy either way.
Cite: [[unclear-source rule](../../../../.claude/agents/reconciler.md);
RM0456 r7 §10.10.4 p.451 (BOOSTEN "must be set in range 1 and range 2")]  SVD: PWR.PWR_VOSR.{BOOSTEN,VOS}
Timing: the write instant (rule 1a).
Note: HAL and Zephyr set BOOSTEN in range 1 (PWR-023-boosten-set-rdy flows), so they raise none. A VOS decrease with
BOOSTEN = 1 is not warned (HAL clears BOOSTEN first, §10.5.4 p.411).

## Errata (ES0499 r12)
- §2.2.13 "PWR_BDCR1 is not write-protected by DBP" [p.12]: reflected in PWR-031-other-svd-registers (BDCR1 is storage
  without a DBP check); no switch needed while BDCR1 is a stub register.
- §2.2.9 / §2.2.10 backup-domain reset missed at power-on [pp.9-10]: excluded (supply sequencing not modeled).
- §2.2.5 (wake-up just before Stop 2/3), §2.2.6 (Standby with LDO), §2.2.14 (PWR_S3WU), §2.2.22 (reset in Stop 2),
  §2.2.26 (hang entering low-power modes) [pp.8, 8, 12, 14, 16]: excluded (no low-power modes).
- §2.2.11 (cache corruption after Stop 2/3) [p.11]: excluded (no low-power modes; added by the reconciler).
- §2.2.17 (U585QII packages without SMPS) [p.13]: excluded. REGSEL is modeled as functional (packages with SMPS); the
  board package was not checked against a cached source (added by the reconciler).
- No erratum concerns VOS, the booster, REGSEL/REGS, DBPR, or UCPDR (§2.2.6 and §2.2.22 depend on the regulator or the
  range, but only in low-power modes).

## HAL / Zephyr flag sequences
- Zephyr `soc_early_init_hook` (soc.c:41-80): AHB3ENR.PWREN (PWR-003-bus-clock-gate); SET UCPD_DBDIS
  (PWR-027-ucpdr-storage); MODIFY CR3.REGSEL = LDO, no REGS wait (PWR-014-cr3-storage). `stm32_clock_control_init`
  (:897-908): MODIFY VOS = range 1, poll VOSRDY (PWR-018-vos-readback, PWR-019-vos-increase-rdy). Backup domain: SET
  DBP, poll DBP (PWR-025-dbp-storage, PWR-026-dbp-output). `stm32_gpioport_init`: RMW SVMCR.IO2SV
  (PWR-028-svmcr-storage). `set_epod_booster` (:496-539): CLEAR BOOSTEN, poll BOOSTRDY = 0 (PWR-024-boosten-clear-rdy),
  SET BOOSTEN, poll BOOSTRDY = 1 (PWR-023-boosten-set-rdy).
- HAL `HAL_PWREx_ControlVoltageScaling`: read ACTVOS (PWR-011-svmsr-power-on, PWR-021-actvos-follows-vos), MODIFY
  VOS|BOOSTEN, poll VOSRDY then ACTVOSRDY, each with a 50 us loop budget (PWR-019-vos-increase-rdy,
  PWR-022-actvosrdy-always-one, PWR-023-boosten-set-rdy). `HAL_PWREx_ConfigSupply`: SET/CLEAR REGSEL, poll REGS
  (PWR-015-regsel-set-regs, PWR-016-regsel-clear-regs). `HAL_RCC_OscConfig` PLL: CLEAR BOOSTEN, ... SET BOOSTEN, PWR
  clock off (PWR-005-state-retention, PWR-024-boosten-clear-rdy). `HAL_RCC_ClockConfig`: PWR clock on, if BOOSTEN poll
  BOOSTRDY (PWR-023-boosten-set-rdy). `HAL_PWR_EnableBkUpAccess` / LSE, LSI paths: SET DBP, poll (PWR-025-dbp-storage).
- HAL `HAL_RCC_OscConfig` LSE path: PWR clock on, SET DBP, poll, ..., PWR clock off again (:781-873); `dbp` stays high
  while the clock is off (PWR-005-state-retention, PWR-026-dbp-output). HAL no-change path of `ControlVoltageScaling`:
  SET BOOSTEN only (PWR-023-boosten-set-rdy). RCC MBOOST write lock with BOOSTEN = 1 (§11.8.9 p.526): RCC side,
  CONFLICT-PWR-09.
- Verified from the HAL and Zephyr sources; the corpus images were not re-disassembled (the acceptance-boot trace gives
  the access order).

## Open questions
See [conflicts](conflicts.md): CONFLICT-PWR-01..09, all settled (01-04, 06 by evidence; 05, 07, 08, 09 by the
unclear-source rule as HW-CHECK deviations, PWR-033-svmsr-monitor-warning and PWR-034-boost-vos-warning warn); no item
for the human. The points kept open stay open.

## Reconciliation mapping
One planner (A), so the IDs PWR-001-register-window..PWR-032-past-svd-offsets are unchanged (A-NNN = PWR-NNN); no
requirement dropped, none added (the omission-hunter findings became conflict entries: CONFLICT-PWR-06, -09, errata
§2.2.11, §2.2.17). A later fixup by the unclear-source rule added PWR-033-svmsr-monitor-warning and
PWR-034-boost-vos-warning (warnings) and the HW-CHECK tags on PWR-023-boosten-set-rdy, PWR-026-dbp-output,
PWR-030-svmsr-ready-zero, and PWR-031-other-svd-registers. Changed text: PWR-005-state-retention (Timing),
PWR-015-regsel-set-regs, PWR-016-regsel-clear-regs, PWR-019-vos-increase-rdy, PWR-021-actvos-follows-vos,
PWR-022-actvosrdy-always-one, PWR-023-boosten-set-rdy (CONFLICT-PWR-01..04, -06), PWR-003-bus-clock-gate and
PWR-026-dbp-output (port names, escalations E1, E2).
Planner open points: OPEN-T-PWR-1 -> CONFLICT-PWR-01, -2 -> 02, -3 -> 03, OPEN-PWR-4/-10 -> 04, -5 -> 05,
OPEN-C-PWR-6 -> 07, -7 -> 08; OPEN-C-PWR-8, -9, OPEN-PWR-11, -12 kept open ([conflicts](conflicts.md)).
