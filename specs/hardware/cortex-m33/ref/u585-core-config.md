# Cortex-M33 as integrated in the STM32U585: configuration facts

Fills reference gaps for the core model (BKPT without debugger, SysTick integration, core revision, FPCCR reset,
MPU size and firmware use, ID register values, debug configuration, how the core's inputs take a change). Written per `.claude/skills/distill-reference/SKILL.md`.
Sources (manifest ids): `ddi0553-bz`, `trm100230-r1p0-08`, `pm0264-r8`, `rm0456-r7`, `ds13086-r10`, `es0499-r12`.
Citation format as in README.md; PM0264, RM0456, DS13086 and ES0499 page = printed page = PDF page.
Firmware evidence: pinned corpus sources under `/cache/src-aside/` (Zephyr dccb095 = v4.4.2, STM32CubeU5 d88042d = v1.9.0,
CMSIS_6 af1b110) and the built corpus `.config` files (see corpus/suites.toml).
Model assumption (tzen0.md): TZEN = 0 means no Security Extension, so every rule below is read for that case.

## 1. BKPT with no debugger attached

### Decision chain (Armv8-M, Main Extension, no Security Extension)
- BKPT (T1, imm8 ignored by hardware) is unconditional, also inside an IT block. Its operation is
  `GenerateDebugEventResponse(DebugEventCause_BKPT)` [DDI0553 rB.z §C2.4.25 p.579].
- Step 1 - halt? `CanHaltOnEvent` returns FALSE when DHCSR.C_DEBUGEN = 0 (or no Halting debug, or already halted)
  [DDI0553 rB.z §E2.1.40 p.1939]. With C_DEBUGEN = 0 a BKPT never enters Debug state [DDI0553 rB.z §B13.4.4 p.334].
- Step 2 - otherwise the BKPT branch of `GenerateDebugEventResponse` always sets DFSR.BKPT, then creates a
  DebugMonitor exception and hands it to `HandleException`; escalation is decided in `ExceptionDetails`
  [DDI0553 rB.z §E2.1.185 p.2002].
- Step 3 - can the DebugMonitor pend? For DebugMonitor, `ExceptionDetails` sets termInst = TRUE, canEscalate = TRUE,
  and canPend = `CanPendMonitorOnEvent(.., checkPri = TRUE, checkEn = TRUE, ..)` [DDI0553 rB.z §E2.1.117 p.1970].
  That function requires the DebugMonitor to exist (= Main Extension [DDI0553 rB.z §E2.1.200 p.2014]), no halt,
  DEMCR.MON_EN = 1 (or UMON_EN for unprivileged code when UDE exists), and `MonitorCanPreempt()`
  [DDI0553 rB.z §E2.1.41 p.1940]. `MonitorCanPreempt` = DebugMonitor priority (SHPR3.PRI_12) is higher (numerically
  lower) than the current execution priority [DDI0553 rB.z §E2.1.305 p.2047].
- Step 4 - if it cannot pend, or its priority is not higher than the execution priority, it escalates to HardFault
  [DDI0553 rB.z §E2.1.117 p.1970] [DDI0553 rB.z §B3.31 p.143]. The architecture says the same in prose: a BKPT that
  can neither halt nor raise DebugMonitor escalates to HardFault [DDI0553 rB.z §B13.4.1 p.322], or enters Lockup
  [DDI0553 rB.z §B13.4.4 p.334].
- Step 5 - HardFault vs Lockup: after escalation, `CreateException` re-checks HardFault itself; if the HardFault
  cannot be taken either (execution priority already -1 or -2, i.e. in HardFault or NMI), the result is
  `lockup` [DDI0553 rB.z §E2.1.78 p.1950] [DDI0553 rB.z §B3.31 p.143].
- Step 6 - syndrome: when a HardFault came from an escalated DebugMonitor, `HandleException` sets HFSR.DEBUGEVT
  (not HFSR.FORCED) [DDI0553 rB.z §E2.1.195 p.2011]. HFSR.DEBUGEVT is defined as "breakpoint with Halting debug
  disabled and DebugMonitor not takeable" [DDI0553 rB.z §D1.2.123 p.1671]. The fault-status table lists
  "HardFault on BKPT escalation -> HFSR.DEBUGEVT" [DDI0553 rB.z §B3.12 p.90].
- Return address: a BKPT exception is synchronous, so the stacked return address is the BKPT itself
  [DDI0553 rB.z §B3.18 p.105]; an escalated (not pended) fault keeps the original fault's return-address rule
  [DDI0553 rB.z §B3.31 p.143]. Returning without changing the stacked PC re-executes the BKPT.
- DFSR.BKPT: set by the pseudocode in this path [DDI0553 rB.z §E2.1.185 p.2002]; the prose leaves DFSR updates on
  escalation IMPLEMENTATION DEFINED [DDI0553 rB.z §B13.4.1 p.322] and recommends setting DFSR.BKPT in every case
  [DDI0553 rB.z §B13.4.1 p.322]. DFSR resets on Cold reset only [DDI0553 rB.z §D1.2.38 p.1530]
  [100230 r1p0-08 §3.1 p.31]. Model choice: follow the pseudocode (set it).

### What the reset/debug-off state implies
- DHCSR.C_DEBUGEN: software writes are ignored (only a debugger can set it); it resets to 0 on Cold reset only
  [DDI0553 rB.z §D1.2.39 p.1537]. So with no debugger (the simulator case), C_DEBUGEN = 0 always and BKPT never halts.
  Note: a Warm reset (e.g. AIRCR.SYSRESETREQ) does not clear it, so on real HW a previously attached debugger can
  leave it set.
- DEMCR.MON_EN: privileged software may write it; it resets to 0 on Warm reset [DDI0553 rB.z §D1.2.37 p.1525].
  With MON_EN = 0, `CanPendMonitorOnEvent` is FALSE, so **every BKPT escalates to HardFault with HFSR.DEBUGEVT = 1**
  (Lockup if executed at priority -1/-2) [DDI0553 rB.z §E2.1.41 p.1940] [DDI0553 rB.z §E2.1.117 p.1970].
- With MON_EN = 1 set by software, BKPT at an execution priority lower than PRI_12 raises DebugMonitor
  (exception 12, pending bit DEMCR.MON_PEND [DDI0553 rB.z §B3.10 p.84]); at equal or higher priority it still
  escalates [DDI0553 rB.z §E2.1.41 p.1940] [DDI0553 rB.z §B3.31 p.143]. (The prose rule RZJLD
  [DDI0553 rB.z §B13.4.4 p.335] is tagged Armv8.1-M + UDE; for the v8.0-M M33 the pseudocode above applies.)
- Derived DebugMonitor exceptions during entry/return are ignored, never escalated [DDI0553 rB.z §B3.24 p.124].
- ST's PM0264 only says BKPT enters debug state if invasive debug is enabled, and reserves imm 0xAB for semihosting
  [PM0264 r8 §3.11.1 p.151]. The M33 TRM adds nothing; the U585 has full debug (8 breakpoints, 4 watchpoints)
  [PM0264 r8 §2.2 Table 17 p.20].
- Corpus relevance (not a citation): all 81 Zephyr corpus builds set CONFIG_SEMIHOST=y and none sets
  CONFIG_CORTEX_M_DEBUG_MONITOR_HOOK (corpus `.config` files), so MON_EN stays 0; semihosting BKPT 0xAB must be
  intercepted before this chain or it is a HardFault. Embassy tests end with BKPT on pass (corpus/README.md), so
  without a debugger hook that BKPT is a HardFault with HFSR.DEBUGEVT.

## 2. SysTick integration on the STM32U585

- One SysTick with TrustZone disabled (two when enabled) [RM0456 r7 §22.2 p.912].
- External reference clock (CLKSOURCE = 0): RCC feeds it with HCLK/8, LSE or LSI; CLKSOURCE = 1 uses HCLK directly
  [RM0456 r7 §11.4 p.486]. The choice is RCC_CCIPR1.SYSTICKSEL[23:22]: 00 HCLK/8, 01 LSI, 10 LSE, 11 reserved
  [RM0456 r7 §11.8.46 p.590]; RCC_CCIPR1 resets to 0x0000 0000, so the reset external clock is HCLK/8
  [RM0456 r7 §11.8.46 p.589]. SVD: RCC.CCIPR1.SYSTICKSEL.
- With LSE/LSI selected, HCLK must be at least 4x that clock, and sampling with HCLK adds up to one HCLK of jitter
  [RM0456 r7 §11.8.46 p.590].
- SysTick is available in Run and Sleep, not in Stop 0-3 / Standby / Shutdown [RM0456 r7 §10.7.1 Table 100 p.420].
- SYST_CSR reset value 0x00000000 [PM0264 r8 §4.4 Table 83 p.205], i.e. **CLKSOURCE resets to 0** (external =
  HCLK/8 at reset). The architecture leaves this IMPLEMENTATION DEFINED [DDI0553 rB.z §D1.2.241 p.1855].
- SYST_CALIB: **0x0010_03E8**, read on the board after a halt at reset: NOREF = 0, SKEW = 0, TENMS = 0x10_03E8
  [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`].
  - The value is stable over 64 reads, 4 resets, stepped loads, and changes of SYSTICKSEL, HPRE, and CLKSOURCE;
    SYST_CALIB_NS (0xE002_E01C) reads 0
    [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`].
  - TENMS resets to an IMPLEMENTATION DEFINED value [DDI0553 rB.z §D1.2.240 p.1853]. RM0456 gives "STCALIB" 0x3E8
    (1000), a 1 ms reference at a 1 MHz SysTick clock [RM0456 r7 §22.2 p.912]: the low bits of the board's value.
    Bit 20 is set, which no document gives.
  - PM0264's NOREF = 1, SKEW = 1, TENMS = 0 (reset "C0000000") [PM0264 r8 §4.4.4 Table 87 p.207]
    [PM0264 r8 §4.4 Table 83 p.205] is the generic Cortex-M33 text. NOREF = 1 would force CLKSOURCE = 1 (RAO/WI)
    [DDI0553 rB.z §D1.2.240 p.1852] [DDI0553 rB.z §D1.2.241 p.1855]; on the board SYST_CSR reads back CLKSOURCE
    written 0 and 1, and reads 0 after the reset
    [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`].
  - Impact: low. No corpus firmware reads CALIB (grep of Zephyr arch/drivers, Cube HAL, CMSIS CoreValidation:
    no `SysTick->CALIB` use).
- Firmware is insensitive to the CLKSOURCE reset value:
  - Cube `HAL_Init` sets CLKSOURCE = 1 (HCLK) before `HAL_InitTick` (stm32u5xx_hal.c:154); `HAL_InitTick` derives the
    reload from CLKSOURCE and, if 0, from RCC_CCIPR1.SYSTICKSEL (stm32u5xx_hal.c:249-277,
    stm32u5xx_hal_cortex.c:467-492). `HAL_SYSTICK_Config` sets only TICKINT|ENABLE, it does not touch CLKSOURCE
    (stm32u5xx_hal_cortex.c:278-297).
  - LL `LL_InitTick` writes CTRL = CLKSOURCE|ENABLE (stm32u5xx_ll_utils.h:293-300).
  - Zephyr `cortex_m_systick.c` writes CTRL with CLKSOURCE = 1 unless the devicetree sets `external-clock-source`
    (lines 20-22, 668-670); the U5 dts/board files do not set it.

## 3. Core revision (CPUID)

- Sources disagree:
  - ES0499: the core is Cortex-M33 **r0p4** [ES0499 r12 §2.1 p.7].
  - PM0264 SCB summary: CPUID reset **0x410FD214** (= r0p4) [PM0264 r8 §4.3 Table 59 p.183]; but its bit table says
    Variant 0, Revision 2 (= r0p2) [PM0264 r8 §4.3.4 Table 63 p.186].
  - RM0456 references the r0p2 TRM [RM0456 r7 §75.13 p.3629]. SVD says r0p1 [SVD STM32U585 v2.1: cpu.revision].
  - Arm: CPUID per revision r0p1 0x410FD211 ... r0p4 0x410FD214, r1p0 0x411FD210 [100230 r1p0-08 §1.9 p.20].
- Best reading: **r0p4, CPUID = 0x410FD214** (the device errata sheet plus PM0264's reset table agree).
  Read on the board: 0x410F_D214 [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`].
- Our TRM is the M33 TRM **r1p0 issue 08** (`trm100230-r1p0-08`). Note: `trm100166-r0p1-04` in the manifest is the
  **Cortex-M4** TRM (cycle-table substitute), not an M33 document.
- r0p4 -> r1p0 differences listed by Arm: new CPUID value and CDE (Custom Datapath Extension) support with the new
  ID_AFR0 register description and ACTLR.SBIST; r0p1-r0p4 list only CPUID changes, ITM_TCR.STALLENA (r0p1) and
  "engineering errata fixes" [100230 r1p0-08 §1.9 p.20] [100230 r1p0-08 Table 7 p.132]. CDE is an optional build
  option [100230 r1p0-08 §1.3 p.11] that no ST document lists for the U5 [PM0264 r8 §2.2 Table 17 p.20].
- Consequence for the model: no architectural behavior we model changes between r0p4 and r1p0 per the TRM; the
  visible differences are CPUID and (if CDE were present) ID_AFR0. UNCLEAR: which "engineering errata" r0p4 still
  has - the Arm Cortex-M33 Software Developer Errata Notice is not in the manifest (not linked from
  support.arm.com/compute-ip/cortex-m33 on 2026-10-18). ST lists one core erratum for the U585
  (MemManage permission fault takes priority over UNALIGNED UsageFault for device memory, MPU enabled)
  [ES0499 r12 §2.1.1 p.7].

## 4. FPCCR reset value with TZEN = 0

- Architecture: ASPEN and LSPEN reset to 1 on Warm reset [DDI0553 rB.z §D1.2.100 p.1633] [DDI0553 rB.z §D1.2.100
  p.1634]; LSPENS/CLRONRET/CLRONRETS reset to 0 [DDI0553 rB.z §D1.2.100 p.1634]; S resets to 1, but S exists only
  in the Secure view and is RAZ/WI from Non-secure state [DDI0553 rB.z §D1.2.100 p.1637]. LSPACT resets to 0
  [DDI0553 rB.z §D1.2.100 p.1638].
- M33: 0xC0000004 in the Secure view, **0xC0000000 in the Non-secure view** [100230 r1p0-08 §6.3.1 p.52].
- ST: FPCCR reset **0xC0000000** [PM0264 r8 §4.6 Table 106 p.220]. Read on the board after a halt at reset:
  0xC000_0000, FPDSCR 0 [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`].
- Answer for the no-Security-Extension model: software reads **0xC0000000** (ASPEN = 1, LSPEN = 1, S = 0). The core
  is always Non-secure, so S reads as 0 (RAZ from Non-secure).
- The internal S bit does not matter afterwards: an FP instruction sets FPCCR_S.S from `IsSecure()` (FALSE)
  [DDI0553 rB.z §E2.1.127 p.1978], and lazy-frame reservation sets it the same way [DDI0553 rB.z §E2.1.418 p.2086],
  before `PreserveFPState` reads it [DDI0553 rB.z §E2.1.331 p.2058]. Implementation note: if the model keeps the
  pseudocode's FPCCR_S.S, reset it to 0 (no Secure FP context can exist).
- Related: FPDSCR resets to 0 and FPCAR has no defined reset value [PM0264 r8 §4.6 Table 106 p.220].

## 5. MPU on the STM32U585

- Regions: **8 Non-secure**, and 8 Secure when TZEN = 1 [PM0264 r8 §2.2 Table 17 p.20] [RM0456 r7 §3.5.2 p.155].
  The datasheet's "up to 16 regions" counts both banks [DS13086 r10 §3.1 p.22] [DS13086 r10 §3.3 p.24].
  PM0264 also says the MPU has eight regions [PM0264 r8 §4.5.9 p.212].
- **MPU_TYPE = 0x00000800**: DREGION = 8, SEPARATE = 0 (Armv8-M has unified regions) [PM0264 r8 §4.5.10 Table 98
  p.214] [DDI0553 rB.z §D1.2.176 p.1756]. MPU_CTRL reset 0, RNR/RBAR/RLAR reset UNKNOWN [PM0264 r8 §4.5.9 Table 97
  p.213]. With TZEN = 0 only one (Non-secure) bank exists (tzen0.md). Read on the board: MPU_TYPE 0x0000_0800,
  MPU_CTRL 0 [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`].
- Erratum: MemManage permission fault beats UNALIGNED UsageFault for device-memory accesses [ES0499 r12 §2.1.1 p.7].
- Firmware use (corpus, not a citation):
  - Zephyr hello_world (b_u585i_iot02a): `CONFIG_CPU_HAS_ARM_MPU=y` but `# CONFIG_ARM_MPU is not set`, and none of
    the 81 Zephyr corpus builds enables it. `ARM_MPU` has no default for Cortex-M (zephyr arch/common/Kconfig:49-63)
    and the U5 SoC only selects `CPU_HAS_ARM_MPU` (soc/st/stm32/stm32u5x/Kconfig:13). Stack overflow protection in
    the 71 builds that have it uses `CONFIG_BUILTIN_STACK_GUARD=y` (PSPLIM/MSPLIM), not the MPU. So Zephyr does not
    program the MPU, read MPU_TYPE, or rely on MemManage.
  - STM32CubeU5 acceptance examples (GPIO_IOToggle, GPIO_EXTI, RCC_ClockConfig, Templates_LL/TrustZoneDisabled,
    CRYP_AES_GCM): no MPU code; MemManage_Handler is the default endless loop.
  - CMSIS-6 CoreValidation `CV_MPU_ARMv8.c`: writes regions 0-7 via RNR/RBAR/RLAR and reads them back
    (`TC_MPU_SetClear`, `TC_MPU_Load`); it does not read MPU_TYPE, does not enable the MPU and expects no MemManage.
    It needs 8 working regions. This matches crates/sim-board-stm32u585/spec/ref/inventory.md (MPU: test corpus only).
  - Conclusion: v1 needs MPU registers as storage with 8 regions; MemManage from the MPU is not exercised by the
    acceptance firmware.

## 6. ID registers (M33 with FPU + DSP, as on the U585)

Values from the M33 r1p0 TRM; ST documents none of them (no hit in PM0264, RM0456, DS13086). Arm marks some as
configuration dependent; the configuration used is FPU SP + DSP + full debug [PM0264 r8 §2.2 Table 17 p.20].

| Register | Value | Source / note |
|---|---|---|
| ID_PFR0 | 0x00000030 | [100230 r1p0-08 §3.1 p.31] [100230 r1p0-08 §3.2 p.33]. The p.31 note claims ID_PFR0[31:28] = 0b0010 (RAS); the board reads 0x0000_0030 (see below the table). |
| ID_PFR1 | 0x00000200 (no Security Extension) | 0x000002X0 with [7:4] = 0 without SE [100230 r1p0-08 §3.1 p.31]. With SE the TRM gives 0b0011 (p.31) and 0b0001 (footnote 3) [100230 r1p0-08 §3.2 p.38]. TZEN = 0 HW value is the open point in tzen0.md §4. |
| ID_DFR0 | 0x00200000 | Full debug; 0 only for minimal debug [100230 r1p0-08 §3.2 p.34] [100230 r1p0-08 §3.2 p.38 fn 2]. |
| ID_AFR0 | 0x00000000 | Depends on CDE parameters [100230 r1p0-08 §3.6 p.42]; register described only from r1p0 [100230 r1p0-08 Table 7 p.132]. The board reads 0 (see below the table). |
| ID_MMFR0 | 0x00101F40 | [100230 r1p0-08 §3.1 p.32] |
| ID_MMFR1 | 0x00000000 | [100230 r1p0-08 §3.1 p.32] |
| ID_MMFR2 | 0x01000000 | [100230 r1p0-08 §3.1 p.32] (WFI can stall) |
| ID_MMFR3 | 0x00000000 | [100230 r1p0-08 §3.1 p.32] |
| ID_ISAR0 | 0x01101110 (no coprocessor interface) | 0x011X1110, X = 0 without, 4 with the external coprocessor interface [100230 r1p0-08 §3.1 p.32]. ST does not state it; the board reads X = 0 (see below the table). |
| ID_ISAR1 | 0x02212000 | DSP present [100230 r1p0-08 §3.1 p.32] |
| ID_ISAR2 | 0x20232232 | Summary value; DSP-dependent fields [100230 r1p0-08 §3.1 p.32] [100230 r1p0-08 §3.2 p.38 fn 6] |
| ID_ISAR3 | 0x01111131 | Summary value; DSP-dependent fields [100230 r1p0-08 §3.1 p.32] [100230 r1p0-08 §3.2 p.38 fn 6] |
| ID_ISAR4 | 0x01310132 | [100230 r1p0-08 §3.1 p.32] |
| ID_ISAR5 | 0x00000000 | [100230 r1p0-08 §3.1 p.32] |
| MVFR0 | 0x10110021 | FPU present (0 without) [100230 r1p0-08 §3.2 p.36] [100230 r1p0-08 §3.2 p.38 fn 4] |
| MVFR1 | 0x11000011 | as above |
| MVFR2 | 0x00000040 | as above |

- Read on the board after a halt at reset, every value of this table as given, ID_AFR0 0, ID_ISAR0 0x0110_1110
  (no coprocessor interface), and ID_PFR1 0x0000_0200
  [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`]. That settles the UNCLEAR
  points of ID_AFR0 and ID_ISAR0, and ID_PFR1's open point in tzen0.md.
- NSACR reads 0, RAZ/WI, not DDI0553's 0x00000CFF; the M33 TRM gives reset 0 [100230 r1p0-08 Table 3-1 p.33]
  [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`]. The details are in tzen0.md.

- Related values (useful for the SCS model): CLIDR 0 and CTR 0x8000_C000, read on the board
  [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`]. The TRM gives 0x8000C000
  without caches [100230 r1p0-08 §3.2 p.35]; its 0x00000000 for "no cache" on p.33 isn't the U585's. The M33 on
  the U585 has no core cache: ICACHE and DCACHE are AHB peripherals [DS13086 r10 §3.2 p.22]. ACTLR resets to 0
  [PM0264 r8 §4.3 Table 59 p.183], and the board reads 0, which settles the ACTLR open point in
  system-registers.md §3.
- The TRM PDF text runs footnote numbers into the values (e.g. "0x101100214" = 0x10110021 + footnote 4); the values
  above are with the footnote digit removed and checked against the §3.1 summary where both exist.

## 7. HW capture list (one run, B-U585I-IOT02A, TZEN = 0, no debugger attached after reset)

Read on the NUCLEO-U575ZI-Q with a debugger attached, after a halt at reset, are items 1, 2, 3, 5, 6, and 7 (the
values in sections 2 to 6) and item 8's reads after a Warm reset (section 8) [NUCLEO-U575ZI-Q, DBGMCU_IDCODE
0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`]. Items 4 and 9 and the reads
after a power-on without a debugger wait for a capture outside the hw-oracle milestone (backlog item
`A-hw-capture-design`, specs/backlog/hardware-captures.md).

1. Read CPUID (0xE000ED00): expect 0x410FD214.
2. Read SYST_CALIB (0xE000E01C) and SYST_CSR right after reset: settles CALIB and CLKSOURCE reset.
3. Write CLKSOURCE = 0 and read back (proves NOREF = 0).
4. Execute BKPT in Thread mode with DEMCR.MON_EN = 0 and no debugger (power-cycle first so C_DEBUGEN = 0): expect
   HardFault, HFSR = 0x80000000, stacked PC = BKPT address; record DFSR. Repeat inside the HardFault handler: expect
   lockup. Repeat with MON_EN = 1: expect DebugMonitor.
5. Read FPCCR after reset: expect 0xC0000000.
6. Read MPU_TYPE: expect 0x00000800.
7. Read ID_PFR0/1, ID_DFR0, ID_AFR0, ID_MMFR0-3, ID_ISAR0-5, MVFR0-2, CTR, CLIDR, ACTLR.
8. Read FP_CTRL (0xE0002000), FP_COMP0-7, DWT_CTRL (0xE0001000) right after power-on: expect 0x10000080, BPADDR
   value (0 or UNKNOWN, §8), 0x40000000. With a debugger: read DHCSR right after power-on and after SYSRESETREQ
   (S_RESET_ST, control bits; §8).
9. Enable DWT_CYCCNT, halt with the debugger for a known time, resume: does CYCCNT advance while halted (§8)?

## 8. Debug configuration on the STM32U585

Architecture rules for these registers are in debug.md. ST and Arm values for the U585:

- Halting debug is implemented: ID_DFR0 = 0x00200000 on a full-debug M33 (§6) [100230 r1p0-08 §3.2 p.34], i.e.
  MProfDbg = 0b0010 and UDE = 0 [DDI0553 rB.z §D1.2.129 p.1683]. DebugMonitor is always present with the Main
  Extension [DDI0553 rB.z §B13.1 p.297].
- The U5 M33 has "8 breakpoints and 4 watchpoints", CTI, DWT data trace + ITM, ETM instruction trace, no WIC
  [PM0264 r8 §2.2 Table 17 p.20]. In TRM terms that is the full set (8 FPB, 4 DWT comparators); the other M33
  options are minimal (no Halting debug) or reduced (4 FPB, 2 DWT) [100230 r1p0-08 §1.3 p.11].
- FPB ("BPU" in ST and TRM): 8 instruction comparators, FP_CTRL/BPU_CTRLR reset 0x10000080 (REV = 1,
  NUM_CODE = 8, ENABLE = 0); 0 literal comparators; FP_REMAP RAZ/WI [RM0456 r7 §75.8 p.3556]
  [RM0456 r7 §75.8.1 p.3556] [100230 r1p0-08 §13.1 p.82] [100230 r1p0-08 §13.2 Table 13-1 p.82]. BPU_DEVARCHR
  0x47701A03 [RM0456 r7 §75.8.1 p.3557].
  - FP_COMPn BPADDR reset: 0x00000000 per RM0456 [RM0456 r7 §75.8.1 p.3557], UNKNOWN per the TRM (BE = 0 in
    both) [100230 r1p0-08 §13.3 p.83]. The board reads 0 in FP_COMP0-7 after a halt at reset
    [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`]. Model 0.
- DWT: 4 comparators; DWT_CTRL reset 0x40000000 (NUMCOMP = 4, NOTRCPKT = NOEXTTRIG = NOCYCCNT = NOPRFCNT = 0)
  [RM0456 r7 §75.6 p.3531] [RM0456 r7 §75.6.1 p.3532]. This settles the TRM's 7-digit reset values
  (system-registers.md §7): 0x4000000 in the TRM is "full DWT with ITM trace" missing a digit
  [100230 r1p0-08 §11.2 Table 11-1 p.77].
  - Contradiction: PM0264 §1.3.3 says the DWT has eight watchpoint comparators [PM0264 r8 §1.3.3 p.5]; its own
    Table 17, RM0456 and the TRM say 4 [PM0264 r8 §2.2 Table 17 p.20] [RM0456 r7 §75.6 p.3531]
    [100230 r1p0-08 §11.1 p.76]. Use 4.
  - Contradiction: data value matching is on COMP1 only per RM0456 [RM0456 r7 §75.6 p.3531], on COMP3 only for a
    full DWT per the TRM [100230 r1p0-08 §11.1 p.76]. Not needed for v1 (no watchpoints modeled); HW check if
    ever needed.
- Debug components (processor ROM table at 0xE00FF000): SCS, DWT, BPU, ITM, ETM 0xE0041000, CTI 0xE0042000
  present; entries 0x010 and 0x01C reserved (no MTB) [RM0456 r7 §75.5 Table 798 p.3520]. The MCU ROM table at
  0xE00FE000 points to the processor ROM table, TPIU 0xE0040000 and DBGMCU 0xE0044000 [RM0456 r7 §75.5 Table 797
  p.3520].
- Authentication: dbgen (= `ExternalInvasiveDebugEnabled()`) is 1 at RDP 0/0.5/1 and 0 at RDP 2
  [RM0456 r7 §75.2.6 Table 790 p.3501]. For the simulator (RDP 0): halting allowed whenever C_DEBUGEN = 1.
- A debugger reaches all debug registers through the AHB-AP / D-AHB [RM0456 r7 §75.1 p.3498]
  [100230 r1p0-08 §9.1 p.64]; the debug components are clocked by the processor clock [RM0456 r7 §75.2.3 p.3500].
- DHCSR reset: TRM 0x00000000 vs ARM S_RESET_ST = 1 after reset - see debug.md §1.1. Read on the board with a
  debugger attached, after AIRCR.SYSRESETREQ (a Warm reset): S_RESET_ST = 1 at the first read, C_DEBUGEN and
  C_MASKINTS kept, C_HALT cleared (0x0300_0009 from a halted core with C_MASKINTS set; 0x0200_0001 with
  DEMCR.VC_CORERESET, then 0x0003_0003 at the vector catch's halt on the reset vector)
  [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`]. The Cold reset value
  after a power-on without a debugger stays open.
- Read on the board after a halt at reset: FP_CTRL 0x1000_0080, DWT_CTRL 0x4000_0000 with DEMCR.TRCENA 0 and 1
  [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`].
- DWT_CYCCNT while halted: not stated in DDI0553, the TRM or RM0456 (debug.md §3.9; HW capture item 9).
- DSCSR: RES0 with no Security Extension [DDI0553 rB.z §D1.2.51 p.1551]; the TRM lists it (reset 0) because the
  silicon has the SE [100230 r1p0-08 §9.1.5 Table 9-4 p.69]. TZ-later.

## 9. Ports

How each input of the core takes a change of its source, by the kinds of the STM32 models' rule
(`crates/sim-periph-stm32/spec/README.md`, "Input sampling"): polled, polled and noted, model synchronizer, or framework-sampled
with a clock and `k`. A reaction across models lands at least one instant later, except a pure derivation
(`specs/planned/reactive-state/promises.md`, "Instants").

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `irq[n]` | not sampled: the line's connection notes each change in a record, which the core takes before each run | exception-model.md section 14 [PM0264 r8 §4.2.10 p.182] [DDI0553 rB.z §B12.2 p.294] | none: an interrupt that is due is entered at the first instruction boundary at or after the change; every delivered rise pends, also one of a pulse with no processor clock edge (exception-model.md section 14, "Pulses") |
| `processor_clock`, `reference_clock` | polled (clock) | core-machine.md "The core's clocks"; SysTick and `CYCCNT` count the delivered clock (section 2) | none |
| `power` | framework-sampled, root clock, `k = 1` | model decision: RM0456 r7 gives no synchronizer for the supply; an asynchronous path is sampled on the root clock with `k = 1` (`promises.md`, "Inputs and streams") | later by 1 ps; the Cold reset's reset sequence starts at the first processor clock edge at or after the delivery, so one processor cycle later than the reaction when the supply changes on an edge |
| `reset` | framework-sampled, root clock, `k = 1` | model decision: the system reset path has no clock [RM0456 r7 §11.3.2 Fig. 37 p.484] | later by 1 ps, plus 1 ps for each sampled hop before it (the reset controller's line); a release's reset sequence starts at the first processor clock edge at or after the delivery, so one processor cycle later than the reaction when the release falls on an edge. The reset pulse is at least 20 µs [RM0456 r7 §11.3.2 p.484] and no document gives the cycles from its release to the first vector fetch: no guest-visible rule changes |
| `rxev` | framework-sampled, root clock, `k = 1` | model decision: the EXTI drives the core's `rxev` from its own pulse generator [RM0456 r7 §23.2.1 p.921] [RM0456 r7 §23.2 Fig. 101 p.920] [RM0456 r7 §23.3.1 Fig. 102 p.922], which no model builds; the event register and the WFE wake take the delivery [PM0264 r8 §2.7.3 p.47] | later by 1 ps; a WFE wake on it starts at the first processor clock edge at or after the delivery |

Tests the later restart can move, each to be checked by hand against this rule (none pins the restart's cycle, as
far as this table's author read them): `crates/sim-machine/tests/machine/core.rs`
(`the_reset_sequence_reads_the_vector_table_at_release`, `power_off_holds_the_core_off_and_power_on_boots_it_again`),
`crates/sim-machine/tests/machine/breakpoints.rs` (`a_breakpoint_at_the_reset_handler_halts_again_after_a_reset`),
`crates/sim-board-stm32u585/tests/register_image.rs`, and the core's tests in `crates/sim-cortex-m/src/core/tests.rs`
that deliver `reset` or `power` and then step (`an_asserted_reset_holds_the_core_off_until_its_release`,
`power_off_holds_the_core_off_and_power_on_is_a_cold_reset`, `interrupt_lines_held_high_pend_again_after_a_reset`).
