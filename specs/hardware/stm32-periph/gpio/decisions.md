# GPIO decisions

The reconciler's decisions for the GPIO spec, from item A-u585-periph-S4, attempts 1 and 2. These are decisions that the sources or the decided architecture settle, so they are not human items. Where the RM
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
  placeholder. The values with nothing connected are derived (GPIO-048-idr-idle-value): a pin that no external party
  drives resolves the port's own drive alone, as a net with the port as its only party would, so `IDR` reads its
  reset pull (the human's decision DP3-lone-pin; reconciler, a later behavior question, 2026-11-15).
  - Old text: "The values with nothing connected are derived (GPIO-048-idr-idle-value)." Its test was deferred: an
    unconnected pin's input kept its default, `Floating`, so every pin read its last clean level 0 and warned.
  - New text: as above. The values stay the derived ones of GPIO-048-idr-idle-value. Port A: MODER 0xABFF FFFF
    [RM0456 r7 §13.4.1 p.633] and PUPDR 0x6400 0000 [§13.4.4 p.635] put PA13..PA15 in alternate function with PA15
    and PA13 pulled up and PA14 pulled down [§13.3.1 p.624], the other pins analog, which read 0 [§13.3.12 p.629]:
    0x0000_A000. Port B: MODER 0xFFFF FEBF and PUPDR 0x0000 0100 pull PB4 up; PB3 is alternate function "in floating
    state no pull-up/pull-down" [§13.3.1 p.624], so it reads its last clean level 0, and the read warns once for pin
    3 (GPIO-046-idr-pin-level; PB3 is not analog, so D-GPIO-7 keeps the warning): 0x0000_0010. Ports C..I are
    analog: 0.
  - The test asserts the PB3 warning: the requirement names it, and GPIO-046-idr-pin-level requires it for a word read
    of a floating pin outside analog mode. It asserts no warning for port A, whose pulled pins are clean.
  - The test `gpio_048_idr_after_reset` is in tests/gpio/pins.rs.
- D-GPIO-5: the lock freezes HSLVR too (GPIO-064-locked-writes, stub). §13.3.6 p.626 opens with "The frozen registers are
  GPIOx_MODER, ..., and GPIOx_HSLVR". A later sentence in the same section omits HSLVR, and that sentence breaks off
  mid-parenthesis. The explicit list decides.
- D-GPIO-6: the pin vocabulary is [docs/reference/interfaces/pin.md](../../../../legacy/docs/reference/interfaces/pin.md) (`Drive`, `Resolved`, `DigitalLevel::read()` plus a warning
  for non-clean levels). The pin spec is signed off, and the orchestrator guidance says to keep the floating rule.
  - This replaces extraction A's `Option<bool>` pin.
  - Because `Released`/`Weak` exist, the input/analog/open-drain/pull behavior is `in` (CONFLICT-GPIO-02).
- D-GPIO-7: GPIO-046-idr-pin-level's warning clause holds only outside analog mode and only for the bits a read
  addresses (reconciler, a later behavior question, 2026-11-14).
  - Old text: "If the resolved level is not clean (floating, undefined, contention), the bit shall read the last clean
    level (initially low) and the GPIO shall emit a trace warning for that read."
  - New text: "While MODER[y] is not 11, if the resolved level is not clean (floating, undefined, contention), the bit
    shall read the last clean level (initially low) and the GPIO shall emit a trace warning for that read; while
    MODER[y] = 11 the GPIO shall emit no warning for pin y, since it samples no level of the pin. A sub-word read of
    IDR shall emit the warning only for the pins whose bits lie in the byte lanes it reads (GPIO-003-access-widths,
    policy P8)."
  - Analog term: in analog mode "The Schmitt trigger input is deactivated ... The output of the Schmitt trigger is
    forced to a constant value (0)" and "Read access to the input data register gets the value 0" [RM0456 r7 §13.3.12
    p.629]. The bit reads 0 whatever the pin, so no sampled level exists that could be unclean, and the old clause,
    read unconditionally, warned about a value the read never returns. The intent of the warning is to flag a read
    value taken from an unclean level; the restatement keeps it. The analog read of 0 itself is unchanged.
  - Lanes: the warning is the simulator's own diagnostic, so the sources are silent; the spec's rules decide. The
    clause speaks of "IDR bit y ... for that read": a byte or half-word read does not read the bits outside its lanes,
    so a warning for them flags a value the firmware never received. Policy P8 (sub-word accesses act per byte lane),
    which GPIO-003-access-widths applies, gives a sub-word access effect only in its lanes, and a warning is a read's
    effect. A word read, as `HAL_GPIO_ReadPin` does, warns for every non-clean pin outside analog mode, as before.
