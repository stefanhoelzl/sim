# MMIO path

Crates: `sim-periph`, `sim-machine`, `sim-time`, `sim-regs-macro`, `sim-cortex-m`, `sim-periph-stm32`
Read first: [Machine description](machine-description.md), [memory access](memory-access.md)

A CPU access to a peripheral or core register takes one of two paths. The generic path walks the placement's
path: the elements in front of the window, the bus-clock gate, the register-policy layer, and the model. The
routed path skips everything that is known to pass the access unchanged and makes one dynamic call into the
model's instance, with the model's register functions inlined behind it. The route cache decides which path an
access takes: for an access key it keeps the answer the access path gave the first time. Both paths call the
same register functions and book the handler the same way, so they give the same results. Each part is a
separate layer, composed by generics and inlining.

```text
 generated code ─► trampoline ─► RunEnv::access ─► System::cpu_access
                                                      │ RouteCache::find(key)
              ┌───────────────────────────────────────┴───────────────┐
              ▼ route: register of a window                            ▼ no route (cold)
   routed: slot borrowed in place                       generic path: Request built
   counters.mmio += 1                                   front elements (for example ApbBridge)
   instance.routed_read / routed_write ◄─ one dyn call  bus-clock gate (off-rule)
     touch ─► MappedMemory fn ─► after                  PolicyLayer: decode, check, warn, RazWi
              │                                         instance.read / write ◄─ one dyn call
              ▼                                         Watch (taps)
   Served { value, handled } ─► block-end rule of the path ◄───────────┘
```

## Concepts
- **`MappedMemory<M>`** (`sim-periph`): one constant table per model type, `Peripheral::MAPPED`: `locate`
  (decoding under the model's register block and policy), `check` (the model's access check, if any), and the
  register functions `read`, `read_pure`, `write`, and `peek`. `#[register_hooks]` generates it. The register
  functions get only clean accesses to a real register, decoded as an `Access`.
- **`PolicyLayer`** (`sim-periph`): the register-policy layer in front of every register window. It decodes the
  access, refuses what the policy refuses, answers offsets without a register under `RazWi` (read 0, write
  ignored), raises the policy warnings (`Warning::Unmapped`, `Warning::SubWordAccess`), and passes every other
  access to the model. It knows no chip rule.
- **`Instance<H>`** (`sim-periph`): the trait of one model in its slot, with all slot operations and the register
  accesses `read`, `write`, `access_check`, `routed_read`, and `routed_write`. The typed implementation,
  `InstanceOf<M>`, is private; `sim_periph::instance()` makes a `Box<dyn Instance<H>>`.
- **Host family** (`Host`, `RegisterHost`, `BusHost`): what an owner lends a handler. A register access gets a
  `RegisterHost`, which has no bus; timer handlers, input reactions, and catch-ups get a `BusHost`. `Env<'a, R>`
  is generic over its host, so every host call in an instance is static. `StandInHost` (`sim-periph`) is the host
  of the harness and of stand-in machines in tests: a fake bus, the order counter, its own clock lines, and no
  booking.
- **`MachineRegisterHost`** and **`MachineBusHost`** (`sim-machine`): the machine's hosts. `MachineRegisterHost`
  books handlers (`touch`, `after`) and grants deferral.
- **`RunClock`** (`sim-time`): the start times of the cycles of one run, made once at the run's start, so the time
  of an access is a few integer operations.
- **Route cache** (`RouteCache`, `sim-machine` `route.rs`): the keyed view of the engine cache for the CPU's slow
  path ([memory access](memory-access.md) has the engine cache's entries, views, and invalidation).
- **Key** (`route::Key`): the address, the width, and the direction always, plus the values of the attribute
  kinds the learned answers read (privilege, access kind). The CPU's master, security domain, and debug
  attribute are fixed on this path, so the key leaves them out.
- **Route** (`route::Route`): the learned answer of a key, an `Answer` plus the master cycles the path adds (0: no
  front holds a `Timing` element). The answers:
  - `Answer::Call { slot, access }`: the slot of the window's model and its `RouteAccess`, the offset in the
    window and the decoded register access;
  - `Answer::Host { delta, writable }`: guest memory;
  - `Answer::Fault` and `Answer::Silent`: a gated window's off-rule.
- **Dependency** (`Deps`): the slots whose answers can change (`Until::Change`), such as a window's bus-clock
  gate, a deferred writer, or the Watch. Each entry records the generations it was learned at.
- **`Served`**: the answer of a register access, its value and whether a handler ran that can have changed the
  model (`handled`; false for a pure read).

## How it works

### The route cache
1. `System::cpu_access` makes the key and looks it up before it builds any access object.
2. On a miss (`Known::Nothing`: the first access, or a dropped entry), the generic path builds the `Request`,
   runs the access, and asks `route_of` for the key's route; the cache keeps the answer, or that the key has none
   (`Known::Generic`).
3. On a hit with `Answer::Call`, the routed path runs. `Answer::Host`, `Answer::Fault`, and `Answer::Silent` are
   answered at once, without a call. A key without a route takes the generic path.

A key gets a route only where nothing on the path does anything to the access except the answering target:
- every element in front of the window passes it unchanged (`Front::learn`);
- the window's register-policy layer is transparent for it (`PolicyLayer::route`: a register, no policy warning,
  no answer of its own);
