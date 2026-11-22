# GPIO conflict list

The reconciler's conflict list for the GPIO spec, from item A-u585-periph-S4, attempts 1 and 2.

Human list: none (CONFLICT-GPIO-09 and OPEN-T-GPIO-1 decided by the orchestrator on 2026-10-20). RM-vs-SVD
decisions are in [decisions.md](decisions.md) (D-GPIO-1..5).

CONFLICT-GPIO-01  pin representation (all pin requirements)
A: `Option<bool>` drive plus a bool input; "not driven" and pulls escalated as E-GPIO-1 [A header, E-GPIO-1]
B: [docs/reference/interfaces/pin.md](../../../../docs/reference/interfaces/pin.md) `Drive`/`Resolved` [B GPIO-040-idr-read-only..GPIO-047-idr-sampling-delay]
Evidence: pin.md is signed off. Orchestrator guidance 2026-10-20 says to keep its floating rule.
Resolution: B (decisions.md D-GPIO-6). The port-kind dependency is escalated in the report.

CONFLICT-GPIO-02  GPIO-043-open-drain-drive, GPIO-044-no-drive-non-output, GPIO-045-pull-drive (open drain, no drive in input/analog/AF, pulls)
A: v1: stub (because of E-GPIO-1) [A-034, A-035, A-040, A-041]   B: v1: in [B-041..B-043]
Evidence: A's only reason for stub was the missing "not driven" state, and pin.md provides it (`Released`, `Weak`). The
human scope includes "IDR from pins". With nothing connected, IDR depends on the reset pulls of the debug pins (PA13,
PA14, PA15, PB4) [§13.3.1 p.624]. Without the pulls, those pins would read as floating with warnings.
Resolution: B.

CONFLICT-GPIO-03  GPIO-047-idr-sampling-delay (IDR latency after a pin change)
A: new value within 2 hc (bounded) [A-037]   B: new value from 1 hc [B-047]
Evidence: "sampled into the input data register every AHB clock cycle" [§13.3.9 p.627]. Sampling at the next AHB edge
shows the new level at most 1 cycle after the change.
Resolution: B (1 c). The read in the same instant as the change: OPEN-T-GPIO-1, decided (old value).

CONFLICT-GPIO-04  GPIO-048-idr-idle-value (IDR after reset)
A: v1: stub (needs pulls) [A-013]   B: v1: in (derived 0xA000 / 0x0010) [B-014]
Evidence: follows CONFLICT-GPIO-02 (pulls are `in`); an unconnected pin resolves the port's own drive (D-GPIO-4).
Resolution: B: port A 0x0000_A000, port B 0x0000_0010 with a floating warning for PB3, ports C..I 0.

CONFLICT-GPIO-05  GPIO-064-locked-writes (does the lock freeze HSLVR?)
A: open [OPEN-GPIO-3]   B: yes [B-062]
Evidence: §13.3.6 p.626: "The frozen registers are GPIOx_MODER, ..., and GPIOx_HSLVR". The shorter list later on the
same page breaks off mid-parenthesis (D-GPIO-5).
Resolution: B.

CONFLICT-GPIO-06  GPIO-068-analog-exti-input (EXTI)
A: stub requirement "GPIO presents the pin level to EXTI line y" [A-046]   B: excluded (EXTI reads the resolved pin)
Evidence: pin.md says edges arise from changes of the resolved level, so EXTI observes the net. The GPIO-side part that
remains is analog mode: "the output of the Schmitt trigger is forced to a constant value (0)" [§13.3.12 p.629], and
§13.3.8 p.627 says EXTI is unavailable in analog mode.
Resolution: keep it as a stub requirement, reduced to the analog-mode part.

CONFLICT-GPIO-07  A-042 (contention)
A: stub requirement "the pin shall be reported as contention" [A-042]   B: not a GPIO requirement
Evidence: contention is reported by the pin net resolution (pin.md "Resolution": "error in the trace"). The GPIO side
(reading a non-clean level) is GPIO-046-idr-pin-level.
Resolution: B. A-042 is dropped as a GPIO requirement.

CONFLICT-GPIO-08  GPIO-004-reserved-bits (port I pins 8..15)
A: storage per SVD (implicit)   B: reserved recommended [OPEN-G4]
Evidence: the RM says "If not present, consider the associated bits as reserved" [§13.4 p.633]. Port I reset values
are 0x0000_FFFF and 0x0000_00FF. DS13086 r10 has no PI8..PI15 in any package (D-GPIO-3).
Resolution: B.

CONFLICT-GPIO-09  GPIO-023-pupdr-storage, GPIO-045-pull-drive (pin effect of the reserved PUPDR code 11)
A: open, store only [OPEN-GPIO-2]   B: stored, acts as no pull [B-023, OPEN-G2]
Evidence: the RM lists "11: Reserved" only [§13.4.4 p.635]. Both planners and the SVD agree on storage, which is
GPIO-023-pupdr-storage `in`. No source gives the electrical effect.
Resolution: decided by the orchestrator (2026-10-20): code 11 gives no pull (`Released`) in every mode (GPIO-045-pull-drive).
UNCLEAR: no source gives the electrical effect; a hardware capture may override it. Tests touched:
gpio_045_pupdr_reserved_code, gpio_023 (storage only).

CONFLICT-GPIO-10  GPIO-046-idr-pin-level (IDR read of a floating pin)
A: undefined, pin.md last level plus warning [A-040]   B: escalated as noisy for unconnected debug pins [OPEN-G1]
Evidence: pin.md "Resolution": last clean level plus a trace warning. Orchestrator guidance: keep it.
Resolution: pin.md rule. The warning is emitted on IDR reads of non-clean pins.

CONFLICT-GPIO-11  gpio_012 test (A) cannot fail on the stand-in model
A: SECCFGR RAZ/WI test without an anchor   B: the same test with an anchor read of MODER
Resolution: B's test (gpio_014_seccfgr_raz_wi).

## Timing
The [timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md) applied.

- Confirmed: a register write changes the pin drive at t_w + 1 cycle of the port clock (convention item 1; both
  planners). This is consistent with the RM's "fast toggle every two clock cycles" [§13.2 p.622].
- OPEN-T-GPIO-1 (decided by the orchestrator, 2026-10-20): an IDR read in the instant of a pin level change returns the
  old value. Instant semantics: state values commit at the end of the instant (builder-and-ports.md "Instant semantics
  and nets"); the bus read runs in the event rounds before the pin net delivers in the commit phase. GPIO-047-idr-sampling-delay. Tests
  touched: gpio_047 (asserts it), and every IDR read after a pin change is placed at least 1 c later (tests.md
  fixture), since a harness read at the same time but in a later instant would not match the machine.

## Human list
None.
