# Ports

Crates: `sim-periph`, `sim-regs-macro`, `sim-machine`, `sim-types`, `sim-iface`
Read first: [machine description](machine-description.md), [peripheral model](peripheral-model.md)

The ports of a model are `pub` items of its `Model`: a `pub fn` is a value output, and a `pub` field is an input, a
stream output, a connector, or a pin pair by its type. A description wires an output handle to an input handle of
the same value type with `.to`; the machine turns each wire into a typed delivery step. A value output delivers its
net change per instant, and a stream counts its items; a receiver takes a change at its sampling or reads its
source's timeline. Only the framework sets inputs and hands out outputs, so a model can't write its own inputs or
take back what it appended. The page for model authors is [ports](../../docs/reference/model/ports.md).

```text
 mod usart: struct Model {                                    description
   pub kernel_clock: Sampled<Clock>, ◄── clock wire ◄─────── rcc.usart1_ker_ck()
   pub reset: Sampled<Reset>,        ◄── wire ◄───────────── rcc.usart1_rst()
   pub tx: Stream<UartDrive>,        ──► items ──► wire ──► the line's other end
 }
 impl Model {
   #[on(reset)] fn system_reset(&mut self)                      reaction at a sampling
   #[on(self.tx_end())] fn tx_stage_ended(&mut self, fx: &mut Effects)    trigger on a timeline
   pub fn irq(&self) -> Level ──► memo ──► commit ──► wire ──► core.cpu.irq(61) (polled)
 }
```

The picture shows USART's ports: its kernel clock and reset inputs, sampled from the wires of RCC's outputs; its
transmit stream, whose items reach the line's other end; and its interrupt output, a view whose committed value the
core reads through its polled line.

