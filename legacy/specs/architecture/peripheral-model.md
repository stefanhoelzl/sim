# Peripheral model

Crates: `sim-periph`, `sim-types`, `sim-regs-macro`, `sim-periph-generic`, `sim-svd`, `sim-machine`
Read first: [machine description](machine-description.md), [laziness](laziness.md)

A peripheral model is one `#[model]` module: a description, the part a machine description holds, and a private
`Model` struct that holds the model's state in cells, its ports, and its methods. The machine owns every model in a
slot. Models never reference each other; they reach the rest of the machine only through their ports and, as bus
masters, through the bus. Because `Model` holds the whole state, it's also the snapshot, and a model runs the same
in a machine and in a test harness. The framework records which cells an action wrote and which cells each of its
own computations read, so after an action it does only the work that the written cells make necessary. The page for
model authors is [model](../../docs/reference/model/model.md); this page describes how the framework runs a model.

```text
 register access ──► #[read] / #[write] method ──────┐
 input sampling  ──► #[on(input)] reaction ──────────┤
 timeline change ──► #[on(timeline)] trigger action ─┼──► Model fields (cells)
 catch-up        ──► #[catch_up] method ─────────────┘        │ writes of watched cells
                                                              ▼  after the action
                     instance (in a machine slot; a harness is a machine)
                       takes the written words: red memos, flipped places,
                       the framework cells written (anchors, warnings, samplings)
                       evaluates red consumed value outputs, appends stream items
                                                              │
                                                              ▼
                     the machine commits them at the action's instant
```

## Concepts
- **Model**: a module with `#[model]` (`sim-regs-macro`): the description (`pub struct Usart`, its fields the
  parameters, built with `Usart::builder()` or `Default`) and `Model`, which the framework creates from the
  description. The macro generates the builder, the port handles of the description, the register tables, the
  visit of the cells, and a hidden trait with the read and write methods.
- **[Slot](../glossary.md)**: the place of one model in the machine; the model lives in an instance there.
- **[Cell](../glossary.md)** (`State<T>`, `Stamp`, `Each<I, State<T>>`, `sim-periph`): a value of model state
  whose reads (`Deref`) and writes (`DerefMut`) the framework records. Each register field without a read method is
  a field cell, and the framework's own fields (an input's sampled value, the anchors, the warnings) are cells too.
- **Memo**: a result the framework computes from the cells and keeps with its read set and its expiry: a value
  output, a `#[continuous]` method's anchored value, a trigger's timeline and guard, a `when` guard, or a read
  method's answer ([red-green memoization](../glossary.md)).
- **View** and **action**: a method with `&self` is a view, memoized; one with `&mut self` is an action, which may
  take `fx: &mut Effects`.
- **Ports**: the `pub` items of `Model`: value outputs (`pub fn`), stream outputs (`Stream<T>`), inputs
  (`Sampled<T>` and `Polled<T>`), connectors, and the pin pair ([ports](ports.md)).
