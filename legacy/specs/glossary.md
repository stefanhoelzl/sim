# Glossary

The project's terms, one line each, with the doc that explains them.

- **Anchored clock**: a clock form with the count and phase where its current form began (`Anchored<Clock>`), the
  value a clock input holds and a `#[continuous]` accessor returns; only an anchored clock is a timeline. See
  [timelines](architecture/timelines.md#concepts).
- **Block**: guest instructions translated as one unit: IR ops ending in one terminator. Loops exist only between
  blocks. See [the IR](../crates/sim-ir/README.md).
- **Cell**: a value of model state whose reads and writes the framework records: a `State<T>` or `Stamp` field of
  `Model`, a field cell, or a framework field. See [peripheral model](architecture/peripheral-model.md#cells-and-tracking).
- **Composite**: a struct whose private fields are its parts (`#[derive(Composite)]`); its constructor wires the
  parts, and its public port methods are its outer ports. See [machine description](architecture/machine-description.md).
- **Connector**: a pair of ports in one field, an input half and an output half, that `.to` joins only with its
  mirror, such as `Requester<R>` and `Handshake<R>`. See [ports](architecture/ports.md#concepts).
- **Counter**: a count of a clock's edges through a wrap and a direction (`Counter`); anchored, it's a timeline
  with the queries `wraps()`, `reaches(v)`, and `below(v)`. See [timelines](architecture/timelines.md#concepts).
- **Description**: the part of a model in a machine description, the `pub struct` of its `#[model]` module, whose
  fields are its parameters; by extension, what a machine is made of and how it's connected, which
  `Machine::build` uses once to create the instances. See [machine description](architecture/machine-description.md).
- **Direct memo**: a memo that the framework calls like a plain function, without recording its reads and never
  green, until its model's memos all go red or, after its writes or its red streak, until it records again. See
  [peripheral model](architecture/peripheral-model.md#memos).
- **Field cell**: the cell of one register field without a read method, at the field's lowest bit of its register's
  word (`self.cr1.ue`). See [register DSL](architecture/register-dsl.md#concepts).
- **Front-end**: the translator from one instruction set to the IR, such as `sim-isa-thumb`. See
  [the IR](../crates/sim-ir/README.md).
- **Gate**: the statements that must hold for a tree to land, checked by `./x gate` and inside `./x merge`. See
  [the gate](process/README.md#the-gate).
- **Instance**: what runs: models in slots, memories as machine-owned buffers, and the core as executor. See
  [machine description](architecture/machine-description.md).
- **`Instant`**: a point in simulated time, picoseconds since the machine started; `SimDuration` is a span of it.
  See [time model](architecture/time-model.md#concepts).
- **Item**: one line of the backlog, named by an ID such as `A-docs-cleanup`. See
  [the backlog](process/README.md#backlog).
- **Laziness**: the design rule that nothing is computed or scheduled unless something can observe it at that
  time. See [laziness](architecture/laziness.md).
- **Oracle**: another implementation the simulator is compared with: Unicorn and QEMU for instructions and test
  firmware; when they disagree, a hardware capture decides. See [testing](architecture/testing.md).
- **Place**: where a cell writes: the position of its word in the thread's dirty buffer and its bit in that word,
  given by the framework's visit of the model's cells. A cell the visit can't reach is a cell without a place and
  writes the scratch word. See [peripheral model](architecture/peripheral-model.md#cells-and-tracking).
- **Place index**: the CPU's index of the places of the interconnects' chains (a chain's kept answer for an address
  range) whose target is a register of a window: for an address, width, and direction, the register access one
  call makes. See [MMIO path](architecture/mmio.md#the-routed-path).
- **Polled input**: an input without a synchronizer (`Polled<T>`): the model reads the source's timeline where it
  needs a value, and the input causes no reaction. See [ports](architecture/ports.md#concepts).
- **Port**: a connection point of a model: a `pub` item of its `Model`, a value output, a stream output, an input,
  a connector, or a pin pair. See [ports](architecture/ports.md).
- **Port handle**: a method of a description that names one of its ports (`usart1.irq()`), typed by the
  description and the value type; `.to` wires two of them. See [ports](architecture/ports.md#concepts).
- **Protected file**: a file an implementer does not change, such as accepted specs, L3 tests, and golden
  outputs. A fresh reconciler decides a question about one. See [reconciler](../.claude/agents/reconciler.md).
- **Read set**: the cells one evaluation read: a memo's evaluation, or a walk of the MMIO path. See
  [peripheral model](architecture/peripheral-model.md#memos) for a memo's and
  [memory access](architecture/memory-access.md#concepts) for a walk's.
- **Red-green memoization**: the framework keeps a result with its read set and its expiry; a write of a cell in
  it or the expiry turns the result red, a red result is computed again at its next use, and an equal result changes nothing downstream. See
  [peripheral model](architecture/peripheral-model.md#memos).
- **Refresh epoch**: one evaluation round of an instance's outputs after an action; a memo other than a read
  method's that is red in 4 refresh epochs in a row turns direct. See
  [peripheral model](architecture/peripheral-model.md#memos).
- **Register image**: a model's register words in their image (`RegisterImage`, laid out by register offset, with
  a view slot per register), plus the engine's mappings of it at each window site, with each mapping's kind bytes
  and formula records; it serves a register word without a model call while its kind says so. See
  [register DSL](architecture/register-dsl.md#register-image) and [MMIO path](architecture/mmio.md#register-image).
- **Requirement ID**: `<P>-<nnn>-<slug>`, such as `USART-001-register-windows`; the slug never changes. See
  [writing style](writing-style.md).
- **Row watch**: the cells of a slot whose writes its owner acts on: the framework's cells, the cells a place or an
  engine cache entry read, and the cells a green memo read. See
  [peripheral model](architecture/peripheral-model.md#cells-and-tracking).
- **Sampled input**: an input with a synchronizer (`Sampled<T>`): it takes a change at the `k`-th edge of its
  sampling clock, where its reaction runs. See [ports](architecture/ports.md#delivery).
- **Slot**: the machine-owned place of one peripheral model; models refer to each other only through ports. See
  [peripheral model](architecture/peripheral-model.md).
- **Stamp**: a cell of the instant of an event (`Stamp`), written only by `record()` and its variants. See
  [timelines](architecture/timelines.md#concepts).
- **Test layers**: L0 unit, L1 instructions, L2 core and exceptions, L3 peripherals, L4 firmware, and L5 system
  properties. See [testing](architecture/testing.md).
- **Timeline**: a value over time, with its value at an instant and its next change (`Timeline`); models describe
  time-dependent state as timelines, and the framework evaluates them. See [timelines](architecture/timelines.md).
- **Trigger**: a method with `#[on(<timeline>)]`; each change of the timeline runs it. See
  [timelines](architecture/timelines.md#triggers-on-timelines).
- **Watch**: the machine's observer behind every place and every walk of the chains, holding the taps. See
  [memory access](architecture/memory-access.md#concepts).
- **Wire**: the connection of one or more outputs to the inputs `.to` joined them with, resolved by the value type
  when several outputs drive it; a pin net is the wire of a pin. See [ports](architecture/ports.md#wiring).
