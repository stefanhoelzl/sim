# TIM conflict list

The reconciler's conflict list for the [TIM2/TIM3/TIM4 requirements](spec.md), written in item A-u585-tim-dma,
attempt 1.

Human list: OPEN-TIM-H1 only (scope, not blocking). Decisions applied, not re-decided: ESC-1 (human 2026-10-21: held
`Level` request + `Strobe` acknowledge,
[DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge)), OPEN-T2
(orchestrator 2026-10-21: UG effects in the access instant, convention 1a). No requirement is UNRESOLVED.

## Conflicts
CONFLICT-TIM-01  TIM-022-cen-start-instant (counter-enable instant after CEN = 1)
A: CEN reaches the kernel domain at `t_w + 1 k` (item 1b), CNT_EN one cycle later: `c0 = t_w + 2 k` [A-021, OPEN-T1]
B: CNT_EN at `E0 = t_w + 1 k`; the RM's one-cycle delay is the crossing [B-021, OPEN-T1]
Evidence: "the actual counter enable signal CNT_EN is set one clock cycle after CEN" [RM0456 r7 §55.4.3 p.2243]; the
convention says "Documented RM delays ... take precedence" over the generic next-cycle rule [timing-convention.md item
1b]: they replace it, they are not added (the accepted RCC-051-clock-enable-latency counts its documented 2 cycles from `t_w`).
Resolution: B. Tests re-timed (A's `c0 = T + 8 k` becomes `E0 = T + 7 k`). The first increment at `E0 + P·k` (both
planners) is gap G-TIM-1.

CONFLICT-TIM-02  TIM-015-storage-registers (CR2, SMCR, CCMRx, CCER, CCRx, ECR, TISEL, AF1, AF2, DCR storage)
A: `v1: in` [A-014]   B: `v1: stub` storage [B-005]
Evidence: storage, reset values and access rules are always `in` (P5 as revised; FAILED_APPROACHES [spec][tests]
2026-10-20: a stub test of implemented storage would pass).
Resolution: A (`in`); the behavior of those fields stays stub (TIM-080-down-counting..TIM-092-input-selection).

CONFLICT-TIM-03  TIM-017-sr-fields (SR write semantics)
A: rc_w0 per the RM, SVD read-write noted as CONFLICT-A1 [A-017]   B: rc_w0 [B-061]
Evidence: SVD marks SR read-write without `modifiedWriteValues`; the RM gives rc_w0 for every flag [§55.5.5
pp.2322-2324] and Table 573 "write 0" [p.2313]. Write behavior is not layout.
Resolution: rc_w0 (RM).

CONFLICT-TIM-04  TIM-020-dmar-passthrough (DMAR access outside a burst)
A: reads 0, writes no effect (OPEN-S1 "RM silent") [A-018]   B: plain storage, reads back [B-005, B-083]
Evidence: "A read or write operation to the DMAR register accesses the register located at the address (TIMx_CR1
address) + (DBA + DMA index) x 4" [§55.5.24 p.2346]. Neither planner's reading; the RM decides the access, only the
index outside a burst (0) is open.
Resolution: RM (access to CR1 + DBA·4); index 0 is gap G-TIM-7.

CONFLICT-TIM-05  TIM-044-ug-clears-counter..TIM-048-ug-udis (UG instant)
A: item 1a recommended, 1b alternative [A-040, OPEN-T2]   B: item 1a chosen, human decision asked [B-043, OPEN-T2]
Evidence: orchestrator decision 2026-10-21 (EGR is a request register like USART RQR; the bench's `EGR = 1; SR = 0`
needs it).  Resolution: decided, 1a.

CONFLICT-TIM-06  TIM-060-dma-request-raise..TIM-064-ude-gating (update DMA request shape)
A: rising edge per UEV, width open, recommended 1 k pulse [A-060, OPEN-D1]   B: rising edge per UEV, width open,
held-until-ack needs an ack port [B-070, OPEN-A1]
Evidence: ESC-1 decided by the human 2026-10-21
([DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge)): event requesters hold their `Level`
until `*_dma_ack`. Resolution: decided; TIM gets `upd_dma_ack: Input<Strobe>`; the lost-request deviation is gone.