- no tap wants the access.

The core's own window (slot 0) is routed like any other window. Behind a bus-clock gate, the route is the gate's
answer as of now: the register access while the clock runs, the off-rule while it is off. The gate's slot is a
dependency of the entry, so a clock change drops it.

Invalidation:
- A generation bump of a slot drops the entries that depend on it before the next lookup, through the cache's
  reverse index. A hit compares nothing.
- A restore replaces the slots: the one funnel `System::tables_changed` forgets every route and every learned
  entry, and the pages of guest memory learn their page view again. The cache stays on or off as it was.
- A deferred writer's covered ranges are no routes: after a restore, the writer's ranges are decided again
  (`Instance::relink`).

### The generic path
For each access to a window, in order:
1. The elements of the placement's front act, for example the STM32 `ApbBridge` on an APB segment, which widens a
   sub-word access and raises its own `SubWordAccess` warning ([memory access](memory-access.md)).
2. The window's bus-clock gate: while the clock is off, the window answers by its off-rule, and the model sees
   nothing. Otherwise the access counts in `counters.mmio`.
3. The register-policy layer (`PolicyLayer::access`):
   1. If the model is out of its slot, because its own handler runs, the answer is `BusError::Denied` and
      nothing else runs.
   2. `locate` decodes the access; its refusal is the answer.
   3. For a model with an access check, if the offset has no register or the access raises a warning, the
      layer asks the check first.
   4. A policy warning goes into the machine's warning log at once, with the access time and the window's slot.
   5. An offset without a register is answered here: read 0, write ignored. Any other access goes to the model.
4. The model's register function runs through `Instance::read` or `Instance::write`, the one dynamic call.
5. The Watch, the machine's one Observe step, shows the access to any tap.

### The routed path
On a route to a register, `routed` in `sim-machine`:
1. returns `None` (generic path) if the slot is a deferred writer or out of the table;
2. counts the access in `counters.mmio`;
3. builds `Mmio { offset, size, now, attrs }` with the time from the `RunClock`;
4. borrows the instance in place, from the slot table or, for the core's window, from the run's context, and
   calls `routed_read` or `routed_write` with a `MachineRegisterHost`.

Inside the instance the call is static: `touch`, then `read_pure` (a pure answer returns without booking), else
`read` or `write`, then `after`.

The generic path and the instance's handler entries are the same code for both paths; only the steps in front
of the model differ.

### Block end
After a slow-path access, the block ends by the rule of its path ([core and machine](core-machine.md)):
- Generic path: a handler produced outputs, a non-pure handler of the core ran, or something is now due before
  the run's deadline (`System::ends_block`).
- Routed access to a peripheral window: only if the access was not pure and the agenda's wake time is before the
  deadline. Every `Agenda::set` lowers the wake time, and produced outputs set it to zero, so the one compare
  sees every change.
- Routed access to the core's window (slot 0): every non-pure access ends the block and marks the core changed;
  pure reads (`ICSR`, `CPUID`, `SysTick` `CVR`, `CYCCNT`) do not.
- A pure read never ends the block: it booked nothing.
- Helpers are not routed: a helper ends the block when the instruction set marks it as one that may make work
  due.

### Time of an access
`System::begin_run` makes the run's `RunClock` once, with a bound of the run's budget plus `RunClock::OVERRUN`
(2^32 cycles). Up to the bound, the time of cycle `n` of the run is integer arithmetic without checks. Beyond it,
or without a `RunClock`, `System::access_time` falls back to the processor clock, in a cold function. Both give
the same instant.

## Details and edge cases
- **Core window.** The core's PPB window has the same layer: the PPB uses `RazWi` with a warning for its
  unmodeled parts, `LanesSilent`, and an access check that refuses unprivileged accesses, also at offsets
  without a register. Clean PPB accesses are routed; unmapped offsets take the generic path, where the layer asks
  the core's check first. During the core's own call (exception stacking, for example) the core is out of its
  slot, so the layer answers `Denied` before any check, answer, or warning.
- **Accesses the layer answers** (`RazWi`, refusals) run no handler: no `touch` or `after`, no instant of their
  own, and no block end. They still count in `counters.mmio`.
- **Access checks** must not depend on deferred-writer state: the layer asks the check on the model in its slot,
  before any catch-up.
- **Deferred writers.** A route to a slot that is a deferred writer at the time of the access is not taken: the
  access runs the generic path, because the writer's catch-up masters the bus.
- **Cache size.** The route cache has a fixed number of entries, indexed by word address and direction; another
  key can take an entry, and the first key then learns again.
