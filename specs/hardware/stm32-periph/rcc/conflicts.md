# RCC conflict list

The reconciler's conflict list for the [RCC requirements](spec.md), from item A-u585-periph-S4, attempts 1 and 2.

Human list: none. CONFLICT-RCC-08 was decided by the orchestrator on 2026-10-20 (RM silent, UNCLEAR). All other
conflicts are decided with evidence below. RM-vs-SVD
reset values are evidence decisions in [decisions.md](decisions.md) (D-RCC-1..3), not conflicts between the planners.

CONFLICT-RCC-01  RCC-060-hpre-decode..RCC-063-msi-range, RCC-071-usartsel-decode (scope of prescaler, MSI-range, x2 timer and USARTxSEL decode)
A: v1: stub (bench needs only the reset tree) [A-040..A-043, A-049]   B: v1: in [B-033, B-035..B-039, B-042]
Evidence: the human scope decision (2026-10-20) names "the reset clock tree MSIS 4 MHz / prescalers 1 / timer x1 /
USART1 kernel clock = PCLK2". The bench never writes CFGR2, CFGR3, ICSCR1 or CCIPR1 (plat.c, stm32.h, scenarios).
Resolution: A. The reset-state values are `in` (RCC-040-sysclk-reset..RCC-045-usart1-kernel-clock). Decoding other codes is `stub`, with B's code tables kept
in the stub requirements and tests.

