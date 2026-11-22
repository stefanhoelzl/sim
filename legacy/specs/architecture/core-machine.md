# Core and machine

Crates: `sim-types`, `sim-isa`, `sim-periph`, `sim-machine`, `sim-engine`, `sim-cortex-m`, `sim-isa-thumb`
Read first: [machine description](machine-description.md), [time model](time-model.md)

The machine runs one CPU core and its peripheral models on one time axis. Between two events the core's executor
runs guest code with an exact cycle budget. At every stop, and whenever something else changed the core, the
machine hands the core one event, and the core decides from its own state what's due. The machine, the engine,
and the IR know no architecture: everything Arm-specific is in `sim-cortex-m` and `sim-isa-thumb`, behind three
narrow traits.

```text
 ┌─ Machine (sim-machine) ─────────────────────────────────────────────────────────────────┐
 │ System::plan: instant ─► on_event ─► run or step ─► instant of the slow paths ─► ...    │
 └──┬──────────────────────────────┬────────────────────────────────────┬──────────────────┘
    │ Box<dyn Executor>            │                                    │ slots 1..n
    ▼                              ▼                                    ▼
 EngineExecutor<C: Cpu>         CoreInstance<C> (slot 0)             Instance of each model
    │ Engine::run(pc, env, budget) │ core model C: Cpu, a #[model(core)]
    ▼                              │ register block C::Registers beside the model
 Engine (sim-engine) ─────────────►│   (generated code reads and writes it in place)
    │ Env::translate               │ Cpu::on_event(fx, regs, CoreEvent, bus) -> Cycles
    ▼                              │ CoreModel::run_mode() -> RunMode
 InstructionSet (sim-isa):         │ Cpu::helper(fx, regs, HelperCall { id, args }, bus)
 the Thumb front-end               └──────────────────────────────────────
```

## Concepts
- **`CoreModel`** (`sim-types`): the seam the machine and the engine share. It names the register block
  (`Registers`: `Pod`, integer fields only, `Default` as its power-on value, serde as its snapshot), the trap
  type, the register layout `LAYOUT` (a `LayoutOf<Registers>`, a layout that fits the register block by type),
  and `run_mode`. It has no register accessor: the register block sits beside the core, not inside it.
- **`CoreEvent`**: what the machine hands `on_event`:
  - `Pending`: no instruction ran, but a handler ran on the core;
  - `Ran`: instructions ran and the run stopped without an instruction event (a used-up budget, a single step,
    or an exit the machine requested);
  - `Trap`, `BusFault`, `Wait`, and `Breakpoint`: an instruction event;
  - `IndirectBranch { target, stop_cycles }`: a branch to a target the core handles itself, such as Arm
    `EXC_RETURN`. The run didn't count the branch as retired; the core adds `stop_cycles` when it takes the
    branch as a plain one.
- **`RunMode`**: what the core does: `Off` (held in reset or unpowered), `Running`, `Stepping`,
  `Sleeping(WaitFor)`, `Halted` (debug state), or `LockedUp`.
- **`InstructionSet`** (`sim-isa`): the front-end's trait. It names the trap, helper, translation
  configuration (`Config`), and entry state (`Entry`) types, translates a block (`translate`), maps IR ids to
  its traps and helpers, and marks the helpers that may make work due (`helper_may_make_work_due`).
- **`Cpu`** (`sim-periph`): a `CoreModel` that a `#[model(core)]` module implements, with a register window and
  an instruction set (`Isa`). A core is a description like every model's: `CortexM::builder().spec(..).build()`,
  its ports generated handles (`cpu.processor_clock()`, `cpu.irq(n)`), and a composite's field; the build puts it
  in slot 0 with its executor. `Cpu` handles `on_event(fx, regs, event, bus)`, gives the translation configuration
  and the entry state, runs helper calls as core methods (`helper(fx, regs, call, bus)`, with
  `HelperCall { id, args }`), completes debugger register transfers (`debug_transfer`), gives the current
  instant's breakpoint addresses (`breakpoints()`, an iterator over the enabled FPB comparators) and Debug-state
  exits, and gives the neutral facts the run loop needs: the program counter, privilege, the processor clock
  port, and the exit conventions of its instruction set (`is_exit_target`, `trap_resume`, `wait_exit`).