- D-GPIO-8: GPIO-046-idr-pin-level's lane clause gets its protected L3 test, and GPIO-047-idr-sampling-delay names the
  machine order of [instants](../../../../legacy/specs/architecture/instants.md) (reconciler RB-SPECTXT, a later behavior
  question, 2026-11-16).
  - Lanes: the test plan row "gpio_046 lanes" said "not written yet: the `IDR` view's kept warnings know no access
    lanes, a framework feature". The framework's kept warnings know the lanes of a read now (the unit test
    `a_byte_read_reads_its_lane_and_warns_for_the_pins_of_its_lane` in `src/gpio/tests.rs`). A unit test is not a
    requirement test, so the row gets its L3 test: `gpio_046_idr_lanes` in `tests/gpio_pins.rs`, the row's stimulus
    and expected values as written (D-GPIO-7; PUPDR of port C resets to 0, GPIO-012-pupdr-reset). The test checks the
    set of warnings, not their order, which the spec does not state. Old row text: "gpio_046 lanes [R] (D-GPIO-7; not
    written yet: the `IDR` view's kept warnings know no access lanes, a framework feature)"; new: "gpio_046_idr_lanes
    [R] (D-GPIO-7; `tests/gpio_pins.rs`)".
  - Order: GPIO-047 and its test row said "the bus read runs in the event rounds, the pin net delivers in the commit
    phase" and cited `builder-and-ports.md` "Instant semantics and nets", a file that no longer exists. An instant runs
    in one pass, and its commit resolves the pin nets after it ([instants](../../../../legacy/specs/architecture/instants.md)
    "Single pass", "Commit", "Pin nets"), so the behavior is unchanged: a read in the instant of the change returns
    the old level. Old text: "state values commit at the end of the instant, builder-and-ports.md "Instant semantics
    and nets"; the bus read runs in the event rounds, the pin net delivers in the commit phase"; new: "value changes
    commit at the end of the instant; the bus read runs in the instant's single pass, and the pin net resolves the
    change in the commit after it", with the citation moved to instants.md. The test row and the comment in
    `gpio_047_idr_latency` follow; no assertion changes.
- D-GPIO-9: the reserved pins 8..15 of port I (D-GPIO-3) come only from the `requires = "pins = Sixteen"` marks of
  `regs/gpio.overrides.toml`; the 104 per-instance `peripheral = "GPIOI"` field removals and the GPIOI SECCFGR reset
  override go as inert (reconciler RB-FIX6, a later behavior question, 2026-11-16).
  - The behavior is unchanged: port I builds with `Pins::Eight` (`Gpio::of`), so the fields its parameters rule out
    don't exist there and read 0 ([register DSL](../../../../legacy/specs/architecture/register-dsl.md#overrides)), which is
    what the removals stated. `svd2regs` doesn't count the bits of a field with `requires` as a reset difference, so
    the SVD value 0x0000_FFFF [STM32U585.svd, DFP 3.2.0] gives port I the RM value 0x0000_00FF [RM0456 r7 §13.4.13
    p.641] without the override. `./x regs` leaves `src/regs/gpio.rs` byte for byte unchanged without the entries.
  - Old text: 104 entries `peripheral = "GPIOI"`, `remove = true` for the pin 8..15 fields MODE, OT, OSPEED, PUPD, ID,
    OD, BS and BR (BSRR), LCK, AFSEL, BR (BRR), HSLV, and SEC; and `peripheral = "GPIOI"; reg = "GPIO_SECCFGR";
    reset = 0x0000_00FF`. New text: none; the comment above the `requires` entries states the port I SECCFGR reset
    value and its source.

## Ports
The ports, bound to the [model API](../../../../legacy/specs/architecture/ports.md).

| Port | Kind | v1 | Notes |
|---|---|---|---|
| `clock` | `Input<Clock>` | in | RCC `gpioa_hclk` (one per port: `gpiob_hclk`, ...). It doesn't gate the port's window: the RCC's gate `rcc.gpioa_bus()` (one per port) in front of the window follows the same line (RCC-054-board-clock-wiring, RCC-119-gated-access-answer; revised 2026-11-20, part 4.13b2, when the model's `#[bus_clock(GATE_OFF)]` went). It is the cycle base of the drive lag (GPIO-042-drive-timing): the lag is a `Step`, no `ClockTimer`; a write keeps the port clock of its instant. |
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
