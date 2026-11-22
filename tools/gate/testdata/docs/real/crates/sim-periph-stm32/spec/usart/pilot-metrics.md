# USART spec pilot — double-extraction metrics

Inputs: extraction-a (planner A), extraction-b (planner B), reconciled into spec.md (115 requirements) and tests.md
(160 tests). Citation checks were done by 7 fresh read-only verifier agents. Each got only the requirement text and
its citation, and checked them against the RM0456 r7 text. The reconciler re-checked every disputed item against
the RM pages, re-dumped the SVD and spot-checked stm32-metapac usart_v4.

## 1. Counts
| | A | B |
|---|---|---|
| Requirements | 91 | 123 (finer split: interrupts 16 vs 1, mute 4 vs 3, ...) |
| Matched to the other planner | 86 | 110 |
| One-sided | 5 | 13 |
| Tests planned | 134 | ~150 |

Matched behaviors (final requirements with both A and B sources): **95** of 115.
Final: 95 from both + 17 one-sided kept (A 5, B 12) + 1 one-sided in conflict (B-094 → USART-091-ddre-0-errors, unresolved) + 2 new
(found by the reconciler) = 115. One-sided dropped: 0.

## 2. One-sided items
A-only (5): all real requirements B missed. None is an error.
- USART-003-dma-request-inputs GPDMA request mapping (A-104; B had it only in checks/fixture). USART-016-rqr-requests RQR write-0 has no effect (A-013).
  USART-020-registers-clock-stopped registers accessible without usart_ker_ck (A-023). USART-032-tdr-bits-sent TDR bits above the frame length ignored
  (A-049, derived). USART-059-txfrq-no-fifo TXFRQ with FIFO off sets TXE (A-060).
B-only (13): 10 real and kept as written (7 v1-in, 3 stub); 2 real but over-claimed, kept after correction; 1 a real
ambiguity that became a conflict. None is a hallucination or out of scope.
- Real, v1-in (7): USART-010-isr-fifoen-bits TXE/TXFNF bit aliases (B-071), USART-011-isr-fifo-flags-off FIFO bits read 0 with FIFOEN=0 (B-072),
  USART-015-error-flags-sticky error flags sticky (B-058), USART-024-rx-oversampling 16/8 samples per bit (B-014), USART-025-brr-write BRR write reloads (B-015),
  USART-041-te-toggle-idle-frame TE 0→1 pulse sends an idle frame (B-025), USART-069-second-stop-unchecked 2nd stop bit not checked (B-048).
- Real, stub (3): USART-102-spi-slave SPI slave/UDR (B-115), USART-105-smartcard-te smartcard TE 1-bit delay (B-112), USART-113-autocr-tdn-tc TDN TC rules
  (B-122, made explicit).
- Real but over-claimed, corrected (2): USART-111-block-end EOBF (B-099 added "while RTOEN=1", not in the RM); USART-114-stop-mode-wakeup Stop
  wake-up (B-123 "all enabled events"; Table 683 excludes CTSIF, TCBGT, IDLE, LBDF, RTOF, EOBF, UDR).
- Became a conflict (1): USART-091-ddre-0-errors DDRE=0 (B-094 chose a reading silently; A had flagged it open) → CONFLICT-USART-03.
Missed by both (found by the reconciler while reading the cited pages): USART-107-over8-forced OVER8 forced to 0 in
smartcard/IrDA/LIN (p.2772); USART-115-ne-fe-modes no NE in IrDA/SPI, no FE in SPI (pp.2772-2773); the 6/8-bit address match in
7/9-bit modes (clause added to USART-099-address-wakeup, p.2780); policy P12, TDR written while TXE=0/TXFNF=0 (p.2841).

## 3. Disagreements on substance
| Topic | A | B | Decided by | Right |
|---|---|---|---|---|
| CR2.STOP 01/11 outside smartcard (USART-028-stop-bits-decode) | 0.5/1.5 stop bits | smartcard values only (stub) | p.2764 "can be configured to 0.5, 1, 1.5 or 2", p.2815 | A |
| TX DMA request needs TE (USART-087-tx-dma-request) | DMAT∧TE∧TXE (flagged open) | DMAT∧TXE | p.2797, Fig.829 | B |
| TXE after a TDR write into a free shift register (USART-044-tdr-write-clears-txe, USART-045-tdr-to-shifter) | "keeps TXE=1" (test: TXE=1 right after the write) | write clears TXE; the move sets it | p.2766 "always clears the TXE bit ... and the TXE bit is set" | B |
| TC "only when TXFIFO empty" (B-070) vs TDN=0 condition | TDN-aware via AUTOCR stub | "only" | p.2832 TDN rules | A |
| TEACK/REACK "while UE=1" | no condition | condition added | p.2830 has none | A (minor) |
| UART4/5 ISR reset (USART-008-isr-reset-uart) | 0x0080_00C0 (RM) | open (RM vs SVD) | — | UNRESOLVED C-01 (rec. A) |
| ISR flags after UE=0 (USART-018-ue-clear-isr-reset) | open for TXE/TC/TXFE/TCBGT | all to reset value | — | UNRESOLVED C-02 (rec. B) |
| DDRE=0 outside smartcard (USART-091-ddre-0-errors) | open | applies, drops the char | — | UNRESOLVED C-03 (rec. B) |
| v1 scope: RTO, RTS/CTS/DE | in | stub (CMF in) | scope-v1.md | split (R8), human confirm P17 |
Counts: 5 decided (A right 3, B right 2), 3 unresolved, 1 scope split. Test-level timing: B asserted unsourced exact
IDLE instants (199/201 µs) and A asserted TXE immediately after a write. Both were replaced by bounded tests (T1, T5).
The RM-internal inconsistencies (TXFT ">" vs ">=", MMRQ sets/resets RWU, TCBGT reset note, SVD ISR views) were
handled the same way by both planners: R1, R2, R5, R7.

