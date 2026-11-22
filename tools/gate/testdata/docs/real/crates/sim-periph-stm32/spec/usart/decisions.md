# USART human decisions (Phase 0 checkpoint, 2026-10-16)

All reconciler recommendations accepted. To be applied to spec.md/tests.md when the USART item enters Phase B
(together with the 10 edits proposed in errata.md and the global timing convention).

## Conflicts
- C1 UART4/5 ISR reset value: RM value 0x0080_00C0 (not SVD).
- C2 TXE/TC/TXFE/TCBGT/CTS after UE=0: back to reset values.
- C3 DMA RX with DDRE=0 outside smartcard: drop the bad character.
- C4 IDLE after RE on idle line: set after one idle frame.

## Policies
- P1 writes to UE-protected fields while UE=1: ignored, trace warning.
- P2 reserved bits: read 0, writes ignored (SVD masks). P3 UART4/5 smartcard/sync bits: as reserved.
- P5 stub tests (revised 2026-10-20, human): `[stub]` tests stay in the test plan only; they are written as code
  when their requirement is promoted to `v1: in` (a normal item: tests from the plan, then implementation).
  Superseded: expected-fail tagging outside the ratchet.
- P7 RQR/ICR read 0. P8 byte/halfword accesses act per byte lane, warning.
- P9 OVER8=1 with BRR[3]=1 / USARTDIV<16: formula as given, warning. P10 M=11: 8-bit, warning.
- P11 TDR written while TE=0: held, sent after TE (and idle frame). P12 TDR written while full: FIFO off
  overwrite; FIFO full drop.
- P13 TXFE after TXFECF while empty: event, stays 0 until FIFO empties again. P14 TXFE with FIFOEN=0: reads 1
  while empty.
- P15 AUTOCR.TECLREN: plain storage. P16 character match on bits [7:0]. P18 unused RDR bits read 0.
- P17 v1 scope: receiver timeout + character match in; RTS/CTS/DE stubs.
- Errata: faithful (rev U), per-erratum switches (specs/architecture/peripheral-model.md).

## Pin-API dependent (architecture)
- P6 v1 RX stimulus = frame port (characters with exact start time + optional injected noise/framing/parity
  errors); sub-bit glitch tests tagged deferred until Pin API.
- P4 "TX not driven" (TE=0) tests deferred until Pin API.

## Kernel clock change mid-character (human decision 2026-10-26, A-clock-runtime-check G1 (b); item A-usart-clock-change)
Decision: a character in flight (TX or RX) when the USART kernel clock changes or stops ends as a corrupted symbol
(the partner sees a framing error); the USART continues on the new clock from the next character; a stopped clock
leaves the character incomplete and it is ended as corrupted when the clock resumes, or at reset. Requirements:
USART-127-clock-change-tx-char..USART-143-partner-truncated (spec.md "Kernel clock change or stop mid-character"); tests: tests.md "Kernel clock change".
Why the model must decide: the RM gives no behavior for it. RM0456 r7 §66.5.3 p.2762 names usart_ker_ck as the
clock source and nothing in the chapter's cited text (the two independent extractions extraction-a/, extraction-b/,
and the reconciled spec) describes a change or stop of that clock during a frame; ES0499 r12 lists no erratum on it
(errata.md: the 7 USART errata). Not verified by this planner: a fresh page-by-page read of the RM chapter and the
datasheet DS13086 (the PDF page renderer, pdftoppm, is not available in the environment). The reconciler/human
should confirm "silent" against the PDF before the spec is accepted.
The defect specified away: the model fixes `bit_time` at the character start while its timers rescale
(tx.rs `start_char`, rx.rs `rx_begin`), so after a speed-up the next `Start` falls inside the old character and
the net drops it (uart.md rule 7), and after a slow-down the receiver stays busy past the partner's next start.
Existing requirements: none is contradicted. USART-123-line-drive-cut lists UE cleared and reset as the causes of an `Abort`
(and "no Abort when nothing is in flight"); USART-127-clock-change-tx-char, USART-128-clock-change-tx-break, USART-134-clock-stop-tx add three causes. USART-126-kc-time-base ("no progress while
off") is kept: the `Abort` at a stop is the line cut, not progress.
Decided by the human 2026-10-29 ("yes" to all): O1, O2, O3 as proposed below; O4, O5 stay scope notes. Decision text for O2: a corrupted character is wrong data; a framing error only if the line is Low at the cut (no uart.md change).
- O1 (decided, human 2026-10-29) Abort instant on a stop. The decision says the character is "ended as corrupted when the clock resumes or at
  reset". The spec cuts the LINE at the stop instant (USART-134-clock-stop-tx: an `Abort` in t_o, so the partner never sees a good
  character after a long stop) and ends the USART's own frame (TC, receiver flags, next `Start`) at the resume
  (USART-135-cut-frame-incomplete, USART-136-clock-resume-tx, USART-141-clock-off-rx) or at reset (USART-137-reset-while-cut: no second `Abort`). Literal alternative: `Abort` at the resume or
  reset instant; then a stop longer than the frame leaves the partner with a complete good character (an `Abort`
  after the end truncates nothing, uart.md rule 6). Tests usart_134/135/136/137 pin the spec's reading.
