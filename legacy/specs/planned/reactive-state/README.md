# Reactive state

Status: signed off by the human in the design discussion; four design reviews applied ([decisions](decisions.md))
Item: `A-reactive-state`
Crates: `sim-types`, `sim-time`, `sim-periph`, `sim-regs-macro`, `sim-svd`, `sim-machine`, `sim-machine-macro`,
`sim-engine`, `sim-iface`, `sim-periph-stm32`, `sim-periph-generic`, `sim-cortex-m`, `sim-board`,
`sim-board-stm32u585`, `sim-board-armcm33`, `sim-gdb`, `sim-harness`, `sim-semihost`, `sim-profile`,
`oracle-unicorn`, and `sim-docs-tests`
Read first: [promises](promises.md), [model reference](docs/reference/model/model.md),
[failed approaches](../../../FAILED_APPROACHES.md) (the entries on lazy time conversion and clock changes)

Firmware repeats a few register patterns millions of times: a status flag polled until hardware sets it, a time base
read in a loop, status re-reads in an interrupt handler, and GPIO writes in a bit-banged bus. On the baseline a P2
time-base read costs about 1 180 Ir, a P1 status poll about 460 Ir, a P3 status read in a handler about 490 Ir, and a
P4 GPIO write about 610 Ir (pattern workloads in [tools/bench/README.md](../../../tools/bench/README.md)); a plain
memory load costs about 9 Ir. The cost comes from a model call per access and from work the framework repeats without
a change of state. This design replaces the peripheral model's interface and the machinery behind it with one
framework: model state in tracked cells, views memoized under red-green tracking, time as timelines, one wire
primitive for connections, memory access middleware on an access path built from interconnects, and transfers run by
the framework in bulk. A register read that changes nothing costs as much as a memory access at a constant address
and no model call at a run-time address, or, for a value known in advance over time, a shadow with an expiry; only
accesses with an effect call a model.

```text
 ┌──────────────────────────────────────────────────────────────────────────┐
 │ 6 caches       MemoryCacheMiddlewareMut, CacheRoute, BlockAnswer, refill │
 ├──────────────────────────────────────────────────────────────────────────┤
 │ 5 transfers    TransferMaster, Transfer, Link, Progress, bulk loop       │
 ├──────────────────────────────────────────────────────────────────────────┤
 │ 4 access path  interconnects, memory access middleware, Route, Latency   │
 ├──────────────────────────────────────────────────────────────────────────┤
 │ 3 model, ports #[model], Effects, reset kinds, Sampled, Polled, .to      │
 ├──────────────────────────────────────────────────────────────────────────┤
 │ 2 time         Instant, Timeline, Seek, Clock, Counter, Step, Latch      │
 ├──────────────────────────────────────────────────────────────────────────┤
 │ 1 cells        State<T>, read recorder, red-green memoization, entries   │
 └──────────────────────────────────────────────────────────────────────────┘
```

Each layer builds on the ones below it, and each is one phase:
- **cells**: every piece of model state is a tracked cell (`State<T>`); the read recorder records what a view or an
  action reads, and red-green memoization keeps a result until a cell it read changes.
- **time**: `Instant` is a count of the root clock; a value over time is a `Timeline` (value at an instant, next
  change); clocks and counters are framework timelines.
- **model, ports**: a model is a `#[model]` module with a description; ports are `pub` fields and `pub fn`
  outputs; inputs are sampled or polled; `.to` makes a wire.
- **access path**: interconnects route every master's accesses through memory access middleware to a target;
  latency and stalls are part of the answer.
- **transfers**: masters that move data on their own offer a `Transfer`; the framework runs its beats per beat or in
  bulk and reports `Progress`.
- **caches**: a cache is cache middleware, a transfer master, and a register target; a per-block check keeps its
  timing cheap for generated code.

## What it replaces
The framework replaces, as a whole, these mechanisms and the parts of `specs/architecture/` and `specs/planned/`
that describe them:
- **State and caching:** the register blocks' storage, the register hooks and memoizing methods, announce
  and collect of outputs, and the route cache's per-slot generations.