- **`CoreInstance<C>`** (`sim-periph`): the core's instance in slot 0, with the register block beside it.
  `instance()` and `instance_mut()` hand out the core as `dyn Instance<H>` for the machine's slot operations.
  `with_core()` lends the core itself, its registers, and the bus to a closure, in an operation of the core's
  instance that closes when the closure returns: it takes what the core wrote and books its effects, so none goes
  forgotten. `registers_mut()` gives the register block.
- **CPU position**: an absolute edge count of the processor clock, where the core acts next. It may be up
  to one instruction or one exception entry ahead of the machine's time, never behind it
  (`Machine::cpu_cycles`).
- **Changed core** (`Book::changed` in `sim-machine`): a handler that can change the core ran on it since its
  last `on_event`: a sampling of one of its inputs, a noted interrupt line, a timer of the core, a debugger access, `start`, or a
  non-pure access of the CPU to its own window. A pure read and the machine's own calls of the core don't set
  it.

## How it works

### The core boundary
The core decides itself what's due; the machine never asks it. The machine calls `on_event` exactly:
- after every stop of a run, once the events up to the CPU position have run: with the stop's instruction
  event, or with `Ran`;
- before a run or a step, with `Pending`, if the core changed since its last `on_event`. This covers the cases
  without a stop: the release of reset and power-on (the reset sequence), an interrupt delivered after an
  exception entry's cycles, a debugger's halt or resume, and `SysTick` reaching zero.

A pending stop and a changed core give one call, with the stop's event; the call clears `Book::changed`. The
machine makes no call while the core is `Off` or `Halted`.

`on_event` handles the event and whatever the core has due then: a reset sequence, an exception to take, a
wakeup, or a debug event. It returns the cycles the core spent beyond the instructions (exception entry,
return, tail chain, fault entry), and the machine adds them to the CPU position.