## Concepts
- **Value output**: a `pub fn(&self[, index]) -> V` of `Model`, a memoized view, as a value or a timeline of it
  ([timelines](timelines.md#timeline-outputs)). `V` needs `PartialEq + Clone`.
- **Stream output** (`Stream<T>`): a count of items over time, with the item per index; an action appends with
  `push`, and the framework keeps an item until every watched receiver sampled it.
- **Sampled input** (`Sampled<T>`): a synchronizer; `#[sampled(clock = <expr>, edges = k)]` names the clock and
  the edge. `T` is a sealed `Sampleable` type: a value type (`Held = T`), `Clock` (`Held = Anchored<Clock>`, stopped
  until its first delivery), or `Stream<T>` (the items since the last sampling).
- **Polled input** (`Polled<T>`): no synchronizer; `*self.x` is the source's timeline, read where the model needs it.
  A polled input causes no reaction.
- **Noted input**: a polled input whose receiver acts at its own next event (the core's interrupt lines): the
  commit stores each change with its instant in a bounded buffer, and the receiver's own logic takes the changes
  at its next event (a crate interface of `sim-periph`).
- **Reaction**: `#[on(input)]` on an action, run at a sampling where the input's value changed; it takes
  optionally `fx`, the index, `change: &Change<T>`, and `items: &[T]`.
- **`when` guard**: `#[on(input, when = <expr>)]`, a generated memoized view; while one that doesn't read `change`
  is false, the framework doesn't watch the input, and one that reads `change` filters each change.
- **Connector** (`Connector`): a pair of ports in one field, an input half and an output half, with its `Mirror`;
  `Requester<R>` and `Handshake<R>` are the two ends of a DMA request.
- **Pin pair** (`Pin<Sampled<Level>>`, `Pin<Polled<Level>>`): the one built-in bundle: a party's drive, a `pub fn`
  of the field's name returning `Drive`, and the resolved level of the pin's wire.
- **Port index** (`PortIndex`): the index type of a port array `Each<I, T>`: an enum with `#[derive(PortIndex)]`,
  `PortNumber<FIRST, LAST>`, or `()`.
- **Port handles** (`OutputHandle<D, V>`, `InputHandle<D, V>`, `ConnectorHandle<D, C>`): generated methods of the
  description, one per port, typed by the description `D` and the value type; `Clone`.
- **Trigger**: `#[on(<timeline>[, when = <guard>])]` on a method, run at each change of the timeline; internal,
  not a port ([timelines](timelines.md#triggers-on-timelines)).
- **`Resolve`** (`sim-periph`): how the drives of several parties resolve, for pin nets:
  `resolve(drives, last) -> Level`, order-independent, with `Default` as a party's drive before its first
  commit. `sim-iface` implements it for `Drive`, whose resolved level is `DigitalLevel`.

## How it works

### Declarations
| | Declared as | Model code |
|---|---|---|
| Value output | `pub fn irq(&self) -> Level`, or `-> impl Timeline<Value = Level>` | a view; the framework evaluates a consumed one after an action whose writes turned its memo red |
| Stream output | `pub tx: Stream<UartDrive>` | an action appends: `self.tx.push(v)` |
| Sampled input | `pub trg: Sampled<Level>`, with `#[sampled(..)]` | `*self.trg`: the last sampled value; `#[on(trg)]` reacts |
| Polled input | `pub vin: Polled<Analog>` | `*self.vin`: the source's timeline |
| Clock input | `pub hclk: Polled<Clock>`, or `Sampled<Clock>` to react | `*self.hclk`: the anchored clock |
| Clock output | `#[continuous] pub fn hclk(&self) -> Clock` | a clock form the framework anchors |
| Connector | `pub dma_tx: Requester<DmaRequest>` | the input half through the field, the output half a `pub fn` of its name |
| Pin pair | `pub sda: Pin<Sampled<Level>>` and `pub fn sda(&self) -> Drive` | `*self.sda`: the resolved level |
| Trigger | the cells its timeline and guard read | `#[on(<timeline>[, when = <guard>])] fn name(&mut self)`: internal, not a port |

A reaction and a trigger's action take only the parameters that
[peripheral model](peripheral-model.md#actions-and-what-they-take) lists, the hidden `bus` of the models that master
the bus among them; any other parameter is a compile error.

### Wiring
- `out.to(input)` in a description accepts only an output handle and an input handle of the same value type; there
  is no implicit conversion between types (an adapter model converts).
- Fan-out is always allowed. Several outputs on one input form one wire, combined by the value type's resolution;
  a value type without one fails the build with `BuildError::MultipleDrivers` (a pin net:
  [machine description](machine-description.md#pin-nets)).
- `.to` joins a connector only with its mirror, both directions in one call; the one other join is a pin with an
  observer's level input.
- A port number outside the port's range, by its type or by the model's parameters, fails the build with
  `BuildError::PortOutOfRange`.
- An input without a wire reads `T::default()` (a sampled clock: a stopped clock), and `Machine::unconnected()`
  lists it. A pin in no net is the exception: it resolves its own drive, its pull or its output, like a net with one
  party.

### Delivery
- A value output delivers only its net change per instant: its final value, and only if it differs from the last
  delivered value. Receivers see the settled value of the instant, never a zero-duration glitch.
- A sampled input captures a changed value at the first edge of its clock after the change and delivers it at the
  `k`-th edge, `k >= 1`; later changes before that sampling schedule nothing, an equal value runs no reaction, and a
  stopped clock delays the sampling. The sampling instant comes from the clock's anchored edges.
- A stream delivers every item, in order, never merged: two pushes in one action are two items at that instant. A
  sampled stream input takes the items since its last sampling; a polled receiver, or one not watched, sees the count.
- Levels are value types and occurrences are stream items. An intended pulse is a stream item or a real duration.
- What `*self.x` reads: a watched input (an `#[on]` whose guard is true, or a guard that reads `change`) the last
  delivered value; any other the source's current value, recorded as a read of the source's output, so a
  view over it goes red at the source's commit.

How an instant commits its changes is in [instants and nets](instants.md).

### Joining
An input joins the watch set when its guard turns true, at the build, and at a reset of its model. Its last
delivered value becomes the source's value at the join instant, and the join instant counts as a change instant:
until the `k`-th edge after it, `*self.x` reads that value; at that edge it reads the source's value then, and no
reaction runs for this delivery. So an edge detector sees no edge from before the join, and an asserted level is
visible at the next sampling edge, without a reaction. A change after the join reacts as usual.

When an input's source reads that input, the join evaluates the source with the input at its default, and the input
holds that value: an inverter wired to its own input reads `High` at its input and `Low` at its output after the
build. The join's first sampling takes the source's value with no reaction, and the loop runs from there.

### The start
At the build, `System::start` computes the initial values with no reaction:
1. Each instance records its sampled inputs' cells, and each polled clock input joins the stopped clock.
2. The clocks commit until quiet.
3. One ordered pass joins the value wires, then the pin wires, then the lone pins, on demand by read set: before
   an item joins, the items into the inputs its source's evaluation read (sampled, polled, pin, and polled clock
   inputs) join first. The pass hands an item that it reaches again inside its own join, a loop through a sampled
   input, after the inner joins, so its input takes the source's value computed with that input at its default.
4. The clock phase commits the clocks until quiet and rejoins only the items whose sources read a moved clock, and
   their downstream, never an item for a clock whose ancestry contains it.
5. The cycle check runs ([Cycles](#cycles)).

A source change before the sampling clock's first start is part of computing the initial values: the join's
sampling takes it with no reaction, as it takes an input rejoined at the build for a clock that moved. After a clock
that ran stops, a change while the clock stands still reacts at the restart. A pin drive put back during a commit of clocks continues the instant, so its wire
resolves in the next commit of the same instant. A model's reset rejoins its inputs from their current
value.

### Cycles
Within an instant only pure derivations cross models: clock derivation, wire resolution, and value outputs read
through polled inputs. The build rejects a cycle of clock wires, and a polled cycle that the static wiring and the
reset values close, with `BuildError::DerivationCycle` (the part paths of the cycle). A cycle that a later guest
write closes, a mux's selection, passes the build: at run time the read of a memo whose evaluation is open is the
cycle, the framework reports `Warning::DerivationCycle { model }`, and the outer memo keeps its value from before
the closing write. The machine cuts a ring of pin drives that a guest write closes at one drive
([instants and nets](instants.md#pin-nets)).

### The signal path
- Each value output keeps its last delivered value in the framework, compared in the real type; a stream keeps its
  items until every watched receiver sampled them.
- Each wire is a typed delivery step, one `dyn` call per delivery into the target slot. The receiver gets a copy
  of the value, because its action may reach the sender's window as a bus master and change the sender's cells.
- After an action, the instance evaluates only the consumed value outputs, wired to an input or net or driving a
  clock wire ([consumed outputs](laziness.md#consumed-outputs)), and of those only the ones whose memo a written
  cell turned red ([memos](peripheral-model.md#memos)); a green one keeps its value.
- Buffers keep their capacity: no allocation in the run loop, no encoding, no `Any` downcast per value, and no size
  limit on values.

### Clock ports
A clock input holds the anchored clock its producer delivers, an `Anchored<Clock>`; the producer is a clock
output, `#[continuous] pub fn x(&self) -> Clock`, a clock form the framework anchors
([time model](time-model.md), [one source per clock](timelines.md#one-source-per-clock)). The model reads
`*self.clk` as a timeline, its edge count at an instant (`fx.value(&*self.clk)`), or as the source of a form in a
`#[continuous]` method (`Counter::on(*self.kernel_clock)`); `freq()` gives its current rate. An unconnected
clock input holds a stopped clock at count 0.
- A `Polled<Clock>` causes no reaction. A clock input that must react is a `Sampled<Clock>`, root-sampled with
  `k = 1`: it reacts only to a change of the clock's form (a rate, a stop, a start, a new anchor), never per cycle.
- `Freq` is an exact fraction; `checked_mul(u64)` and `checked_div(NonZeroU64)` are exact and return
  `FreqError::Overflow` beyond 64 bits (a zero divisor doesn't type-check).
- A model never stores a copy of a clock: it builds counters and latches in `#[continuous]` methods from the
  current input, so a clock change can't leave a stale copy behind.
- A firmware-visible counter is an `Anchored<Counter>` over a clock input; a read method returns the counter itself
  ([timelines](timelines.md#read-methods-that-return-timelines)).
- A harness drives a clock input by frequency, `h.clock(port, freq)`.

### Generated code
`#[model]` on the module generates the port tables, the port handles of the description, the hidden model trait,
and the dispatch of reactions and triggers. The macro recognizes ports by type: `Sampled<T>`, `Polled<T>`,
`Stream<T>`, `Pin<..>`, the connectors, and `Each<I, ..>` of them; a port nested in another type or under another
name (a type alias) fails, and so does `Each<I, ..>` of a stream.
- Port indices, which are also the commit order: the ports in declaration order, the value outputs in method
  order.
- `sim_periph::__private` holds what generated code names: port tables, function pointers that project fields
  or call the model's methods. Besides generated code, only the framework crates `sim-periph`, `sim-regs-macro`,
  and `sim-machine` name it. `sim-machine-macro` names only the machine's own hidden module,
  `sim_machine::__private`: the code of its `#[derive(Composite)]` implements the module's `Register`. The model
  trait is `sim_periph::model::ModelDef`, hidden from the docs: generated code implements it, and model code never
  calls its methods. Every operation that changes framework state (setting an input, taking a stream's items,
  taking the warnings) is crate-private, so generated code and models can build descriptions but never set an
  input or retract an item.

## Details and edge cases
- Arrays: `Each<I, Sampled<T>>`, `Each<I, Polled<T>>`, `Each<I, Pin<..>>`, and value outputs with an index
  parameter of type `I`. There is no `Vec` of ports, and no port array of streams: a stream input or output is one
  field.
- Inputs come from wiring only. Tests stimulate inputs through port handles of the harness's test core.
- Warnings go through `fx.warn(w)`. Register-policy warnings aren't the model's: the register-policy
  layer logs them at the access time ([MMIO path](mmio.md#the-generic-path)).
- A register read by a value output or a cached view is never plain storage: every register store goes
  through the model, outside a handler an owner reaches a model only as `&M`, and the framework evaluates
  outputs after every action ([register DSL](register-dsl.md)).
- A filter that reads `change`, on a `Seek` source of a value type with a finite domain (the sealed `Finite`, for
  `bool` and `Level`), schedules only the passing changes; any other source or value type schedules every change
  and filters at its evaluation.

## Guarantees
- A model can't set its inputs or retract its outputs (`sim-regs-macro` `tests/compile/module/fail_input_deref_mut.rs`,
  `tests/compile/module/fail_output_mut.rs`), and `.to` between handles of different value types
  doesn't compile (`tests/compile/module/fail_handle_mismatch.rs`).
- Signal and clock delivery allocate nothing in steady state (a counting-allocator test).
- The commit order is the declaration order, without a counter or hidden state.
- A polled input has no reaction (`tests/compile/module/fail_on_polled.rs`, `fail_on_polled_clock.rs`).
- A pin in no net resolves its own drive, so the guest reads the same level whether or not the pin joins a net; a
  lone pin with a polled input half and no tap resolves only at a read of its level, a tap added to it, the start,
  and a reset of its model, and a floating one reads the level of its last resolution.
- A model reaches `sim_periph::__private` only through generated code. The layer check fails a crate outside
  `private_allowed` in `tools/layers/layers.toml` whose source names `__private` ([crates](crates.md#how-it-works)).
  The model trait `sim_periph::model::ModelDef` lies outside `__private`, and a generic function over a
  description reaches it through `Description::Model`; the `disallowed-methods` of the `clippy.toml` in
  `sim-periph-stm32`, `sim-periph-generic`, and `sim-cortex-m` ban the calls of its methods, and gate statement 7
  checks that each bans exactly the trait's methods.

## Limits
- No delayed stream pushes; a trigger and a push in its action do the same.
- The bus nets of the interfaces (I2C, SPI, CAN, USB) are future work ([interface nets](../planned/interface-nets.md)).
- The ban on the model trait's methods covers the three model crates only: board and test crates share the root
  `clippy.toml` with `sim-machine`, which calls them. The associated constants and types of the model trait
  (`ModelDef::PORTS`, `ModelDef::Inputs`) stay reachable; they only describe the model.
- The layer check reads `.rs` files only: the Rust examples in Markdown that `sim-docs-tests` compiles aren't
  scanned for `__private`.

## Decisions
- Ports are `pub` items of `Model`: a field for an input, a stream, a connector, or a pin, a method for a value
  output. Why: the kind follows from a type or a signature, and a mix-up doesn't compile.
- Every port has its value type, and `.to` takes only equal types. Why: a mix-up doesn't compile.
- No implicit conversion between types; an adapter model converts. Why: every conversion is visible in the
  description.
- The macro generates the handles as methods of the description, typed by it. Why: a handle exists only for a port
  that exists.
- Across models a change reaches a reaction at a sampling, one instant later at the earliest. Why: every hop of a
  loop advances time, and a synchronizer is where the hardware has one.
- Each interrupt line into the core is a noted polled input. Why: the core reads a line where it decides, as the NVIC
  does, and a reaction per line change cost about 20 % on the interrupt rows.
- Net change per instant for value outputs. Why: a zero-duration high or low never exists on silicon.
- A loop through a sampled input builds, with the input at its default during the join. Why: on the chip a loop
  through a synchronizer is a ring through a flip-flop with a reset value.
- Rejected: `self.now()` through a framework-stamped field (stale outside handlers), `self.bus()` through a field
  (needs `Rc<RefCell>` or `unsafe`), a context object, a send-order counter, and value outputs set explicitly
  (easy to forget).