CONFLICT-RCC-02  RCC-009-plain-storage, RCC-014-icscr3-crrcr-reset, RCC-017-pll-regs-reset, RCC-018-cier-cifr-reset, RCC-024-smenr-reset (storage and reset values of registers whose features are stubs)
A: v1: in [A-008, A-012..A-014, A-021, A-054]   B: v1: stub [B-013, B-014, B-023, B-026]
Evidence: under P5 a stub test must fail on the v1 model. Storage per SVD is implemented in v1 (scope: "SVD/RM register
storage for the rest"), so tests of reset values and read-back would pass and break the gate. In the USART pilot all
reset values are `in` ([USART requirements](../usart/spec.md) USART-006-reset-values).
Resolution: A. Storage, reset values and access rules are `in`; behavior is `stub`.

CONFLICT-RCC-03  RCC-005-access-widths (sub-word accesses)
A: v1: stub [A-004]   B: v1: in [B-006]
Evidence: the RM allows word, half-word and byte access on every RCC register [§11.8.1 p.512]. Accepted policy P8
defines the effect. This is register access, not a feature.
Resolution: B.

CONFLICT-RCC-04  RCC-003-reserved-writable-bits (SVD fields of peripherals the U585 lacks)
A: plain storage per SVD ("SVD is the layout authority") [A-027 note]   B: treat as reserved [B OPEN-R2]
Evidence: the RM bit notes say "only available on some devices ... If not present, consider this bit as reserved". The
USB note says "reserved on other devices". RM Table 6 per-device columns pp.145-148, RM Table 7 p.149 and DS13086 r10
pp.18-20 give the presence per peripheral (decisions.md D-RCC-7). The RM makes an explicit per-device statement, which
the guidance ranks above the U5-superset SVD.
Resolution: B (reserved, P2), with the bit list and masks in D-RCC-7.

CONFLICT-RCC-05  RCC-073-rmvf-clear-flags (RMVF clears the reset flags)
A: v1: stub [A-050]   B: v1: in [B-070]
Evidence: orchestrator guidance (from decided architecture "Power and reset"): the flags may stay stub when the bench
does not read them. The bench never reads or writes CSR.
Resolution: A (stub).

CONFLICT-RCC-06  RCC-077-rstr-assert (peripheral reset outputs from the RSTR bits)
A: v1: stub [A-052]   B: v1: in [B-049, B-050]
Evidence: the bench never writes RSTR (plat.c). The system reset of the peripherals is wired directly in v1
(decisions.md ports).
Resolution: A (stub). RSTR storage is `in` (RCC-009-plain-storage, RCC-019-rstr-reset).
Addendum 2026-10-31 (human "(a)", item A-rcc-periph-reset): RCC-077-rstr-assert is promoted to `in`. Reason: the acceptance boot
(HAL force/release-reset flows) needs real peripheral resets, and the RCC now generates each peripheral reset (system
reset OR RSTR bit). Release/assert instants and system-reset pass-through are RCC-077-rstr-assert, RCC-087-rstr-release, RCC-088-system-reset-or; the board wiring is
RCC-089-reset-wiring. The "bench never writes RSTR" evidence above no longer decides.

CONFLICT-RCC-07  RCC-076-ready-interrupts (RCC interrupt line 9)
A: v1: in, wiring only [A-002]   B: v1: stub [B-003]
Evidence: every RCC interrupt source (ready flags, CSS) is a stub, so the `irq` output has no observable `in`
behavior. A's test only checked wiring metadata, which no L3 test can observe.
Resolution: B. The IRQ number is kept in RCC-076-ready-interrupts.

CONFLICT-RCC-08  RCC-053-usart1-kernel-gate (does USART1EN also gate the USART1 kernel clock?)
A: open, recommends "gated" [A-032, OPEN-RCC-4]   B: open, recommends "gated" [B-047, OPEN-4]
Evidence: §11.4.24 p.503 says "Each peripheral clock can be enabled by the corresponding EN bit". §11.4 p.486 separates
bus-derived peripheral clocks from independent kernel clocks without saying whether EN gates the latter. The Stop-mode
text on p.503 ("this clock is distributed to all enabled peripherals") points to "gated" but is about clock requests.
The USART chapter (§66.4) says nothing on gating. The RM does not decide it.
Resolution: decided by the orchestrator (2026-10-20): USART1EN also gates `usart1_ker_ck`, with the same latency rules
as the bus clock (RCC-053-usart1-kernel-gate). UNCLEAR: the RM is silent; a hardware capture may override it. The bench is unaffected: it
sets USART1EN before any USART1 access. Tests touched: rcc_053, rcc_010 (expects the line off after reset), rcc_031 and
rcc_045 (line on only after USART1EN is set).

CONFLICT-RCC-09  RCC-051-clock-enable-latency (start of the 2-cycle enable latency)
A: bounded, on at t_w + 3 hc, "exact count start OPEN-T1" [A-030]   B: exactly t_w + 2 bus cycles [B-048]
Evidence: the RM says "the clock is active after 2 cycles of the peripheral bus clock" [§11.4.24 p.503]. The decided
architecture says "the clock line turns on 2 bus cycles after the write" (builder-and-ports.md, bus-clock gating, per
orchestrator guidance). Timing convention: no hidden latency.
Resolution: B (exact, counted from the write instant; D-RCC-10).

CONFLICT-RCC-10  RCC-054-board-clock-wiring (accesses to a peripheral whose clock is off)
A: trace warning only [OPEN-RCC-5]   B: access works, with a warning [OPEN-3]
Evidence: decided architecture, builder-and-ports.md "Peripheral builder and bus-clock gating": for STM32, writes are
ignored, reads return 0, and no trace warning is emitted.
Resolution: decided architecture. Both recommendations are overruled. Not a human item.

CONFLICT-RCC-11  rcc_005 test (WWDGEN under a half-word write)
A: a half-word write 0x0001 clears WWDGEN [A rcc_004]   B: WWDGEN is set-only [B-064]
Evidence: the RM marks WWDGEN "rs": "set by software ... reset by hardware system reset" [§11.8.33 pp.562-564].
Resolution: B. The test is rewritten so it does not clear WWDGEN.

CONFLICT-RCC-12  RCC-074-reset-source-flags, RCC-075-sysresetreq-flag (which flags a reset sets)
A: OPEN-RCC-3   B: own flag, PINRSTF open [OPEN-6]
Evidence: the guidance puts the flags in stub when the bench does not read them (it does not).
Resolution: stub. Detail deferred to promotion (OPEN-RCC-S3).

## Timing
The [timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md) applied.

- Confirmed: write → effect at the next `hclk` cycle for clock gating off (RCC-052-clock-disable-latency) and for stub prescaler/range
  writes. The enable latency is exactly 2 bus cycles (RCC-051-clock-enable-latency). Flag → interrupt in the same cycle (RCC-076-ready-interrupts).
- Remaining OPEN-T (stub only, not on the human list now): OPEN-T-RCC-1 oscillator start-up and PLL lock instants
  (DS13086 gives typ/max); OPEN-T-RCC-2 SWS update instant.

## Human list
None. CONFLICT-RCC-08 was decided by the orchestrator on 2026-10-20 (see above).
