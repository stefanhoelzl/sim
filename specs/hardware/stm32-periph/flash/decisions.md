# FLASH decisions

The decisions behind the [FLASH requirements](spec.md): the human's scope decision, and the planner's decisions that
the sources or the timing convention settle. The planner worked on the item "FLASH and ICACHE in acceptance boot"
(v1.1).

## Human decision
- D-FLASH-1 (human, 2026-10-25, option (a) only): `FLASH_ACR.LATENCY` (and `PRFTEN`) are stored and read back; no timing
  effect; no LATENCY-too-low check. The rest of FLASH is out of scope (full FLASH peripheral: v2, item A-flash-full).
  Applied in FLASH-004-latency-readback..FLASH-008-lpm-sleeppd-storage; the
  [Out of scope](spec.md#out-of-scope-option-a) section of the spec lists the excluded parts.

## Planner decisions
Settled by sources or convention; not human items unless marked.
- D-FLASH-2 (decided, human 2026-10-29, C2): `LPM` and `SLEEP_PD` are stored as plain rw and read back
  (FLASH-008-lpm-sleeppd-storage); `PDREQ1/2` and the reserved bits read 0 and ignore writes
  (FLASH-012-pdreq-reserved-zero); writable mask 0x0000_490F. The RM calls PDREQ1/2 "rs", write-protected by
  `FLASH_PDKEYxR` [RM0456 r7 §7.9.1 pp.329-330]; power-down is out of scope. Pinned by `flash_008_lpm_sleep_pd_stored`
  and `flash_012_pdreq_and_reserved_read_zero`.
- D-FLASH-3: offsets without a modeled register follow the default register policy `RazWi` with a trace warning
  ([register DSL](../../../../legacy/specs/architecture/register-dsl.md#access-semantics)). Not a statement
  that real hardware reads 0 there (OPEN-C-FLASH-2).
- D-FLASH-4: reset value 0x0000_0000 from the RM and the SVD (they agree). U585 has one flash with two banks; no
  per-device reset-value variants for `FLASH_ACR` in the RM register description (§7.9.1 p.329).
- D-FLASH-5: the LATENCY read-back happens in the access instant (timing-convention rule 1a); the RM only requires
  software to read back (OPEN-T-FLASH-1).
- D-FLASH-6 (decided, human 2026-10-29, C1): the tests use `sim_periph_stm32::flash::Flash::new()` and a `reset` input
  port (`ports().reset`, kind `Reset`), named after the RCC and TIM models. If the implementer's interface step names
  them differently, the tests' import and one port access change; the behavior is unaffected.
- D-FLASH-7 (decided, human 2026-10-25): the LATENCY read-back takes the convention default "immediate": a read in the
  write instant returns the new value (FLASH-005-latency-same-instant, OPEN-T-FLASH-1).

## Later behavior questions
### No bus-clock input (2026-11-20)
Question (part 4.13b2): the model's own bus-clock gate is gone; the RCC's gate of `FLASHEN` (`rcc.flash_bus()`),
memory access middleware in front of the FLASH registers, answers while `flash_hclk` is off
(RCC-119-gated-access-answer, RCC-054-board-clock-wiring; specs/architecture/memory-access.md). The FLASH's
`bus_clock` input only gated its window (the spec times nothing: "No timing effect of LATENCY or PRFTEN", Out of
scope). What do the Ports say now?
- Decision: the input goes; no requirement changes (the gating of `FLASHEN` was already out of the FLASH spec, in
  RCC-054-board-clock-wiring). Source: RM0456 r7 §11.4.24 p.503; D-FLASH-1.
- Old text: "Inputs `bus_clock` (the RCC's `flash_hclk`) and `reset`, no outputs. ...", with the row "`bus_clock` |
  polled (clock) | RCC-054-board-clock-wiring | none". New text: "Input `reset`, no outputs; no clock input (no FLASH
  behavior in scope is timed). The RCC's gate of `FLASHEN` (`rcc.flash_bus()`, RCC-054-board-clock-wiring) sits in
  front of the registers on the board. ...", without the row.
- Tests: the protected `tests/flash_acr.rs` drops the handle and its `h.clock(..)`; no assertion changes.
