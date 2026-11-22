# sim-periph

Read first: [Peripheral model](../../specs/architecture/peripheral-model.md),
[MMIO path](../../specs/architecture/mmio.md), [memory access](../../specs/architecture/memory-access.md)

The peripheral API and the framework side of a model. A model author writes a `#[model]` module (crate
`sim-regs-macro`) and uses the field types of this crate: its ports ([`Sampled`], [`Polled`], [`Pin`],
[`Stream`]), [`Stamp`], and [`State`], and the timelines of [`time`]. An owner, the machine in `sim-machine` or a
stand-in in tests, holds each model in an instance ([`Instance`], made by [`instance_of`]), which keeps the
model's rules: inputs only from wiring, effects collected after every handler, and one instant at a time. The
crate also has the register runtime ([`regs`], `__private::MappedMemory`), the register-policy layer
([`PolicyLayer`]), the bus a master sees ([`Bus`]), deferred writers ([`Deferral`]), the capability traits of path
elements ([`element`]) and the walk over them ([`Front`], [`through`]), and the instance of a CPU core
([`CoreInstance`]).

```text
 owner (machine or stand-in)
   │ Env { now, host }: RegisterHost for a register access, BusHost for every other handler
   ▼
 Instance ── one handler of the model ──► model fields
   │           (register method, reaction, trigger action, catch-up)
   │
   ├─ after the handler: value outputs evaluated, warnings taken
   ├─ changes(): changed values, once per instant ──► commit()
   ├─ commit_clocks(): the commit of clocks at the quiet point: anchors continued,
   │                    changed clock outputs handed over, triggers scheduled
   └─ end_instant(): buffers cleared
```

## Concepts
- A model: the `struct Model` of a `#[model]` module, with its register table ([`model::ModelDef`]).
- [`Sampled`], [`Polled`], [`Pin`], [`Stream`]: the framework's field types of a model's ports. [`State`] and
  [`Stamp`] are cells of the model's own state.
- A trigger: an `#[on(<timeline>)]` method, which the framework runs at each change of its timeline; the
  framework keeps its next change in the instance's timer queue.
- [`PortInfo`]: a port's name and its number of ports, in a model's [`PortList`].
- [`CatchUpRequest`]: what a catch-up is handed; a write method takes its write request, a field's
  `FieldWrite<R, V>` or a register's generated `<Desc><Reg>Write`.
- [`Instance`]: the trait of one model in its owner's slot; its typed implementation is crate-private.
- [`Env`]: what an owner lends an instance for one handler, the handler's time and the owner's host. The host
  traits are [`RegisterHost`] (no bus) and [`BusHost`]; [`Host`] names an owner's family of hosts, and
  [`StandInHost`] is the host of stand-in machines in tests.
- [`Clock`]: the clock form, also the kind of clock ports: a clock input holds the anchored clock
  ([`time::Anchored`]) that its producer's net delivers to every consumer.
- [`time`]: time as timelines ([`time::Timeline`], [`time::Seek`]): clock and counter forms, the anchored values
  the framework gives out ([`time::Anchored`]), steps, latches, stamps, and [`time::Now`], through which a
  handler asks a timeline for its value at its instant. The framework evaluates them for read methods, outputs,
  and triggers; the feature `check` adds the test helpers of their contract
  ([timelines](../../specs/architecture/timelines.md)).

## How it works

### The instant of an instance
1. The owner starts the instance: power-on is the model's constructor, and the first instant runs at the
   start.
2. Each handler operation (an input delivery, a trigger action, a register access, a catch-up) runs one handler
   at [`Env::now`] and books it through the host: [`RegisterHost::touch`] before it and
   [`RegisterHost::after`] with its [`HandlerEffects`] after one that can have changed the model.
3. After a handler that can change the model, the instance acts on the cells the handler wrote, which the
   tracking logged: written covered ranges are decided and written warnings are taken. A write turns red every
   memo that read the cell;
   only the red consumed outputs are evaluated again, and a green one keeps its value. After a pure read
   (`MappedMemory::read_pure`) nothing is reconciled.
