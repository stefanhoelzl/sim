# USART human decisions

The human's decisions on the [USART requirements](spec.md), taken at the Phase 0 checkpoint (2026-10-16) unless an
entry names another date. All reconciler recommendations accepted. Applied to [spec.md](spec.md) and
[tests.md](tests.md), together with the edits proposed in [errata.md](errata.md) and the global timing convention.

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
- P7 RQR/ICR read 0. P8 byte/halfword accesses: the APB bridge widens each to a 32-bit access, the data in every
  lane, without a warning (USART-118-sub-word-access; revised 2026-10-21 and
  [2026-11-16](#a-sub-word-access-without-a-warning-2026-11-16)).
- P9 OVER8=1 with BRR[3]=1 / USARTDIV<16: formula as given, warning. P10 M=11: 8-bit, warning.
- P11 TDR written while TE=0: held, sent after TE (and idle frame). P12 TDR written while full: FIFO off
  overwrite; FIFO full drop.
- P13 TXFE after TXFECF while empty: event, stays 0 until FIFO empties again. P14 TXFE with FIFOEN=0: reads 1
  while empty.
- P15 AUTOCR.TECLREN: plain storage. P16 character match on bits [7:0]. P18 unused RDR bits read 0.
- P17 v1 scope: receiver timeout + character match in; RTS/CTS/DE stubs.
- Errata: faithful (rev U), per-erratum switches ([silicon errata](../../../../specs/architecture/peripheral-model.md#silicon-errata)).

## Pin-API dependent (architecture)
- P6 v1 RX stimulus = frame port (characters with exact start time + optional injected noise/framing/parity
  errors); sub-bit glitch tests tagged deferred until Pin API.
- P4 "TX not driven" (TE=0) tests deferred until Pin API.

## Kernel clock change mid-character
Human decision 2026-10-26, A-clock-runtime-check G1 (b); item A-usart-clock-change.

Decision: a character in flight (TX or RX) when the USART kernel clock changes or stops ends as a corrupted symbol
(the partner sees a framing error); the USART continues on the new clock from the next character; a stopped clock
leaves the character incomplete and it is ended as corrupted when the clock resumes, or at reset. Requirements:
USART-127-clock-change-tx-char..USART-143-partner-truncated ([spec.md](spec.md#kernel-clock-change-or-stop-mid-character)); tests: [tests.md](tests.md#kernel-clock-change).
Why the model must decide: the RM gives no behavior for it. RM0456 r7 §66.5.3 p.2762 names usart_ker_ck as the
clock source and nothing in the chapter's cited text (the two independent extractions extraction-a/, extraction-b/,
and the reconciled spec) describes a change or stop of that clock during a frame; ES0499 r12 lists no erratum on it
([errata.md](errata.md): the 7 USART errata). Not verified by this planner: a fresh page-by-page read of the RM chapter and the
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
  (for example a broken-stop `end`); that is an interface change (human sign-off), not made here. USART-143-partner-truncated pins the Low case.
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

## Later behavior questions
Decided by a fresh reconciler against the sources; each entry gives the old text, the new text, and the source.

- USART-138-clock-change-rx, a kernel-clock change inside a symbol's first half bit (between its start edge t_r and
  its `line_start` delivery at the start-bit middle). The spec left it open (O4: "the receiver has not seen it"), and
  the model counted the start from the change, because the count at t_r came from the clock form after the change.
  Sources: RM0456 r7 §66.5.7 p.2768 (Fig. 813: the receiver detects the start bit from the falling edge and samples
  it on the 3rd, 5th, 7th and the 8th, 9th, 10th sampling clocks, so the reception runs from the start edge); the
  human decision of [Kernel clock change mid-character](#kernel-clock-change-mid-character) (a character in flight
  at a change ends as a corrupted symbol). RM0456 says nothing of a clock change inside the start bit: HW-CHECK,
  [hardware-capture queue](../../../../ops/hw-capture-queue.md). Decision: the symbol is in flight from its start
  edge, and a change at t_r <= t_c before the delivery corrupts it; the receiver learns of it at the delivery, so it
  ends there (FE, RXNE/RXFNE, BUSY never set). This replaces the clause of O4 on such a change.
  Old text (spec.md "Kernel clock change or stop mid-character"): "a received symbol is in flight from its
  `line_start` delivery (USART-124-line-start-receive)"; USART-138 had no sentence on such a change.
  New text: "a received symbol is in flight from its start edge t_r (USART-124-line-start-receive: its `line_start`
  delivery comes ½ bit later)"; USART-138 adds "If `kernel_clock` changes in t_c at or after a symbol's start edge
  t_r and before its `line_start` delivery (t_r <= t_c < t_r + ½ bit, USART-124-line-start-receive), then the USART
  shall end that reception in the delivery instant in the same way, without setting BUSY." Test:
  `usart_138_rx_change_in_start_bit`.
- USART-141-clock-off-rx, a kernel-clock stop or resume (or a first start) inside a symbol's first half bit. The
  clause of USART-138-clock-change-rx above covers a `change` only (spec.md "Kernel clock change or stop
  mid-character", Terms: one frequency to another without an off phase); a stop or a resume had no rule, and the model
  treated both like a change. Sources: RM0456 r7 §66.5.7 Fig. 813 and its note p.2768 (the receiver detects a start bit
  from the sampled sequence 1 1 1 0, a falling edge after idle samples, and an incomplete sequence returns it to idle
  with no flag set); §66.5.3 p.2762 (usart_ker_ck is the USART clock source, so nothing is sampled without it); the
  human decision of [Kernel clock change mid-character](#kernel-clock-change-mid-character) (a character in flight
  at a stop stays incomplete and ends as corrupted when the clock resumes). RM0456 says nothing of a stop or a resume
  inside the start bit: HW-CHECK, item 34 of the [hardware-capture queue](../../../../ops/hw-capture-queue.md).
  Decision: the clock's state at the start edge t_r decides (a delivery in t_r takes effect at the end of t_r). Clock
  off at t_r (a first start or a resume at t_u >= t_r): the receiver sampled no falling edge, so the symbol is not
  received and sets no flag, as a symbol delivered while the clock is off. Clock on at t_r and stopped before the
  delivery: the symbol is in flight and USART-141 applies, BUSY unset because the start bit was not validated
  (USART-076-busy-flag, validation at t_r + 10/16 Tbit), and it ends as corrupted at the resume, or in the delivery
  instant if the clock resumed before it. A clock running from before t_r through the delivery with only a frequency
  change in between is USART-138's clause, unchanged.
  Old text (USART-141): "While `kernel_clock` is off with a symbol in flight on the receiver, the reception shall stay
  unfinished (RXNE, FE unset, BUSY=1; USART-126-kc-time-base). When the clock resumes in t_u, the USART shall end the
  reception in t_u as USART-138-clock-change-rx does." Terms: "a received symbol is in flight from its start edge t_r
  (...)".
  New text (USART-141): "... the reception shall stay unfinished (RXNE, FE unset, BUSY as at the stop: set only for a
  start bit validated before it, USART-076-busy-flag; USART-126-kc-time-base). When the clock resumes in t_u, the USART
  shall end the reception in t_u as USART-138-clock-change-rx does; a symbol whose clock stopped and resumed before its
  `line_start` delivery ends in the delivery instant. If `kernel_clock` is off at a symbol's start edge t_r (the clock
  starts for the first time or resumes in t_u >= t_r, before the delivery), then the USART shall not receive that
  symbol: it sets no RXNE, FE, or BUSY for it, as for a symbol delivered while the clock is off. A stop or resume in
  t_r itself takes effect at the end of t_r: a stop in t_r leaves the symbol in flight, and a resume in t_r leaves it
  unseen." Terms: "... in flight from its start edge t_r (...), if `kernel_clock` runs at t_r (USART-141-clock-off-rx)".
  Not specified: whether the idle and receiver-timeout counts see the unseen symbol. Tests:
  `usart_141_rx_stop_in_start_bit`, `usart_141_rx_resume_in_start_bit`.
- USART-141-clock-off-rx, more than one stop and resume inside one first half bit. The rule "the clock's state at
  t_r decides" has no exact implementation within the coding guidelines: the receiver learns of a symbol only at
  its start-bit middle (USART-124-line-start-receive), the half bit has no upper bound, so any number of stops and
  resumes can lie between t_r and the delivery, and their whole history would need an allocation in the clock
  delivery, a named no-allocation hot path (specs/architecture/coding-guidelines.md "Runtime hygiene"). The model
  keeps the last stop and the last resume; with both in t_r up to the delivery it took their order as the
  answer, so a clock off at t_r that resumed, stopped and resumed again (three toggles) was received, and one on at
  t_r that stopped, resumed and stopped again was dropped. Sources: RM0456 r7 §66.5.7 Fig. 813 and note p.2768 and
  §66.5.3 p.2762 say nothing of a clock that stops and resumes inside a start bit (HW-CHECK, item 34 of the
  [hardware-capture queue](../../../../ops/hw-capture-queue.md)). Options: an unbounded history (needs a guideline
  exception); a fixed-depth history (moves the limit to a higher count, at the cost of more state); the limit stated
  on the two stamps. Decision: the limit stated on the
  two stamps, with a model warning wherever it can apply. With both the last stop and the last resume in t_r up to
  the delivery, the USART takes them as the only ones since t_r: the earlier of the two decides (a stop: the clock
  ran at t_r; a resume: it was off). This is exact for up to two stops and resumes in that window, and it is the
  model's behavior; the warning makes the case visible. The intent of USART-141 stays: the state at t_r decides
  wherever the two stamps determine it.
  Old text (USART-141): "... A stop or resume in t_r itself takes effect at the end of t_r: a stop in t_r leaves the
  symbol in flight, and a resume in t_r leaves it unseen."
  New text (USART-141): the same, then "Limit: the USART judges the clock's state at t_r from its last stop and its
  last resume only. If `kernel_clock` both stops and resumes in t_r up to the delivery instant, then the USART shall
  take that last stop and that last resume as the only ones since t_r: the clock ran at t_r if the last stop is the
  earlier of the two, and was off if the last resume is; with three or more stops and resumes in that window, this
  can differ from the clock's real state at t_r. In that case the USART shall report a model warning at the
  delivery." Cite adds the silence of RM0456 and the runtime-hygiene rule. Test:
  `usart_141_rx_toggles_in_start_bit`.
- USART-141-clock-off-rx, the scope of the limit's model warning (text only, no change of behavior). Its last
  sentence, "In that case the USART shall report a model warning at the delivery.", followed the clause on three or
  more stops and resumes, so it read as a warning for three or more only. The decision above gives "a model warning
  wherever it can apply", and the two stamps cannot tell one stop and one resume in t_r up to the delivery from three
  or more, so the warning applies whenever both lie in that window; the model (src/usart/rx.rs
  `kernel_ran_at_start_edge`) and `usart_141_rx_toggles_in_start_bit` already behave so.
  Old text (USART-141): "... this can differ from the clock's real state at t_r. In that case the USART shall report a
  model warning at the delivery."
  New text (USART-141): "... this can differ from the clock's real state at t_r. If `kernel_clock` both stops and
  resumes in t_r up to the delivery instant, then the USART shall report a model warning at the delivery, also for
  exactly one stop and one resume there, because the two stamps cannot tell them from three or more." Source: the
  decision above.
- Input sampling of the reactive model (2026-11-13; spec.md "Ports", [input sampling](../README.md#input-sampling)). `reset` is
  framework-sampled on the root clock with `k = 1`: the reset instant of USART-117-reset-input and
  USART-137-reset-while-cut is 1 ps after the line asserts. Source: the reset path has no clock [RM0456 r7 §11.3.2
  Fig. 37 p.484]; an asynchronous path is sampled on the root clock with `k = 1`
  (`specs/planned/reactive-state/promises.md`, "Inputs and streams"). No requirement text changes ("when the reset
  input is asserted" names the reset instant). Tests it moves: `usart_117_reset_input` and `usart_123_abort_reset`,
  the `Abort` 1 ps later. The received symbols are a stream sampled on the root clock with `k = 1`: the delivery
  wakes the receiver, and USART-124-line-start-receive takes each symbol at its emission instant, the delivery minus
  1 ps, the start-bit middle the partner hands it at (uart.md rule 2), because the receiver's own start-bit detection
  already is the synchronizer [RM0456 r7 §66.5.7 Fig. 813 p.2768]; timing from the delivery would move every
  reception. No reception instant changes. The acknowledge halves of the `Requester`s `tx_dma` and `rx_dma` are
  polled and noted (`DV3-ack-noted`, until phase 5); a level requester leaves `ack` unconnected
  (`specs/architecture/external-interfaces.md`, "DMA request acknowledge"), so nothing changes.
- `kernel_clock` sampled (spec.md "Ports" and "Input sampling", "Kernel clock change or stop mid-character";
  USART-127-clock-change-tx-char..USART-143-partner-truncated). The human's decision on the reactive model: a clock
  input whose change of form a model acts on is a `Sampled<Clock>`, root-sampled with `k = 1`, with no exception for
  polled inputs; it reacts on a change of form only, and bit timing reads the sampled anchored clock. RM0456 r7
  §66.5.3 p.2762 names usart_ker_ck as the clock source and says nothing of a change during a frame, so the instant
  of the USART's reaction is a model decision. Decision: the USART takes a change of t_c at t_c + 1 ps; the effects
  the requirements place in t_c happen in that reaction; an instant counted in new kc from t_c doesn't move.
  Old text (section preamble): "The USART reacts in t_c (end of instant); all effects below are visible from t_c +
  1 ps." New text: "The USART takes the change at t_c + 1 ps, in its reaction to the root-sampled `kernel_clock`
  ([Input sampling](spec.md#input-sampling)): the `Abort` and each other effect that the requirements below place in
  t_c (the end of a cut frame or reception, TC, RXNE, FE, BUSY) happen in that reaction, at t_c + 1 ps. A guest access
  at t_c + 1 ps comes before the reaction; an L3 test reads after its run through t_c + 1 ps, which ends that instant.
  Whether a character is in flight is judged in the reaction; for a change on a kc edge, as in the tests, that is the
  same as at t_c. An instant counted in new kc from t_c (...) doesn't move." The `kernel_clock` row of "Input
  sampling", old: "polled (clock); the record of a stop, a start or a frequency change reacts to the model's own view
  of it, in the change's instant | ... | none"; new: framework-sampled, root clock, `k = 1`, later by 1 ps. The crate's
  rule ([input sampling](../README.md#input-sampling)) changes the same way. Tests it moves, by 1 ps each: the `Abort`
  of `usart_127_*`, `usart_128_*`, `usart_129_*` (control), `usart_130_*`, `usart_132_*` to `usart_137_*`, the TX
  control of `usart_142_*`, and `usart_143_*` (its bits sent stay 3: the fourth middle lies at t_S + 560 u); the reads
  after a received item's reaction in `usart_141_rx_toggles_in_start_bit` (t_r + 80 u + 1 ps to + 2 ps, the warnings
  read after the run through the reaction).
- USART-130-back-to-back-clock, the `Abort` of a character started in the change instant. With the reaction at
  t_c + 1 ps (the entry above), the `Start` emitted in t_c and the `Abort` at t_c + 1 ps fall in different instants,
  so the net's same-instant withdrawal no longer applies. Emitting both in t_c would need a reaction in t_c, which the
  sampled `kernel_clock` rules out: the USART learns of the change only at its delivery. The intent of O3 stays: the
  `Start` of t_c runs on the old clock, is in flight at the change, and is cut, costing one queued character.
  Sources: RM0456 r7 §66.5.3 p.2762 (silent on a clock change); the planned UART interface
  (`specs/planned/interfaces/uart.md` "Rules" 3: an abort in a later instant than the start and before the start-bit
  middle delivers nothing when the line is High at that middle, and `start` with `Truncated { bits_sent: 0, line: Low
  }` when it is Low); O2 above (a framing error only for a line Low at the cut). Old text: "When a back-to-back
  character starts in the change instant itself (t_S = t_c), the USART shall cut it in t_c like any character in
  flight (USART-127-clock-change-tx-char): `Start` and `Abort` are both emitted in t_c (the net withdraws it, uart.md
  rule 7; the partner sees nothing), and the data written for it is consumed." New text: "When a back-to-back
  character starts in the change instant itself (t_S = t_c), the USART shall cut it like any character in flight
  (USART-127-clock-change-tx-char): its `Start` is emitted in t_c on the old clock and its `Abort` at t_c + 1 ps, the
  USART's reaction to the change; the data written for it is consumed. The `Abort` falls before the start-bit middle,
  so on a line that is High there (idle, no routed pin) the partner sees nothing (planned uart.md rule 3: an abort in
  a later instant than the start and before the start-bit middle)." Test: `usart_130_tx_start_in_change_instant`,
  `tx()` = [Start 0x55 at t_S, Start 0x66 at E, Abort at E + 1 ps], its comment with it.
- The register block named in spec.md "SVD and stm32-data cross-check" (C1, P3, P7, P15). The generator emits no
  register struct for the USART: `src/regs/usart_v4.rs` holds the instance enum, the field enums, and the
  `usart_v4_regs!` list that the `#[model]` USART uses, and `tests/usart_v4_regs.rs`, the smoke test of the struct,
  is gone. No behavior changes: C1, P3, P7, and P15 stay as decided ([conflicts.md](conflicts.md); RM0456 r7 and the
  SVD as cited there), and each keeps a requirement test on the model, through the bus, in `tests/usart/layout.rs`.
  C1 (USART-008-isr-reset-uart): `usart_008_isr_reset_basic`. P3 (USART-009-uart-no-sync-modes):
  `usart_009_basic_no_sync`, `usart_009_basic_no_smartcard`, `usart_009_basic_reserved_masks`. P7
  (USART-005-write-only-read-only): `usart_005_ro_wo`. P15 (USART-006-reset-values): `usart_006_reset_values`,
  `usart_006_teclren`. Old text: "The generated register block (`src/regs/usart_v4.rs`, `tests/usart_v4_regs.rs`)
  follows C1, P3, P7 and P15." New text: "The generated register list (`src/regs/usart_v4.rs`: the instance enum, the
  field enums, and `usart_v4_regs!`) carries the layout of the `#[model]` USART. Its tests drive the model through
  the bus, in `tests/usart/layout.rs`: C1 `usart_008_isr_reset_basic`; P3 `usart_009_basic_no_sync`,
  `usart_009_basic_no_smartcard`, and `usart_009_basic_reserved_masks`; P7 `usart_005_ro_wo`; P15
  `usart_006_reset_values` and `usart_006_teclren`." No test changes.

### A sub-word access without a warning (2026-11-16)
Question (FX2-ATTR): no model or bus element warns on a sub-word access any more (human rule: a narrow access acts as
the hardware does, without a warning). USART-118-sub-word-access promised one P8 trace warning per sub-word access,
raised by the APB bridge. What does an 8- or 16-bit access to a USART register do: a bus error, the widening of the
APB bridge, or an action on the addressed lanes?
- Decision: the APB bridge widens it to a 32-bit access, the data duplicated into every lane, without a bus error and
  without a warning. The widening, the read side effects, and the returned lanes stay as they were; only the warning
  goes. The ID and its slug stay.
  - RM0456 r7 §2.1.12 p.133: "When an 8- or 16-bit access is performed on an APB register, the access is transformed
    into a 32-bit access: the bridge duplicates the 8- or 16-bit data to feed the 32-bit vector." It names no bus
    error and no other consequence.
  - RM0456 r7 Table 6 p.148 places USART1 on APB2 and USART2, USART3, UART4, and UART5 on APB1, so the rule applies
    to every instance of this spec.
  - RM0456 r7 §66.8 p.2806: "The peripheral registers have to be accessed by words (32 bits)." The USART chapter
    states no consequence of another width; §2.1.12 is the consequence the bus gives.
  - Not a hardware check: the RM states the behavior. The USART errata of ES0499 r12 §2.21 (pp.33-34,
    [errata.md](errata.md)) include none on register access.
- Old text: "An 8- or 16-bit access to the USART shall reach it as a 32-bit access: [...] and the bus returns the
  addressed lanes. Each sub-word access shall emit one P8 trace warning. This is the APB segment's `ApbBridge` [...]"
- New text: "When software makes an 8- or 16-bit access to the USART, the USART shall take it as a 32-bit access,
  without a bus error and without a trace warning: [...] and the bus returns the addressed lanes. This is the APB
  segment's `ApbBridge` [...]" (the text between the brackets is unchanged).
- Test: `usart_118_subword` (deferred, `tests/usart/DEFERRED.md`: the harness takes no bus element) keeps its
  stimulus and values and expects no new warning instead of one per access; its accessors fail on a bus error, so it
  also pins that none occurs. The bridge's own unit tests in `src/bus.rs` check the widening and that it records no
  warning; the board test `gpdma_121_machine_bus` (`tim_dma.rs`) checks the widening on TIM2 ARR and USART1 TDR on
  the machine and expects no warning.
- Model: `ApbBridge` loses its Observe role and its `Warning::SubWordAccess`; it keeps Translate and Shape. The
  variant `Warning::SubWordAccess` goes from `sim-periph`, which no other product code raised.
- Also changed, as consequences: the P8 line under the policies, the model-warnings note after the ports table
  (P8 is no longer a warning), tests.md's row for `usart_118_subword`, and its entry in `tests/usart/DEFERRED.md`.

### The UART4/5 overrides beside the `requires` marks (2026-11-16)
Question (reconciler RB-FIX6): do the per-instance UART4 and UART5 entries of `regs/usart_v4.overrides.toml` (the ISR
reset value of C1 and the field removals of P3) still say anything that the `requires` marks on the same fields don't?
- Decision: no; the 26 entries go as inert. C1 and P3 stand unchanged, carried by the `requires` marks alone.
  - The 24 removals (CR1.EOBIE, CR2.CLKEN, CPOL, CPHA, LBCL, DIS_NSS, SLVEN, CR3.SCEN, NACK, SCARCNT, TCBGTIE, GTPR.GT,
    each for UART4 and UART5) name fields that each carry `requires = "synchronous = Present"` or
    `"smartcard = Present"` (CLKEN either). `Usart::uart()` builds UART4/5 with neither, so these fields don't exist
    there and read 0 ([register DSL](../../../../specs/architecture/register-dsl.md#overrides)), as P3 requires
    [RM0456 r7 Table 673 p.2757, Table 674 p.2758; §66.8.1 p.2807, §66.8.3 pp.2816-2817, §66.8.4 pp.2818-2820,
    §66.8.7 p.2825].
  - The two ISR resets (0x0080_00C0) differ from the SVD value 0x0280_00C0 [STM32U585.svd, DFP 3.2.0] only in bit 25,
    TCBGT, which carries `requires = "smartcard = Present"`. `svd2regs` doesn't count the bits of such a field as a
    reset difference, and the instances without smartcard read it as 0, so UART4/5 reset to the RM value 0x0080_00C0
    [RM0456 r7 §66.8.10 p.2828] (C1).
  - Proof: `./x regs` leaves `src/regs/usart_v4.rs` byte for byte unchanged without the entries. The tests of C1 and
    P3 (`usart_008_isr_reset_basic`, `usart_009_basic_no_sync`, `usart_009_basic_no_smartcard`,
    `usart_009_basic_reserved_masks`) are unchanged.
- Old text: the section "UART4/UART5: no smartcard mode" with `peripheral = "UART4"`/`"UART5"; reg = "ISR"; reset =
  0x0080_00C0` and the 24 `remove = true` entries. New text: none; the comment above the `requires` entries states the
  UART4/5 ISR reset value and its source.

### No bus-clock input, and the bridge as middleware (2026-11-20)
Question (part 4.13b2): the model's own bus-clock gate (`#[bus_clock(GATE_OFF)]` on `bus_clock`) is gone; the RCC's
gate `rcc.usart1_bus()`, memory access middleware in front of the USART, answers while `usart1_pclk` is off
(RCC-119-gated-access-answer, RCC-054-board-clock-wiring; specs/architecture/memory-access.md). `ApbBridge` is only
middleware on the APB bus's input (`crates/sim-periph-stm32/src/bus.rs`), no longer an element of an APB segment.
The USART's `bus_clock` input only gated its window. What do the Ports, USART-118, and tests.md say now?
- Decision: the input goes; USART-118 keeps its behavior and names the bridge's middleware. Source: RM0456 r7
  §11.4.24 p.503; §2.1.12 p.133 (the bridge's widening, unchanged).
- Old text of USART-118, last sentence: "This is the APB segment's `ApbBridge` for the APB range of the USART; the
  model sees only 32-bit accesses, and the L3 harness runs with the same bus element." New: "This is the AHB-to-APB
  bridge's middleware `ApbBridge` in front of the APB bus of the USART; the model sees only 32-bit accesses, and the
  L3 test puts the same middleware in front of the USART in its harness." The old "the L3 harness runs with the same
  bus element" was not so: `usart_118_subword` is unwritten (`tests/usart/DEFERRED.md`), and the other tests make word
  accesses on `Harness::of(..)` without the bridge.
- Also changed: the Ports table and the input sampling table lose the `bus_clock` rows; the "Bus access" paragraph,
  tests.md's "Bus accesses" line, its Fixture (no `bus_clock`), and the ACCESS-POLICY note; `tests/usart/DEFERRED.md`
  (the pieces of `usart_118_subword` exist; the test is not written). The protected `tests/usart/fixture.rs`,
  `tests/image_words.rs`, `tests/props/image_words.rs` and `tests/props/usart_timeline.rs` drop the handle and its
  `h.clock(..)`; no assertion changes.
- Part review fix (same part): the new last sentence still stated the L3 test in the present. Now: "This is the
  AHB-to-APB bridge's middleware `ApbBridge` in front of the APB bus of the USART; the model sees only 32-bit
  accesses. Its L3 test `usart_118_subword` puts the same middleware in front of the USART in its harness; it is
  planned and not written yet (`tests/usart/DEFERRED.md`)." The metadata line names the test as deferred. No
  behavior changes.

## Requirement promotion log
The promotion notes, moved here from the spec headings.

- USART-008-isr-reset-uart: decided (C1, 2026-10-16)
- USART-018-ue-clear-isr-reset: decided (C2, 2026-10-16)
- USART-074-idle-detect: decided (C4, 2026-10-16)
- USART-091-ddre-0-errors: decided (C3, 2026-10-16)
