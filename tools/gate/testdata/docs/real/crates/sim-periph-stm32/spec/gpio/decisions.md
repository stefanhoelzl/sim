# GPIO decisions (reconciler, A-u585-periph-S4 attempts 1-2)

These are decisions that the sources or the decided architecture settle, so they are not human items. Where the RM
makes an explicit per-device statement for the U585, it wins over the U5-family SVD (orchestrator guidance,
2026-10-20).

## Source decisions
- D-GPIO-1: GPIOI MODER resets to 0x0000_FFFF (GPIO-010-moder-reset).
  - The RM gives "0x0000 FFFF (for port I on STM32U575/585), 0xFFFF FFFF (for port I on STM32U59x/5Ax/5Fx/5Gx)"
    [RM0456 r7 §13.4.1 p.633]. The SVD gives 0xFFFF_FFFF.
  - The register map summary (Table 129 p.641, row "ports C..I") also shows all ones. That table is generic; the
    per-device line in §13.4.1 decides.
- D-GPIO-2: SECCFGR reads 0 and ignores writes while TZEN = 0 (GPIO-014-seccfgr-tzen0).
  - The RM says "When the system is not secure (TZEN = 0), this register is RAZ/WI" [§13.4.13 p.641].
  - The SVD reset value 0x0000_FFFF applies to TZEN = 1 only. With TZEN = 1, port I resets to 0x0000_00FF
    (GPIO-066-seccfgr-tzen1, stub).
- D-GPIO-3: on port I, pins 8..15 are reserved (P2: they read 0 and writes are ignored) in every register (GPIO-004-reserved-bits).
  - The RM says "If not present, consider the associated bits as reserved" [§13.4 p.633].
  - The per-device reset values match: MODER 0x0000_FFFF, SECCFGR 0x0000_00FF [§13.4.1, §13.4.13].
  - DS13086 r10 has no PI8..PI15 in any package [Table 27 pp.132-133; Tables 28/29 pp.144, 153].
- D-GPIO-4: IDR follows the pins (GPIO-046-idr-pin-level, GPIO-048-idr-idle-value). The RM gives "0x0000 XXXX" [§13.4.5 p.635]; the SVD gives 0, a
  placeholder. The values with nothing connected are derived (GPIO-048-idr-idle-value).
- D-GPIO-5: the lock freezes HSLVR too (GPIO-064-locked-writes, stub). §13.3.6 p.626 opens with "The frozen registers are
  GPIOx_MODER, ..., and GPIOx_HSLVR". A later sentence in the same section omits HSLVR, and that sentence breaks off
  mid-parenthesis. The explicit list decides.
- D-GPIO-6: the pin vocabulary is docs/reference/interfaces/pin.md (`Drive`, `Resolved`, `DigitalLevel::read()` plus a warning
  for non-clean levels). The pin spec is signed off, and the orchestrator guidance says to keep the floating rule.
  - This replaces extraction A's `Option<bool>` pin.
  - Because `Released`/`Weak` exist, the input/analog/open-drain/pull behavior is `in` (CONFLICT-GPIO-02).

## Ports (bound to the model API, specs/architecture/builder-and-ports.md)
| Port | Kind | v1 | Notes |
|---|---|---|---|
| `clock` | `Input<Clock>` | in | RCC `gpioa_hclk` (one per port: `gpiob_hclk`, ...). Also the bus clock (`#[bus_clock(GATE_OFF)]`, RCC-054-board-clock-wiring). It is the cycle base of the drive lag (GPIO-042-drive-timing): the lag is a `Step`, no `ClockTimer`; a write keeps the port clock of its instant. |
| `reset` | `Input<Reset>` | in | v1: the system reset line. At promotion of RCC-077-rstr-assert it is rewired to the RCC `gpioa_rst` output. |
| `pin_drive` | `#[output(len = 16)] fn pin_drive(&self, n: usize) -> Step<Drive>` | in | Read lazily: the drive of MODER, OTYPER, PUPDR, ODR as they were before the last changing write steps to the drive of the registers one cycle of the port clock of that write later (GPIO-042-drive-timing); the port keeps its drive while the clock is gated. |
| `pin_level` | `[Input<Resolved>; 16]` | in | Resolved net level per pin. IDR is computed from it on read (GPIO-046-idr-pin-level). Optional `#[input]` reaction not needed in v1. |
| `warnings` | `Output<Warning>` | in | Non-clean IDR reads (GPIO-046-idr-pin-level); register-DSL policies. |
Port I exposes 16 entries like every port. Pins 8..15 are never driven (`Released`) and are never read (D-GPIO-3).

Dependency: the `Drive`/`Resolved` kinds and pin nets do not exist in the code yet. The orchestrator's state lists
them under A-machine-1b. Two documents still say "GPIO uses plain bool levels" in v1: specs/architecture/scope-v1.md
and pins-and-streaming.md. This is escalated in the report, and was not decided here.

Implementer notes:
- The drive state the GPIO applies (MODER, OTYPER, ODR, PUPDR) lags the register values by one `clock` cycle
  (GPIO-042-drive-timing). Keep it as model fields that a `ClockTimer` sets. Register reads return the written values at once.
- IDR timing (GPIO-047-idr-sampling-delay): reading `pin_level` at the read instant meets "new level from 1 cycle after the change". A
  read in the same instant as a change returns the old value (OPEN-T-GPIO-1, decided 2026-10-20): reading the
  `pin_level` input at the read instant gives exactly that, since the net delivers in the commit phase.
- Reset (GPIO-015-reset-input): the reset reaction is `*self = Self::new()`, which also resets the applied drive state, so the
  reset drives appear at the reset instant (no `ClockTimer`).
- PUPDR = 11 (GPIO-045-pull-drive): no pull (`Released`) in every mode (CONFLICT-GPIO-09, decided 2026-10-20).
