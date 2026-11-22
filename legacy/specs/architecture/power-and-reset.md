# Power and reset

Crates: `sim-periph`, `sim-regs-macro`, `sim-periph-generic`, `sim-cortex-m`, `sim-board`, `sim-board-stm32u585`
Read first: [ports](ports.md)

Power and reset are plain inputs. A model declares a power input for each supply it hangs on and a reset input where
silicon has one; when a model resets and what survives is its own behavior, which its reference manual states. The
framework gives each model a generated reset: power-on is the model's build, and a model's reaction to its reset
input calls `self.reset()` or `self.reset(kind)`, which writes every cell not marked to survive the kind back to its
reset value. From outside, a model is never reset: the host, the tools, and the harness build it again.

```text
 Supply ── power ────────────────────────────────────► Sampled<Power> of the core and models
 core.sysresetreq ──► ResetController ── reset ───────► Sampled<Reset> of the core and the RCC
   (a stream item)    (held 20 us)
 RCC ── <periph>_rst ─────────────────────────────────► Sampled<Reset> of the other models

 a reaction to the reset input: self.reset() or self.reset(kind)
                                     │ in the action, through the tracked path
                                     ▼
 every cell not marked #[survives(kind)] ─► its reset value; counters 0, clock phases restarted
                                         ─► inputs rejoined from their current value, no reaction
```

The picture shows the reset wiring of a U585 board and what a model's reset does: the supply powers the core and the
models, the core's reset request drives the reset controller, whose line resets the core and the RCC, and the RCC's
peripheral reset outputs reset the other models; each model's reaction calls its generated reset.

## Concepts
- **`Power`** (`On` or `Off`, `is_on`) and **`Reset`** (`Asserted` or `Released`, `is_asserted`): value types
  with `From<bool>`. Their defaults are `Power::On` and `Reset::Released`, so an unconnected model runs.
- **Supply**: an output of a component, such as the board's `Supply` (`sim-periph-generic`).
- **`ResetController`** (`sim-periph-generic`): an item on its `request` stream input asserts its reset output
  for a hold time, in root time; a request while asserted restarts the hold time.
