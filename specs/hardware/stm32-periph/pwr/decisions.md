# PWR decisions

The reconciler's decisions on later behavior questions about the PWR spec.

## Later behavior questions
### Input sampling of the reactive model (2026-11-13)
Question: when does each input take a change, once a reaction across models lands at least one instant later
(spec.md "Ports", [input sampling](../README.md#input-sampling))?
- `reset`: framework-sampled on the root clock with `k = 1`, so the reset instant of PWR-012-system-reset and
  PWR-013-cr3-reset-fsten is 1 ps after the line asserts ([input sampling](../README.md#input-sampling)). Source: the
  reset path has no clock [RM0456 r7 §11.3.2 Fig. 37 p.484]; an asynchronous path is sampled on the root clock with
  `k = 1` (`specs/planned/reactive-state/promises.md`, "Inputs and streams"). No requirement text changes. Tests it
  moves: none; `pwr_012_system_reset_values`, `pwr_012_reset_drops_pending_transition` and
  `pwr_013_cr3_on_system_reset` read after the reset.

### Reset kinds (2026-11-14)
Question: the register list marks `survives(System)` on `CR3.FSTEN`, `SR.SBF`, `BDCR1`, `BDCR2`, and `BDSR`, but a
`#[model]` with `survives` needs two or more reset kinds, and the spec named one reset input. Which reset clears each
of these, and does the PWR need a second reset input?
- Decision: two reset kinds, `System` (the `reset` input) and `Backup` (a new input `backup_reset`, the backup domain
  reset). A power-on reset is the model's build.
  - `CR3.FSTEN`: power-on only [RM0456 r7 §10.10.3 p.449]; survives `System` and `Backup`.
  - `SR.SBF`: power-on or CSSF only [§10.10.15 p.462]; survives `System` and `Backup`.
  - `BDCR2`: power-on reset value, "System reset: not affected" [§10.10.10 p.457], not in the list of §11.3.3;
    survives `System` and `Backup`.
  - `BDCR1`: "Backup domain reset value", "System reset: not affected" [§10.10.9 p.456]; the backup domain reset
    affects PWR_BDCR1 [§11.3.3 p.485]; survives `System`.
  - `BDSR`: "Backup domain reset value", "System reset: not affected" [§10.10.17 p.463]; survives `System`.
  - Every other register survives `Backup`: the backup domain reset affects the LSE, the RTC, the TAMP, the backup
    registers, RCC_BDCR, and PWR_BDCR1 only [§11.3.3 p.485].
- Old override text: `survives = ["System"]` on the five entries. New: as listed, plus `survives = ["Backup"]` on
  every other register (`regs/pwr.overrides.toml`).
- New requirements: PWR-035-system-reset-keeps (what the system reset keeps of the backup registers; PWR-013 keeps
  FSTEN) and PWR-036-backup-domain-reset (the input and what it clears). Tests:
  `pwr_035_system_reset_keeps_backup_registers`, `pwr_036_backup_reset_clears_backup_registers`,
  `pwr_036_backup_reset_keeps_the_rest`.
- RCC: its spec has no backup domain reset output; BDRST is a stub of RCC-086-bdcr-controls in the acceptance-boot
  scope the human set. Driving `backup_reset` from BDRST changes that scope, so it goes to the human; until then the
  board leaves `backup_reset` unwired (released), and a BDRST write does not clear `BDCR1`.

### PWR-003 as a behavioral test (2026-11-14)
Question: `pwr_003_bus_clock_gate` checks `<Pwr as Peripheral>::BUS_CLOCK`, which a `#[model]` cannot express.
- Decision: the requirement holds unchanged; its test checks the behavior the requirement names instead of the
  declaration: while `bus_clock` is off, a read gives 0, a write is ignored, and neither is a bus error; when the clock
  runs again, the registers answer with the value from before. Source: RM0456 r7 §11.4.24 p.503 ("When the peripheral
  clock is not active, read or write accesses to the peripheral registers are not supported") with the chip-wide
  off-rule `bus::GATE_OFF` that PWR-003-bus-clock-gate names. Old test: the gate's input index and
  `GateOff::ReadZeroIgnoreWrite` = `bus::GATE_OFF`. New test: the accesses, read one `hc` after each clock change; it
  needs a harness that applies the gate, as `sim_machine::Harness` does.

### PWR-031 on a first write to a read-only register (2026-11-14)
Question: the registers of PWR-031-other-svd-registers move to the register list's `unmodeled` mark, which warns on
the first read or write of each register. The old model has no write path for `BDSR` and `WUSR` (every field
read-only), so a write to them did not warn. Which is right?
- Decision: the requirement holds unchanged; a write is an access, so the first write warns even when it changes no
  bit. Source: PWR-031's text ("When software first accesses such a register, the PWR shall record one trace warning
  `Unmodeled{offset}`") and the Default Stub rule it cites ([peripheral model](../../../../legacy/specs/architecture/peripheral-model.md#default-stub):
  "The first access to each register raises one `Warning::Unmodeled { offset }`"); RM0456 r7 §10.10.17 p.463 and
  §10.10.18 p.464 (BDSR and WUSR fields `r`) and the SVD (fields `ro`): the write stores nothing. The old model's
  silence was an untested gap, not a requirement.
- New test: `pwr_031_first_write_to_read_only_register_warns` (tests.md). It fails on the old model, which does not
  warn at the write.
- Storage is enough for every register the mark covers: no requirement gives them behavior beyond storage under
  their field modes and their `survives` keys. BDCR1 and BDSR return to 0 at a backup domain reset and BDCR1, BDCR2,
  BDSR, and SR.SBF keep their values through a system reset (PWR-035-system-reset-keeps,
  PWR-036-backup-domain-reset): the reset keeps the bits of a register's `survives` kinds whatever its `unmodeled`
  mark, and no reset clears the first-access marks. The hardware-set flags (SR.SBF/STOPF, BDSR, WUSR) stay at their
  reset value 0 in v1 (spec.md "Scope").

### The tests on `Harness` and the reset instant (2026-11-14)
Question: the PWR tests move from `PeripheralHarness<Pwr>` to `sim_machine::Harness` with port handles of the
description `Pwr::default()`. Is each change an API move, and which test reads in the reset's own instant?
- Decision: every change of the fixture of `tests/pwr/` and of `tests/pwr_backup_reset.rs` is an API move: the same
  accesses, drives, and expectations, with handles instead of `h.ports()`, `Reply::into_result()` on an access, and
  warnings without instants. One test reads in the reset instant: `pwr_012_system_reset_values` checks the instant of
  the fall of `dbp`, which the "Input sampling" entry above missed.
- Old text (spec.md "Ports", `reset` row): "The tests of `tests/pwr/` read after the reset: unchanged." New text:
  "Tests it moves: `pwr_012_system_reset_values` (the fall of `dbp`, 1 ps after the line asserts); the other tests of
  `tests/pwr/` read after the reset." No requirement text changes.
- Old test: the fall at `t_r - HC_PS`, the instant `reset` asserts. New test: at `t_r - HC_PS + 1`. Source: PWR-012's
  timing is the reset instant, which is the delivery, 1 ps after the line asserts
  ([input sampling](../README.md#input-sampling)).

### Two reset lines in one instant (2026-11-14)
Question: the generated `reset(kind)` makes every input that doesn't survive `kind` join its source again, which
drops a change of that input not yet taken. A system reset would then drop a `backup_reset` change of its instant,
and a backup reset a `reset` change. Does the PWR take both resets?
- Decision: yes. RM0456 r7 names three types of reset [§11.3 p.483], each with its own sources and its own effect
  [§11.3.2 p.484, §11.3.3 p.485], and states no exception for the other type; a VDD power-on after VDD and VBAT were
  off is a source of both. The model marks the `reset` line `survives(Backup)` and the `backup_reset` line
  `survives(System)`.
- Old text of PWR-036-backup-domain-reset: "... and keep every other register, its pending transitions, and `dbp`."
  New text adds: "When `backup_reset` and `reset` assert in the same instant, or one of them in the reset instant of
  the other, the PWR shall take both resets." The cite adds §11.3 p.483 and §11.3.2 p.484.
- New tests: `pwr_036_both_resets_in_one_instant`, `pwr_036_system_reset_in_the_backup_reset_instant`,
  `pwr_036_backup_reset_in_the_system_reset_instant` (`tests/pwr_backup_reset.rs`). Without the `reset` line's mark
  the second fails; without the `backup_reset` line's mark the first and the third fail.

### The register list's citation (2026-11-14)
Question: the sources line and the cite of PWR-031-other-svd-registers name the generated stub table `PWR_REGS` of
`u585_stubs.rs`, which the generated Default Stubs no longer hold (PWR is a modeled peripheral, so `regs/stubs.toml`
leaves it out). What holds the SVD register list the requirement cites?
- Decision: the generated register list `pwr_regs` (`crates/sim-periph-stm32/src/regs/pwr.rs`, `./x regs` from the SVD
  and `regs/pwr.overrides.toml`). Its 38 registers are the SVD's, and the ones it marks `unmodeled` are exactly
  PWR-031's offsets 0x00, 0x04, 0x14-0x24, 0x30-0x38, 0x40-0x94. No requirement text and no test changes.
- Old text (sources line): "also the generated stub table `PWR_REGS` in `crates/sim-periph-stm32/src/u585_stubs.rs`".
  New text: "also the generated register list `pwr_regs` in `crates/sim-periph-stm32/src/regs/pwr.rs`, from the SVD
  and `regs/pwr.overrides.toml`".
- Old cite of PWR-031: "crates/sim-periph-stm32/src/u585_stubs.rs `PWR_REGS`". New cite: "crates/sim-periph-stm32/src/
  regs/pwr.rs `pwr_regs` (the registers marked `unmodeled`)".

### One behavior per requirement in PWR-036 (2026-11-16)
Question (RB-SPECTXT): PWR-036-backup-domain-reset states three behaviors (the input, what its reset clears and
keeps, and the rule for both resets in one instant), and its note calls driving the line from BDRST "a scope question
to the human", which the human has decided: backlog item `A-rcc-backup-reset` (`specs/backlog/soc-boot.md`).
- Decision: split, keep every behavior. PWR-036 keeps the input and its reset in one event sentence; the same-instant
  rule becomes PWR-037-two-resets-instant, with the cite of
  [Two reset lines in one instant](#two-reset-lines-in-one-instant-2026-11-14) (§11.3 p.483, §11.3.2 p.484, §11.3.3
  p.485, checked against RM0456 r7). Its three tests move to the new ID: renamed `pwr_036_*` -> `pwr_037_*`, the
  failure messages name PWR-037-two-resets-instant; stimulus and expected values unchanged.
- Old text of PWR-036: "The PWR shall have a reset input `backup_reset`, the backup domain reset. When `backup_reset`
  is asserted, the PWR shall restore `BDCR1` and `BDSR` to 0x0000_0000 and keep every other register, its pending
  transitions, and `dbp`. When `backup_reset` and `reset` assert in the same instant, or one of them in the reset
  instant of the other, the PWR shall take both resets." Note: "Driving it from BDRST is a scope question to the
  human (decisions.md, "Reset kinds")."
- New text of PWR-036: "When the reset input `backup_reset`, the backup domain reset, is asserted, the PWR shall
  restore `BDCR1` and `BDSR` to 0x0000_0000 and keep every other register, its pending transitions, and `dbp`." Its
  cite drops §11.3 p.483 and §11.3.2 p.484, which move to PWR-037. Note: "Driving it from BDRST is the backlog item
  `A-rcc-backup-reset` (`specs/backlog/soc-boot.md`; decisions.md, "Reset kinds")."
- New requirement PWR-037-two-resets-instant: "When `backup_reset` and `reset` assert in the same instant, or one of
  them in the reset instant of the other, the PWR shall take both resets."
- Tests: `pwr_036_both_resets_in_one_instant`, `pwr_036_system_reset_in_the_backup_reset_instant`, and
  `pwr_036_backup_reset_in_the_system_reset_instant` become `pwr_037_both_resets_in_one_instant`,
  `pwr_037_system_reset_in_the_backup_reset_instant`, and `pwr_037_backup_reset_in_the_system_reset_instant`
  (`tests/pwr_backup_reset.rs`); tests.md and the doc comments of `src/pwr.rs` follow.

### PWR-003 behind the RCC's gate (2026-11-20)
Question (part 4.13b2): the model's own bus-clock gate (`#[bus_clock]`, `GateOff`, `bus::GATE_OFF`) is gone; a
peripheral's bus clock gates it through the RCC's gate, memory access middleware in front of the peripheral
(specs/architecture/memory-access.md; specs/planned/reactive-state/promises.md "An access to a target whose bus
clock is gated never reaches it"). `pwr_003_bus_clock_gate` switched the PWR's `bus_clock` input in a one-model
harness and fails: the PWR no longer gates itself. What do PWR-003 and its test say now?
- Decision: the requirement keeps its ID and its intent (the PWR's registers can't be reached while `PWREN` keeps
  `pwr_hclk` off: reads 0, writes ignored, no bus error, values and `dbp` kept); it names the RCC's gate as what
  answers, and the gating instants of RCC-111's lines (RCC-112-extra-enable-latency, RCC-113-extra-disable-latency)
  instead of RCC-051 and RCC-052, which are RCC-050's. The PWR keeps `bus_clock` as a plain clock input, the clock
  of `hc`. Source: RM0456 r7 §11.4.24 p.503 ("When the peripheral clock is not active, read or write accesses to the
  peripheral registers are not supported"), §11.8.32 pp.561-562 (PWREN bit 2), §10.4.7 p.409 (step 1); the answer
  is RCC-119-gated-access-answer (HW-CHECK, hardware-capture queue entry 38); the board places both PWR windows behind
  `Rcc::pwr_bus` (`crates/sim-board-stm32u585/src/lib.rs` `flash_and_pwr`).
- Old text: "The PWR shall have a bus-clock input `bus_clock` that gates its register window by the STM32 off-rule
  (reads 0, writes ignored, no bus error, `GateOff::ReadZeroIgnoreWrite`). The SoC wires it to the RCC output
  `pwr_hclk` (`AHB3ENR.PWREN`, RCC-111-extra-clock-gating). An unwired bus clock is off (human decision m2b-gate), so
  the board must wire this line (escalation E2)."
- New text: "While the RCC line `pwr_hclk` is off (`AHB3ENR.PWREN` = 0, RCC-111-extra-clock-gating, including the two
  cycles of RCC-112-extra-enable-latency), a bus access to the PWR's registers shall read 0 and leave every register
  and the `dbp` output unchanged, without a bus error and without a trace warning. The SoC places both PWR windows
  behind the RCC's gate of `PWREN` (`rcc.pwr_bus()`), which answers such an access itself
  (RCC-119-gated-access-answer), and wires the PWR's `bus_clock` input, the clock of `hc`, to `pwr_hclk`."
- Test: `pwr_003_bus_clock_gate` moves from `regs.rs` to `gate.rs`: the RCC and the PWR at their SVD windows in one
  harness, the PWR behind `rcc.pwr_bus()`, its `bus_clock` on `pwr_hclk`; PWREN switches the line through `AHB3ENR`
  (0x094, reset 0x8000_0000, RCC-023-other-enr-reset) instead of the test driving `bus_clock`. It keeps every old
  check (reads 0 while off, the UCPDR and DBPR writes ignored, `dbp` unchanged, the values kept, a write taking
  effect when on again) and adds the reads from reset and inside the 2-cycle latency. It fails without the gate (VOSR
  reads 0x8000 from reset). Part review fix: the two `dbp` checks compare the whole history of `dbp` since power-on
  with no change, as the old `fx.dbp_is(.., &[])` did (`h.history(&dbp)`, filtered as `Fx::dbp` in
  `tests/pwr/fixture.rs`), not its level at two instants, which would miss a rise and fall between them.
- Also changed: the Ports row of `bus_clock` (cite PWR-005 and rule 1b instead of the gate), the context diagram (the
  gate in front of the registers), and tests.md.
