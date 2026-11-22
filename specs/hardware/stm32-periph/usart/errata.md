# USART errata check

The ES0499 errata check of the [USART requirements](spec.md). Source: ES0499 Rev 12, June 2026 (manifest id
`es0499-r12`). The planner read the whole document: summary Tables 3 and 4
(pp.2-6) and every description section (pp.7-41) and the revision history (pp.43-45). Rule: the reconciler's errata check. Each erratum is `reflected in
<REQ-ID>` or `excluded: <reason>`. The proposed changes are listed
[below](#proposed-specmd-changes) and are applied in [spec.md](spec.md).

Silicon revisions [ES0499 r12 Table 2 p.1]: X (REV_ID 0x2001), W (0x3001), U (0x3007). Nothing in the repo fixes
the revision the simulator models. Proposed policy **P19a**: model rev U, the newest revision. The "Rev." columns
below use that choice. Only 2.21.4 depends on it.

Proposed policy **P19** (silicon limitations): reflect an erratum when both its trigger and its effect are fully
specified and deterministic. Exclude it when the effect is "may corrupt / may miss" with no defined outcome, because
modeling it would mean inventing behavior. Where the trigger is cheap to detect, emit a trace warning instead. A
human must confirm P19, because it decides whether the simulator copies silicon bugs.

## USART errata (ES0499 §2.21)

| Erratum | Rev. X/W/U | Workaround | Effect on model |
|---|---|---|---|
| 2.21.1 Data corruption due to noisy receive line [ES0499 r12 §2.21.1 p.33] | - / A / A | Use a noiseless line, or filter glitches | **Excluded.** The effect is only "may be corrupted" (a glitch to 0, shorter than half a bit, in the second half of the stop bit; all modes except synchronous slave). The resulting data is not defined. The spec already excludes receiver tolerance (ideal sampling, spec.md header). Optional trace warning: an RX low pulse shorter than Tbit/2 inside the second half of a stop bit. |
| 2.21.2 USART does not generate DMA requests after setting/clearing DMAT [ES0499 r12 §2.21.2 p.33] | A / A / A | Do not clear DMAT. Or, after clearing DMAT, toggle UE (acceptable only if the receiver is unused). Or clear DMAT only if the next transmission uses polling/IT | **Reflected in new USART-116-dmat-clear-erratum, plus an exception clause in USART-087-tx-dma-request** (wording below). This is the erratum behind `USART_DMAREQUESTS_SW_WA`; see the next section. |
| 2.21.3 Wakeup on a character match interrupt fails, in autonomous mode with FIFO disabled [ES0499 r12 §2.21.3 p.33] | A / A / A | Use DMA for reception | **Reflected in USART-114-stop-mode-wakeup (v1: stub)**: add an exception for CMF while FIFOEN=0. The RM already requires DMA for the FIFO-on case [RM0456 r7 Table 683 note 6 p.2805]. |
| 2.21.4 Wrong data received in smartcard mode and 0.5 stop bit configuration [ES0499 r12 §2.21.4 p.33] | A / - / - | Use 1.5 stop bits | **Excluded.** Only rev X is affected, and P19a models rev U. Smartcard is also `v1: stub` (USART-104-smartcard-mode). Revisit if X is chosen. |
| 2.21.5 Wrong data received by SPI slave receiver in autonomous mode with CPOL=1 [ES0499 r12 §2.21.5 p.34] | A / A / A | In autonomous mode, keep CPOL=0 | **Excluded.** The corrupted output is not specified (the external slave "receives wrong data"). Synchronous master mode and autonomous mode are stubs (USART-101-sync-clock, USART-112-autocr-trigger). Optional trace warning: CLKEN=1, CPOL=1 and AUTOCR.TRIGEN=1 together. |
| 2.21.6 Received data may be corrupted upon clearing the ABREN bit [ES0499 r12 §2.21.6 p.34] | A / A / A | Do not clear ABREN | **Excluded.** The effect is "may miss or corrupt", with no defined result. Auto baud rate is a stub (USART-108-auto-baud). Optional trace warning: ABREN written 1→0 after ABRF while a reception is ongoing (BUSY=1). |
| 2.21.7 Noise error flag set while ONEBIT is set [ES0499 r12 §2.21.7 p.34] | N / N / N | None | **Reflected in USART-064-onebit-sampling (and USART-063-noise-flag)**. On every revision, NE is set when noise is detected on the start bit, even with ONEBIT=1. This makes USART-064-onebit-sampling ("shall never set NE") wrong for silicon. Trigger and effect are deterministic: the start-bit noise condition is already defined in USART-061-start-bit-reject, USART-063-noise-flag. |

## LPUART errata (ES0499 §2.22): outside this spec

LPUART1 has its own RM chapter and is out of scope for the [USART requirements](spec.md) (spec.md header). Carry these to the LPUART spec:

| Erratum | Rev. X/W/U | Note for the LPUART spec |
|---|---|---|
| 2.22.1 LPUART does not generate DMA requests after setting/clearing DMAT [ES0499 r12 §2.22.1 p.34] | A / A / A | Same mechanism and workaround as 2.21.2. Reflect it the same way. The HAL workaround covers LPUART too (same HAL file). |
| 2.22.2 Wakeup on character match fails, autonomous mode, FIFO disabled [ES0499 r12 §2.22.2 p.35] | A / A / A | Same as 2.21.3. |
| 2.22.3 Possible transmitter issue with low BRR[15:0] [ES0499 r12 §2.22.3 p.35] | P / P / P | The bit-length sequence is not reset between bytes when the kernel-clock/baud ratio is a non-integer in [3,4). This is jitter with an unpublished sequence. Likely excluded, with a trace warning for ratios in that range. |

## Other errata that touch USART (system, core, DMA)

| Erratum | Rev. X/W/U | Effect on model |
|---|---|---|
| 2.2.4 Peripheral triggers connected to RTC wakeup timer interrupt instead of rtc_wut_trg [ES0499 r12 §2.2.4 p.8] | A / A / A | **Reflected in USART-112-autocr-trigger (v1: stub)** and should go to the interconnect/RTC spec. U(S)ART1-5 triggers are named. So usart_trg11, listed as rtc_wut_trg in [RM0456 r7 Table 677 p.2761], is really the RTC wakeup-timer interrupt. A new trigger needs WUTF cleared first (workaround text). |
| 2.2.17 Bootloader interfaces (including USART) unavailable if TZEN set, STM32U585QII only [ES0499 r12 §2.2.17 p.13] | N / - / - | **Excluded.** It concerns the ST system bootloader in RSS (rev X, bootloader 9.2), not the USART block. The ROM bootloader is not part of the USART model, and v1 runs with TZEN=0. |
| 2.1.1 Access permission faults prioritized over unaligned device faults [ES0499 r12 §2.1.1 p.7] | N / N / N | Not USART-specific (core MPU fault priority). Out of scope here. It belongs to the core notes ([exception model](../../../sim-cortex-m/spec/ref/exception-model.md)). |
| GPDMA / LPDMA | n/a | ES0499 r12 lists no GPDMA or LPDMA limitation (Tables 3-4 pp.2-6). The DMA mentions in §2.2.26 p.16 and the FMC/OCTOSPI sections (pp.18-21) cover flash, PSRAM and memory-mapped access. None of them changes USART request behavior. |

Totals for the USART spec: 7 USART errata. **3 reflected** (2.21.2, 2.21.3, 2.21.7) and **4 excluded** (2.21.1,
2.21.4, 2.21.5, 2.21.6). Cross-cutting: 2.2.4 reflected (stub), 2.2.17 excluded. LPUART: 3, deferred to the LPUART
spec.

## Resolution of the `USART_DMAREQUESTS_SW_WA` hint (USART-087-tx-dma-request / USART-088-rx-dma-request)

- The hint matches erratum 2.21.2 (TX, DMAT) [ES0499 r12 §2.21.2 p.33]. ES0499 has **no RX/DMAR erratum**. The HAL
  treats DMAR the same way only by symmetry.
- What the HAL does with the define set (`stm32u585xx.h:22923`, STM32CubeU5 d88042d, `stm32u5xx_hal_uart.c`):
  - DMA TX complete no longer clears DMAT (lines 3749-3754).
  - DMA RX complete no longer clears DMAR (lines 3807-3812).
  - ICR.TCCF is written before the DMA channel starts, not after (lines 1460-1464 vs 1527-1531).
  - Polling/IT transmit and receive clear DMAT/DMAR before they start (lines 1122-1129, 1229-1236, 1324-1331,
    1403-1410).
  - This follows workaround bullets 1 and 3: never clear DMAT between DMA transfers, and clear it only when the
    next transfer is polling/IT.
- Gap that the HAL workaround leaves open: a DMA TX, then a polling/IT TX (which clears DMAT), then a DMA TX (which
  sets DMAT again) on the same UART stalls on silicon. Nothing re-arms DMA requests unless UE is toggled. This
  follows directly from the erratum text. If USART-116-dmat-clear-erratum is adopted, the simulator reproduces the stall.
- Conclusion:
  1. **USART-087-tx-dma-request stays as is for the level behavior.** Under the HAL workaround, DMAT (and DMAR) stay 1 after a
     transfer completes. The request then stays asserted while TXE=1 with no DMA channel serving it. The model must
     not drop it on its own. GPDMA must ignore requests on a disabled channel (cross-reference for the GPDMA spec).
     A request is level-sensitive and is honored as soon as a channel is enabled. That is why the HAL clears TC
     before starting the channel. Add a clause: "except as in USART-116-dmat-clear-erratum".
  2. **USART-088-rx-dma-request: no change.** There is no RX erratum. Add only a note that DMAR may stay 1 between transfers
     (HAL workaround).
  3. **New USART-116-dmat-clear-erratum** models the lock-out (wording below).
  4. Trigger details that ES0499 does not give are left open (OPEN-E1). The minimal reading is used:
     - Is a 1→0→1 DMAT sequence enough, or must a DMA transfer have happened before? Minimal reading: the sequence
       is enough.
     - Does it require TE=1? Minimal reading: no.
     - Does clearing TE re-arm the requests? Minimal reading: no, only UE=0 does (workaround bullet 2) or reset.
     - A HW capture on B-U585I-IOT02A should check all four points (specs/architecture/correctness.md: one-off
       captures).

## Proposed spec.md changes
The planner's proposals; they are applied in [spec.md](spec.md), [conflicts.md](conflicts.md), and [tests.md](tests.md).


1. **USART-087-tx-dma-request**: append ", except as in USART-116-dmat-clear-erratum". Add to Cite: `[ES0499 r12 §2.21.2 p.33]`.
2. **New USART-116-dmat-clear-erratum (v1: in)**: "If DMAT is cleared while UE=1 after having been 1 since UE was last set, the USART
   shall keep usart_tx_dma deasserted, even when DMAT is set again, until CR1.UE is cleared (or reset). The next
   UE=1 period starts with normal DMA requests." Cite: `[ES0499 r12 §2.21.2 p.33]`;
   `[RM0456 r7 §66.8.1 bit 0 note p.2809]` (DMA requests are reset by UE=0). Src: new (erratum). OPEN-E1 lists the
   trigger details. Recommend a trace warning when the lock-out engages.
3. **USART-088-rx-dma-request**: add a note: "DMAR may stay 1 between transfers (HAL with USART_DMAREQUESTS_SW_WA); ES0499 r12 has
   no RX counterpart of 2.21.2."
4. **USART-064-onebit-sampling**: replace with: "While ONEBIT=1, the receiver shall take one center sample per bit and shall not set
   NE for data, parity or stop bits. Start-bit noise (USART-063-noise-flag start-bit clause) shall still set NE with
   RXNE/RXFNE." Cite add: `[ES0499 r12 §2.21.7 p.34]`. Note that the RM [§66.8.4 bit 11 p.2819] says NE is not set;
   the erratum decides for silicon (all revisions, no workaround).
5. **USART-114-stop-mode-wakeup (stub)**: append: "CMF∧CMIE shall not wake the device from Stop mode in autonomous mode while
   FIFOEN=0." Cite add: `[ES0499 r12 §2.21.3 p.33]`.
6. **USART-112-autocr-trigger (stub)**: append: "usart_trg11 is driven by the RTC wakeup-timer interrupt, not rtc_wut_trg." Cite
   add: `[ES0499 r12 §2.2.4 p.8]`. Cross-reference to the RTC/interconnect spec.
7. **Errata section**: replace the "pending ES0499" paragraph with the table summary above (3 reflected, 4 excluded,
   cross-cutting 2.2.4 / 2.2.17, LPUART deferred).
8. **HAL flag-sequence table**, rows HAL_UART_Transmit_DMA and Receive_DMA: with the workaround, ICR.TCCF comes
   before the DMA start; DMAT/DMAR are not cleared at DMA end.
9. **conflicts.md**: add P19 (model silicon limitations?), P19a (modeled silicon revision) and OPEN-E1 (USART-116-dmat-clear-erratum
   trigger details; HW capture).
10. **tests.md**, new tests:
    - `usart_116_dmat_relock`: DMAT=1, then 0, then 1 while UE=1 and TXE=1. Expect the tx request to stay 0.
    - `usart_116_ue_rearm`: after that, UE 0→1 then DMAT=1. Expect the tx request to be 1.
    - `usart_064_onebit_start_noise`: ONEBIT=1 with the usart_063_start_noise stimulus. Expect NE=1 and RXNE=1.
    - The existing `usart_064_onebit` (data-bit glitch → NE=0) stays valid.