- **`#[continuous]` method**: a method that returns a clock, counter, or latch form whose shape changes at run
  time; the generated accessor returns its `Anchored<T>`, continued across each change of the form, with the
  anchor in a framework cell ([timelines](timelines.md#anchors-and-continuation)).
- **[Trigger](../glossary.md)**: `#[on(<timeline>[, when = <guard>])]` on a method; each change of the timeline
  while the guard holds runs it ([timelines](timelines.md#triggers-on-timelines)).
- **`Effects`**: what an action and a warning view get: `fx.warn(w)` and `fx.value(&timeline)`.
- **Default stub**: the generated `#[model]` of a peripheral that has no model of its own, one per register layout
  of the board's unmodeled peripherals (`sim-periph-stm32`).

## How it works

### Ports
A port has one declaration, and its kind follows from its type or its signature: a `pub fn` of `Model` is a value
output, and a `pub` field is an input, a stream output, a connector, or a pin pair by its type
([ports](ports.md)). The macro generates a handle per port as a method of the description
(`usart1.irq()`), typed by the description and the value type, so `.to` between two handles of different value
types doesn't compile. Values travel in their real type. Across models, a committed change reaches its receivers
one instant later: a sampled input at the `k`-th edge of its sampling clock, a polled input through the source's
timeline. The wiring is in [machine description](machine-description.md).

### Actions and what they take
The framework calls a model's methods, each with what it may use; there is no context object:
- A read method takes its read request (a field's `FieldRead<R>`, a register's `<Desc><Reg>Request`), a write
  method its write request (a field's `FieldWrite<R, V>`, a register's `<Desc><Reg>Write`, with `written()`), and an
  array method the element's index ([register DSL](register-dsl.md#register-methods)).
- A reaction takes optionally `fx`, the index of an input array, `change: &Change<T>` of a value input, and
  `items: &[T]` of a stream input; a trigger's action takes optionally `fx` and `change: &Change<T>` of its
  timeline.
- `fx.value(&timeline)` is the only way an action asks for a value at its instant; a model never reads the instant
  itself ([timelines](timelines.md#values-in-handlers-and-the-expiry)), which also names the users of the hidden
  `fx.instant()`. The core is the one exception: its `on_event`, and its run hook after a run that ended
  `RunEnd::Retry`, take the point where its instructions resume from the hidden `fx.instant()`
  ([the core boundary](core-machine.md#the-core-boundary)).
- A `#[catch_up]` method of a deferred writer gets a `CatchUpRequest`
  ([deferred writers](machine-description.md#deferred-writers)).

Reactions, trigger actions, and `#[catch_up]` methods of GPDMA and of the test models that master the bus take
`bus: &mut dyn Bus`, a hidden form, and issue each access on one of their master ports (`MasterPorts`) through
`bus.on(port)`, such as `bus.on(GpdmaPort::P0).read(..)`; the gate check `hidden-seams` (statement 7) holds the list
of the files whose `#[on]` methods may take it and fails at such a method in any other file, and at a listed file
without one.
Register methods have no bus: as in hardware, a register access starts bus traffic at the earliest in the next
event, for example in the action of a trigger whose timeline it changed. So no access ever nests inside another.

The actions of one model in one instant run in one pass: the bus accesses first, then the hardware actions
(reactions and triggers) in the order of their methods in the source. At an instant after 0
([timelines](timelines.md#triggers-on-timelines)), a trigger whose timeline an earlier action of the instant changes
at that instant runs once, after that action ([instants](instants.md)).

### Effects
An action changes the model's cells. After the action, the instance acts only on what the action wrote, as the take
of its operation tells ([cells and tracking](#cells-and-tracking)); a pure read writes nothing:
- Value outputs: the instance evaluates each consumed value output whose memo went red; a green one keeps its
  value, and there is no explicit set.
- Stream outputs: every item appended with `self.tx.push(v)`, in order; the framework keeps an item until every
  watched receiver sampled it.
- Time: the cells a trigger's timeline or guard reads, for example a `Stamp` recorded with
  `self.done.record_after(d)` or a count stored from `fx.value(&self.cnt())`; at the commit of the instant the
  framework schedules each trigger whose memo went red at its timeline's next change. A timeline over a clock
  input counts its edges, so a clock change moves the change without model code.
- Anchors: at the quiet point after an action of the model, the instance continues each `#[continuous]` method
  whose memo went red and applies the loads and restarts of its `_mut` handles; only a consumed clock output gets
  handed over ([laziness](laziness.md#consumed-outputs)).
- Warnings: `fx.warn(w)`, taken only if the action wrote the warning cell. A view that warns keeps its warnings
  with its memo, which reports them again on each read it serves.

An IRQ line change ends the CPU's block as a consumed output; a model never asks for a block exit itself.

### Cells and tracking
- **Cells.** Every field of `Model` is a cell, a port, or a parameter: a `State<T>`, a `Stamp`, an
  `Each<I, State<T>>`, a field cell of a register, or a framework field (an input's sampled value, the anchors'
  carried parts and queued loads, the warnings, a deferred writer's covered ranges). `State<T>` needs
  `T: PartialEq + Clone + Serialize + DeserializeOwned`, and `State` has neither `PartialEq` nor `Clone`, so no cell
  sits inside the value of another. The macro generates the visit of the cells, so no hand-written visit hides
  model state. A field cell's place is its register's word and the field's lowest bit: a read of a field records
  that bit, and a register store marks the fields whose bits changed.
- **Places.** The framework visits a model's cells in declaration order at build and restore, and stores in each
  cell its place: the position of its word in the thread's dirty buffer and its bit in that word. The owner lays
  out one row of words per slot, sized by the model's cell count, 64 cells to a word. Word 0 is the scratch word,
  outside every row.
- **Operations.** Every change of a model runs in an operation of its instance (`Tracked`, the only holder of
  `&mut` to the model): an action, the framework's own writes to its fields, a refresh. Before model code runs,
  the operation installs the owner's row watch in a mirror beside the thread's buffer. A write sets its
  bit and lists its word only if the mirror has the bit, so a write nothing watches lists nothing. At its end the
  operation takes the words listed in its row; with nothing listed, the take is one load.
- **Row watch.** The cells whose write the owner acts on: the framework's cells, the cells a place or an engine
  cache entry read, and the cells a green memo read ([row watch](../glossary.md)).
- **Drain.** The taken words mark red the green memos that read one, hand the places and entries that read one to
  the cache, which flips them ([memory access](memory-access.md#invalidation)), and note which framework cells the
  operation wrote. A per-word index of the memos and entries that read a word makes the drain visit only the
  taken words.
- **Assignment of a whole cell.** Dropping a placed cell in an operation of its owner counts as a write of it and
  makes the slot visit its cells again, so the framework sees `*self.x = v` as well as a replaced cell. A model
  leaves its instance (the old model of a restore) only with every cell without a place, so it writes only the
  scratch word, and two owners on one thread never see each other's words.

### Memos
- The framework memoizes each value output, each `#[continuous]` method, each trigger's timeline and guard, each
  `when` guard, and each read method that wrote nothing ([red-green memoization](../glossary.md)). It evaluates a
  memo in a frame that records the memo's [read set](../glossary.md): per word of the slot's row, the bits the
  evaluation read. A repeated read of one word costs one OR, and a read outside every frame costs one load and
  records nothing.
- A memo stays green until a taken word overlaps its read set or its expiry comes: the earliest next change of
  the timelines its evaluation asked for their value through `fx.value`
  ([timelines](timelines.md#values-in-handlers-and-the-expiry)). A red memo computes again at its next use, and a
  result equal to the one before changes nothing downstream (backdating).
- The memo of a read action keeps the result only if the action wrote no cell.
- A memo turns into a [direct memo](../glossary.md), called without a frame and never green, for one of three
  causes: its recorded evaluation read the instant itself (the hidden `fx.instant()`, which names no timeline and
  gives no expiry), the access (an accessor of the request other than its offset,
  [register DSL](register-dsl.md#register-methods)), or a cell without a place; its last 4 recorded evaluations
  wrote a cell, so a writing evaluation before that leaves it red; or it went red in 4
  [refresh epochs](../glossary.md) in a row (its red streak).
- A memo other than a read method's counts its red streak with a counter of its own: each refresh epoch in which
  it records without writing a cell counts once. A refresh epoch with no such recording starts the count again:
  one the memo answered green in, one that didn't evaluate it, and one whose only recordings wrote a cell. A
  read method's memo has no red streak, because a refresh never asks it: it stays memoized however often it goes
  red. A memo that records every evaluation, a value output's whose reads the cycle check of polled inputs watches
  (`Instance::watch_reads`), turns direct neither for its red streak nor for its writes. Every other memo, the
  core's among them, has its red streak.
- A memo that turned direct for the instant, the access, or a cell without a place stays direct until the
  model's memos all go red, at a restore. One that turned direct for its writes or its red streak records again at
  its `2^k`-th use, `k` being how often it turned direct since then (at most 16): a quiet one turns green again,
  and one whose result stays unfit for a memo pays a recording at logarithmic intervals. This way back leaves the
  memo one writing evaluation or one red refresh epoch short of its streak.

### Power-on, reset, and snapshots
- Power-on is the model's build from its description; the instance runs its first instant at the start. From
  outside, a model is never reset: the host, the tools, and the harness build it again from its description.
- A model resets itself in an action, in its reaction to a reset input: the generated `self.reset()`, or
  `self.reset(kind)` for a model with a `#[derive(ResetKind)]` enum, writes every cell not marked
  `#[survives(kind)]` to its reset value through the tracked path, sets its counters to 0, restarts its clock
  phases, and rejoins its inputs from their current value, so no reaction runs for a value the input already had.
  The anchors of a surviving `#[continuous]` method continue. The reset allocates nothing.
- An action never moves a value past a cell's `DerefMut` and `Drop` (`mem::swap`, `mem::replace`, `mem::take`,
  slice reordering): the clippy configuration of the model crates other than `sim-periph` bans these methods
  (`cells-in-place`, below).
- No code skips a drop, because a register's `RegMut` writes its cell when it drops: the lints of the workspace
  refuse `std::mem::forget`, `std::mem::ManuallyDrop::new`, and `Box::leak` in every crate (fixture in
  `tools/gate/testdata`; the rule and its two exceptions:
  [coding guidelines](coding-guidelines.md#determinism-hygiene-enforced-via-clippy-disallowed-types--disallowed-methods)).
- `Model` is the snapshot (serde); a cell serializes as its value and carries no place. A sampled input's last
  sampled value and its pending change, the retained stream items, clock inputs, stamps, and the anchors are state,
  and the framework derives the timer queue from them. On restore, the framework places the cells, evaluates the
  consumed value outputs once, treats the results as delivered, and schedules the triggers, samplings, and output
  changes after the restore instant ([snapshots](snapshots.md)).

### Registers
`#[model(regs = <x>_regs)]` takes the register list that `svd2regs` generates from the SVD; `regs` is optional,
and a model without registers has no window. The list holds the reset values, so the generated reset writes them.
Each field has at most one `#[read]` and one `#[write]` method, and so has each register; a field with neither is
plain storage. The DSL is in [register DSL](register-dsl.md); the path of an access to the register methods is in
[MMIO path](mmio.md).

The words of a model's registers live in its [register image](register-dsl.md#register-image), which the engine
maps so that it serves a word without a model call. The instance registers the image at build and keeps it; a
restore writes each cell in place and the decoded words into the model's own register image, named by its type,
so the engine's mappings stay valid. An inline store
writes a word without the tracking, which is sound only while nothing reads the word's cells: the machine gives a
word its store kind only then, and a reader that comes to a cell of the word, or a memo that turns direct, ends it
([MMIO path](mmio.md#register-image)).

### Behavior style
A model's behavior is its actions plus an explicit state machine in its cells.

## Details and edge cases

### Default stub
- A peripheral without a model of its own is a Default Stub: `svd2regs --stubs` (`./x regs`) generates one
  `#[model]` module per distinct register layout of the board's unmodeled peripherals (`u585_stubs`), its register
  list with the reset values and field modes of the SVD and every register marked `unmodeled`, and a table of
  the placement of each stubbed peripheral. It resolves `derivedFrom`, and peripherals with identical register lists
  share one module.
- A stub is a real mapping, placed like any model with registers at an interconnect output, the external PPB's
  included.
  Loads return the stored value, the reset value until written. Stores go through the SVD field modes:
  read-only bits keep their value, write-only bits read 0, `w1c` bits clear, read actions apply, and write-once
  bits lock.
- The first access to each register raises one `Warning::Unmodeled { offset }`. A word without a register
  reads 0, ignores writes, and raises `Warning::Unmapped` on every access. Sub-word accesses act on their byte
  lanes without a warning. Peeks never warn.
- Exclusive accesses need nothing of the stub: the core's monitor is local, `LDREX` is a load, and a `STREX`
  that passes the monitor is a store.
- A stub has no behavior and special-cases no bit: a poll for a ready or busy flag that the reset value doesn't
  satisfy never ends. Such a peripheral needs a real model.
- A stub has no bus clock and one `reset` input, whose assertion returns every register to its reset value;
  registers already warned about stay warned.
- The generator's rules for SVD defects: of registers sharing an offset, the first in document order stands for
  the word; reset bits outside the fields become read-only bits; an 8-bit or 16-bit register is its 32-bit word.

### Silicon errata
- A model is faithful to the hardware by default and models one silicon revision, which its chip crate
  chooses.
- An erratum whose effect the vendor leaves undefined (`data may be corrupted`) isn't modeled; entering the
  critical situation raises a trace warning instead.

### Switch mechanism
- Each modeled erratum is a parameter of the model's description, a two-valued enum (`erratum_2_21_2: Feature`
  of USART), with the modeled revision's value, the erratum on, as its default.
- Tests set the parameters through the builder, to select the reference-manual behavior or to show an erratum.

### Warnings
- A model reports model-level warnings, such as an unimplemented feature, through `fx.warn(w)` with a variant of
  its own `#[derive(ModelWarning)]` enum; the instance takes them, in order, after every action that raised one.
  Models never use `tracing`.
- The policy warning of a register window (`Warning::Unmapped`) isn't the model's:
  the register-policy layer in front of the window raises it at the access time, attributed to the window's
  model ([MMIO path](mmio.md#concepts)).
- The machine keeps both kinds in one log, up to `BuildOptions::warning_limit`, and `Machine::take_warnings`
  takes them; a harness shows them with `h.warnings()`.

## Guarantees
- Inputs come from wiring only. An input has `Deref` and no `DerefMut`, and setting its value is crate-private in
  `sim-periph`; generated code reaches the framework only through the hidden module `sim_periph::__private`,
  which models never name ([ports](ports.md#guarantees)).
- A reaction on an item that isn't an input, a wrong method signature, a call of a read or write method from
  model code, a write of a parameter, and a `build()` with a required parameter missing don't compile. The compile
  tests in `crates/sim-regs-macro/tests/compile/module` hold this.
- A model holds no host handle: its cells require plain serializable data.
- A model runs without a board: a `Harness` ([testing](testing.md)) is a machine with a test core, so it runs the
  model with the same instance rules as a board's slot.
- Memoization changes how often the framework computes, never a result: a green memo answers only while no cell of
  its read set changed, and a read the frame can't record makes the memo direct. The L5 equivalence tests and the
  property test `memoized_results_are_the_recomputed_ones` (`sim-periph`) compare from outside.
- The cost of the tracking follows reads and changes, not the size of the model: a take, a drain, a check, and a
  flip visit the words an operation touched or a memo read. Test: `sim-periph` `src/instance/tracked_tests.rs`
  `an_operation_visits_the_words_it_read_and_wrote_whatever_the_model_s_size` (2^16 cells and 128 cells).

## Performance
Measured at c0c24de3, callgrind instructions in the gate profile:
- Per access, with the loop of the micro test: a write nothing watches 19, a watched write to a word already
  listed 31, a read outside every frame 12, a read in a frame 59; an operation whose one write nothing watches 31,
  and one with a watched write and its take of one word 126.
- Per call on the speed rows: a take of one listed word 68; the drain after it 53, plus 44 to 78 for the memos and
  45 to 127 for the framework cells (a flip: [memory access](memory-access.md#performance)); a direct recompute 29
  to 33 of bookkeeping beside the computation; a direct read method 31.
- The functions of the tracking take, of the seven profiled speed rows, 0.00 % (`p4_gpio_bitbang`) to 8.9 %
  (`s3_timdma`); the mirror test of a write, the idle read, and the install of an operation, inlined into their
  callers, aren't in that share.
- A cell holds its 12-byte place beside its value: `State<u32>` is 16 bytes.

## Invariants not enforced by types
- **`cells-in-place`**: outside the three model crates (`sim-periph-stm32`, `sim-periph-generic`, `sim-cortex-m`),
  no code moves a cell; a restore writes each cell in place and marks every cell written.
  Not enforced: the clippy ban on the methods that move a cell without `DerefMut` or `Drop` (`mem::swap`,
  `mem::replace`, `mem::take`, slice reordering) holds per crate; a model's own code reaches its cells as fields,
  and cargo has no per-target `clippy.toml` for the test models of `sim-periph` and `sim-machine`. It has no
  planned exit. Site: the mark of every cell at a restore (`InstanceOf::restore_state`). Guard: `sim-periph`
  `src/memo_tests.rs` `a_restore_marks_every_cell_written_and_every_memo_red`, the reassignment tests of
  `src/track/tests.rs`, and the clippy fixtures of the ban (`tools/gate/testdata`).

## Limits
- Models are Rust code; there are no runtime-scriptable models.
- No code maps a silicon revision to the errata parameters; each machine description sets them on the builder.
- A model has at most 2^20 cells: a cell id has 20 index bits beside its 12 slot bits. No build check holds the
  limit: cell 2^20 + k gets the id of cell k, so the tracking lists a place that read it under the word of cell
  k, and a write of the cell doesn't flip the place; the framework notes a write of a framework cell past the limit
  as one of cell k.
- A memo direct for the time, the access, or a cell without a place stays direct while it's quiet, so it pays its
  computation at every use where a recorded memo would be green. Each of these causes has its exit in the
  [decisions](../planned/reactive-state/decisions.md) on direct memos: a time read with the expiry of time reads, an
  access read with attribute keys, and a read of a cell without a place with generated cells that the visit
  reaches. A memo direct for its writes or its red streak pays its computation until its next recording, at most
  `2^16` uses.
- The thread's buffers of the tracking (the dirty buffer with its mirror, the row tags, the list of dirty words,
  the frame scratch words, and their touched list) at least double when they grow, and the old ones leak: per
  thread that ever ran a model, the leaked buffers hold at most twice the largest size of each until the process
  ends.

## Decisions
- `Model` is the snapshot. Why: no second state format, and snapshot safety is a trait bound.
- Model state in cells that record their reads and writes, and memos of what the framework computes from them.
  Why: after an action the framework does only the work the written cells make necessary, and no author writes a
  list of what a result depends on.
- The recorder is a thread-local buffer reached by one load, not a handle in each cell. Why: it measured as fast or
  faster, and it also sees the cells the visit can't reach, so their readers turn direct instead of green.
- Each method gets what it may use as its own arguments, not a context object. Why: each kind of method gets
  exactly what it may use, and register methods get no bus.
- Register methods never master the bus. Why: no nested accesses, by type, as in hardware.
- A model resets itself through its generated reset, and the framework never resets a model from outside. Why: a
  reset is the hardware's reaction to a reset line, and the model decides what survives it
  ([power and reset](power-and-reset.md#decisions)).
- Errata switches are parameters of the description. Why: the description is the power-on state. Rejected: a
  global errata registry queried at run time (a hidden dependency) and cargo features (not switchable per
  machine).
- A peripheral without a model is a stub from its SVD layout, not a fault. Why: firmware that only configures
  it runs on, and the warnings show what it touched.
