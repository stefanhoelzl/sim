# crates/sim-cortex-m/spec/ref - Cortex-M33 core reference notes

Paraphrased index into the Arm sources for the core model (CortexMSpec preset Cortex-M33,
specs/architecture/core-model.md). Written per `.claude/skills/distill-reference/SKILL.md`.
Scope v1: Armv8-M Mainline (Main Extension) + DSP + FPv5 single precision; Security Extension
(TrustZone) treated as absent, with `TZ-later:` notes where it would change behavior.

## Files
| File | Content |
|---|---|
| [exception-model.md](exception-model.md) | Exception numbers, priorities/grouping, entry/return/tail-chain/late arrival, derived faults, lockup, frames, lazy FP, EXC_RETURN, masks, WFI/WFE/SLEEPONEXIT, reset, the interrupt lines' pend rule; pseudocode function names with refs |
| [registers-and-modes.md](registers-and-modes.md) | Core registers, XPSR/EPSR (IT/ICI), CONTROL, MSP/PSP, MSPLIM/PSPLIM + STKOF, modes, privilege, MRS/MSR SYSm map |
| [system-registers.md](system-registers.md) | SCS: NVIC, SCB, SysTick, MPU (PMSAv8), FPU control, DWT; v1 relevance table |
| [instruction-set.md](instruction-set.md) | T32 encoding structure, instruction groups (Mainline/DSP/FPv5), UNPREDICTABLE notes for differential testing |
| [timing-notes.md](timing-notes.md) | What Arm publishes on M33 timing (no cycle tables), pipeline facts, measurement plan |
| [debug.md](debug.md) | Debug Control Block (DHCSR, DCRSR/DCRDR + REGSEL map, DEMCR, DSCSR, DAUTHCTRL), DFSR, debug events (halt, step, BKPT, vector catch, DebugMonitor, lockup), FPB v2, ROM table, debugger sequences, reset table |
| [memory-map.md](memory-map.md) | The default system address map's regions and their XN, the faults of an instruction fetch (IACCVIOL, IBUSERR), when they are recorded, their CFSR bits, escalation |
| [tzen0.md](tzen0.md) | STM32U585 with TZEN = 0: core behaves as without the Security Extension |
| [u585-core-config.md](u585-core-config.md) | M33 as integrated in the U585: BKPT without debugger, SysTick clock/CALIB, CPUID revision, FPCCR reset, MPU size and firmware use, ID register values, debug configuration (FPB/DWT counts, ROM tables, dbgen per RDP), the sampling of the core's inputs |

## Sources (ids from sources/manifest.toml)
| Cite as | Manifest id | Document | Revision |
|---|---|---|---|
| `DDI0553 rB.z` | ddi0553-bz | Armv8-M Architecture Reference Manual | B.z (ID06022026, 2026-02-06) |
| `100230 r1p0-08` | trm100230-r1p0-08 | Arm Cortex-M33 Processor TRM | Issue 08, product r1p0 |
| `SVD STM32U585 v2.1` | stm32u585-svd-dfp-3.2.0 | STM32U585 CMSIS-SVD (Keil STM32U5xx_DFP 3.2.0) | SVD 2.1; cpu block CM33 r0p1, FPU, MPU, 4 priority bits |

Now in the manifest (downloaded manually): PM0264 (`pm0264-r8`), RM0456 (`rm0456-r7`), DS13086 (`ds13086-r10`),
ES0499 (`es0499-r12`), and the **Cortex-M4** TRM (`trm100166-r0p1-04`, only the cycle-table substitute for
timing-notes.md; it is not an M33 document - the M33 TRM is `trm100230-r1p0-08`). Not in the manifest: Arm
DDI0624/DDI0625 (fault ordering spreadsheets referenced by DDI0553 B3.18).

## Conventions
- Citation: `[DDI0553 rB.z §<section> p.<page>]`, `[100230 r1p0-08 §<section> p.<page>]`,
  `[SVD STM32U585 v2.1: <PERIPH>.<REG>.<FIELD>]`. Page = PDF page number; in both Arm PDFs this
  equals the printed footer page.
- Pseudocode functions are named exactly as in DDI0553 Part E (E2.1 alphabetical list, p.1930-2094);
  the implementation keeps these names (specs/architecture/testing.md). Step lists in the notes
  are paraphrases of the pseudocode structure, not copies - re-read the cited page when coding.
- `UNCLEAR:` = gap or conflict in the sources; both readings and citations are given.
- `TZ-later:` = behavior that differs once the Security Extension is modeled.
- Register layouts: the STM32U585 SVD has no core peripherals (no NVIC/SCB/SysTick/MPU/FPU/DWT; see
  system-registers.md section 0), so core register layouts are cited from DDI0553 Part D1 and
  the TRM instead.
- Text was extracted with `pdftotext -layout` into a scratch directory outside the repo; no PDFs or
  dumps are committed.

## Cross-cutting open points
- UNCLEAR: STM32U585 core revision - SVD says r0p1, our TRM covers r1p0 (CPUID variant 1); ES0499 and PM0264
  point to r0p4 (0x410FD214), see u585-core-config.md §3. HW read pending.
- UNCLEAR: with STM32U585 TZEN = 0, does the core behave as `HaveSecurityExt()` = FALSE (affects
  EXC_RETURN values, NSACR, AIRCR.BFHFNMINS, SCS alias, reset state)? Needs RM0456/PM0264 + HW.
- UNCLEAR: IMPLEMENTATION DEFINED choices of the M33 (late arrival of async IRQs, partial stacking,
  ICI resume vs restart, constrained-UNPREDICTABLE outcomes) - decide by HW golden capture.