## Gap decisions (`derived:` in spec.md; for specs/hardware/capture-queue.md; human may veto)
| ID | Requirement | Decision | Analogy / premise |
|---|---|---|---|
| G-TIM-1 | TIM-022-cen-start-instant | first increment at `E0 + P·k` (no count at `E0` itself) | CNT_EN is a registered signal: the counter sees it from the next edge; both planners |
| G-TIM-2 | TIM-030-cen-stop-instant | CEN = 0: a tick at or before `t_w + 1 k` happens, later ones do not | symmetric to G-TIM-1 (CNT_EN falls at `t_w + 1 k`) |
| G-TIM-3 | TIM-031-cen-resume | prescaler counter holds its value while stopped and continues on restart | "the prescaler is clocked ... as soon as CEN is written" (§55.4.5 p.2256): clock gated, state kept |
| G-TIM-4 | TIM-027-arr-zero-blocked | ARR_act = 0 blocks only the counter; first counter tick = first prescaler tick strictly after ARR_act becomes non-zero | "The counter is blocked" (§55.5.14 p.2336): the prescaler is not named |
| G-TIM-5 | TIM-029-cnt-write | CNT write while running: value at `t_w`, next tick increments it, prescaler unchanged | CNT writable "even when the counter is running" (§55.4.3 p.2242); 1a storage |
| G-TIM-6 | TIM-034-cnt-above-arr | CNT > ARR_act: count to 0xFFFF_FFFF, wrap to 0 without UEV | overflow = reaching ARR (§55.4.4 p.2244), 32-bit counter |
| G-TIM-7 | TIM-020-dmar-passthrough | DMAR outside a burst uses DMA index 0 | §55.5.24 p.2346 (index "controlled by the DMA transfer") |
| G-TIM-8 | TIM-061-dma-ack-lower | an ack at t does not lower a request raised by a UEV at t | one request per event; order-independent within the instant |
| G-TIM-9 | TIM-064-ude-gating | clearing UDE drops a held request, setting UDE again does not restore it | UDE "0: Update DMA request disabled" (§55.5.4 p.2321) |
| G-TIM-10 | TIM-062-dma-request-merge | a UEV while the request is held adds no second request | one request line (Table 571 p.2312) |
| G-TIM-11 | TIM-041-arr-immediate | derived: with ARPE = 0 the transparent ARR transfer at `t_w + 1 k` is suppressed while UDIS = 1 | UDIS: "shadow registers keep their value" (§55.5.1 p.2315) |
| G-TIM-12 | TIM-041-arr-immediate | derived: when UDIS returns to 0 (or ARPE goes 1 → 0) with ARR ≠ ARR_act, ARR_act keeps its value until the next UEV | no UEV, no transfer; by analogy with G-TIM-11 |

## Consequence decisions (orchestrator rule: consequence of decided docs)
- TIM-072-stub-control-warning unimplemented-feature warning on stub controls (A OPEN-W1, B OPEN-A2):
  [peripheral model "Warnings"](../../../../legacy/specs/architecture/peripheral-model.md#warnings).
- TIM-006-counter-width 32-bit TIM3/TIM4 (B OPEN-R1): RM Table 556 p.2236 + HAL `IS_TIM_32B_COUNTER_INSTANCE` (source).

## Dropped / not taken
- A OPEN-T3 (read at a tick instant) and OPEN-T6 (first tick after clock on): settled by the harness/`ClockTimer`
  semantics ([spec "Timing"](spec.md#timing-global-convention-applied) last bullet;
  ports.md "Clock ports"), no separate requirement.
- B "Deferred: falling edge of `upd_dma`": now specified (TIM-061-dma-ack-lower).

## Open for the human
- OPEN-TIM-H1 (scope): instance TIM5 (same IP; 0x4000_0C00, IRQ 48, REQSEL 76) with this model? Recommended: when a
  consumer needs it. Decided 2026-10-21 (human, "later"): TIM5 is instanced when a consumer needs it.

## Checks (figures)
- Requirements: 68 (55 `in`, 13 `stub`). Origin: agreed 54, one-sided kept 7 (A-003, A-012, A-026, A-070, B-024, B-062,
  B-063), one-sided dropped 0, resolved 3 (CONFLICT-TIM-01, -02, -04), decided 3 (ESC-1/OPEN-T2), new 1 (TIM-062-dma-request-merge);
  `derived:` gaps 10. Planner granularity: A 58, B 57 requirements.
- Citations: 68 checked by a fresh verifier (requirement text + citation only); 3 page ranges wrong (TIM-015-storage-registers §55.5.15
  p.2336, TIM-081-center-aligned p.2256, TIM-086-encoder-mode p.2300), fixed; 0 contradicted.
- SVD: every register/field of TIM2 (CR1..DMAR) is covered by TIM-004-register-offsets, TIM-005-unmodeled-offsets, TIM-013-cr1-fields..TIM-020-dmar-passthrough; masks recomputed from the SVD
  match; reset values match except none (ARR 0xFFFF_FFFF both). SVD DMAR field name ETRSEL is a copy error (layout
  unaffected). Registers excluded: none.
- HAL flag sequences: 7 flows, every step mapped (spec.md table). Errata: 0 reflected, 5 excluded with reasons.
