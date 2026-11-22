# ICACHE requirements

Model: `sim_periph_stm32::icache::Icache`
Sources: RM0456 r7 ch. 8 pp.363-381 (§8.4.2 p.367, §8.4.5 p.369, §8.4.7 p.371, §8.4.11 p.374, §8.6 p.376, §8.7
pp.376-381), Table 6 p.147; SVD Keil STM32U5xx_DFP 3.2.0 `ICache`; ES0499 r12; STM32CubeU5 HAL d88042d
(`stm32u5xx_hal_icache.c`, `stm32u5xx_ll_icache.h`) and Zephyr dccb095 (`drivers/cache/cache_stm32.c`) as the second
opinion. Printed page = PDF page.
Instances: one ICACHE register block with a secure alias; control and status registers only (option (a), decision
D-ICACHE-1).
Read first: [global timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md),
[TZEN = 0](../../../sim-cortex-m/spec/ref/tzen0.md), [USART policies](../usart/decisions.md#policies),
[decisions](decisions.md)

The ICACHE model holds the control and status registers that the boot path uses to enable the instruction cache and to
wait for its invalidate; the caching itself is transparent, so instruction and data traffic pass unchanged. Every
invalidate completes in the instant that starts it (decision D-ICACHE-2). One planner wrote this spec;
[Out of scope](#out-of-scope-option-a) lists what the model leaves out.

## Terms
- P2: reserved bits read 0 and ignore writes. P7: write-only registers read 0. P8: byte and half-word accesses act per
  byte lane. All three are the [USART policies](../usart/decisions.md#policies).
- Timing: the [global timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md); "rule 1a" is
  its access-effect rule, "rule 2" its flag-to-interrupt rule.
- TrustZone: TZEN = 0 ([TZEN = 0](../../../sim-cortex-m/spec/ref/tzen0.md)).
- Clock: the ICACHE has no RCC enable bit; the C-AHB bus clock clocks it [RM0456 r7 §8.4.2 p.367]. The RCC
  illegal-access flags ICACHE_REGIF are out of scope.

## Out of scope (option (a))
No caching: no tag or data memories, no hit or miss, no replacement, no line fill; the ICACHE model does not touch
instruction and data traffic (transparent), whether `EN` is 0 or 1. No timing effect (no wait states, no fill latency).
No address remapping: `ICACHE_CRRx` are storage only, accesses are never translated. No performance counting: `HITMON`
and `MISSMON` stay 0. No error detection: `ERRF` is never set (cacheable-write detection, §8.4/§8.6), so `ERRIE` has no
effect. No AHB bus-error propagation, no dual-master selection effect (`MSTSEL`, `HBURST`), no 1-way or 2-way behavior
(`WAYSEL` is storage only), no security (SAU and TrustZone) checks, no low-power behavior. The invalidate procedure has
no duration (ICACHE-012-cacheinv-instant). ICACHE content erase by BDRST (ES0499 §2.2.24) is not modeled.

## Ports
Input `reset`, output `irq`. The input takes a change of its source as the [input sampling](../README.md#input-sampling) rule
says:

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `reset` | framework-sampled, root clock, `k = 1` | model decision ([input sampling](../README.md#input-sampling)); ICACHE-011-reset-invalidate-done, ICACHE-023-system-reset | later by 1 ps: the reset instant (the registers, the invalidate, `irq` low) is 1 ps after the line asserts. `icache_023_reset` reads after the reset and checks the last level of `irq`, not its instant: unchanged. |

## Instances, layout, reset

## ICACHE-001-register-window ICACHE register window
Status: in (v1.1)  Conflicts: none  Test: `icache_001_window`
The ICACHE shall occupy a 1 KB register block at 0x4003_0400 (nonsecure) with a secure alias at 0x5003_0400.
Cite: [RM0456 r7 §2.3.2 Table 6 p.147]  SVD: ICache baseAddress 0x40030400, addressBlock size 0x400  Timing: none

## ICACHE-002-register-offsets Register offsets
Status: in (v1.1)  Conflicts: none  Test: `icache_002_register_offsets`
The ICACHE shall place CR at 0x00, SR at 0x04, IER at 0x08, FCR at 0x0C, HMONR at 0x10, MMONR at 0x14, and CRR0..CRR3 at
0x20, 0x24, 0x28, 0x2C, with the field layout of the SVD.
Cite: [RM0456 r7 §8.7.8 Table 88 pp.380-381; §8.7.1-§8.7.7]  SVD: ICACHE.* addressOffset  Timing: none

## ICACHE-003-cr-reset-value CR reset value
Status: in (v1.1)  Conflicts: none  Test: `icache_003_cr_reset`
The ICACHE shall reset `ICACHE_CR` to 0x0000_0004 (EN = 0, WAYSEL = 1 n-way, monitors off).
Cite: [RM0456 r7 §8.7.1 p.376 "Reset value 0x0000 0004"; §8.4.4 p.368; §8.4.13 p.375 (disabled at boot)]
SVD: ICACHE.ICACHE_CR resetValue 0x00000004  Timing: none

## ICACHE-004-ier-reset-value IER reset value
Status: in (v1.1)  Conflicts: none  Test: `icache_004_ier_reset`
The ICACHE shall reset `ICACHE_IER` to 0x0000_0000.
Cite: [RM0456 r7 §8.7.3 p.378]  SVD: ICACHE.ICACHE_IER resetValue 0  Timing: none

## ICACHE-005-crr-reset-value CRRx reset value
Status: in (v1.1)  Conflicts: none  Test: `icache_005_crr_reset`
The ICACHE shall reset each of `ICACHE_CRR0..3` to 0x0000_0200 (RSIZE = 001, 2 Mbytes; region disabled).
Cite: [RM0456 r7 §8.7.7 p.379 "Reset value 0x0000 0200"; RSIZE encoding p.380]  SVD: ICACHE.ICACHE_CRRx resetValue 0x200
Timing: none

## Control register CR

## ICACHE-006-en-storage EN stored and read back
Status: in (v1.1)  Conflicts: none  Test: `icache_006_en_readback`, `icache_006_zephyr_enable_flow`
The ICACHE shall store `ICACHE_CR.EN` (bit 0) and return the written value on a read in the same instant.
Cite: [RM0456 r7 §8.7.1 p.377 (bit 0); §8.4.5 p.369]  SVD: ICACHE.ICACHE_CR.EN rw  Timing: 0 (access instant).
HAL: `HAL_ICACHE_Enable` hal_icache.c:226-231; `HAL_ICACHE_Disable` :239-268 polls `EN == 0`; Zephyr `cache_instr_enable` /
`cache_instr_disable` cache_stm32.c:125-154 (polls `LL_ICACHE_IsEnabled` until 0).

## ICACHE-007-waysel-write-lock WAYSEL write ignored while enabled
Status: in (v1.1)  Conflicts: none  Test: `icache_006_zephyr_enable_flow`, `icache_007_waysel_locked_while_enabled`
If software writes `ICACHE_CR.WAYSEL` (bit 2) while `EN` = 1, then the ICACHE shall ignore the write to WAYSEL. While
`EN` = 0, the ICACHE shall store WAYSEL and return it on read.
Cite: [RM0456 r7 §8.7.1 p.377 (bit 2 "can be written by software only when cache is disabled"); §8.4.4 p.368]
SVD: ICACHE.ICACHE_CR.WAYSEL rw  Timing: 0. HAL: `HAL_ICACHE_ConfigAssociativityMode` :169-188 (checks EN first);
Zephyr `LL_ICACHE_SetMode(1WAY)` before enabling (cache_stm32.c:127-129). Decision D-ICACHE-9: the ignored write
records a trace warning (spec text, untested).

## ICACHE-008-cacheinv-reads-zero CACHEINV reads zero
Status: in (v1.1)  Conflicts: none  Test: `icache_008_cacheinv_reads_zero`
The ICACHE shall read `ICACHE_CR.CACHEINV` (bit 1) as 0 and take a write of 0 to it as no effect.
Cite: [RM0456 r7 §8.7.1 p.377 (bit 1 "w", "cleared by hardware", "writing 0 has no effect"); §8.4.11 p.374]
SVD: ICACHE.ICACHE_CR.CACHEINV write-only  Timing: 0. Writing 1: ICACHE-012-cacheinv-instant.

## ICACHE-009-monitor-bits-storage Monitor enable and reset bits stored
Status: in (v1.1)  Conflicts: none  Test: `icache_009_monitor_bits`
The ICACHE shall store `ICACHE_CR.HITMEN` (bit 16), `MISSMEN` (17), `HITMRST` (18), and `MISSMRST` (19) and return the
written values on read, with no further effect.
Cite: [RM0456 r7 §8.7.1 pp.376-377 (all "rw"); §8.4.12 p.375]  SVD: ICACHE.ICACHE_CR.{HITMEN,MISSMEN,HITMRST,MISSMRST} rw
Timing: 0. HAL: `HAL_ICACHE_Monitor_Start/Stop/Reset` hal_icache.c:385-426.

## ICACHE-010-cr-reserved-bits CR reserved bits read zero
Status: in (v1.1)  Conflicts: none  Test: `icache_010_cr_reserved_bits`
The ICACHE shall read `ICACHE_CR` bits 31:20 and 15:3 as 0 and ignore writes to them. The readable mask is 0x000F_0005,
the writable mask 0x000F_0007 (CACHEINV is write-only).
Cite: [RM0456 r7 §8.7.1 p.376-377 ("Res., must be kept at reset value"); policy P2]  SVD: ICACHE.ICACHE_CR field list  Timing: none

## Status, flags, interrupt

## ICACHE-011-reset-invalidate-done Reset invalidate complete at reset
Status: in (v1.1)  Conflicts: OPEN-T-ICACHE-1  Test: `icache_006_zephyr_enable_flow`, `icache_011_sr_after_reset`
When the ICACHE comes out of reset, the ICACHE shall have completed its automatic invalidate in the reset instant: the
first read of `ICACHE_SR` returns 0x0000_0002 (BUSYF = 0, BSYENDF = 1), with the ICACHE disabled.
Cite: [RM0456 r7 §8.4.2 p.367 (invalidate launched at reset release: SR = 0x1, then SR = 0x2 when finished, EN stays 0);
§8.7.2 p.377 and Table 88 p.380 (reset value 0x1: the busy state)]  SVD: ICACHE.ICACHE_SR resetValue 0x1
Timing: 0 (decision D-ICACHE-2, the human's "keep immediate"). OPEN-T-ICACHE-1: the RM gives no duration.
HAL: `HAL_ICACHE_WaitForInvalidateComplete` :338-368 skips the wait when BUSYF = 0; Zephyr `wait_for_icache`
cache_stm32.c:116-123 loops on BUSYF then clears BSYENDF.

## ICACHE-012-cacheinv-instant CACHEINV invalidate completes instantly
Status: in (v1.1)  Conflicts: OPEN-T-ICACHE-1  Test: `icache_012_cacheinv_completes_immediately`, `icache_012_hal_invalidate_flow`
When software writes `ICACHE_CR.CACHEINV` = 1, the ICACHE shall complete the invalidate in that instant, whether `EN`
is 0 or 1: BUSYF stays 0, BSYENDF is set, and CACHEINV reads 0.
Cite: [RM0456 r7 §8.4.11 p.374 (BUSYF set, valid bits cleared, then BUSYF cleared and BSYENDF set; CACHEINV self-clears);
§8.4.5 p.369]  SVD: ICACHE.ICACHE_CR.CACHEINV, ICACHE_SR.BSYENDF  Timing: 0 (D-ICACHE-2; OPEN-T-ICACHE-1).
HAL: `HAL_ICACHE_Invalidate` :285-299, `HAL_ICACHE_Invalidate_IT` :309-331; Zephyr `cache_instr_invd_all` :161-165.

## ICACHE-013-disable-invalidate Disable starts instant invalidate
Status: in (v1.1)  Conflicts: none  Test: `icache_013_en_clear_invalidates`
When `ICACHE_CR.EN` goes from 1 to 0, the ICACHE shall start an invalidate that completes in that instant: BSYENDF is
set and BUSYF stays 0.
Cite: [RM0456 r7 §8.4.5 p.369 (the procedure occurs "when EN is cleared"); §8.4.3 p.367 (valid bits reset on EN = 0)]
SVD: ICACHE.ICACHE_CR.EN, ICACHE_SR.BSYENDF  Timing: 0 (D-ICACHE-2).
HAL: `HAL_ICACHE_Disable` :239-268 clears BSYENDF first ("it automatically starts a cache invalidation"), then clears EN.
Decision D-ICACHE-8: writing EN = 0 while EN is already 0 starts no invalidate (spec text, untested).

## ICACHE-014-enable-no-flags Enable leaves BUSYF and BSYENDF
Status: in (v1.1)  Conflicts: none  Test: `icache_014_en_set_does_not_invalidate`
When EN goes from 0 to 1, the ICACHE shall leave BUSYF and BSYENDF unchanged.
Cite: [RM0456 r7 §8.4.5 p.369 (invalidate occurs at reset release, CACHEINV and EN clear; not at enable)]
SVD: ICACHE.ICACHE_SR  Timing: 0. Shall-not side of ICACHE-013-disable-invalidate.

## ICACHE-015-fcr-clears-bsyendf FCR clears BSYENDF
Status: in (v1.1)  Conflicts: none  Test: `icache_006_zephyr_enable_flow`, `icache_012_hal_invalidate_flow`, `icache_015_cbsyendf_clears`
When software writes 1 to `ICACHE_FCR.CBSYENDF` (bit 1), the ICACHE shall clear `ICACHE_SR.BSYENDF` in that instant.
When software writes 0 to the bit, the ICACHE shall take it as no effect.
Cite: [RM0456 r7 §8.7.4 p.378; Table 87 p.376 ("Set CBSYENDF to 1")]  SVD: ICACHE.ICACHE_FCR.CBSYENDF write-only
Timing: 0 (timing-convention rule 1a). HAL: `HAL_ICACHE_WaitForInvalidateComplete` :365, Zephyr `LL_ICACHE_ClearFlag_BSYEND`.

## ICACHE-016-fcr-reads-zero FCR reads zero, CERRF no effect
Status: in (v1.1)  Conflicts: none  Test: `icache_016_fcr_reads_zero`
The ICACHE shall read `ICACHE_FCR` as 0. When software writes 1 to `CERRF` (bit 2), the ICACHE shall take it as no
effect, because `ERRF` is never set.
Cite: [RM0456 r7 §8.7.4 p.378-379 (write-only; CERRF clears ERRF); policy P7]  SVD: ICACHE.ICACHE_FCR write-only
Timing: none

## ICACHE-017-sr-read-only SR read-only
Status: in (v1.1)  Conflicts: none  Test: `icache_017_sr_read_only`
The ICACHE shall make `ICACHE_SR` read-only: a bus write to it has no effect. The ICACHE shall read SR bits 31:3 and
`ERRF` (bit 2) as 0.
Cite: [RM0456 r7 §8.7.2 p.377 (bits "r"; reserved 31:3); §8.6 p.376 (ERRF only for a cacheable write, out of scope)]
SVD: ICACHE.ICACHE_SR access read-only  Timing: none

## ICACHE-018-ier-storage IER bits stored
Status: in (v1.1)  Conflicts: none  Test: `icache_018_ier_mask`
The ICACHE shall store `ICACHE_IER.BSYENDIE` (bit 1) and `ERRIE` (bit 2) and read all other bits (31:3, 0) as 0,
ignoring writes to them. The writable mask is 0x0000_0006.
Cite: [RM0456 r7 §8.7.3 p.378]  SVD: ICACHE.ICACHE_IER.{BSYENDIE,ERRIE} rw  Timing: 0

## ICACHE-019-bsyend-interrupt BSYEND interrupt line
Status: in (v1.1)  Conflicts: none  Test: `icache_019_irq_follows_flag_and_enable`
While `ICACHE_SR.BSYENDF` = 1 and `ICACHE_IER.BSYENDIE` = 1, the ICACHE shall hold its interrupt line `irq` (NVIC 107)
high, and otherwise low. The line follows the flag and the enable in the same instant.
Cite: [RM0456 r7 §8.6 p.376 and Table 87 (flag, enable, clear method); §8.4.11 p.374]  SVD: ICACHE interrupt "ICACHE" 107
Timing: 0 (timing-convention rule 2). HAL: `HAL_ICACHE_Invalidate_IT` :309-331 (clear flag, enable BSYENDIE, set CACHEINV);
`HAL_ICACHE_IRQHandler` :479-505 (disables IER, clears the flag). `ERRIE` alone never raises the line (ERRF never set).

## Monitors, regions

## ICACHE-020-monitors-read-zero Monitor counters read zero
Status: in (v1.1)  Conflicts: none  Test: `icache_020_monitors_read_zero`
The ICACHE shall read `ICACHE_HMONR` and `ICACHE_MMONR` as 0 and ignore writes to them, whatever the monitor enables in
CR hold (no hit or miss is counted).
Cite: [RM0456 r7 §8.7.5-§8.7.6 p.379 (read-only counters); §8.4.12 p.375]  SVD: ICACHE.ICACHE_HMONR, ICACHE_MMONR read-only
Timing: none. Option (a): no caching, so no counts.

## ICACHE-021-crr-fields-storage CRRx fields stored
Status: in (v1.1)  Conflicts: none  Test: `icache_021_crr_fields`
The ICACHE shall store `ICACHE_CRRx` fields BASEADDR (7:0), RSIZE (11:9), REN (15), REMAPADDR (26:16), MSTSEL (28), and
HBURST (31) and return them on read, and read bits 30:29, 27, 14:12, and 8 as 0, ignoring writes to them. The writable
mask is 0x97FF_8EFF. The stored values have no effect (no remapping).
Cite: [RM0456 r7 §8.7.7 pp.379-380; §8.4.7 p.371]  SVD: ICACHE.ICACHE_CRRx field list  Timing: none
HAL: `HAL_ICACHE_EnableRemapRegion` hal_icache.c:555-607 (not in the boot path).

## ICACHE-022-crr-address-lock CRRx address fields locked while enabled
Status: in (v1.1)  Conflicts: none  Test: `icache_022_crr_locked_while_enabled`
While `ICACHE_CR.EN` = 1, the ICACHE shall ignore writes to the BASEADDR and REMAPADDR fields of `ICACHE_CRRx`.
Cite: [RM0456 r7 §8.7.7 p.379 ("write locked (read only) when EN = 1"); §8.4.7 p.371]
SVD: ICACHE.ICACHE_CRRx.{BASEADDR,REMAPADDR}  Timing: 0. Decision D-ICACHE-9: only these two fields are locked; the
others are untested.

## Reset, unmapped

## ICACHE-023-system-reset System reset restores registers
Status: in (v1.1)  Conflicts: none  Test: `icache_023_reset`
When the ICACHE is reset (system reset), the ICACHE shall restore every register to its reset value (CR 0x4, IER 0,
CRRx 0x200), drop `irq`, and run the post-reset invalidate of ICACHE-011-reset-invalidate-done (SR = 0x2).
Cite: [RM0456 r7 §8.4.2 p.367; §8.7 pp.376-381]  SVD: ICACHE.* reset values  Timing: in the reset instant.
The chapter does not give the source of the ICACHE reset signal (no RCC reset bit): the reset source follows the
model-wide policy (decision D-ICACHE-4; untested).

## ICACHE-024-unmodeled-offsets Unmodeled offsets read zero
Status: in (v1.1)  Conflicts: none  Test: `icache_024_unmapped_offsets`
If software accesses an offset of the block that holds no register (0x18, 0x1C, 0x30..0x3FC), then the ICACHE shall
read 0, ignore a write, and record one trace warning `Unmapped{offset}` per access (policy `RazWi`).
Cite: [[register DSL](../../../../specs/architecture/register-dsl.md#access-semantics) "unmapped
offsets: RazWi"; RM0456 r7 Table 88 p.380 (no registers there)]  Timing: none

## Errata
- ES0499 r12 §2.2.11 "ICACHE and DCACHE access might be corrupted after exiting Stop 2/3" [p.11]: excluded (low power and
  cache content are not modeled).
- ES0499 r12 §2.2.24 "SRAM2, PKA SRAM and ICACHE erased when BDRST is set" [p.15]: excluded (content not modeled).
- ES0499 r12 §2.2.26 [p.16] mentions ICACHE only as a condition of a flash or low-power hang: excluded.

## HAL flag sequences (what the boot path touches)
- Zephyr `cache_instr_enable` (cache_stm32.c:125-138): optional `WAYSEL = 0` (EN = 0: ICACHE-007-waysel-write-lock);
  loop on BUSYF = 0 (ICACHE-011-reset-invalidate-done: first read is 0); FCR.CBSYENDF write
  (ICACHE-015-fcr-clears-bsyendf, SR.BSYENDF -> 0); RMW set EN (ICACHE-006-en-storage, ICACHE-014-enable-no-flags).
- `HAL_ICACHE_Enable`: RMW set EN. `HAL_ICACHE_Disable`: FCR.CBSYENDF, clear EN, poll EN = 0 (ICACHE-006-en-storage,
  ICACHE-013-disable-invalidate, ICACHE-015-fcr-clears-bsyendf).
- `HAL_ICACHE_Invalidate`: if BUSYF = 0 set CACHEINV; `WaitForInvalidateComplete` (BUSYF = 0: no wait), FCR.CBSYENDF
  (ICACHE-012-cacheinv-instant, ICACHE-015-fcr-clears-bsyendf). `HAL_ICACHE_Invalidate_IT`: BUSYF check, FCR.CBSYENDF,
  IER.BSYENDIE, CACHEINV; the handler clears IER.BSYENDIE and FCR.CBSYENDF (ICACHE-018-ier-storage,
  ICACHE-019-bsyend-interrupt, ICACHE-015-fcr-clears-bsyendf).
- RMW accesses of CR read CACHEINV as 0, so a RMW never re-launches an invalidate (ICACHE-008-cacheinv-reads-zero).
- Verified from the HAL and Zephyr sources only; corpus images were not re-disassembled.

## Open questions
- OPEN-T-ICACHE-1: duration of the invalidate (post-reset, CACHEINV, EN clear). RM: none (flags only). Convention default
  and human rule: immediate (BUSYF never observed as 1 through the bus). The reset-value row SR = 0x1 is then the
  transient of the reset instant. A real device is observed busy for some cycles; polling firmware cannot tell.
- OPEN-C-ICACHE-4: access sizes: the ICACHE chapter does not state the allowed sizes; the model-wide policy P8 applies,
  untested.
