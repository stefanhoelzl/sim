# sim-machine

Read first: [Machine description](../../specs/architecture/machine-description.md),
[core and machine](../../specs/architecture/core-machine.md), [snapshots](../../specs/architecture/snapshots.md)

The machine: it builds a description into a running machine and runs it. A description ([`Component`]s: parts,
the core, memories, interconnects, and `#[derive(Composite)]` composites) says what exists and how it is
connected; [`Machine::build`] flattens it and drives the crate-private machine builder, which checks and
assembles it. [`Machine`] runs it: the core's executor runs guest code on the core's registers in place up to the
next event, `on_event` follows with the cycles it reports, and instants deliver the models' outputs. The machine
is architecture-neutral and not generic over the core: the core crate implements [`sim_periph::Cpu`], and the
machine holds the core's executor as one `Box<dyn Executor>`.

```text
 description ── Machine::build / build_with(BuildOptions) ──► Machine
                                                                │ run_for(d): stop granules of 1 ms
                                                                ▼
 ┌─ Machine ───────────────────────────────────────────────────────────────────────────┐
 │ exec: Box<dyn Executor> = EngineExecutor<C>: the core instance, the JIT, guest memory │
 │ sys: System                                                                          │
 │   plan ─► Plan::Instant | CoreEvent | Run | Step | Halted | HostInput | Done(Exit)   │
 │   slots 1..n (dyn Instance), Book: agenda, touched slots, changed core               │
 │   clock nets, pin nets, chains and places, engine cache, probes, input log, warnings │
 └──────────────────────────────────────────────────────────────────────────────────────┘
          ▲ StopHandle::stop() from any thread
```

## Concepts
- [`Machine`]: a built machine and its control API. It is `Send` and `Debug`.
- [`BuildOptions`]: what a machine is built with besides its description: the JIT options, the debug probes,
  and the warning limit ([`Machine::build_with`]).
- `EngineExecutor<C>`: the executor of one core type, written once and monomorphized per core. It holds the core
  instance and its engine, which owns guest memory, and contains the hot loop: dispatch, chaining, and static
  calls of `C::on_event`.
- `System`: everything that does not need the core's type: the slot table, the event queue, the clock nets,
  the chains of the interconnects, the probes, and the host-input log. `System::plan` decides each step of the run loop.
- `Book`: the bookkeeping of handlers: the agenda (one entry per source), the touched slots, whether a handler
  produced outputs, and whether the core changed since its last `on_event`.