After every run of instructions, except one the JIT refuses, the machine calls the core's run hook `Cpu::run_ended`
(with `fx`, the cycles the run retired, and a `RunEnd`) in an operation of the core's instance, without a handler;
the machine calls nothing at a run's start. The machine reads the run's stop before the hook: `RunEnd::Stopped` for
a stop that `on_event` takes next, `RunEnd::Retry` for a translate error, which no `on_event` follows. The core keeps
where its instructions resume: the processor clock's count that its last `on_event` left (the call's instant, read
through the hidden `fx.instant()`, plus the cycles it returned), or, after a run that ended in a translate error,
the count at that run's end. It keeps none after any other run's end, after power-off, or while it doesn't execute;
a run the JIT refuses has no end, so the point stays for the next try. The core is a user of that read that stays
([timelines](timelines.md#values-in-handlers-and-the-expiry) lists the users). An anchor that a handler of the run
left red commits first, at that handler's instant. If the hook then wrote a framework cell or a cell that a memo
reads (a consumed output, a `#[continuous]` method, a trigger), or the head of the instance's timer queue moved, the
instance books its effects as after a handler; otherwise it books nothing.

### The run loop
`Machine::run_for` runs the loop until the end time. Each step is one `Plan` of `System::plan`:
1. Queued host input and probe exits come first.
2. `Halted`: time stands still, and the probes get `Halted`. Without a probe or host input that resumes the core,
   `run_for` returns `Exit::Halted`.
3. `Off`, or the processor clock off: time jumps to the next event, or to the end.
4. An event of the event queue before the CPU position, or at it while the core doesn't execute: the machine runs
   that instant first. An executing core makes its accesses at its position before the events due there
   ([the order of actions](instants.md#the-order-of-actions-in-one-instant)).
5. A pending stop or a changed core: `on_event`.
6. `Sleeping` or `LockedUp`: time jumps to the next event. An input to the core then gives `on_event(Pending)`,
   which wakes the core if the input makes work due.
7. `Running`: a run with a budget of processor-clock cycles up to the first cycle after the next event, so the
   core makes its accesses at that event's instant before the event, or up to the first cycle at or after the end.
   A run up to the end executes at the end too if an event is due then. `Stepping`: `Engine::step`, one
   instruction, then `on_event(Ran)`.

After a run, the instant of its slow-path handlers runs at the time of the last one. It stays open for the
core's `on_event` at the same time to join, and every other step ends it first, so each timestamp ends one
instant. An instant with nothing due and only clean touched slots only advances the time
([skipped instants](laziness.md#skipped-instants)).

The machine asks `run_mode()` again after every delivery to the core. After a stop, the program counter points
at the next instruction for `Ran`, `Wait`, `SVC`, and `Pending`, and at the faulting instruction otherwise.

### Registers in place
The engine gets the core's register block by reference, and generated code reads and writes it in memory at the
offsets of `LAYOUT`. On every call back into Rust (a helper, or an MMIO slow path, also to the core's own
window) generated code stays suspended, and the runtime takes the register reference again after the call;
generated code reloads one base pointer. A helper gets the core and its registers through `CoreInstance::with_core`; an
MMIO slow path gets the core's window without the registers. Nothing gets copied, and `unsafe` exists only in the
`sim-engine` runtime ([crates](crates.md)).

Only generated code and helpers read or write the guest registers during a run. Exception entry and return
happen in `on_event`, between runs. A debugger's register transfer happens only while the core stays halted,
through the `Halted` token of `Cpu::debug_transfer`. The types enforce this: the register block isn't a field
of the core model, and the machine's CPU access path reaches only `instance_mut()`, the model. The core's own
reactions, such as `SysTick` reaching zero, never see the registers.

### Block end
After every slow-path call, the block ends if one of these holds since the run started:
- a consumed output of a model emitted or changed its value; this is how a peripheral's interrupt line ends the
  block;
- a non-pure handler of the core ran, or a core helper that may make work due (Thumb: `CPSIE`, `MSR` to a mask
  register, `SEV`);
- the event queue has an entry before the run's deadline.

Pure core-window reads (`ICSR`, `CPUID`, `SysTick` `CVR`, `CYCCNT`) and helpers that can't make work due
(`MRS`, and `CPSID`, which only masks) end nothing. The instruction set marks its helpers in a constant table,
per helper id. How each access path evaluates the rule is in [MMIO path](mmio.md#block-end). JIT-internal
exits, for page bits and code writes, end a run on their own ([JIT memory](jit-memory.md#machine-bits)).

### Interrupts and faults
Each interrupt line of the core is a noted polled input, `pub irq: Each<Irq, Polled<Level>>` (`cpu.irq(n)` in a
description); the pending latches, priorities, masks, and the NVIC and SCB registers are core state. A line's
commit stores its level and instant with no reaction and notes the line, and the core's own line logic takes the
noted lines at its next `on_event`: it pends a line whose level is high, or one whose high interval covers an edge
of its processor clock. The core takes an interrupt before the next instruction after its event:
- A line change during a run ends the block, because it's a consumed output. The run's instant notes it on the
  core, and the core takes it in the `on_event` of that stop.
- A line change in an instant outside a run notes the line and marks the core changed, so the next step starts with
  `on_event(Pending)`.
- A debugger read of the pending state (`ISPR`, `ICSR`) between a change and the core's next step sees the line
  pending: those registers are views over the pending state and the noted lines.
- A core write that enables or pends an interrupt (an NVIC register, `CPSIE`, `MSR BASEPRI`) ends the block as a
  non-pure core handler or helper.

Fault sources are the instruction set's traps (`sim_isa_thumb::Trap`: `Undefined`, `Svc`, `Bkpt`, and `Usage`)
and the neutral `CoreEvent::BusFault`; the core maps them to its fault status registers.

### The core's clocks
A description connects the processor clock to the core with `hclk.to(core.cpu.processor_clock())`, a generated
handle like every model's. The machine delivers that clock, computes the budget from it, and hands the same anchored
clock to the core's input `processor_clock`. So the budget and the core's own counters (`SysTick` with
`CLKSOURCE` = 1, DWT `CYCCNT`) count one grid of edges. A description that leaves it unconnected gives the core a
stopped clock, and `Machine::unconnected()` lists it. The `SysTick` reference clock is a second clock input,
`reference_clock`.

A store that switches the processor clock, such as a write of the RCC `SW` mux, takes the remaining cycles of
its instruction at the new clock: the next instruction starts at the time of the write plus those cycles at the new
period (`sim-machine` `tests/machine/hclk_switch.rs`).

### Translation inputs
The instruction set declares two kinds of state that translation depends on:
- `Config`: state that rarely changes (Thumb: `EPSR.T`, the `CCR` trap enables, and the sticky `stack_limits`
  bit). A change flushes the code cache.
- `Entry`: state at block entry beyond the program counter (in Thumb, ITSTATE). It's part of the block key, and
  `Entry::default()` uses the fastest lookup.

A `Translation` carries the block, the guest bytes it covers, and `leaves_default`: whether the entry state after
its last instruction is `Entry::default()` (Thumb: outside an IT block). The engine chains a block only then.

The engine side is in [engine](engine.md), the Thumb values in
[`sim-isa-thumb`](../../crates/sim-isa-thumb/README.md). Code writes, breakpoint changes, `Config` changes, and a
snapshot restore invalidate translated code.

## Details and edge cases
- The core acts at its position only after every event up to it's processed, and executes only before the end
  of `run_for`; its `on_event` at the end comes in the run that ends there. So any split of a run into
  `run_for` calls makes the same steps and ends the same instants.
- `Machine::cpu_cycles` reports the CPU position caught up to the machine's time for a core that didn't
  execute, such as a sleeping one. It's a query and changes no later execution.
- A run never passes the next event: it ends at the first instruction boundary at or after it
  ([exact budget](engine.md#exact-budget)).
- The CPU masters the bus during a run through the machine: the machine lends guest memory into each slow path, and the
  core's stacking, unstacking, and vector reads take the direct memory path first
  ([machine description](machine-description.md#access-path)).

## Guarantees
- Any split of a run gives the same result (`sim-machine` `tests/machine/invariance.rs`).
- No MMIO slow path can reach the guest registers: the types give it only the core model.
- `on_event` runs once per stop and once per change of the core, never for a pure read.

## Invariants not enforced by types
- **`slot-lent`**: a slot is out of its table only while its own handler runs (`MachineHost::lend` takes it out,
  `give_back` puts it back), and the machine reaches a slot by its index (`slot_of`, `MachineHost::catch_up`,
  `Machine::slot`) only between handlers, or as a slot whose code ran in the walk that just ended (the listing of
  the cells a walk read), so the slot is there. Not enforced: the table holds one `Option` per
  slot, and a handler gets the whole machine host as its bus, so no borrow separates the running slot from the
  others; an access path refuses a slot that's out before it reaches it: the window's register-policy layer, and the
  interconnect's window target ([MMIO](mmio.md#the-generic-path)). Guard: `sim-machine` `tests/machine/masters.rs`
  `an_access_into_the_masters_own_window_is_a_bus_error`, `a_lent_slot_is_refused_at_the_interconnect`,
  `exception_stacking_into_the_cores_own_window_is_a_stacking_bus_fault`. Exit: a slot table that lends the running
  slot apart from the others, a design change.
- **`catch-up-granted`**: a deferred writer's catch-up accesses only the bytes its grants cover, so on a master port
  an interconnect attaches each of its accesses is its own beat, which answers at the target without a walk
  (`MachineHost::issued`). So inside another master's walk, which has the chains, only a catch-up masters the bus,
  and its accesses need no chains. Not enforced: a `#[catch_up]` method gets the whole `bus`, and nothing in its type
  ties an access to a grant; an access of a catch-up that is no own beat is a bug of the model, and the machine
  panics there, inside a walk or not. A writer whose ports no interconnect attaches has its access answered through
  its table. Guard: `sim-machine` `src/held_tests.rs`
  `a_catch_up_past_its_grants_inside_a_walk_is_a_model_bug`,
  `a_catch_up_past_its_grants_at_the_end_of_a_run_is_a_model_bug`, `an_exact_catch_up_past_its_grants_is_a_model_bug`,
  `a_catch_up_inside_a_walk_makes_its_own_beats`.
  Exit: transfers the framework makes for a writer, so that its catch-up holds no bus, a design change.
- **`cpu-between-walks`**: the core runs no handler with a bus while a walk has the chains. So on a core whose
  ports an interconnect attaches, the host that lends the core its own bus (stacking, vector reads) holds the chains
  (`MachineHost::core_bus_access`): the core is no step or target of a chain, so no walk runs a handler of the core,
  and a pin store's host runs no handler of the core that uses a bus. The CPU's other ways in (`System::access`) get
  the chains by type. Not enforced: every instance gets its bus through one host bundle, `MachineHosts`, with one
  `Env` for the core and every model, and a host whose chains a walk took out, or a pin store's host, may lend
  slot 0; no type tells the core's handler from a model's there. Guard: `sim-machine` `src/core_places_tests.rs`
  `a_cpu_on_an_interconnect_runs_like_on_an_address_space` and
  `an_unprivileged_access_to_a_ppb_offset_without_a_register_is_refused` (the core's stacking on such a core). No
  test reaches the panic: a test can place the core in no chain, so it can't make the core's bus run inside a walk.
  Exit: the end of the kept `bus` parameter. Once no other handler holds a bus, the core's own bus is the only one
  `MachineBusHost` serves, and its host holds the chains by type.
- **`slot-handle-model`**: a `Handle<M>` of the hidden inspection seam names a slot that holds an `M`, and each
  end of a `#[model]` wire names the slot of its part's model: `Machine::find` makes a handle only for a slot whose
  type test finds the model, and `Machine::model` finds the model by the same type test; the build resolves each
  wire's ends to the slots of their parts, whose instances the delivery step finds by a type test (`sim-periph`
  `describe/wire.rs`), a recorder's receiver to the test core, and each middleware step of a chain to the part of
  its middleware, whose model the walk finds by a type test (`sim-periph` `walk.rs`). The machine's chains
  resolve each step's part and each master port's part to a slot (`sim-machine` `path/machine.rs`: `Resolved`'s
  `part` and `Resolved::slot`) and run a step on its slot through the type test `dyn Instance::step::<M>` for the
  model of the step's middleware (`sim-periph` `slot.rs`), which lends the model to the step once
  (`InstanceOf::step`, `MachineParts::run`). Not enforced: the slots are `dyn Instance`, and a handle of another
  machine has the same type (`Machine::model`, `# Panics`). Guard:
  `sim-machine` `tests/machine/description.rs` `parts_are_named_by_their_field_paths_in_field_order`, `sim-periph`
  `src/slot_tests.rs` `an_output_of_another_model_is_refused` and `a_store_into_an_input_of_another_model_is_refused`,
  `sim-machine` `src/path_tests.rs` `a_nested_bus_runs_its_steps_in_path_order`, `sim-machine`
  `src/path/machine_tests.rs` `a_built_machine_answers_a_master_port_through_its_chain`,
  `an_acting_step_runs_as_a_handler_of_its_slot`, and `a_pure_step_answers_through_a_chain`, and every machine
  test that delivers on a `#[model]` wire. Exit: the seam's removal, wire ends typed by their own instances, and
  chain steps that reach their middleware through an instance typed by its model, so the walk's `model_of` downcast
  and the step's `dyn Instance::step::<M>` go.
- **`board-core-cortex-m`**: the core of every `sim-board` assembly is a `CortexM`, so the CLI's stop message
  finds it (`Machine::core::<CortexM>`). Not enforced: the human's decision
  keeps `Machine::core::<C>() -> Option` and `Board::new -> Self`; an assembly typed by its core
  changes 32 `.core::<` sites, 6 of them in spec-pipeline tests. Guard: `sim-board-stm32u585` `tests/cli.rs`
  `a_run_that_stops_without_an_exit_request_fails`. Exit: the
  typed core handle (`Machine::core_of(Handle<C>)`).
- **`board-description-builds`**: a board's fixed description (no overlap, no fan-in, each peripheral window on a
  bus of its interconnect) always builds, so `Board::build` returns the board, not a `Result`. Not enforced: the
  same decision; `Board::new -> Result` changes 21 sites, 16 in spec-pipeline tests. Guard: every
  `sim-board-stm32u585` test builds the board. Exit: `Board::new -> Result`.
- **`probe-typed-id`**: the probe id `Board::build` keeps for semihosting names the `Semihosting<C>` it plugged
  in, so `Board::semihosting` finds it; the probe id the CLI's boot keeps for its `CoreReader` names that
  reader, so the `SIM-CORE` line finds it; and each pin tap id the CLI keeps for `--gpio` names the `PinRecorder` it
  plugged in, so the `SIM-GPIO` lines find it (`Machine::probe` and `Machine::pin_tap` are type tests). Not enforced:
  the same decision; `ProbeId<P>` changes 64 sites, 10 in spec-pipeline tests. Guard: `sim-board-stm32u585`
  `tests/cli.rs` `a_run_prints_the_guest_output_and_exits_with_its_status` and
  `stats_report_time_cycles_and_counters`, `tests/cli_gpio.rs`
  `the_trace_gives_the_level_changes_the_moder_and_bsrr_stores_cause`, and `sim-board` `src/cli.rs`
  `the_core_line_shows_a_fault_handler_and_a_lockup`. Exit: a typed `ProbeId<P>` and pin tap id.
- **`slot-index-fits`**: the slot index of a deferred writer's grant cell fits a `u32` id (`MachineCell::id`,
  [memory access](memory-access.md#learned-answers)): a machine has at most `Row::LAST` slots, which the build
  checks. Not enforced: the slots are `usize` indices into the machine's tables; a larger index would saturate and
  share the last id, which flips more readers, never fewer. Guard: `sim-machine` `src/cells.rs`
  `the_cells_have_distinct_ids` and `grants_of_huge_slots_share_the_last_id_and_never_the_watchs`, and the grant
  flips of `src/route_tests.rs`. Exit: typed slot indices the build issues.
- **`chain-ids-fit`**: a place's id names its chain by a `u16` ([memory access](memory-access.md#learned-answers)),
  which the chain's index fits: a machine has at most 2^16 interconnect lists, which the build checks
  (`BuildError::TooManyChains`). Not enforced: the chains are `usize` indices of the interconnects' paths, and the
  walk narrows an index to the id's 16 bits; two chains with one id could let one chain's place replace the other's
  listing, so a cell change would miss a place. Guard: `sim-machine` `src/path_tests.rs`
  `the_last_of_the_chains_an_id_can_name_gets_its_place_dropped` and
  `more_chains_than_an_id_can_name_is_a_build_error`, and `sim-periph` `src/walk_tests.rs`
  `an_id_names_the_last_chain_an_owner_can_number`. Exit: chain indices the build issues as `u16`.

## Limits
- One core per machine; a description without a core doesn't build.
- The U585 boards don't wire the core's `lockup` output. A locked-up core stays locked up until an NMI
  preempts or a debugger halts it, and `run_for` returns `Exit::Lockup` when nothing can wake it.
- There is no RISC-V core. The traits carry no Arm type; a RISC-V core brings its own `CoreModel` and `Cpu`
  implementation, with `Entry = ()`.

## Decisions
- The core is one memory-mapped peripheral that owns the processor-internal region
  ([core model](core-model.md)). Why: multi-step sequences such as tail chaining, fault escalation, and the
  debugger's `DCRSR` transfer stay synchronous; as separate models connected by signals, they saw stale values.
- The core decides what's due; the machine has no query for it. Why: a machine-side check duplicates the
  core's exception logic and needs an exit request for every case it misses.
- Generated code works on the register block in place. Why: a helper call per register access costs a factor
  of 20 to 80.
- `Pending` and `Ran` are separate events. Why: a single step completes only when an instruction ran.
- Pure core-window reads and helpers that can't make work due don't end the block. Why: `MRS` in every
  CMSIS-RTOS2 call and the polling of `CYCCNT` or `SysTick` `CVR` would each pay a stop of about 2 k host
  instructions.
- `Translation` lives in `sim-ir`, and `sim-isa` re-exports it. Why: `sim-engine` must not depend on `sim-isa`.
- The description of the core declares the processor clock; the core doesn't report it. Why: the budget and
  the core's counters can't diverge, and `CoreModel` needs no clock type.