4. The owner delivers the instant's changed values once, as net change, and repeats while handlers produce values.
5. At the quiet point the owner runs the commit of clocks: the anchors of the red `#[continuous]` methods
   continue, each changed consumed clock output goes to the owner for its consumers, and each trigger with a red
   memo gets its next change scheduled. A trigger due now or a delivered clock makes the instant go on; then the
   owner ends the instant.

### The cell tracking
A model's state is in cells: [`State`] fields, the framework's fields, and register fields (one cell per field of a
[`regs::RegStorage`]'s words), which the visit of [`Cells`] places in the owner's row for the slot. Each operation
of an instance (a handler, a refresh of its outputs) runs model code in an operation of the recorder
`sim_types::track`. The framework evaluates each value output, `#[continuous]` method, trigger, and read
method in a frame that records the cells it reads and the expiry its timelines give.
A write of a cell that a memo, a place of the machine's chains, or the framework reads lists its word; at the
operation's end the instance takes its row, and only the memos and places that read a taken word go red or flip.
A red memo recomputes at its next use, and an equal result changes nothing downstream.

```text
 operation ──► model code ──► writes: listed words ──► take ──► drain ──► memos red, entries flipped
 evaluation ──► frame ──► reads: (word, bits) ──► memo mask ──► watch
```

## Details and edge cases
- A register access never masters the bus: what it starts runs in a later event at the access time.

## Guarantees
- The instance's operations are the only way to change its framework state: the wire values, the timer queue,
  and the output slots are crate-private.
- `sim-machine`'s harness and the machine run a model by the same instance code, so an L3 test sees the model as a
  machine slot does.
- A register's write request is typed by its register: a write method's `<Description><Reg>Write` carries the
  value the write gives that register, and model code reaches a register's word only through its field cells, so a
  word of the register image never changes but through a cell the tracking sees (`sim-regs-macro`
  `tests/compile/module/fail_register_words_reached.rs`).

## Invariants not enforced by types
- **`state-serde-round-trips`**: a model's state and every other snapshot type writes in the snapshot format and
  reads back (`state::encode`). Not enforced: serde gives no type for "this `Serialize` impl cannot fail"; a
  hand-written impl or a field type without a postcard form is a bug of the model, found at its first snapshot (a
  state that does not read back is refused, a `StateError`, when the snapshot is decoded). Guard:
  `src/state_serde_tests.rs` `a_model_whose_state_cannot_be_written_panics_at_its_snapshot`,
  `a_model_whose_state_does_not_read_back_is_refused_at_its_decode`, `src/state.rs`
  `a_state_that_does_not_serialize_panics`. Exit: a `Result` through every snapshot (the machine's), a design
  change.
- **`reconcile-has-bus`**: a front with a pending Reconcile element is walked with a bus (`front.rs` `lent`). The
  machine's host lends its bus to every element handler (its `SlotsMut::handle`), and the machine walks a front
  only through `through`, which refuses a front with a Reconcile element at compile time. Not enforced: an element
  handler takes an `Option<&mut dyn Bus>` (`ElementHandler`), so the walk cannot tell by type whether its slots
  lend a bus. Guard: `tests/compile/module/fail_reconcile.rs`, `src/front_tests.rs`
  `the_walk_runs_translate_guard_timing_reconcile_target_shape_and_observe_in_order`. Exit: slots typed by whether
  they lend a bus (an associated type of `SlotsMut`), a design change.
- **`debug-registers-lent`**: `DebugTransfer::after_debug_access` is handed the core's instance that
  `CoreInstance::lend` lent together with these registers, so the downcast to the core's `#[model]` instance
  finds it.
  Not enforced: the owner keeps the two apart while it drives the instance (the instance in its slot table as
  `dyn Instance`, the registers as `dyn DebugTransfer`) and hands the instance back through its host. Guard:
  `sim-cortex-m` `src/debug/tests.rs` `the_lent_registers_transfer_only_while_the_core_is_halted`, `sim-machine`
  `tests/machine/probes.rs` `semihosting_is_served_through_dcrsr_and_dcrdr`. Exit: the owner lends the
  instance with its registers as one typed value, a change of the machine's host.
- **`anchor-freq-terms`**: the frequency of a running anchored clock (`Anchored<Clock>::freq`) has a nonzero
  numerator and denominator: a grid's period and denominator are at least 1, so `den * 10^12 / period` reduced, or
  rounded to a 64-bit numerator (`nearest_fit`, whose whole part is at least 1), is a frequency. Not enforced:
  the reduced terms (`n / g`, `d / g`, `nearest_fit`) are nonzero by arithmetic only, and `Freq::new` takes plain
  terms. Guard: `src/time/clock_tests.rs` `the_frequency_is_the_rate_of_the_edges_after_the_anchor`,
  `a_frequency_past_64_bits_is_rounded_to_a_denominator_that_fits`. Exit: an infallible `Freq` constructor
  from nonzero terms, a change of `sim-time` and `sim-types`.
- **`walk-value-type`**: the store a walk of a lazy pin's drive fills (`Outputs::walk_stale`, `Outputs::peek`: a
  `Vec` of the drive's value type) holds the type of the value that the model's `ModelDef::output` hands the walk
  for that port, so the walk's downcast of the store finds it. `#[model]` generates `output` to hand each port a
  value of its own type, and both callers pass a `Vec` of the port's type (`describe/wire.rs` `DriveWire`). Not
  enforced: `OutputSink::put` is generic over the value type, one method for every port of the model, so the walk
  sees the store only as `dyn Any`. Guard: `sim-machine` `tests/machine/lazy_pins.rs`
  `an_unobserved_lazy_pin_costs_no_commit_per_drive_change` and `a_tap_added_mid_run_sees_each_change_from_then_on`
  (a host's read walks the drive, `Outputs::peek`), `tests/machine/lazy_views.rs`
  `a_view_of_a_part_with_a_lazy_pin_ends_at_a_change_of_the_pin_s_drive` (a register read resolves the pin,
  `Outputs::walk_stale`). Exit: a sink typed by the port it evaluates (an `output` per port, generic over its
  sink's value type), a change of the generated code.
- **`noted-line-in-group`**: a line that the framework notes in a noted store, or that model code reads of it
  (`NotedLines::note`, `NotedLines::at`, which `NotedHandshake::request` reads), lies in the store's group. The
  generated store has one line per index of its input's `PortIndex`, the framework notes only the ports of the
  input's group (the build refuses a wire to an element past it), `request` takes a line of the group's type, and a
  restore takes only a store of as many lines whose noted list names its lines with changes once
  (`NotedLines::fits`, a `StateError` otherwise). Not enforced: the store takes a line as a `usize`, one store type
  for every group size. Guard: `src/model/noted_tests.rs` `a_note_of_a_line_past_the_group_panics`,
  `a_read_of_a_line_past_the_group_panics`, `a_store_refuses_a_saved_store_of_another_line_count`,
  `a_store_refuses_a_saved_noted_list_that_is_not_each_line_with_changes_once`; `src/instance/noted_tests.rs`
  `a_snapshot_with_a_noted_store_of_another_line_count_is_refused_and_restores_nothing`. Exit: the noted store goes
  with `Note` and `#[on_noted]` in the rebuild of the DMA handshake, which moves the core's lines to polled inputs
  whose recorded changes the core reads, and GPDMA's request lines and TIM's acknowledge to the rebuilt handshake.
- **`reaction-places`**: a model has fewer than 16 383 `#[on]` methods, so the place of each in source order fits
  the place bits of its timer queue entries below the place of the inputs without a reaction (`timer::place`).
  `#[model]` generates the port table whose reactions these are. Not enforced: the table's reactions are a slice of
  any length, and the place bits of an entry's key are 14. Guard: `src/timer.rs`
  `a_place_below_the_place_of_the_inputs_without_a_reaction_is_kept`,
  `the_place_of_the_inputs_without_a_reaction_is_no_place_of_a_reaction`. Exit: `#[model]` refuses a model with
  that many `#[on]` methods, a change of `sim-regs-macro`.
- **`entry-ports`**: a model samples only flat input ports below 2^16 and has fewer than 2^30 output ports, so the
  port of each timer queue entry fits its port bits: 16 below the place of a reaction's entry
  (`timer::input_port`), 30 below the tag of an output's entry (`timer::LineEntry::output`); a lazy pin's drive
  port is a 32-bit key in a peek (`model::ports::peek_value::key`). A port that never samples, such as a line of a
  wide noted group, may lie past 2^16. `#[model]` generates the port table whose ports these are. Not enforced: the
  table's inputs and outputs are slices of any length, with counts of any size, and the kind of an input says only
  at run time whether it samples. Guard: `src/timer.rs` `the_last_sampling_port_takes_the_last_port_bits`,
  `a_sampling_of_an_input_port_past_the_port_bits_panics`, `an_output_port_past_the_output_bits_panics`, and the
  last output port in `keys_order_masters_first_then_by_slot_trigger_and_output_before_counted_entries`;
  `src/model/ports.rs` `a_peek_key_of_a_drive_port_past_32_bits_panics`. Exit: `#[model]` refuses a
  model whose sampled inputs or outputs reach that many ports, a change of `sim-regs-macro`.
- **`anchor-id-cells`**: the first cell of a `#[continuous]` method's slot has an index below 2^20 in its row's
  table, so the slot's id, the cell's id with the row above the index (`AnchorId`, `track::cell_id`), names it
  alone and is never `u32::MAX`, the id of a clock no placed slot anchors; a clock keeps that id in 4 bytes of its
  anchor. Not enforced: the visit of a model's cells counts them in a `u32`, and no type bounds a model's cells.
  Guard: `src/time/anchors_tests.rs` `every_slot_place_has_an_id_of_its_own_and_none_is_the_id_of_no_slot`,
  `a_slot_past_the_index_bits_of_a_cell_id_has_no_id`. Exit: the build refuses a model whose cells pass the index
  bits of a cell id, a change of the cell visit.
- **`timeline-value-and-next-change-agree`**: [`time::Timeline`] and [`time::Seek`] implementations agree with
  themselves ([timelines](../../specs/architecture/timelines.md#invariants-not-enforced-by-types)).
- **`latency-links`**: a [`time::Latency`] holds at most four links, so `a.then(b)` finds a free link for each
  link of `b`. Not enforced: a latency is `Copy` and without an allocation, so its chain is an array of fixed
  length, and the number of links a model chains is known only when it runs. The framework never chains a path's
  latencies into one `Latency`: each step's reply counts its own from where it starts. Guard:
  `src/time/latency_tests.rs` `a_fifth_link_panics`. Exit: none planned; a chain that grows needs an allocation.
- **`stall-reply-value`**: a model reads the value of a reply only where it has one, never of
  `Reply::stall_until`'s, which holds the access and repeats it. Not enforced: the agreed `Reply::into_result`
  returns a `Result<V, E>` for every reply, and a stall has neither. Guard: `src/model/effects_tests.rs`
  `a_stall_reply_has_no_value`. Exit: a stall of its own type, a change of the agreed `Reply` API.

The typed views of a slot (`dyn Instance::of`, `of_mut`), the typed instances of a `#[model]` wire's ends
(`describe/wire.rs`), the test core a recorder reaches (`test_core.rs`), the model of a chain's middleware
step (`walk.rs`), and the slot a machine runs that step on (`dyn Instance::step::<M>`, `slot.rs`; in `sim-machine`
`path/machine.rs`: `Resolved::slot`, `Resolved`'s `part`, and `MachineParts::run`) rely on `slot-handle-model`
([core and machine](../../specs/architecture/core-machine.md#invariants-not-enforced-by-types)).

## Decisions
- An instance is generic over its owner's host family, and the owner holds it as one `Box<dyn Instance<H>>`.
  Why: one dynamic call per operation, and every host call inside it is static.
- There is no untyped input entry point. Why: hand-written input dispatch is impossible.
