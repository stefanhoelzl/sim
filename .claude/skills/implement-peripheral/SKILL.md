---
name: implement-peripheral
description: Implement one STM32U585 peripheral model against its spec and L3 tests, with the #[model] module, the register DSL, the ports, triggers, and timelines of the peripheral model. Use when the plan's part builds a peripheral model.
---

# implement-peripheral

Read first: [model](../../../docs/reference/model/model.md), [ports](../../../docs/reference/model/ports.md),
[time](../../../docs/reference/model/time.md), [testing a model](../../../docs/reference/model/testing.md),
[peripheral model](../../../specs/architecture/peripheral-model.md),
[register DSL](../../../specs/architecture/register-dsl.md), [laziness](../../../specs/architecture/laziness.md).

## Steps
1. Read the spec, its conflict list, and the tests. Then read the matching `FAILED_APPROACHES.md` entries.
2. Run the tests to see the starting failures: `./x env cargo nextest run -p <crate> [<filter>]`.
3. Build the model on the peripheral API, requirement by requirement, and run the tests after each.
4. On each failure, use `triage-divergence`. Fix the model, never the test.
5. Check that an unused peripheral costs nothing: no trigger watched and no input sampled while idle.

## Building a model
- **Structure:** one `#[model(regs = <x>_regs)]` module with the description, a `pub struct` named after the
  peripheral whose fields are the parameters, and the private `Model` with the cells, the ports, and the methods.
  `regs` is optional for a model without registers. A two-valued parameter, an erratum switch included, is an enum.
- **Registers** come from the SVD-generated register list. Each field and each register has at most one `#[read]` and
  one `#[write]` method; a field with neither is storage, a field cell such as `*self.cr1.ue`. A read takes `&self` when
  pure, and `&mut self` only for a read with effects. A write method stores into the cells when it decides to; it takes
  its write request (`FieldWrite<R, V>` for a field, `<Desc><Reg>Write` for a register; `req.written()`) only where the
  write matters. The field write methods of one register write see the values from before the write; a register write
  method sees its own stores.
- **Inputs:** a `Sampled<T>` field, with `#[sampled(clock = .., edges = k)]` where the spec names a synchronizer, and an
  optional `#[on(x)]` reaction that takes `change: &Change<T>`; a `Polled<T>` field where the model reads the source
  when it needs a value. A guard `when = ..` decides when the input matters.
- **Outputs:** a value output, such as an IRQ, is a `pub fn` computed from state, never set by hand; a DMA request is a
  `Requester<DmaRequest>` connector. Occurrences are items of a `Stream<T>` field, appended with `push`. A model never
  asks for a block exit: an IRQ line change ends the block by itself.
- **Time:** describe time-dependent state as timelines over `#[continuous]` clocks and counters, `Stamp` cells, and
  latches; react to a timeline's change with `#[on(<timeline>)]`, not by polling. An action asks a timeline for its
  value now with `fx.value(&timeline)`; a model never reads the instant. A model takes no `bus` parameter: GPDMA's
  engine, which masters the bus, is the one interim exception.
- **Effects:** an action takes `fx: &mut Effects` for warnings, `fx.warn(w)` with a variant of the model's
  `#[derive(ModelWarning)]` enum, and for `fx.value`. A view takes `fx` only to warn.
- **Reset:** a reaction to the reset input calls the generated `self.reset()`, or `self.reset(kind)` with a
  `#[derive(ResetKind)]` enum; mark what survives with `#[survives(kind)]` and cite the reference manual.
- **State** lives in cells of `Model`, serializable and snapshot-safe, with no host handles.
- **Helpers:** use the shared ones, such as counters and FIFOs, instead of local copies.

## Laziness
For every trigger and every sampled input you watch, name the observer that exists then: an enabled interrupt or DMA
request, a connected and consumed output, a filter with a consumer. If the only observer is a software read of a status
flag, a counter, or a busy bit, don't watch it: make the flag a timeline over the recorded instant, which the read
evaluates. Let the guard turn true when the enable bit or port appears.

Do no work per cycle, tick, bit, beat, or character that a closed-form catch-up can do. A multi-step transfer watches
one change for the next observable instant, and register reads, other masters' accesses, and input changes catch it
up first. A remaining eager step carries `// eager: <reason, spec ID>`.

## Avoid
- Test values or test names in `src/`, or branches that exist only to satisfy a test.
- `todo!`, `unimplemented!`, placeholder returns, silently ignored writes to modeled fields, swallowed errors.
- References between models: use ports.
- Moving values past a cell's `DerefMut` (no `mem::swap`, `mem::replace`, `mem::take`, no slice swap, rotate, or
  reverse), or replacing a cell or the model by assignment of a framework type: a model resets itself through its
  generated reset.
- Storing a copy of a clock: a clock input holds the anchored clock; build counters from `*self.clk` in a
  `#[continuous]` method.
- Changes to the peripheral API. If it can't express a behavior, stop and report it.

A test or spec you think is wrong goes in your report, with the requirement ID and a citation.