- **Warnings.** Elements in front raise their warnings in their own slot before the layer acts. A model's own
  warnings go through `self.sys.warn`.
- **Purity.** Whether a read is pure is the model's alone (`read_pure`); a policy warning does not make a read
  impure.
- **Debugger.** Probe accesses are debug-master accesses on the generic path; the layer acts as for every master,
  and the core's check admits `Attrs.debug`. `peek` decodes with `PolicyLayer::peek_at`: no warning and no check.
- **Downcasts.** One checked `Any` downcast remains, behind typed functions on `dyn Instance<H>` (`model`,
  `ports`, `value`, `holds`). The simulation uses it only for wire deliveries; off the simulation path it serves
  `Machine::model`, `Machine::find`, `Machine::core`, and the builder's handle check. The MMIO paths have none.
- **Core instance.** `CoreInstance<C>` wraps the core's `InstanceOf<C>` and its guest registers, and hands out
  `instance()` and `instance_mut()` as `dyn Instance<H>` by an unsizing coercion. `core_call` books the core
  through `MachineRegisterHost` like every other handler.
- **Models without registers.** Mapping one is a build error ("a mapped model has registers", from
  `MappedMemory::OF`). It is post-monomorphization, so `cargo check` does not show it; the test
  `sim-machine` `tests/compile/unmapped_model.rs` builds a fixture with code generation.

## Guarantees
- The routed and the generic path give the same guest output, memory, interrupts, traces, warnings, and
  tier-independent counters. Tests: `sim-board-stm32u585` `tests/route_cache.rs`, `tests/modes.rs`, and
  `tests/deferred_writers.rs`, with the route cache on and off; `sim-machine` `tests/machine/routed.rs` and
  `src/route_tests.rs`.
- A routed access keeps all bookkeeping of the generic path: the `counters.mmio` count, the handler's `touch`
  and `after`, the block-end rule, warnings at the access time, and bus faults.
- The interpreter uses the same slow path; lowering, the hybrid plan, and the disk cache are unaffected.
- Switching the cache changes only the host's work. `Machine::set_route_cache(false)` turns off the route cache,
  and `Machine::set_access_cache(false)` turns off the whole engine cache, for differential tests.
  `Machine::learned_entries` shows what the cache holds.
- No access starts inside a routed access: register functions have no bus parameter, and `MachineRegisterHost`
  has no bus and no path to other slots or the core.
- No new `unsafe`: `sim-machine` and `sim-periph` forbid it, and the split borrow in `routed` is checked by the
  borrow checker.
- A panic in a slow path called from generated code aborts the process; no machine state is observed after it.

## Performance
Measured on main 2d85d70d with `machine/s2_const_mmio`: 648.5 host instructions per access in the gate profile,
635.3 in the release profile. There is no fixed per-access target; the perf ratchet guards the cost of every
scenario and catches broken inlining. The routed path adds no work per access for the policy layer: a route
exists only where the layer is transparent. The rest of the cost is outside the routed spine: the register
functions (`RegMut::store` field modes), `after`, and `Agenda::set`.

## Limits
- No direct call from generated code to a register function, and no model pointer in generated code: every MMIO
  access goes through the slow-path trampoline.
- Only the CPU's data accesses in a run use the route cache; other masters use their own page entries
  ([memory access](memory-access.md)).
- Helpers, interpreter fetches, the debugger, and bus-master accesses always take the generic path.
- Taps on windows, deferring slots, and first accesses of a key take the generic path.

## Decisions
- Composition of separate layers by monomorphized generics and inlining, with exactly one dynamic call per
  access; no hand-merged functions. Why: each layer keeps one responsibility, and the call chain still
  collapses.
- `Peripheral::MAPPED`, a constant table per model type. Why: a call through it is a direct, inlinable call.
- One framework-owned register-policy layer in front of every register window, built from the model's register
  block and policy; the model's functions see only clean accesses. Why: one implementation of the policy for
  the machine, the harness, and the core's stand-in.
- Chip rules, such as the STM32 AHB-to-APB byte-lane replication, stay chip middleware in front of the window.
  Why: the generic layer knows no chip.
- The bus-clock gate stands in front of the layer. Why: a gated window answers by its off-rule for every offset,
  with no policy warning.
- The key is looked up before the access object is built. Why: a hit builds only the routed path's `Mmio`.
- A route exists only where every layer is transparent. Why: the routed path then needs no layer at all.
- A restore clears the route cache instead of keeping generations in snapshots. Why: generations are not
  snapshot state.
- Host traits with a register host without a bus. Why: no nested access, by type.
- Eager access time from a per-run `RunClock`. Why: no 128-bit division and no lifetime on the access types.
- The checked downcast stays for wire deliveries and typed views. Why: value types are open, and an unchecked
  cast needs `unsafe`.
- The routed path ends a peripheral access's block by one compare of the wake time. Why: a peripheral access
  cannot change what the core has due except through outputs, which set the wake time.