- O2 (decided, human 2026-10-29) Partner sees a framing error. uart.md can only express a corrupted TX character as `Abort`; the partner's
  `decode` gives a framing error only when `line` samples Low (rule 6), but a High (idle, no routed pin) line gives
  the sampled bits followed by 1s and no framing error. A guaranteed framing error needs an interface addition
  (e.g. a broken-stop `end`); that is an interface change (human sign-off), not made here. USART-143-partner-truncated pins the Low case.
- O3 (decided, human 2026-10-29) Back-to-back start in the change instant (USART-130-back-to-back-clock). Strict reading of "a signal at t takes effect at the end of
  the instant": the `Start` in t_c runs on the old clock and is cut (withdrawn), costing one queued character.
  Alternative: start it at the first new-kc cycle (no data loss, but then a `Start` and a withdrawn one must be
  distinguished inside one instant). Test usart_130 pins the strict reading.
- O4 (scope note) Not specified (no test): an idle frame in progress at a change (nothing is on the line; timers rescale as today);
  FIFOEN=1 variants (USART-132-cut-frame-data-waits, USART-136-clock-resume-tx hold for "data waits" generally, tested with FIFOEN=0); a change between a
  symbol's physical start edge and its `line_start` delivery (the receiver has not seen it); RX data value and PE of a
  corrupted character; PRESC changes (UE-protected).
- O5 (scope note) Receiver reset while stopped (the RX counterpart of USART-137-reset-while-cut) is not a new requirement: USART-117-reset-input already drops
  the reception, and the L3 test could not fail on today's model.
- O2/O4 (decided, human 2026-10-29) A corrupted RX character always sets FE (USART-138-clock-change-rx as written); the RX data value and PE of the corrupted character stay unspecified (O4).
- USART-131-cut-frame-no-data (corrected, human 2026-10-29) TC rises after a cut data frame, not after a cut break: RM0456 r7 §66.8.10 bit 6 sets TC only for a frame containing data (USART-047-tc-set, USART-048-tc-held-back); the earlier wording via USART-128-clock-change-tx-break contradicted its own source.
- O4 (scope note, 2026-10-29) After a corrupted reception the idle and receiver-timeout counts start at the cut (t_c) or resume (t_u) tick, as implemented (rx_clock_changed); not pinned by a test.

## Requirement promotion log (migrated from the spec headings)
- USART-008-isr-reset-uart: decided (C1, 2026-10-16)
- USART-018-ue-clear-isr-reset: decided (C2, 2026-10-16)
- USART-074-idle-detect: decided (C4, 2026-10-16)
- USART-091-ddre-0-errors: decided (C3, 2026-10-16)
