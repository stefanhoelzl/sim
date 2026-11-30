# USART conflict list

The human list of the [USART requirements](spec.md): only what could not be decided from the sources.

## Phase B refresh status and open questions
Written at the Phase B refresh, 2026-10-20.
Status of the Phase 0 list below (human checkpoint 2026-10-16, [decisions.md](decisions.md)):
- CONFLICT-USART-01..04: decided (C1 RM value, C2 reset values, C3 reading (a), C4 reading (a)); applied in USART-008-isr-reset-uart,
  USART-018-ue-clear-isr-reset, USART-091-ddre-0-errors, USART-074-idle-detect. No conflict is UNRESOLVED.
- P1-P18: decided; applied as listed in the [resolution log](spec.md#resolution-log). P5 as revised on 2026-10-20 (stub tests plan only).
- T1-T8: decided by the global timing convention ([timing convention](../../stm32u585/ref/timing-convention.md), "rec." options); applied in
  [spec.md](spec.md#timing).
- E1 / P6 (RX stimulus): the frame-port part is provided by the signed-off uart.md (`start` with `Symbol`: parity and
  stop errors, breaks, other bit times; `end` with `Truncated`); sub-bit glitches are not (uart.md "Not included:
  Bits/edges"; pin.md "Pin view of bus interfaces" 4), so those tests stay deferred ([tests.md](tests.md#deferred), v2 pin view).
- E2 / P4 (TX "not driven"): v1 deviation (uart.md revision 2, human 2026-10-21); tests deferred (v2 pin view).
- P19 (model silicon limitations: reflect deterministic errata, exclude undefined effects) and P19a (silicon revision
  rev U), proposed in [errata.md](errata.md): decided by "Errata: faithful (rev U), per-erratum switches" ([decisions.md](decisions.md)).

Resolved (orchestrator, 2026-10-21; consequences of decided documents and sources, applied in spec.md/tests.md):
- OPEN-D1 resolved (orchestrator, 2026-10-21): v1 uses `Level` DMA request outputs ad hoc ([DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge),
  decided 2026-10-18) and GPDMA is in v1; only the v2 internal DMA interface is postponed. DMA requirements stay
  `v1: in` and their tests are runnable (usart_003 stays `[machine]`).
- OPEN-T9 resolved (orchestrator, 2026-10-21): RTOF at the start of the count + RTO·Tbit + 1 kc (convention item 4,
  inside the RM window p.2831). Recorded deviation: a gap of exactly RTO bit times with the next start edge in
  (RTO·Tbit, RTO·Tbit + 2·S] still sets RTOF, because uart.md delivers the start at the start-bit middle.
- OPEN-T11 resolved (orchestrator, 2026-10-21): STOP=01 reception is unreachable in v1 (uart.md has no 0.5 stop bit,
  pending U2); tests stay deferred. By analogy RXNE would be at t_r + (1+N)·Tbit + ½·Tbit (p.2774). Superseded by the
  human U1/U2 decision below (uart.md revision 2): usart_065_rxne_half_stop is runnable, bounded(T11).
- OPEN-T12 resolved (orchestrator, 2026-10-21): items 1 + 4 of the timing convention give exactly t_w + 1 kc + F·Tbit.
- OPEN-T13 resolved (orchestrator, 2026-10-21): item 3 + RM p.2768 (start bit validated by samples 8-10) and p.2830
  (BUSY reset at the end of the reception): set at t_r + 10/16·Tbit, cleared at the RXNE instant. Corrected 2026-10-21
  (implementation review): the start-bit detection takes 16 samples per bit also with OVER8=1 (RM p.2767 "the same when
  oversampling by 16 or by 8", Fig.813 p.2768); the former "10·S" gave 1.25·Tbit with OVER8=1.
- OPEN-T14 resolved (orchestrator, 2026-10-21): "no hidden latency" with `ClockTimer`s in whole kc: each sample
  boundary = ceil(exact rational instant), computed from the character start (no accumulation). usart_022 is exact.
- OPEN-U3 resolved (orchestrator, 2026-10-21): `Symbol.data` in line order with DATAINV applied (uart.md "data bits as
  sent"; `Format` has no bit order or inversion).
- OPEN-U5 resolved (orchestrator, 2026-10-21): uart.md rule 3 + `decode`: a mismatched format is received as
  `decode(sent, own format, None)`; the "receiver tolerance excluded" line is replaced.
- OPEN-U6 resolved (orchestrator, 2026-10-21): RTSE=0 → `line_rts` = true (uart.md rule 5) (stub).
- OPEN-U8 resolved (orchestrator, 2026-10-21): UNCLEAR by source priority (p.2765 vs the TE notes p.2809 and
  §66.8.2): the current character completes and no `Abort` is emitted, consistent with USART-041-te-toggle-idle-frame.
- OPEN-U10 resolved (orchestrator, 2026-10-21): the negative requirement is met by construction on the line interface;
  the test part stays deferred.
- OPEN-C2 resolved (orchestrator, 2026-10-21): the reconciler recommendation is accepted (decisions.md "All reconciler
  recommendations accepted"): flags return to their reset values, CTS keeps mirroring the input (p.2831) (stub).
- OPEN-C3 resolved (orchestrator, 2026-10-21): FIFO mode as FIFO off (p.2819 "the erroneous data is not transferred"):
  the character is not stored in the RXFIFO.
- OPEN-P14 resolved (orchestrator, 2026-10-21): with FIFO off TXFE = TXE (consistent with USART-056-txfe-flag).
- OPEN-B1 resolved (orchestrator, 2026-10-21): all five instances stay `in`; the model is instance-parametrized and
  the model tests run per instance with harness clocks; the machine wires USART1 only until the RCC adds the other lines,
  so the `[machine]` test parts for USART2..UART5 are deferred.
- Reviewer fixup (2026-10-21): USART-118-sub-word-access read warnings follow the human decision of 2026-10-20 "after_read hooks get
  the access size" (A-hook-read-size; precedent rcc_005_byte_read_warns); the warning part is no longer open.

Hardware capture (for specs/hardware/capture-queue.md; the orchestrator adds them):
- USART-041-te-toggle-idle-frame, USART-123-line-drive-cut (former OPEN-U8): TE cleared mid-character: does the character complete?
- USART-091-ddre-0-errors (former OPEN-C3): DMA RX with DDRE=0 and an injected parity error, FIFO off and on.
- USART-116-dmat-clear-erratum (OPEN-E1): erratum 2.21.2 trigger details.
- USART-008-isr-reset-uart (C1): UART4->ISR after reset.

Resolved (human, 2026-10-21; applied in spec.md/tests.md):
- OPEN-T0 resolved (human, 2026-10-21): timing convention item 1 split (commit ecddfda): 1a effects of the access
  itself (ICR/W1C clears, TDR write → TXE/TC clear, RDR read → pop/RXNE, RQR flag effects, TEACK/REACK) act in the
  access instant; 1b logic behavior at the next kernel cycle. The 18 former `[OPEN-T0]` tests follow item 1a.
- OPEN-P8 resolved (human, 2026-10-21): machine-description.md "Access path": the USART is behind
  the AHB-to-APB bridge; 8/16-bit accesses become 32-bit accesses with the data duplicated into all lanes (RM0456 r7
  §2.1.12 p.133), applied by the APB segment's `ApbBridge`, plus the P8 warning (USART-118-sub-word-access, usart_118).
- OPEN-U1, OPEN-U2 resolved (human, 2026-10-21): uart.md revision 2 (commit 4fc173c) adds `Format.data_bits` 6 and
  `StopBits::Half`; usart_030_parity_7bit, usart_028_stop_half and the STOP=01 part of usart_077 are runnable.
  RXNE with 0.5 stop bits (former T11): the RM gives no instant; usart_065_rxne_half_stop asserts the bounds (after the
  last data bit's center samples, at the latest the end of the character per `Symbol::duration`); the analogy with
  p.2774 (end of the 0.5 stop bit) coincides with the upper bound.
- OPEN-U4, OPEN-U7, OPEN-U9 resolved (human: deviation, 2026-10-21): uart.md revision 2 v1 deviations. TXINV/RXINV/SWAP:
  symbols unchanged + trace warning; TE=0: the line stays idle instead of releasing the pin; `Symbol` carries no noise,
  so NE is unreachable in v1. Recorded in spec.md (header and USART-034-tx-inversion..USART-038-tx-pin-released, USART-063-noise-flag); affected tests deferred with the
  reason "v2 pin view"; the deviation behavior has its own tests (usart_034/035/036_v1_deviation, usart_038_v1_idle).
- OPEN-B2 resolved (human, 2026-10-21, commit 7e457f2): the uart.md types are implemented now, types only, in the crate
  `sim-iface` (item A-iface-types).

Still open: none for the human. OPEN-E1 (USART-116-dmat-clear-erratum trigger details of erratum 2.21.2, minimal reading applied: a
1→0→1 DMAT sequence is enough; TE not required; clearing TE does not re-arm, only UE=0 or reset) waits for the hardware
capture listed above.

## Phase 0 list
Decided 2026-10-16; kept for history.


Conflicts decided with evidence are logged in the [resolution log](spec.md#resolution-log) (R1-R8). This file holds what is left:
4 unresolved conflicts, 18 policy decisions, 8 timing questions and 2 escalations. Each item has a recommendation.

## Unresolved conflicts

CONFLICT-USART-01  USART-008-isr-reset-uart (UART4/5 ISR reset value)
A: 0x0080_00C0 [RM0456 r7 §66.8.10 p.2828 "XX = 08 if FIFO supported and smartcard mode not supported"; Table 674
p.2758]   B: left open between the RM value and the SVD value 0x0280_00C0 [SVD UART4/5 derivedFrom USART1].
Evidence: the RM is explicit and per-instance. The SVD makes no UART4-specific claim (it is a generic derivedFrom).
The rule "SVD wins on layout" and "RM wins on behavior" point different ways for a reset value. The difference is
only TCBGT (bit 25), a smartcard-only flag.
Resolution: UNRESOLVED. Recommendation: 0x0080_00C0 (RM). A hardware read of UART4->ISR after reset would settle it.

CONFLICT-USART-02  USART-018-ue-clear-isr-reset (TXE/TXFNF, TC, TXFE, TCBGT and CTS after UE is cleared)
A: open; flags with reset value 0 are cleared, the others are unknown [§66.8.1 p.2809]   B: all ISR flags return to
their reset values (TXE=TC=TXFE=TCBGT=1) [§66.8.1 p.2809].
Evidence: the RM says only "all the USART_ISR status flags are reset". That can mean "to reset value" or "cleared".
HAL re-init polls TXE right after UE=1/TE=1; both readings work if TXE follows "TDR empty" as a level. CTS mirrors a
pin.
Resolution: UNRESOLVED. Recommendation: reset value (B). TXE/TXFNF/TXFE describe empty buffers, which is true after
the discard. CTS keeps mirroring the pin.

CONFLICT-USART-03  USART-091-ddre-0-errors (DDRE=0 with DMAR=1 outside smartcard)
A: open — does it apply only in smartcard mode? [§66.8.4 bit 13 p.2819 "(used for smartcard mode)"]   B: it applies
whenever DMAR=1: the error flag is set, RXNE is kept 0 and the character is dropped [same cite].
Evidence: the bit text has no mode condition, only the parenthetical. HAL/LL do not decide it (DDRE is only set or
cleared). It matters for HAL_UART_Receive_DMA with parity/framing errors (HAL default DDRE=0).
Resolution: UNRESOLVED. Recommendation: B (the literal reading), checked by a hardware capture (DMA RX with an injected
parity error).

CONFLICT-USART-04  USART-074-idle-detect (IDLE after RE is enabled on an idle line, no character received)
A (OPEN-08) / B (OPEN-13): (a) IDLE is set one idle frame after enabling [§66.5.11 note p.2780: "If the USART is
activated while the line is idle, the idle state is detected after the duration of one IDLE frame"]; (b) IDLE needs a
received character first [§66.8.10 bit 4 note p.2833].
Evidence: the p.2780 note sits in the mute-mode section. HAL ReceiveToIdle clears IDLE before enabling IDLEIE, which
suggests IDLE can already be set.
Resolution: UNRESOLVED. Recommendation: (a).

## Policy decisions needed
Behavior the RM leaves undefined.


P1 Writes to UE-protected fields while UE=1 (USART-012-ue-protected-fields). The RM says "can only be written when UE=0". Options: ignore the
   field write, or store it. Recommendation: keep the old field value (ignore the write for those fields only) and emit
   a trace warning. No firmware in the corpus does this (HAL, Embassy and Zephyr clear UE first).
P2 Reserved register bits (all instances), including bits that stm32-data/Embassy may write (CR3.WUS/WUFIE, ICR.WUF).
   Recommendation: read 0 and ignore writes (writable mask from the SVD).
P3 UART4/5 smartcard/sync/SPI-slave bits (CLKEN, CPOL, CPHA, LBCL, SLVEN, DIS_NSS, SCEN, NACK, SCARCNT, TCBGTIE, EOBIE,
   GT; also TXFRQ in non-FIFO use). The RM says they are reserved; the SVD shows them as read/write. Recommendation:
   treat them like P2 (read 0, writes ignored), because the RM marks them reserved for these instances. Alternative:
   plain storage without effect, following the SVD.
P4 TX pin "not driven" with v1 bool pins (USART-038-tx-pin-released, USART-036-pin-swap, USART-103-half-duplex). Recommendation: a pin owner/drive-enable flag in the
   pin model. While the USART is not driving, the GPIO output value applies. This is an architecture question
   (escalation E2).
P5 Test tagging for stub features. 26 tests are [stub] (USART-092-rts-flow-control..USART-115-ne-fe-modes and the stub sources of 014/086). The
   anti-gaming rules forbid #[ignore]. Recommendation: a per-requirement status in the coverage manifest
   (`v1: stub`). The gate reports those tests as "expected-fail (stub)" outside the ratchet, and fails if one of them
   starts passing without a promotion. The same mechanism covers [UNRESOLVED] tests until the human decides.
P6 model-test RX stimulus granularity (USART-024-rx-oversampling, USART-061-start-bit-reject..USART-064-onebit-sampling): sub-bit glitches need a waveform-level RX input with kc-exact edge
   times. Recommendation: the harness drives pin edges at kc resolution, with `rx_frame` as a helper on top.
   Architecture question (escalation E1).
P7 Read value of the write-only RQR and ICR. Recommendation: 0. HAL/LL do read-modify-write on RQR, so 0 avoids
   re-triggering requests.
P8 Byte/halfword accesses (the RM requires word access, p.2806). Recommendation: act on the addressed byte lanes, with a
   trace warning; HAL uses 32-bit accesses.
P9 OVER8=1 with BRR[3]=1, or USARTDIV<16. Recommendation: ignore BRR[3] and use the formula as given, with a trace
   warning. HAL never writes these values.
P10 CR1.M=11 (not defined). Recommendation: behave as 8-bit (M=00), with a trace warning.
P11 TDR written while TE=0 (the RM says TE must be set first, p.2765). Recommendation: the data stays in TDR (TXE=0) and
   is sent after TE is set and the idle frame.
P12 TDR written while TXE=0 (FIFO off) or TXFNF=0 (FIFO full) (p.2841 "must be written only when TXE/TXFNF=1"; neither
   planner raised this). Recommendation: FIFO off: overwrite the TDR buffer; FIFO full: drop the write. Trace warning
   in both cases.
P13 TXFE after ICR.TXFECF while the TXFIFO stays empty (event vs level). This matters because Embassy writes the ISR
   value into ICR. Recommendation: event semantics; TXFE stays 0 until the FIFO becomes empty again.
P14 ISR bit 23 (TXFE) while FIFOEN=0. The RM marks it reserved, but the reset value has it set with FIFOEN=0.
   Recommendation: it reads 1 while TDR and the shift-in path are empty, mirroring the TXFIFO-empty state; capture
   later.
P15 AUTOCR.TECLREN (bit 31, SVD-only, reset 1, undocumented in RM r7). Recommendation: plain read/write storage, no
   behavior, a trace warning when cleared.
P16 Character-match width for M=10 / M=01 (USART-080-character-match). Recommendation: compare the received data bits [7:0] (for 7-bit
   frames ADD[7] must be 0 to match).
P17 v1 scope (Resolution R8): RTO and CMF are "in"; RTS/CTS/DE are "stub" (scope-v1: USART not connected). Confirm.
P18 Unused RDR high bits (for example RDR[8] for M=00). Recommendation: read 0 (HAL masks in software anyway).

## Timing questions
The exact instant is not given by the RM; tests are bounded until decided.

Recommendation for all of them: one convention, "no hidden latency", tightened by a hardware capture if available.
- T1 Start of the idle frame after TE=1 and of the start bit after a TDR write into a free shift register: next kc
  after the write (rec.), or next edge of a free-running baud grid.
- T2 TEACK/REACK latency after the CR1 write: same cycle (rec.).
- T3 SBKF clear instant within the 2 break stop bits: at the start of the first stop bit (rec.).
- T4 RXNE instant with 1 stop bit: after the stop-bit center samples (sample 10, that is t_r + 9·Tbit + 10·S) (rec.), or
  at the end of the stop bit.
- T5 IDLE instant: F·Tbit of high line counted from the end of the last stop bit (rec.).
- T6 FIFO mode: PE/FE/NE visible when the character becomes the head of the RXFIFO (rec.), or when it enters the FIFO.
- T7 Interrupt line latency after a flag/enable change: same cycle (rec.).
- T8 RTS change point relative to the stop bit of the character that fills RDR/RXFIFO: at the RXNE instant (rec.).

## Escalations
Architecture questions, not decided here.

- E1 RX stimulus seam for model tests (see P6).
- E2 Pin ownership / "not driven" for bool pins (see P4).
