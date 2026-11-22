# GPDMA conflict list

The reconciler's conflict list for the [GPDMA1 requirements](spec.md), from item A-u585-tim-dma, attempt 1.

Human list: OPEN-GPDMA-H1 (scope veto, not blocking). Decisions applied, not re-decided: ESC-1 (human 2026-10-21: `ack[n]` Strobe per request line after a
hardware-request beat's write; event requesters hold, level requesters' data access drops the line), ESC-2 (human
2026-10-21: exact beats; a lazy implementation must be observably identical), the orchestrator's instruction that the
beat cost is a gap decided by analogy. No requirement is UNRESOLVED.

## Conflicts
CONFLICT-GPDMA-01  GPDMA-074-destination-request (DREQ = 1: are later reads prefetched?)
A: the first read of a block waits for the request; later reads follow the previous write without a request; each
write waits for a request [A-057, OPEN-T4]   B: no prefetch, every beat (read and write) per request, identical for
DREQ 0 and 1 [B-069, OPEN-R2]
Evidence: "the first memory read of a ... block ... is gated by the occurrence of the corresponding and selected
hardware request. This first read request to memory is not taken into account earlier by the arbiter" [RM0456 r7
§17.4.11 p.721]; source bursts are scheduled "as early as possible" by the FIFO level, "FIFO level ≤
2^dma_fifo_size[x] − burst bytes" [§17.4.10 p.716], half FIFO 4 bytes on channels 0..11 [Table 135 p.687].
Resolution: A, generalized by the FIFO rule (GPDMA-051-slot-offers): one word item ahead on channels 0..11 (S3-timdma: BSRR write
at `next(t_UEV)` after the first beat of a block), up to 4 bytes / 16 bytes for narrow items or channels 12..15.

CONFLICT-GPDMA-02  GPDMA-100-suspend-active (when is a suspension complete?)
A: no access from `next(t_w)`, SUSPF/IDLEF at `next(t_w)`; an item read but not written stays in the FIFO [A-069,
A-070]   B: finish the beat in flight (its write), SUSPF at the later of `next(t_w)` and that write [B-027]
Evidence: suspension waits "for the completion of any ongoing GPDMA transfer over its master ports" [§17.4.3 p.695]
(a completed read is a completed transfer); "After having suspended an active transfer, the user may need to read
FIFOL[7:0] ... to know how many data have been transferred to the destination" [§17.8.8 p.739]: data may remain in the
FIFO when suspended.  Resolution: A.

CONFLICT-GPDMA-03  GPDMA-013-seccfgr-tzen0, GPDMA-015-rcfglockr-tzen0 (SECCFGR, RCFGLOCKR with TZEN = 0)
A: read 0, ignore writes [A-013, A-015]   B: store as written, no effect (stub) [B-110, OPEN-S1]
Evidence: SECCFGR "A write access to this register must be secure" [§17.8.1 p.734] and "All secure registers in
TrustZone-aware peripherals are RAZ/WI" [§3.5.7 p.169]; RCFGLOCKR "If TZEN = 0, this register cannot be written"
[§17.8.3 p.736].  Resolution: A (precedent GPIO-014-seccfgr-tzen0).

CONFLICT-GPDMA-04  GPDMA-025-tr1-fields (CxTR1 SSEC/DSEC)
A: read 0, writes ignored; mask 0x4FFB_7BFB [A-023]   B: SVD mask 0xCFFB_FBFB [B-007]
Evidence: SSEC/DSEC are "a secure register bit. This bit can only be read by a secure software ... A secure write is
ignored when GPDMA_SECCFGR.SECx = 0" [§17.8.10 pp.743-744]; with TZEN = 0 no access is secure. The SVD gives the
field positions (layout agrees); the RM gives the access.  Resolution: A.

CONFLICT-GPDMA-05  GPDMA-005-reserved-writable-masks, GPDMA-026-tr2-fields (TRIGSEL width)
A: SVD 6 bits (21:16), mask 0xC33F_CE7F [A-024, OPEN-S1]   B: RM 7 bits (22:16), mask 0xC37F_CE7F recommended
[B OPEN-L1]
Evidence: the RM contradicts itself: the CxTR2 bit diagram says TRIGSEL[6:0] at 22:16 [§17.8.11 p.747]; the register
map [Table 144 p.763] and the interconnect chapter [§16.3.16 p.681] say TRIGSEL[5:0]. SVD and HAL
(`DMA_CTR2_TRIGSEL_Msk` 0x3F) give 6 bits. Trigger numbers above 63 (Table 139: jpeg_*) belong to peripherals the
U585 does not have. The SVD is authoritative for layout.  Resolution: SVD (6 bits). Stub field (GPDMA-113-trigger-gating).