- [`StopHandle`]: a request to end a running [`Machine::run_for`] from another thread.
- [`InputLog`]: the host-input log ([replay](../../specs/architecture/snapshots.md#replay)).
- [`TakenWarnings`]: the warnings a host takes from the machine's bounded log.
- [`Snapshot`]: the state of a machine at a quiet point.

## How it works

### The control API
The Rust API of [`Machine`] is the control API:
- [`Machine::run_for`] is the only run call. A pause is the end of a `run_for`; a debugger step is the core's
  `Stepping` mode through its probe. The machine has no `run`, `step`, `pause`, or `stop` call.
- Host input, which the input log records: [`Machine::host_request`], [`Machine::pin_set_at`], and
  [`Machine::pin_set`].
- Observation: [`Machine::now`], [`Machine::cpu_cycles`], [`Machine::model`], [`Machine::find`],
  [`Machine::read_memory`], [`Machine::pin_level`], [`Machine::pin_tap`], [`Machine::parts`], and the counts and the
  profile through [`Machine::profiler`] ([`Profiler::counts`], [`Profiler::collect`]). What a machine records is a
  build option, [`BuildOptions::profiler`] with a [`Recorder`], fixed for its life: the profile covers the whole run
  from build, and nothing starts or stops it.
- State: [`Machine::snapshot`], [`Machine::restore`], and [`Machine::replay`].
- Additions and removals are the `add_` and `remove_` methods of each kind ([`Machine::add_tap`],
  [`Machine::add_pin_tap`]); a `take_` method empties a buffer ([`Machine::take_warnings`],
  [`Machine::take_tap_hits`]).

### Stopping a run
[`Machine::stop_handle`] gives a [`StopHandle`]: `Send + Sync` and `Clone`, and all clones share one request.
[`StopHandle::stop`] from any thread ends the machine's running [`Machine::run_for`] with [`Exit::Stopped`]:
- `run_for` cuts a run into stop granules of 1 ms of simulated time, the multiples of 1 ms since time zero, and
  looks at the request only at the end of a granule. A request ends the run at that granule's end, exactly as
  `run_for` of the time up to it would have ended: every event up to it is processed, deferred writers have
  caught up, and the next run goes on from there.
- The request is level-triggered: it stays until a run takes it. A request made between runs, or in the last
  granule of a run that then ends by its time, stops the next run at its first granule.
- A run whose end lies in its first granule never looks.
- A stop is not host input and is not logged; the log records the stopped run as [`Exit::TimeReached`], so
  [`Machine::replay`] reaches the next call's time by an ordinary run.

The board command lines of `sim-board` make one `run_for` per run and stop it only through the handle: the
signal handler of a `--profile` run raises the run's `Interrupt` (exit status 130), and the GDB front stops the
run when the debugger has input or the probe has a reply, then delivers them and runs again.

### The warning log
The machine keeps the first `limit` model warnings ([`BuildOptions::warning_limit`], 10 000 by default; 0 keeps
none) and only counts the later ones, so a host that never takes them cannot make the log grow without bound.
[`Machine::take_warnings`] returns the kept warnings in log order and the number dropped since the last take,
and starts both over. A host that reports warnings also reports a nonzero `dropped`.

## Details and edge cases
- The latency of a stop is one granule of simulated time: 1 ms of a 160 MHz core is 160 k cycles, well under a
  millisecond of host time.
- A halted, locked-up, or idle machine returns its own [`Exit`] without waiting for a granule.
- Which granule takes a stop request depends on the host's timing; the machine's steps do not.
- [`Machine::unconnected`] lists the inputs no wire drives; they hold their kind's default.

## Guarantees
- The control types are `Send`, the handles and errors `Send + Sync`, the errors `std::error::Error` enums,
  and the types a host holds or compares `Debug` (compile test `tests/compile/api.rs`).
- A stopped run leaves the machine at a quiet point: `snapshot` and `restore` work there
  (`tests/machine/pins/stop.rs`).

## Invariants not enforced by types
- **`description-built-once`**: `Machine::build` moves each part's model out of the description once, at the
  one path the part has in it: a second build, and a part a build reaches at a second path, are refused
  (`PartState::built`, `PartState::claim`, `BuildError::AlreadyBuilt`) before any model moves. Not enforced: a
  description is a graph of shared parts (`Rc`) that the caller's composite keeps, so the build reaches the models
  through `&`, not by value. Guard: `tests/machine/description.rs` `a_description_is_built_once`, and
  `src/description/flatten_tests.rs` `a_part_in_two_places_is_refused_at_its_second_path` and
  `a_described_part_is_built_once_and_has_one_parent`. Exit: a consuming build, which the parts shared with their
  connections rule out.
- **`description-added`**: every component that a connection, a front or a pin join reaches is a part of the
  description, and `Machine::build` adds every part before it wires any, so the far end's slot or node exists
  when it is wired. Not enforced: connections are made in the caller's code before the build, so they hold their
  far end weakly (`Weak`) and a host pin's node in a cell (`OnceCell`) that the build's add phase fills;
  `Header::check` refuses an unreachable component before anything is added, and `wiring::check` a host pin
  outside the description that a `#[model]` pin joins and a wire to a part outside it, so `wiring::nets` finds
  each wire's receiver and its slot. Guard: `tests/machine/description.rs`
  `a_component_reachable_only_through_a_connection_is_a_build_error`, `tests/machine/model_pin_nets.rs`
  `a_model_pin_joined_to_a_host_pin_outside_the_description_is_a_build_error`, `src/description/wiring_tests.rs`
  `a_wire_to_a_part_outside_the_description_fails_the_build`. Exit: a build in two typed phases
  (the add phase returns the handles by part index, the wire phase takes them).
- **`pin-net-kind`**: the members and the drives of a pin net are of its kind, and the net of a `#[model]` pin's
  join is a `NetRef`. Not enforced: the builder keeps the pin ports, host pins and nets of every kind in one
  union-find (`PinSet`) and the built nets as `dyn Resolving`, so a member and a drive travel as `dyn Any`; a pin
  join carries its net as `dyn Any`, because `sim-periph`, which records it, can't name `sim-machine`'s `NetRef`.
  The description joins only pins and nets of one kind (`HostPin::join`, the `Peer` impls of `PinNet` and
  `HostPin`), and only those `Peer` impls record a join. Guard: `tests/machine/pins.rs`
  `the_pin_api_refuses_a_net_of_another_kind`, `tests/machine/model_pin_nets.rs`
  `a_pin_joined_to_a_pin_and_to_a_net_forms_one_net`. Exit: builder nodes typed by their kind, and the join's net
  a typed handle that `sim-periph` defines.
- **`pin-drive-listed`**: a description lists the drive type of each of its pin pairs (`Description::Drives`), so
  the build finds the maker of every pin port a wire, a join, or a pin element of the part names (`wiring.rs`
  `maker`). Not enforced: the pin's ends carry their drive type as a `TypeId`, because `sim-periph`, which records
  them, can't name `sim-machine`'s pin makers, and the part looks the maker up in its list (`Node::pin_maker`);
  generated code fills the list from the model's pin pairs. Guard: `tests/machine/model_pin_nets.rs`
  `a_pin_joined_to_a_pin_and_to_a_net_forms_one_net` (a join), `a_pulled_net_gives_an_undriven_model_pin_its_pull`
  (a pin element no handle names), `tests/ports/pins.rs`
  `two_parties_resolve_and_an_observer_reads_the_wire_without_driving_it` (a wire). Exit: the pin's ends
  carry their maker, which `sim-periph` would name through a trait the machine implements.
- **`committed-output`**: a commit phase hands on only outputs whose sender committed a value, so the delivery
  step finds the sender's committed value (`sim-periph` `describe/wire.rs`: a wire's `read`, a pin's `drive`); a
  join (the start, a reset) follows the sender's first evaluation, so it finds the sender's evaluated value (a
  wire's `read_current`, a pin's `current`). Not enforced: the step reads it through the sender's instance
  (`InstanceOf::output`, `None` before a first commit; `InstanceOf::current_output`, `None` before a first
  evaluation). Guard: `src/instant_tests.rs` `every_reaction_of_a_commit_phase_sees_all_its_inputs_settled`,
  `src/join_tests.rs` `a_self_wired_inverter_builds_with_its_input_high_and_reacts_from_the_second_sampling_on`.
  Exit: the commit phase hands the committed value to its delivery steps, and the start the evaluated one.
- **`handed-clock-net`**: the commit of clocks hands over only consumed clock outputs, and a consumed clock
  output drives a clock net, so the machine finds the net of each handed clock (`System::commit_producers`). Not
  enforced: the instance learns only whether an output is consumed (`Instance::consume`), and the machine looks the
  net up by slot and port (`Routes::driver`, `None` for an output without a clock net). Guard:
  `tests/machine/clock_net.rs` `a_real_change_takes_effect_at_its_instant_and_notifies_once`. Exit: `consume` hands
  the instance the net of each consumed clock output, which it gives back with the clock.
- **`slot-index-u32`**: every slot index the machine converts to a `SlotId` fits a `u32` (`slot_id` in
  `lib.rs`). Not enforced: the machine keeps its slots, names, writers and its chains' parts in vectors indexed
  by `usize`; a built machine has at most `Row::LAST` slots (`BuildError::TooManyPeripherals`), and an index
  before that check counts the parts or elements of a description held in memory. Guard: `tests/machine/layouts.rs`
  `a_machine_has_at_most_4094_peripherals`. Exit: slot tables indexed by `SlotId`, which the build hands out.
- **`profile-key-u16`**: every number a profile key holds fits a `u16`: the slot of a model, the index of one of
  its registers or output ports, and a trigger's index plus one (`profiling.rs` `slot_key`, the one conversion the
  profile keys, the profiler's memory use and the routed accesses' keys share). Not enforced: a built machine has
  at most `Row::LAST` slots (`BuildError::TooManyPeripherals`), a register's index lies below its view slot of the
  register image (a `u16` of `ImageLayout`), and a model declares each port and trigger as a field or an element of
  a port array of its struct, so their counts stay far below a `u16`, but the machine holds the slots as `usize`
  and `u32` and the other indices as `usize`, and nothing checks the ports and triggers. Guard:
  `tests/machine/layouts.rs` `a_machine_has_at_most_4094_peripherals`, the slot bound of the register block macro
  (`sim-regs-macro` `src/block_tests.rs` `a_register_image_has_at_most_65_536_slots` and the compile test
  `tests/compile/module/fail_block_over_the_slot_bound.rs`), and `profiling.rs`
  `an_index_past_a_key_panics` and `a_route_slot_past_a_key_panics`. Exit: the model macro refuses a model with
  more ports or triggers than a `u16` numbers (a trigger's plus one), and the machine hands out each index as a
  `u16`.
- **`harness-handle`**: a port handle a test hands its `Harness` is a handle of a part the harness placed, taken
  before the build, so the harness finds the part's slot and an output's recorder, which makes the output consumed
  and evaluated from the start;
  `inspect` names the model of a placed part. Not enforced: a handle names its part by the part's shared state
  (`Rc<PartState>`), which the harness compares with its placed parts, and a handle of a part outside the harness
  has the same type (`# Panics` of `Harness::drive` and the others). A `CoreBench` takes the handles of its core
  alike (`CoreBench::drive`, `CoreBench::history`). Guard: `tests/harness/main.rs`, every test that drives, reads
  or inspects a port; `tests/ports/bench.rs`. Exit: handles branded by their harness.
- **`idle-executor`**: the machine of a `Harness` runs the idle executor of its test core, and the machine of a
  `CoreBench<D>` the idle executor of the core of `D`, so their runs never fail (`Machine::run_idle`) and the bench
  finds its core, both by a type test of the machine's executor. Not enforced: the machine holds its executor as
  `dyn Executor`; the harness's build adds its test core, which gets that executor
  (`MachineBuilder::add_test_core`), and the bench builds its machine through `Machine::build_bench`, which gives
  the core of the description that executor. Guard: `tests/harness/main.rs`, every test that advances the time;
  `tests/ports/bench.rs`, every test that calls the core. Exit: a machine typed by its executor.
- **`test-core-parts`**: every part the test core of a harness or a core bench records is a `#[model]` part of the
  same description, with a slot, and each of its unconnected pin pairs is of a drive type its description lists, so
  the build wires each recorder and joins each pin's party (`description/test_core.rs`). Not enforced: the test
  core names its parts by their shared state (`Rc<PartState>`), which the build looks up among the flattened
  parts, and a pin pair's drive type travels as a `TypeId`, which the part's node and its host pins look up among
  the description's drive types (`Node::pin_maker`, `HostPin::add`); the harness and the bench list only parts they
  register, and generated code lists the drive type of each pin pair. Guard: `tests/harness/main.rs`, every test
  that reads an output's history; `tests/harness/lone_pin.rs` `a_handled_unjoined_pin_is_the_test_core_s_party_once`.
  Exit: the test core holds its parts' typed handles, which carry their slots and pin makers.
- **`cycle-cuttable`**: every cycle the cycle search of the start or of the run finds has a value output or a pin
  drive on it, which the search cuts (`cycles.rs` `canonical`). Not enforced: the search's graph has clock outputs
  as nodes beside them, and a cycle of clock outputs alone would be a cycle of clock nets between slots, which the
  build refuses before the start (`Parts::check_cycles`, `BuildError::DerivationCycle`). Guard:
  `tests/machine/clock_net.rs` `a_two_model_clock_loop_is_a_build_error_whatever_it_drives`, `tests/ports/cycles.rs`
  `a_selection_that_closes_a_cycle_warns_and_the_receiver_keeps_its_value_until_it_opens`. Exit: a search graph
  whose clock edges are contracted into the cuttable nodes they lead to.
- **`attempt-placed-reads`**: the attempt of a held register access (`track::attempt`), or the frame of the chain
  step whose answer made the access timed (`Parts::attempt_reads`), reads only placed cells of its model's own row,
  so the hold's listing names every cell whose change wakes it: register methods and middleware steps take no
  `bus` and make no nested access, their inputs hold a `State` of the row, their memo frames and anchors are the
  row's, a model that stalls reads the time through a timeline's value (`fx.value(..)`), and a read of a reply's
  value or the mark of the access's own instant, a reserved cell of the machine's own, is skipped as a walk's is.
  Not enforced: a cell without a place (a local `State::new(..)`), a model's own read of the instant
  (`Effects::instant`, `Now::instant`), a cell of another row, and a cell of the machine's own reach the attempt as
  reads no model's row holds (`CellId::NONE`, `Rows::close`, `SlotId::MACHINE`), and no type tells model code that
  it runs in a stalling attempt; no product model stalls. The machine checks it where it lists the hold
  (`System::list_attempt`). Guard: `src/held_wake_tests.rs` `a_stall_on_an_unplaced_cell_panics`,
  `a_marker_in_a_nested_memo_is_no_unplaced_read`, `a_reply_read_in_an_attempt_is_skipped`,
  `a_middleware_stall_lists_no_earlier_attempts_reads`. Exit: none planned.
- **`harness-access-completes`**: an access of a test through its `Harness` that answers with latency or a stall
  has a machine's hold of it (`held.rs`) that ends: at a known instant (its latency's clock runs, each stall's
  timeline has a known next change, a stall repeated in its own instant passes there, inside `same_instant` after
  the instant), or for a stall at a change of what its attempt read that an action of a model makes, within 1 s of
  simulated time after it started. Not enforced: the access's answer comes from the model at run time, and the
  harness returns the completed access; it runs from one due action of a model to the next and panics, naming the
  access, when no action is due any more or once the access hasn't completed 1 s after it started (`# Panics` of
  `Harness::access` and `Harness::same_instant`). Guard: `tests/harness/replies.rs`
  `a_stall_without_a_known_change_panics`, `a_latency_on_a_stopped_clock_panics`,
  `a_stall_that_repeats_in_its_own_instant_again_panics`; `src/held_wake_tests.rs`
  `a_stall_no_action_wakes_panics_after_its_bound`. Exit: none planned; what stays is an access whose reads never
  change.

## Decisions
- `run_for` is the only run call, and a stop from outside goes through a [`StopHandle`]. Why: a run split at a
  granule makes the same steps as a whole run, so a stop never changes the result.
- Stop granules of 1 ms. Why: shorter, and the per-granule cost shows in the speed of a run; longer, and a stop
  of a busy guest waits for more host time.
- `pin_set` and `pin_set_at` keep their object-first names. Why: accepted tests and specs use them.
- The warning log is bounded and counts what it drops. Why: a host that never drains, such as a benchmark,
  keeps constant memory.
- The machine is not generic over the core. Why: one `dyn` call per stop granule (at most 1 ms of a run call) is cheap
  against a granule's work, and the run loop's decisions stay non-generic.