- **Time:** time functions (rising steps, filters), `Trigger` fields, clock epochs and lines, and the name `SimTime`.
- **Models:** the public model struct and `#[derive(Peripheral)]`, model constructors, `Sys<Self>`,
  `Warning::Model(&'static str)`, the models' reset code (`Sys::reinit`, `reinit_keeping`, and
  `CortexM::keep_over_warm_reset`), and the decision "No framework reset" of
  [power and reset](../../architecture/power-and-reset.md).
- **Ports and wiring:** the output syntax (`#[output]`, `Output<K>` and `emit`, `OutputArray`), event kinds and
  `Strobe`, `StateBuffer`, `Input<K>` and `get()`, event inputs, `InputRequest<V>`, `#[input(when)]`, `Handle<M>`,
  `Part<M>`, event rounds, and the `Net` trait with its net timers.
- **Access path:** the eight element traits, `bus_policy` and the register-policy layer,
  `#[register_hooks(check)]`, `AddressSpace`, segments and `BusMaster::of(..).only(..)`, the `Timing` trait, latency
  booking (`Book`), and the bus-wait handling of the generic path.
- **Transfers:** `bus: &mut dyn Bus` in handlers, deferred writers and `#[catch_up]`, the closed form of DMA beat
  batching, beat and slot-by-slot list catch-up, the GPDMA per-slot arbiter and offers, the special handling of
  peripheral RAM windows, the core's own memory accesses in exception entry and return, and the debugger's bus access
  path.
- **Caches:** the ICACHE model's register-only form.
- **Tests:** `PeripheralHarness` with its fake bus.

## Steps
Six phases, in order, each a checkpoint of one workspace that merges once; [phases](phases.md) lists them.

## Reading order
1. This file, then [promises](promises.md): what the framework guarantees.
2. The user docs in their published form, in this order:
   [model](docs/reference/model/model.md), [ports](docs/reference/model/ports.md),
   [time](docs/reference/model/time.md), [memory access](docs/reference/model/memory-access.md),
   [transfers](docs/reference/model/transfers.md), [testing](docs/reference/model/testing.md), then the guide
   [write a peripheral model](docs/guides/write-a-peripheral-model.md) and the interface pages
   [pin usage](docs/reference/interfaces/pin-usage.md) and [UART introduction](docs/reference/interfaces/uart-intro.md).
3. [Phases](phases.md): the seven phases, each with its scope, size, the phases it needs, and its checkpoint.
4. [Decisions](decisions.md): every decision with its reason.
5. [Invariants](invariants.md): the named exception, the contracts the oracle tests cover, and the existing
   exceptions each phase removes or changes.
6. [Hardware facts](hardware-facts.md): the cross-cutting analysis facts and the pattern catalog A to K.

## Files
- [README.md](README.md): status, what and why, the layers, what the framework replaces, the steps, and the
  reading order
- [promises.md](promises.md): semantics, equivalences, cost promises, and limits
- [phases.md](phases.md): the seven phases, each with its scope, size, the phases it needs, and its checkpoint
- [decisions.md](decisions.md): the decisions D1 to D21, G1 to G8, R1, R3, R4, R5, R8, R9, R12, V1 to V4, H1, H3,
  H4, and `DR4-master-ports`, each with its reason
- [invariants.md](invariants.md): invariants not enforced by types
- [hardware-facts.md](hardware-facts.md): masters, reach, middleware, bus matrix, error responses, and the pattern
  catalog A to K with costs
- [docs/reference/model/](docs/reference/model/model.md): `model.md`, `ports.md`, `time.md`, `memory-access.md`,
  `transfers.md`, and `testing.md`, the model reference in its published form
- [docs/guides/write-a-peripheral-model.md](docs/guides/write-a-peripheral-model.md): TIM6 end to end with a harness
  test
- [docs/reference/interfaces/](docs/reference/interfaces/pin-usage.md): `pin-usage.md` and `uart-intro.md`, the
  changed parts of the pin and UART interface pages
