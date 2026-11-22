# FLASH requirements

Model: `sim_periph_stm32::flash::Flash`
Sources: RM0456 r7 §7.3.3 pp.295-297, §7.9.1 pp.329-330, Table 6 p.147, Table 79 p.360; SVD Keil STM32U5xx_DFP
3.2.0 `FLASH` (`FLASH_ACR`); ES0499 r12; STM32CubeU5 HAL d88042d and Zephyr dccb095 as the second opinion. Printed
page = PDF page.
Instances: one FLASH register block with a secure alias; only `FLASH_ACR` is modeled (option (a), decision D-FLASH-1).
Read first: [global timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md),
[TZEN = 0](../../../sim-cortex-m/spec/ref/tzen0.md), [USART policies](../usart/decisions.md#policies),
[RCC requirements](../rcc/spec.md)

The FLASH model holds the access control register `FLASH_ACR` that the boot path writes: software sets the wait
states and the prefetch, reads them back, and nothing else of the FLASH acts. One planner wrote this spec; what the
boot path touches comes from the RCC boot-scope review (`archive/reviews/2026-10-21-rcc-boot-scope.md` at `922dd838`).
The rest of the FLASH peripheral is deferred to v2; [Out of scope](#out-of-scope-option-a) lists it.

## Terms
- In scope: `FLASH_ACR.LATENCY`, `PRFTEN`, `LPM`, and `SLEEP_PD`, stored and read back (decisions D-FLASH-1, D-FLASH-2);
  nothing else.
- P2: reserved bits read 0 and ignore writes. P8: byte and half-word accesses act per byte lane. Both are the USART
  policies, also applied in the [RCC requirements](../rcc/spec.md).
- Timing: the [global timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md); "rule 1a" is
  its access-effect rule.
- TrustZone: TZEN = 0 ([TZEN = 0](../../../sim-cortex-m/spec/ref/tzen0.md)); `FLASH_ACR` is nonsecure and
  accessible by secure and nonsecure software [RM0456 r7 §7.9.1 p.329].

## Out of scope (option (a))
No timing effect of LATENCY or PRFTEN (no wait states, no prefetch buffer); no check that LATENCY suits HCLK and VCORE
(Table 54/55 are not evaluated); any effect of LPM, SLEEP_PD (stored only), and bank power-down `PDREQ1/2` (read 0) and
the `PDKEYxR` unlock; keys, control, status, ECC, option bytes, write protection, privilege and secure configuration
registers (`NSKEYR`..`BWR1`, `PRIVCFGR`: offsets 0x04 and 0x08..0x3FC); program and erase and the FLASH interrupts
(IRQ 6/7); flash content access by the core (a machine matter); RCC bus-clock gating by `AHB1ENR.FLASHEN`
(RCC-054-board-clock-wiring, `[machine]`). All of it is the full FLASH peripheral, deferred to v2.

## Ports
Input `reset`, no outputs; no clock input (no FLASH behavior in scope is timed). The RCC's gate of `FLASHEN`
(`rcc.flash_bus()`, RCC-054-board-clock-wiring) sits in front of the registers on the board. The input takes a change
of its source as the [input sampling](../README.md#input-sampling) rule says:

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `reset` | framework-sampled, root clock, `k = 1` | model decision ([input sampling](../README.md#input-sampling)); FLASH-009-system-reset | later by 1 ps: the reset instant is 1 ps after the line asserts. `flash_009_reset` reads after the release: unchanged. |

## Register window and layout

## FLASH-001-register-window FLASH register window
Status: in (v1.1)  Conflicts: none  Test: `flash_001_window`
The FLASH shall occupy a 1 KB register block at 0x4002_2000 (nonsecure) with a secure alias at 0x5002_2000.
Cite: [RM0456 r7 §2.3.2 Table 6 p.147]  SVD: FLASH baseAddress 0x40022000, addressBlock size 0x400  Timing: none

## FLASH-002-acr-offset ACR at offset 0
Status: in (v1.1)  Conflicts: none  Test: `flash_002_acr_at_offset_0`
The FLASH shall place `FLASH_ACR` at offset 0x00 of its block.
Cite: [RM0456 r7 §7.9.1 p.329; Table 79 p.360]  SVD: FLASH.FLASH_ACR addressOffset 0x0  Timing: none

## FLASH-003-acr-reset-value ACR reset value
Status: in (v1.1)  Conflicts: none  Test: `flash_003_reset_value`
The FLASH shall reset `FLASH_ACR` to 0x0000_0000 (LATENCY = 0 wait states, PRFTEN = 0).
Cite: [RM0456 r7 §7.9.1 p.329 "Reset value 0x0000 0000"; §7.3.3 p.296 "after reset ... 0 WS ... normal read mode"]
SVD: FLASH.FLASH_ACR resetValue 0x00000000  Timing: none

## ACR fields

## FLASH-004-latency-readback LATENCY stored and read back
Status: in (v1.1)  Conflicts: none  Test: `flash_004_latency_values`
The FLASH shall store a value written to `FLASH_ACR.LATENCY` (bits 3:0, 16 values 0..15) and return it on read.
Cite: [RM0456 r7 §7.9.1 p.330 (bits 3:0, "0000: zero wait state ... 1111: fifteen")]  SVD: FLASH.FLASH_ACR.LATENCY rw
Timing: none. HAL: `__HAL_FLASH_SET_LATENCY` stm32u5xx_hal_flash.h:671, `LL_FLASH_SetLatency` stm32u5xx_ll_system.h:2171.

## FLASH-005-latency-same-instant LATENCY readable in write instant
Status: in (v1.1)  Conflicts: OPEN-T-FLASH-1  Test: `flash_005_readback_same_instant`
When software writes `FLASH_ACR.LATENCY`, the FLASH shall return the new value to a read in the same instant (the
write is the effect; software's read-back check of the RM sequence succeeds at its first read).
Cite: [RM0456 r7 §7.3.3 pp.296-297 "check ... by reading back FLASH_ACR"; timing-convention.md rule 1a]
SVD: FLASH.FLASH_ACR.LATENCY  Timing: 0 (access instant; `OPEN-T-FLASH-1`: the RM gives no latency of the read-back, so
"immediate" is the convention default, confirmed by the human, decision D-FLASH-7).
HAL: `HAL_RCC_ClockConfig` stm32u5xx_hal_rcc.c:1371-1378, 1556-1563 and :493-501 in `HAL_RCC_DeInit` (single read, `HAL_ERROR` on mismatch);
`RCC_SetFlashLatencyFromMSIRange` :2279-2284; `LL_SetFlashLatency` stm32u5xx_ll_utils.c:446-458 (`timeout = 2` reads).

## FLASH-006-no-latency-check No LATENCY check against HCLK
Status: in (v1.1)  Conflicts: none  Test: `flash_006_no_latency_check`
The FLASH shall accept every `LATENCY` value without a check against HCLK or VCORE. The FLASH shall not raise a trace
warning for any `LATENCY` value.
Cite: [RM0456 r7 §7.3.3 Table 54/55 p.295-296 (the table is guidance to software, the register has no check)]
SVD: FLASH.FLASH_ACR.LATENCY  Timing: none. Decision D-FLASH-1 (no LATENCY-too-low check).

## FLASH-007-prften-storage PRFTEN stored independently
Status: in (v1.1)  Conflicts: none  Test: `flash_007_prften`
The FLASH shall store `FLASH_ACR.PRFTEN` (bit 8) and return it on read, independent of `LATENCY`.
Cite: [RM0456 r7 §7.9.1 p.330 (bit 8); §7.3.3 p.296 (prefetch)]  SVD: FLASH.FLASH_ACR.PRFTEN rw  Timing: none.
HAL: `HAL_Init` stm32u5xx_hal.c:143-145 (`__HAL_FLASH_PREFETCH_BUFFER_ENABLE`, stm32u5xx_hal_flash.h:700).
Note: the RM says PRFTEN "must be set only if at least one wait state is needed" [§7.3.3 p.296]; software guidance, no check
(FLASH-006-no-latency-check applies).

## FLASH-008-lpm-sleeppd-storage LPM and SLEEP_PD stored
Status: in (v1.1)  Conflicts: none  Test: `flash_008_lpm_sleep_pd_stored`
The FLASH shall store `FLASH_ACR.LPM` (bit 11) and `SLEEP_PD` (bit 14) and return them on read, with no further
effect (option (a): no read-mode or power-down behavior).
Cite: [RM0456 r7 §7.9.1 p.330 (bits 14 and 11, "rw")]  SVD: FLASH.FLASH_ACR.{LPM,SLEEP_PD} read-write  Timing: none.
Decision D-FLASH-2. HAL: `__HAL_FLASH_SLEEP_POWERDOWN_ENABLE` stm32u5xx_hal_flash.h:712.

## FLASH-012-pdreq-reserved-zero PDREQ and reserved bits read zero
Status: in (v1.1)  Conflicts: none  Test: `flash_012_pdreq_and_reserved_read_zero`
The FLASH shall read `FLASH_ACR.PDREQ1` (bit 12), `PDREQ2` (bit 13), and the reserved bits (31:15, 10:9, 7:4) as 0 and
ignore writes to them. The writable mask of `FLASH_ACR` is 0x0000_490F.
Cite: [RM0456 r7 §7.9.1 pp.329-330 (PDREQx "rs", write-protected by FLASH_PDKEYxR; reserved bits); policy P2]
SVD: FLASH.FLASH_ACR.{PDREQ1,PDREQ2}  Timing: none. Decision D-FLASH-2: power-down is out of scope.

## Reset and access

## FLASH-009-system-reset System reset restores ACR
Status: in (v1.1)  Conflicts: none  Test: `flash_009_reset`
When the FLASH is reset (system reset), the FLASH shall restore `FLASH_ACR` to 0x0000_0000.
Cite: [RM0456 r7 §7.9.1 p.329 (reset value)]  SVD: FLASH.FLASH_ACR  Timing: in the reset instant.
Note: which reset sources reach the FLASH is the RCC's matter (RCC-074-reset-source-flags, RCC-075-sysresetreq-flag
stubs); the model reacts to its `reset` input.

## FLASH-010-access-widths Word, half-word and byte accesses
Status: in (v1.1)  Conflicts: none  Test: `flash_010_subword`
The FLASH shall accept word, half-word, and byte accesses to `FLASH_ACR` without a trace warning. When software writes
a sub-word, the FLASH shall change only the addressed byte lanes. When software reads a sub-word, the FLASH shall
return the addressed lanes.
Cite: [RM0456 r7 §7.9.1 p.329 "word, half-word, and byte access"]  SVD: FLASH.FLASH_ACR  Timing: none

## FLASH-011-unmodeled-offsets Unmodeled offsets read zero
Status: in (v1.1)  Conflicts: OPEN-C-FLASH-2  Test: `flash_011_unmapped_offsets`
If software accesses an offset of the block that holds no modeled register (0x04..0x3FC), then the FLASH shall read 0,
ignore a write, and record one trace warning `Unmapped{offset}` per access (policy `RazWi`).
Cite: [[register DSL](../../../../specs/architecture/register-dsl.md#access-semantics) "unmapped
offsets: RazWi"; RM0456 r7 Table 79 p.360 (registers exist there; option (a) does not model them)]  Timing: none.
Decision D-FLASH-3.

## Errata
- ES0499 r12 §2.2.25 "Flash programming can remain stuck" [p.15]: excluded, programming is out of scope (option (a)).
- ES0499 r12 §2.2.26 "Device may hang up when entering low-power modes" (prefetch + latency >= 4) [p.16]: excluded,
  low-power entry and flash timing are not modeled; the register itself behaves as FLASH-004-latency-readback and
  FLASH-007-prften-storage say.
- No erratum changes the behavior of the `FLASH_ACR` read-back.

## HAL flag sequences (what the boot path touches)
- `HAL_Init`: RMW set `PRFTEN` (FLASH-007-prften-storage). `HAL_RCC_ClockConfig` / `HAL_RCC_DeInit`:
  `MODIFY_REG(ACR, LATENCY, n)` then read `ACR & LATENCY` and compare (FLASH-004-latency-readback,
  FLASH-005-latency-same-instant, FLASH-007-prften-storage, FLASH-008-lpm-sleeppd-storage). Zephyr and `Templates_LL`:
  `LL_FLASH_SetLatency` then up to two reads of `LL_FLASH_GetLatency` (FLASH-005-latency-same-instant). No boot path
  reads other FLASH registers ([inventory](../../../sim-board-stm32u585/spec/ref/inventory.md): FLASH 1/0/0/0/0 and
  4/0/0/0/0 accesses; all `ACR`).
- Verified by reading the HAL and Zephyr sources only; the corpus images' ACR accesses were not re-disassembled.

## Open questions
- Decided (was OPEN-C-FLASH-1, decision D-FLASH-2): LPM and SLEEP_PD stored, PDREQ1/2 read 0
  (FLASH-008-lpm-sleeppd-storage, FLASH-012-pdreq-reserved-zero).
- OPEN-C-FLASH-2: other registers read 0 with a warning (FLASH-011-unmodeled-offsets); real `FLASH_NSCR.LOCK` resets
  to 1 and `FLASH_NSSR` has bits that reset non-zero (not verified here), so "0" is wrong for those. Not touched by boot.
- OPEN-T-FLASH-1: instant of the LATENCY read-back (FLASH-005-latency-same-instant): convention default "same instant"
  assumed.