CONFLICT-GPDMA-06  GPDMA-055-width-conversion (width conversion with PAM[1] = 0)
A: `v1: in` (Table 141 right-aligned pad / sign-extend / truncate) [A-044]   B: `v1: stub` with a warning, data
undefined [B-116, OPEN-U1]
Evidence: Table 141 pp.718-720 defines the result fully; a stub needs an invented data result (anti-pattern "no
stubs/placeholders"), the `in` rule costs one value transform. No v1 consumer uses it either way.
Resolution: A. (Scope-flavored; human may veto.)

CONFLICT-GPDMA-07  GPDMA-030-sr-flags (FIFOL)
A: stub, reads 0 [A-080]   B: stub, reads 0 [B-119]
Evidence: agreed, but CONFLICT-GPDMA-02 and -01 leave items in the FIFO that software must read through FIFOL
[§17.8.8 p.739]; reading 0 would contradict the RM. Resolution: `in` (consequence of the two resolutions).

CONFLICT-GPDMA-08  GPDMA-103-abort-active (RESET of an active, not suspended channel)
A: immediate [A-072, OPEN-P3]   B: undefined, not tested [B OPEN-S2]
Evidence: "The reset is effective when the channel is in steady state, meaning ... suspended ... or ... disabled"
[§17.8.9 RESET p.742]. Resolution: neither: RESET waits for the next steady state (gap G-GPDMA-8 for the waiting).

CONFLICT-GPDMA-09  GPDMA-072-request-presence..GPDMA-076-inactive-no-requests (request sampling)
A: high level at a decision edge or a memorized rising edge; edges memorized only while enabled [A-055, A-058]
B: R*: one pending bit set by an edge or the level at enable, re-sampled after each write; requests while disabled
lost [B-063..B-067, OPEN-R1/R4]
Evidence: ESC-1 decided 2026-10-21: requesters hold the line until served (event requesters until `ack`, level
requesters until their data access). With that, level sampling at each slot serves a held line once per ack cycle and
needs no edge memory; nothing is lost while the channel is disabled or suspended.
Resolution: decided (GPDMA-072-request-presence); A-058's and B-067's lost-request deviation removed.

## Gap decisions
The gaps marked `derived:` in [spec.md](spec.md), for the [hardware-capture queue](../../../../ops/hw-capture-queue.md); the human may veto them.

| ID | Requirement | Decision | Analogy / premise |
|---|---|---|---|
| G-GPDMA-1 | GPDMA-050-bus-slots | one bus access per hclk slot over the whole GPDMA; a beat = read slot then write slot | AHB single per cycle; arbitration per granted single (§17.4.11 p.721); orchestrator instruction; both planners |
| G-GPDMA-2 | GPDMA-051-slot-offers | a channel offers its ready write before its read | FIFO "pipelined" transfers (§17.4.10 p.716); keeps S3-dma at 2 c per word as both planners proposed |
| G-GPDMA-3 | GPDMA-052-software-request, GPDMA-072-request-presence | first access / request seen at `next(t)` | convention 1b (clock-domain crossing); both planners |
| G-GPDMA-4 | GPDMA-082-round-robin, GPDMA-083-low-priority-queues | round-robin pointers start at the lowest index / queue 0; a queue pointer moves only when it grants | RM gives the policy, not the start (§17.4.11 pp.721-722); both planners |
| G-GPDMA-5 | GPDMA-095-source-bus-error, GPDMA-096-destination-bus-error | a failed access does not advance its own address/BNDT | the failed transfer did not happen (§17.4.16 p.728) |
| G-GPDMA-6 | GPDMA-062-restart-after-end | enable after DTEF without RESET is accepted | RM requires RESET (§17.4.16 p.729) but defines no refusal |
| G-GPDMA-7 | GPDMA-101-resume-suspended | IDLEF reads 0 again on resume | IDLEF "asserted ... in suspended or disabled state" (§17.8.8 p.740) |
| G-GPDMA-8 | GPDMA-103-abort-active | RESET on an active channel waits for the next steady state | "effective when the channel is in steady state" (§17.8.9 p.742) |
| G-GPDMA-9 | GPDMA-044-invalid-config-rules | BNDT = 0 is USEF in v1 also with UB1 = 1 | linked-list update is a stub (GPDMA-110-linked-list-mode) |
| G-GPDMA-10 | GPDMA-075-ack-pulse | `ack` in the write instant, after the write access; none for a failed write | ESC-1 text "after its write" |
| G-GPDMA-11 | GPDMA-059-tcem-single-lli | with LLR = 0 every TCEM value gives the block events (the block is the only LLI) | TCEM levels block / LLI / list (§17.8.11 p.747) coincide for one LLI |
| G-GPDMA-12 | GPDMA-096-destination-bus-error | derived: a refused destination write ends the transfer (DTEF, EN cleared) and the FIFO is cleared at the error instant (FIFOL = 0) | by analogy with the other ends of a transfer (completion, channel reset; G-GPDMA-8); unverified on hardware (§17.4.16 p.728) |

## Consequence decisions
- GPDMA-117-stub-feature-use unimplemented-feature warning + plain transfer for stub settings (A OPEN-P5, B OPEN-U1): peripheral-model.md
  "Warnings" and the USART P9/P10 precedent.
- GPDMA-014-privcfgr-storage PRIVx read-only while channel x is enabled (new, RM §17.8.2 p.735; P1 warning).
- Handler parameter `bus` in the slot `#[timer]` handler and port arrays (A OPEN-A2, B ESC-3): allowed by
  peripheral-model.md "Handlers and their requests" ("Optional handler parameters ... `bus: &mut dyn Bus` ...
  Applies to `#[input]`, `#[timer]`"; "Arrays: `[Input<K>; N]`, `OutputArray<K, N>`").
- Implementation note (not a requirement): the slot handler must see a request line as it was before the slot even
  when the requester's handler ran in the same instant (GPDMA-072-request-presence).

## Dropped
- B-085 (deterministic arbitration): framework-wide property ([determinism](../../../../specs/architecture/determinism.md)); every test asserts exact
  sequences.
- B-102 (abort flow) and B-101 (HAL_DMA_Init flow) as separate requirements: folded into GPDMA-102-abort-reset's tests.

## Open for the human
- OPEN-GPDMA-H1 (scope): GPDMA-055-width-conversion width conversions with PAM[1] = 0 are `in` (CONFLICT-GPDMA-06) although no v1
  consumer uses them; veto → `stub` with the GPDMA-117-stub-feature-use warning. (TIM5 scope: [TIM conflicts](../tim/conflicts.md) OPEN-TIM-H1.) Decided 2026-10-21 (human, "in"): GPDMA-055-width-conversion stays `in`.

## Checks
The reconciliation figures.

- Requirements: 84 (71 `in`, 13 `stub`). Origin: agreed 60, one-sided kept 10, one-sided dropped 1 (B-085), resolved 9,
  decided 3 (ESC-1/ESC-2), new 2 (stub notes); `derived:` gaps 11. Planner granularity: A 83, B 89 requirements.
- Citations: 83 checked by a fresh verifier (requirement text + citation only); 7 failed: TRIGSEL width (CONFLICT-05,
  citation now names both RM statements), GPDMA-056-bndt-countdown page (p.754), GPDMA-061-large-fifo-channels FIFO wording (32 bytes, H = 16 half),
  GPDMA-062-restart-after-end derived premise (now cites the RESET rule), GPDMA-092-no-ulef-tof page (p.725); all fixed; 0 left contradicted.
- SVD: every GPDMA1 register and field is covered (GPDMA-003-global-offsets..GPDMA-005-reserved-writable-masks, GPDMA-013-seccfgr-tzen0..GPDMA-017-smisr-zero, GPDMA-020-lbar-storage..GPDMA-031-fcr-clear-flags); masks recomputed from the
  SVD; SVD gives no register `access` (fields only), the RM decides SECCFGR/RCFGLOCKR/SSEC/DSEC access. Excluded: none.
- HAL flag sequences: 8 flows, every step mapped (spec.md table). Errata: 0 reflected on the GPDMA side, 4 excluded
  (2.21.2 reflected in USART-116-dmat-clear-erratum).
