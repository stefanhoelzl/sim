# MMIO path

Crates: `sim-periph`, `sim-machine`, `sim-time`, `sim-regs-macro`, `sim-cortex-m`, `sim-periph-stm32`
Read first: [machine description](machine-description.md), [memory access](memory-access.md)

A CPU access to a peripheral or core register takes one of two paths. The generic path takes the access's chain
([memory access](memory-access.md#the-walk)): a place of the chain serves it, or a walk runs the middleware in front
of the window, the access rules, the register-policy layer, and the model. The routed path skips everything that's
known to pass the access unchanged and makes one dynamic call into the model's instance, with the model's register
functions inlined behind it. The CPU's place index decides which path an access takes: for an access key it keeps
the place that served it, with its resolved register access. Both paths call the same register functions and book
the handler the same way, so they give the same results. Each part is a separate layer, composed by generics and
inlining. Ahead of both paths, the register image serves a register word that needs no model: inline at a constant
address, and in the slow path otherwise. The machine sets the word's kind through its
[image entry](#register-image).

```text
 generated code ─► trampoline ─► RunEnv::access ─► System::cpu_access
                                                      │ the place index: an entry for the key?
              ┌───────────────────────────────────────┴───────────────┐
              ▼ armed entry: register of a window                     ▼ miss (cold)
   routed: slot borrowed in place                       generic path: Request built
   counters.mmio += 1                                   the port's chain: a place, or the walk:
   instance.routed_read / routed_write ◄─ one dyn call    steps, rules, PolicyLayer, model
     touch ─► MappedMemory fn ─► after                  instance.read / write ◄─ one dyn call
              │                                         Watch (taps)
              ▼
   Served { value, handled } ─► block-end rule of the path ◄───────────┘
```

## Concepts
- **`MappedMemory<M>`** (`sim_periph::__private`): one constant table per model type, its register table
  `ModelDef::REGISTERS`: `locate` (decoding under the model's registers and policy), `check` (the model's access
  check, if any), and the register functions `read`, `read_pure`, `write`, and `peek`. `#[model]` generates it. The
  register functions get only clean accesses to a real register, decoded as an `Access`.
- **`PolicyLayer`** (`sim-periph`): the register-policy layer in front of every register window. It decodes the
  access, refuses what the policy refuses, answers offsets without a register under `RazWi` (read 0, write
  ignored) with the policy warning `Warning::Unmapped`, and passes every other access to the model, a sub-word
  access on its byte lanes without a warning. It knows no chip rule.
- **`Instance<H>`** (`sim-periph`): the trait of one model in its slot, with all slot operations and the register
  accesses `read`, `write`, `access_check`, `routed_read`, and `routed_write`. The typed implementation,
  `InstanceOf<M>`, is private; `sim_periph::instance()` makes a `Box<dyn Instance<H>>`.
- **Host family** (`Host`, `RegisterHost`, `BusHost`): what an owner lends a handler. A register access gets a
  `RegisterHost`, which has no bus; trigger actions, input reactions, and catch-ups get a `BusHost`. `Env<'a, R>`
  is generic over its host, so every host call in an instance is static. `StandInHost` (`sim-periph`) is the host
  of stand-in machines in tests: a fake bus, the order counter, whether a deferred writer gets
  the ranges it asks to cover, and no booking.
- **`MachineRegisterHost`** and **`MachineBusHost`** (`sim-machine`): the machine's hosts. `MachineRegisterHost`
  books handlers (`touch`, `after`) and grants deferral.
- **`RunClock`** (`sim-machine` `cpu_clock.rs`): the start times of the cycles of one run, made once at the run's
  start, so the time of an access is a few integer operations.
- **Place index** (`PlaceIndex`, `sim-machine` `path/index.rs`): the CPU's places whose target is a register of a
  model's window, the core's own window included, by access key, each with its resolved target; a derived view of
  the places ([memory access](memory-access.md#three-views-of-the-one-cache) has the engine cache's views and
  invalidation).
- **Key** (`route::Key`): the address, the width, the direction, the privilege, and the access kind of a CPU access
  in one word. An entry compares the address, the width, and the direction always, and the attribute bits too
  where its place's walk read an attribute (`Key::place_mask`). The CPU's master, security domain, and debug
  attribute stay constant on this path, so the key leaves them out.
- **Short target** (`ShortTarget`): the resolved target of an armed entry: the slot of the window's model and its
  `RouteAccess`, the offset in the window and the decoded register access, with no latency, as a place in the index
  keeps none.
- **Read set** of a place: the [read set of its walk](memory-access.md#concepts); a change of one of its cells
  drops the place and its entries ([memory access](memory-access.md#invalidation)).
- **`Served`**: the answer of a register access, its value and whether a handler ran that can have changed the
  model (`handled`; false for a pure read).
- **Pure read**: a read that can't change the model (`read_pure`): a `&self` read method, storage without read
  actions, or a `&mut self` read method whose memo is green and kept no warning ([memos](peripheral-model.md#memos)).
- **Image entry**: the reader of the engine cache that sets the kind of one word of a mapped window site in one
  direction: a load kind, a view, or a formula for loads, a store kind for stores ([Register image](#register-image)).

## How it works

### The generic path
For each access to a window that the place index doesn't serve, in order:
1. The access takes the place of its chain that holds it, or walks the chain: the steps in front of the window act,
   and the window's access rules run in front of its fields ([memory access](memory-access.md#the-walk)).
2. The access counts in `counters.mmio`.
3. The register-policy layer (`PolicyLayer::access`):
   1. If the model is out of its slot, because its own handler runs, the answer is `BusError::Denied` and
      nothing else runs.
   2. `locate` decodes the access; its refusal is the answer.
   3. For a model with an access check, if the offset has no register, the layer asks the check first.
   4. The `Unmapped` warning of such an offset goes into the machine's warning log at once, with the access time
      and the window's slot.
   5. Here an offset without a register gets its answer: read 0, write ignored. Any other access goes to the model.
4. The model's register function runs through `Instance::read` or `Instance::write`, the one dynamic call.
5. The Watch, the machine's one Observe step, shows the access to any tap.

The STM32 RCC is memory access middleware in front of each peripheral whose bus clock it gates (`rcc.usart1_bus()`,
[memory access](memory-access.md)): while the peripheral's gated line is off, the RCC answers by the STM32 off-rule,
read 0 and write ignored, without a bus error or a warning, and the peripheral sees nothing. Its step reads only the
line's state, so a line that turns on or off flips the places behind the gate. The STM32 `ApbBridge` is the
middleware of each APB bus's input: it forwards a sub-word access as the word access, its written data in every
lane. The boards place both on their interconnect; a harness places them with `.with(range, handle)`.

### The routed path
1. `System::cpu_access` makes the key and looks it up in the place index before it builds any access object
   (`System::place_hit`): the entry number folds the word address and adds the direction, and a hit is one masked
   compare of the key.
2. On a miss, the generic path builds the `Request` and takes the access's chain. The place that serves the access
   fills the index: its second access leaves a candidate entry, and its third arms the entry.
3. On a hit, the routed path runs.

A place gets an entry only where nothing on the path does anything to the access except the answering target:
- the place serves every access of its range alike: no hidden bit, no expiry, no change of size, no acting step,
  and no latency;
- its target is a model's window that accepts no deferred writes, the window's own steps pass, and the
  register-policy layer reaches a register;
- the Watch holds no armed tap: a tap's arming empties the index, and no entry fills while one stays armed.

The core's own window (slot 0), in the core's private part, has entries like any other window
([the core's private part](memory-access.md#the-cores-private-part)).

Invalidation:
- A change of a cell in a place's read set drops the place before the next access, and its entries with it. A hit
  compares the key alone.
- A port's new table key empties the index; the places of the old key's table stay.
- A restore replaces the slots: the one funnel `System::tables_changed` drops every place, and with them every
  entry, forgets every learned entry, and the pages of guest memory take their starting page view again.
- A deferred writer's covered ranges have no entries: after a restore, the writer's ranges get a new decision
  (`Instance::relink`).

On a hit, `routed` in `sim-machine`:
1. returns `None` (generic path) if the slot is a deferred writer or out of the table;
2. counts the access in `counters.mmio`;
3. builds `Mmio { offset, size, now, attrs }` with the time from the `RunClock`;
4. borrows the instance in place, from the slot table or, for the core's window, from the run's context, and
   calls `routed_read` or `routed_write` with a `MachineRegisterHost`.

Inside the instance the call is static: `touch`, then `read_pure` (a pure answer returns without booking), else
`read` or `write` in an operation of the instance, whose take and drain act on the cells it wrote, then `after`.
A read method answers from its green memo without a call.

The generic path and the instance's handler entries are the same code for both paths; only the steps in front
of the model differ.

### Block end
After a slow-path access, the block ends by the rule of its path ([core and machine](core-machine.md)):
- Generic path: a handler produced outputs, a non-pure handler of the core ran, or something is now due before
  the run's deadline (`System::ends_block`).
- Routed access to a peripheral window: only if the access wasn't pure and the agenda's wake time is before the
  deadline. Every `Agenda::set` lowers the wake time, and produced outputs set it to zero, so the one compare
  sees every change.
- On both paths, a handler that turns the memo of a `#[continuous]` method or of an `#[on(timeline)]` trigger red
  counts as producing outputs, also when nothing is due before the deadline: the commit of its instant stores the
  anchor or schedules the trigger's next change before the core runs on, so a change one edge later is on the
  agenda in time ([timelines](timelines.md#triggers-on-timelines)).
- Routed access to the core's window (slot 0): every non-pure access ends the block and marks the core changed;
  pure reads (`ICSR`, `CPUID`, `SysTick` `CVR`, `CYCCNT`) don't.
- A pure read never ends the block: it booked nothing.
- Helpers aren't routed: a helper ends the block when the instruction set marks it as one that may make work
  due.

### Register image
The engine serves a register word from its register image without a model call while the word's kind byte says so
([JIT memory](jit-memory.md#register-image)). The machine decides the kinds, per word and direction, through the
word's image entry, a reader of the engine cache like a place: every cell the kind depends on lists it, and a
change of one clears the kind. The image entries are a table of their own, sized at build by the words of the
mapped window sites, so no eviction of the place index touches a kind; a word's load entry and its store entry
are apart. The places of the CPU's word accesses teach the kinds. The counter `kind_flips` counts each change of a
kind byte.

```text
 place of a word load or store ──► load kind, or store kind (word unwatched)
 read a place or the index serves, wait over ──► view (green memo) or formula (anchored counter)
                │ entry listed by the cells its place's walk and memo read
                ▼
 cell change, a watch of the word, expiry, forget-all ──► kind cleared ──► next access: slow path
```

Four sources set a kind:
- **Load kind.** The place of a word load to a register whose layout has `ALLOW_LOAD` sets `KIND_LOAD`. Every
  cell the place's walk read lists the entry: a tap's Watch, the steps' cells, and the register cells, and so do
  the cells the window's own steps read.
- **View.** A word read of a register with `ALLOW_VIEW` that a place or a hit of the place index serves tries a
  view after a doubling wait per entry (1, 3, 7, and so on to 127 reads; the count is inline, the try out of line).
  Once the read method's memo has answered 16 reads green since its recording, the machine writes its result, the
  word a read gives (write-only bits 0), into the register's view slot and sets `KIND_LOAD`. The cells the memo read
  list the entry, and so do the cells the place's walk read; a hit of the index tries from its entry's place. A
  direct memo gives no view, and its entry stops its tries until a restore. The stop saves only the tries and
  changes no result: a `&self` read method's memo leaves direct only at a restore, which resets every entry's wait
  (`ImageEntries::clear_all`).
  Creating a view changes nothing in the memo: a read method's memo has no red streak
  ([peripheral model](peripheral-model.md#memos)), so a memo the view serves stays memoized.
- **Formula.** A register with `ALLOW_FORMULA`, whose read method returns an anchored counter, tries a formula the
  same way: the counter's formula record (`Anchored<Counter>::formula`) goes into the mapping and the slot gets
  `KIND_FORMULA`. The record places the count in the read method's bits a read gives (the readable bits of the
  descriptor), beside the register's other stored bits as a read gives them, so a field narrower than the word is a
  formula too. A record needs a place only where its count can leave those bits or other bits show; then the slot
  also gets `KIND_PLACED`, and a load without it, a whole register's, reads no place. The record holds every wrap
  and roll-over, so a formula has no expiry; the cells the counter read (its anchor, the active prescaler and reload
  value, its enable, its kernel clock) and the cells of the register's other fields list the entry.
- **Store kind.** The place of a word store to a register with `ALLOW_STORE` sets `KIND_STORE` while no one reads
  the word's cell (no framework cell, place, or green memo) and no memo of the model is direct, because a direct
  memo has no read set and counts as a reader of every cell of its model. An inline store writes the word and lists
  nothing, as the call does for a cell no one reads. A reader that comes to the word, or a memo that turns direct,
  lists the entry with the instance; the machine takes that list at the close of each of the instance's operations
  and clears the kind at every window site of the model. The place stays, and a later store it serves retries the
  rule after the doubling wait.

Rules of every kind:
- Only a place that serves every access of the word alike, with no expiry, and whose walk read no attribute sets a
  kind, because a kind serves every later access whatever its attributes.
- A place teaches only while the engine's view is the one of the CPU's table key its place is in; the image entry
  lists none of the cells the selectors on the port's lists read.
- The core's window (slot 0) has no mapping, and a deferred writer's words get no kind: a read of them must catch
  the writer up first.
- A model whose layout allows no kind on any register has no mapping either: a Default Stub's, whose
  registers are all `unmodeled` and so allow none, costs no mapping and no image entries at build.
- The taps and the grants stay in the place: the image entry reads their cells as the place's walk does, so a tap
  or a grant change clears the kind, and the next access gets the chain's new answer.
- A timed view is on a list with the earliest expiry. Before the core acts, the machine clears the views whose
  expiry is at or before the core's position (a step clears every timed view), and a run's budget ends at the first
  cycle at or after the earliest expiry, so every access a view serves lies before its expiry. A timed view made
  during a run that expires by the run's deadline ends the run, so the next budget ends at its expiry.
- `System::tables_changed` (a restore, every forget-all) clears every kind and empties the image entries.
- An access the image serves reaches no model and counts in none of `mmio`, `slow_loads`, and `slow_stores`
  ([Profiling](profiling.md#the-engines-counters)).

### Time of an access
`System::begin_run` makes the run's `RunClock` once, with a bound of the run's budget plus `RunClock::OVERRUN`
(2^32 cycles). Up to the bound, the time of cycle `n` of the run is integer arithmetic without checks. Beyond it,
or without a `RunClock`, `System::access_time` falls back to the processor clock, in a cold function. Both give
the same instant.

## Details and edge cases
- **Core window.** The core's PPB window has the same layer: the PPB uses `RazWi` with a warning for its
  unmodeled parts and an access check that refuses unprivileged accesses, also at offsets without a register.
  Clean PPB accesses take the place index, an entry kept for the privilege serving only privileged accesses;
  unmapped offsets take the generic path, where the layer asks the core's check first. During the core's own call
  (exception stacking, for example) the core is out of its slot, so the layer answers `Denied` before any check,
  answer, or warning.
- **Accesses the layer answers** (`RazWi`, refusals) run no handler: no `touch` or `after`, no instant of their
  own, and no block end. They still count in `counters.mmio`.
- **Access checks** must not depend on deferred-writer state: the layer asks the check on the model in its slot,
  before any catch-up.
- **Deferred writers.** An entry of the place index whose slot is a deferred writer at the time of the access isn't
  taken: the access runs the generic path, because the writer's catch-up masters the bus.
- **Index size.** The place index has 256 entries, indexed by the key's folded word address and direction; another
  key can take an entry, and the first key's place then serves it on the generic path until its entry arms again.
- **Warnings.** A window's policy warning is logged at once, during the access; the warnings that middleware or a
  model raise through `fx.warn` are stamped when the instant ends, in slot order.
- **Purity.** Whether a read is pure is the model's alone (`read_pure`), and its memos'; a policy warning doesn't
  make a read impure. A `&mut self` read method whose memo went red runs on the side-effecting path, and the memo
  keeps its result only if it wrote no cell.
- **Debugger.** Probe accesses are debug-master accesses on the generic path; the layer acts as for every master,
  and the core's check admits `Attrs.debug`. `peek` decodes with `PolicyLayer::peek_at`: no warning and no check.
- **Downcasts.** One checked `Any` downcast remains, behind typed functions on `dyn Instance<H>`. Off the
  simulation path it serves the hidden `Machine::model` and `Machine::find`, `Machine::core`, and the builder's
  handle check. The MMIO paths have none.
- **Core instance.** `CoreInstance<C>` wraps the core's `InstanceOf<C>` and its guest registers, and hands out
  `instance()` and `instance_mut()` as `dyn Instance<H>` by an unsizing coercion. `core_call` books the core
  through `MachineRegisterHost` like every other handler.
- **Models without registers.** A description without registers has no window: placing one fails the build
  with `BuildError::Placement`, and a harness adds one with `.join(d)`.

## Guarantees
- The routed and the generic path give the same guest output, memory, interrupts, traces, warnings, and
  tier-independent counters. Tests: `sim-board-stm32u585` `tests/place_index.rs`, `tests/modes.rs`, and
  `tests/deferred_writers.rs`; `sim-machine` `tests/machine/routed.rs`, `src/core_places_tests.rs`, and
  `src/private_part_tests.rs`.
- A routed access keeps all bookkeeping of the generic path: the `counters.mmio` count, the handler's `touch`
  and `after`, the block-end rule, warnings at the access time, and bus faults.
- The interpreter uses the same slow path; lowering, the hybrid plan, and the disk cache stay the same.
- The register image changes no result: a differential test runs the bench workloads and the counter firmware
  with the kinds on against them off, in `compile_first()`, `production()`, and `interpret_only()`, whole and in
  slices, and compares memory, time, and cycles at every millisecond (`sim-board-stm32u585`
  `tests/props/image_kinds.rs`); the machine tests turn off one kind at a time. The kinds turn off through a
  `#[doc(hidden)]` option, `BuildOptions::image_off` (on the board `Board::with_image_off`), an inspection seam of
  these tests alone.
- The place index has no switch (it's always on).
- No access starts inside a routed access: register functions have no bus parameter, and `MachineRegisterHost`
  has no bus and no path to other slots or the core.
- No new `unsafe`: `sim-machine` and `sim-periph` forbid it, and the split borrow in `routed` passes the check of the
  borrow checker.
- A panic in a slow path called from generated code aborts the process; nothing observes machine state after it.

## Performance
Measured at c0c24de3 with `machine/s2_const_mmio`: 924 host instructions per access in the gate profile (45.9 M
per iteration, 49,655 accesses). There is no fixed per-access target; the speed check guards the cost of every
scenario and catches broken inlining. The routed path adds no work per access for the policy layer: an entry of
the place index exists only where the layer is transparent. The rest of the cost is outside the routed spine: the
register functions (the field modes of a store), the operation and its take, the outputs computed again, `after`,
and `Agenda::set`. The functions of the tracking are 8.2 % of the row. Per access, the row writes 1.3 cells, 0.22
of them in the row watch, takes 0.22 words, and computes 0.67 outputs again, each to the value it had. These
counts come from a study branch with counters at f91c2092; the call counts at c0c24de3 give the same 0.22 takes
per access.

## Limits
- No direct call from generated code to a register function, and no model pointer in generated code: every MMIO
  access the register image doesn't serve inline goes through the slow-path trampoline.
- Only the CPU's data accesses in a run use the place index; other masters use their own page entries
  ([memory access](memory-access.md#three-views-of-the-one-cache)).
- Helpers, interpreter fetches, the debugger, and bus-master accesses always take the generic path.
- Accesses while the Watch holds an armed tap, deferring slots, and the first accesses of a place take the generic path.

## Decisions
- Composition of separate layers by monomorphized generics and inlining, with exactly one dynamic call per
  access; no hand-merged functions. Why: each layer keeps one responsibility, and the call chain still
  collapses.
- `ModelDef::REGISTERS`, a constant table per model type. Why: a call through it's a direct, inlinable call.
- One framework-owned register-policy layer in front of every register window, built from the model's register
  block and policy; the model's functions see only clean accesses. Why: one implementation of the policy for
  the machine, the harness, and the core's stand-in.
- Chip rules, such as the STM32 AHB-to-APB byte-lane replication, stay chip middleware in front of the window.
  Why: the generic layer knows no chip.
- The lookup of the key comes before the build of the access object. Why: a hit builds only the routed path's `Mmio`.
- An entry of the place index exists only where every layer is transparent. Why: the routed path then needs no
  layer at all.
- The place index is a derived view of the places: a place that goes clears its entries. Why: one invalidation
  mechanism serves the places and the index, and a hit compares the key alone.
- A restore drops every place and entry instead of keeping read sets in snapshots. Why: the places of the cells
  aren't snapshot state.
- Host traits with a register host without a bus. Why: no nested access, by type.
- Eager access time from a per-run `RunClock`. Why: no 128-bit division and no lifetime on the access types.
- The checked downcast stays for wire deliveries and typed views. Why: value types are open, and an unchecked
  cast needs `unsafe`.
- The routed path ends a peripheral access's block by one compare of the wake time. Why: a peripheral access
  can't change what the core has due except through outputs, which set the wake time.
- The image entries are a table of their own, sized by the mapped words, not entries of the place index. Why: an
  eviction of an index entry would clear a kind, and a model's reader list holds only the entries that read its
  cells.
- The taps and the grants stay in the place, and a kind is a reader of the place's cells.
  Why: one invalidation mechanism serves the places and the kinds, and a kind never bypasses a step in front.
- A view or a formula only after 16 green answers of its memo and a doubling wait per entry. Why: a view for
  every green memo cost more registrations than the reads between two changes save.
- A store kind only for a word no one reads. Why: an inline store logs no write, so a reader would miss the
  change.
- Kinds per mapping, not per image. Why: an alias of a model behind other middleware never shares a kind.