- **Reset kind**: an enum of a model with `#[derive(ResetKind)]`, one variant per kind of reset its hardware has; a
  single variant marks what the one reset keeps ([model](../../docs/reference/model/model.md#reset)).
- **`#[survives(kind, ..)]`**: on a cell, a `#[continuous]` method, or a port; a register field takes it from the
  register list (`survives(System)` on a field of a backup-domain register).

## How it works

### Wiring
Models declare `Sampled<Power>` and `Sampled<Reset>` inputs where silicon has them, several where a block hangs on
several supplies. A model without a power input is always on. `.to` wires supplies and reset lines in a
description like any other port. On the U585 boards, the core variant `CortexM33` (`sim-board`) wires its parts
inside:
- its `Supply`, `core.vdd`, powers the core;
- the core's `sysresetreq` stream drives its `ResetController`, `core.reset`, which holds the system reset line
  asserted for 20 µs, the minimum internal reset pulse [RM0456 r7 §11.3.2 p.484];
- the system reset line resets the core and, on the `Bench` board, the RCC; the RCC's peripheral reset outputs
  reset the other models.

Every model on a line goes into reset and leaves it at the release, so the machine needs no reset order.

### A model's reset
A model's reset is its reaction to its reset input: the generated `self.reset()`, or `self.reset(kind)` for a model
with a reset kind. The reset, in the action and through the tracked path like any other write:
1. writes every cell not marked to survive the kind to its reset value (`#[default]`, the register list's reset
   value, or `T::default()`), per register word for the field cells;
2. sets the counters to 0 and restarts the clock phases; the anchors of a surviving `#[continuous]` method
   continue;
3. rejoins every input not marked to survive from its current value, so an already high level gives no edge and
   no reaction runs for it.

What survives a reset, such as the RCC reset flags or the core's debug registers, is the model's `#[survives]`
marks, citing its reference manual. No reset touches the items a stream keeps for its receivers. The reset writes
each cell in place and allocates nothing. Every cell it writes counts as written, so the commit anchors the
`#[continuous]` methods it reset afresh and schedules the triggers and output changes from the new state.

### The core
- The core's reset kinds are `CoreReset { Cold, Warm }`. Reset asserted or power off: `RunMode::Off`. Time
  advances and nothing executes; a system reset also ends debug state.
- Power-on is a Cold reset, `CoreReset::Cold`: every field and register field of the core takes its reset value
  except the count of Debug-state exits, the one field marked `survives(Cold)`; the comparators clear
  ([debug](debug.md#breakpoints)).
- An asserted reset line is a Warm reset, `CoreReset::Warm`: the fields and register fields marked
  `survives(Warm)` keep their values. These are the debug configuration of `DHCSR`, `DEMCR.TRCENA` and the vector
  catch enables, `DFSR`, `FP_CTRL.ENABLE` and the comparators, and a power-on register initialization still due
  from a Cold reset.
- The register block sits beside the core, so no reset touches it: `R0` to `R12`, PSP, and S0 to S31 keep
  their values over a Warm reset (UNKNOWN architecturally [DDI0553 rB.z §E2.1.402 p.2080-2081]; a simulator
  choice), and the reset sequence sets the architected ones. The engine's pointer to the register block stays
  valid.
- On release the core notes its reset sequence as pending. The release is a reaction on the core, so the machine
  calls `on_event(Pending)` before the next run, and the core performs the pseudocode `TakeReset()`: it reads
  its vectors through its own `VTOR`, with vector catch `VC_CORERESET`. A core as built starts with the
  reset sequence pending.
- A reset that changes the translation configuration (the `CCR` trap bits, `EPSR.T`, `stack_limits`) flushes
  the code cache once; the reset itself doesn't.

## Details and edge cases
- A model never replaces a cell by moving values past its `DerefMut`; the clippy configuration of the model crates
  bans the methods that do ([`cells-in-place`](peripheral-model.md#invariants-not-enforced-by-types)).
- By its type an input holds only what its wire delivers or the default: it has `Deref` and no `DerefMut`, and no
  setter.
- A `Stamp` or the state a trigger's timeline reads that survives a reset keeps that trigger scheduled from the kept
  state.
- A reset of a model with no reset kind resets everything; `#[survives]` names only a kind of the model's enum.

## Guarantees
- A reset input held asserted runs its reaction once per sampled change, and the reset rejoins the input with no
  reaction, so it doesn't loop.
- A reset allocates nothing in steady state (a counting-allocator test).
- `sim-periph` `src/instance/reset_tests.rs` covers the reset from every action kind, the survivals, and the
  rejoined inputs.

## Limits
- No model drives a supply from power domains: the PWR model has no supply outputs and no VBAT switch, and the
  board supply of the U585 boards is always on.
- The reset controller doesn't model the RCC reset flags, watchdog resets, or NRST.

## Decisions
- Power and reset are plain inputs with own value types. Why: type safety, and behavior stays the model's.
- Reset kinds are the model's own, with a generated reset and `#[survives]` marks; this reverses the earlier
  decision "No framework reset" that rebuilt a model and kept state through a closure. Why: the framework-owned
  state of a model (its inputs, anchors, and samplings) resets with its cells, as on the chip; the generated reset
  writes each cell in place through the tracked path, so the framework sees every change.
- From outside a model is rebuilt from its description, never reset. Why: hardware resets arrive as inputs, and a
  rebuilt model is its power-on state.
- The system reset is wiring through a reset controller. Why: every model on the line resets and releases in
  the same instant, without a machine-side order.
- Input values stay in the model's fields, not in the instance. Why: reads cost a field access, and no
  thread-local handler context or `unsafe` is necessary.