## 4. Citation verification
| | A | B |
|---|---|---|
| Requirements checked (all citations each) | 91 | 123 |
| Verifier OK | 74 | 101 |
| Wrong page/section (PAGE) | 5 | 4 |
| Partially supported (PARTIAL) | 12 | 17 |
| Contradicted (WRONG) | 0 | 0 |
| Reconciler: material failures (wrong page for the fact, or behavior not in the source) | 3: A-001 (Table 673 has no addresses), A-043 ("keeps TXE=1"; the verifier passed it), A-100 (TE term) | 5: B-002 (p.914 vs 915), B-017 (STOP decode; the verifier passed it), B-070 ("only"), B-099 (RTOEN), B-123 (wake events) |
Most PARTIALs are correct inferences the RM states only by implication ("write 0 has no effect", bit 6 for 7-bit
MSB-first, "break data = 0", "no gap" back-to-back, depth 8 taken from Table 674). These are kept and marked
`derived:` in spec.md. PAGE findings for A-087..089 and B-110/111/114 were missing secondary citations (FIFO depth,
instance table); these were added. Material failure rate: A 3/91 = 3.3 %, B 5/123 = 4.1 %. Two of the eight (A-043,
B-017) passed the citation verifier and were caught only because the other planner disagreed.

## 5. SVD / stm32-data / HAL / errata
- SVD: bases, IRQs, offsets, field positions, access and reset values match the RM, except for 4 SVD issues that both
  planners found: UDR missing in ISR_enabled; ISR_disabled reset 0xC0; UART4/5 derivedFrom USART1 (C-01, P3);
  AUTOCR.TECLREN not in the RM (P15). There are no field position mismatches. Every register is covered.
- stm32-data usart_v4 (b99bf17): AUTOCR, DIS_NSS, TCBGTIE, TCBGT, UDR and ICR.TXFECF/TCBGTCF/UDRCF are missing. It
  adds WUS/WUFIE/WUF (reserved on U5). Confirmed by grep. Not a layout source; relevant to P2.
- HAL/LL/Embassy/Zephyr flag sequences: 13 flows. Every step maps to a requirement (spec.md table). Two flows depend
  on USART-013-ue-set-applies-fields (same-write UE): HAL FIFO enable and Embassy configure.
- Errata: pending ES0499 (blocked download, sources/manifest.toml `es0499-r12`). 0 reflected / 0 excluded. Lead from
  both planners: `USART_DMAREQUESTS_SW_WA` (HAL clears DMAT/DMAR before polling/IT) → candidates USART-087-tx-dma-request, USART-088-rx-dma-request.
  Datasheet DS13086 is pending (tWUUSART, stub only).

## 6. Judgment: what a single extraction + checks would have missed
- A alone + checks: 12 real requirements only B found, 7 of them v1-in behavior that firmware or tests touch
  (TE-pulse idle frame, 2nd stop bit unchecked, BRR reload, sticky errors, FIFO-bit read-0, sample count, bit
  aliases). Citation checks cannot find omissions. A's "TXE stays 1" passed the verifier and would have been
  implemented and tested as is.
- B alone + checks: 5 low-risk A-only items. More important: B's STOP decode error passed the verifier, and B made
  two silent choices on real RM ambiguities (UE=0 flag values, DDRE=0), which would never have reached the human
  list. The verifier caught B's other three over-claims.
- Missed by both: 2 stub requirements, 1 clause, 1 policy. A single extraction would miss them too. They came from
  the reconciler reading the full cited pages during conflict work.
- Net: double extraction added 17 one-sided requirements (15 % of the final spec, 0 hallucinations) and caught 2
  behavior errors that the citation check passed. It also turned 3 silent choices into explicit human decisions.
  For a peripheral of this size and firmware relevance, that is worth about 2× the planner cost. Cheaper option
  for simple peripherals: one extraction plus a second "omission hunter" pass that reads the chapter against the
  requirement list (that is how the missed-by-both items were found).
- Process notes: the two planners used very different granularity (B 123 vs A 91), which makes "matched pairs" a
  many-to-one count. Recommend a granularity rule in extract-spec (one requirement per flag/condition pair). Both
  planners wrote unsourced exact instants into tests; the timing convention T1-T8 needs one human decision.
