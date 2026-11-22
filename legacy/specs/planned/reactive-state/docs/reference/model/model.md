# Model

Planned: published to `docs/reference/model/` by phase 3 of the planned design `A-reactive-state`. The
publishing phase rewrites the links that leave `docs/reference/model/` to their published location and drops this
line.

This page describes how to write a peripheral model: the `#[model]` module, its description and parameters, the
cells that hold its state, the register fields generated from the System View Description (SVD) of the chip, the
read and write methods the bus calls, the access rules per field, the order of a model's actions in one instant, its
reset, and what the framework memoizes. It's for authors of peripheral models. The ports of a model
and its wiring are in [ports](ports.md), its timelines in [time](time.md), and its tests in [testing](testing.md).

Before you start:
- [Ports](ports.md): outputs, inputs, reactions, and wiring.
- [Time](time.md): `Instant`, `SimDuration`, timelines, clocks, and counters.
- [Memory access](memory-access.md): requests, replies, latency, and memory access middleware.

## The model module
A model is one module with the attribute `#[model(regs = <x>_regs)]`. `svd2regs` generates the macro `<x>_regs!` from
the SVD; it hands the register and field list to `#[model]`. The module holds two structs:
- the description, a `pub struct` named after the peripheral (`Usart`, the universal synchronous and asynchronous
  receiver-transmitter): what the machine author sees. Its fields are the parameters.
- `Model`, a private struct: the model itself, with its cells, ports, and methods. The framework creates it from the
  description; `Model` has no constructor.

`regs` is optional: a model without registers, such as a supply or a clock source, has no window, and a test adds it
to a harness with `.join(d)` ([testing](testing.md#several-models-and-memory)).

```text
 machine description ──► Usart (description)  ──► Model (created by the framework)
                          parameters                parameters, read-only
                          builder() .. build(),     cells: State<T>, field cells from the SVD
                          or default()              views (&self), actions (&mut self)
                          port handles              ports: pub fn, pub fields
```

The description is the part in the machine description: a composite holds `usart1: Usart`, and the port handles are
methods of the description ([ports](ports.md#wiring-in-the-machine-description)). A description isn't `Clone`; it
carries its identity, which `build()` or `default()` creates ([Building a description](#building-a-description)).

```rust
#[model(regs = usart_regs)]
mod usart {
    use sim_periph::{Effects, State};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature { Present, Absent }  // a two-valued parameter is an enum, not a bool

    pub struct Usart {
        synchronous: Feature,         // required: CR2.CLKEN, CPOL, CPHA, LBCL exist
        smartcard: Feature,           // required: CR3.SCEN, GTPR.GT exist
        #[default(Feature::Present)]
        erratum_2_21_2: Feature,      // optional, one parameter per erratum
        #[default(Feature::Present)]
        erratum_2_21_7: Feature,
    }

    struct Model {
        #[default(Fifo::new())]
        rx_fifo: State<Fifo<u16, 8>>, // the receive first-in, first-out buffer (FIFO)
        tx_shift: State<Option<Frame>>, // the frame being sent, with its end count; reset: None
        // generated from the SVD: self.cr1.ue, self.cr1.te, self.brr.brr, self.isr.tc, ...
    }

    impl Model {
        // views, actions, read and write methods, outputs, reactions
    }
}
```

## Parameters
A field of the description is a parameter: a setting fixed when the machine builds.
- A parameter without an attribute is a required one. `#[default(expr)]` makes it optional with the default `expr`.
- The macro copies the parameters into `Model` as read-only values: model code reads `*self.synchronous`. A parameter
  has `Deref` only; it isn't a cell, the framework doesn't track it, and it isn't in the snapshot.
- A parameter with two values is an enum, not a `bool`, so that a builder call says what it sets.
- Parameters decide which register fields exist: the register list marks a field with the parameter it `requires`.
  A `Usart` with `synchronous: Feature::Absent` has no `CR2.CLKEN` field.
- The window, the base address, isn't a parameter: the machine description places the model. There is no
  instance value; each difference between instances is a parameter of its own.

## Building a description
The macro generates a builder for every description. The description itself has no setters, no associated function
per parameter, and no `new()`:
- `Usart::builder()` returns the builder. It has one setter per parameter, called in any order, and `build()`
  returns the description. The builder is a typestate builder (`UsartBuilder<S>`, where `S` records the required
  parameters set so far): `build()` exists only once the builder has every required parameter, so a missing one is a
  compile error.
- A description without required parameters also implements `Default` (generated): `Gpdma::default()` is the
  finished description of the general-purpose direct memory access controller (GPDMA) with every default. An optional
  parameter is set through the builder, also after a helper: `Usart::usart().erratum_2_21_2(Feature::Absent).build()`.
  `Nvic::default()` builds the nested vectored interrupt controller (NVIC).
- `build()` and `default()` create the description's identity: each call is a new part.

Variants are hand-written helpers in an `impl` of the description. A helper returns a builder, so the machine author
can still refine it, and then calls `build()`:

```rust
impl Usart {
    pub fn usart() -> UsartBuilder<Complete> {  // Complete: every required parameter is set
        Self::builder().synchronous(Feature::Present).smartcard(Feature::Present)
    }

    pub fn uart() -> UsartBuilder<Complete> {   // UART4, UART5
        Self::builder().synchronous(Feature::Absent).smartcard(Feature::Absent)
    }
}

let usart1 = Usart::usart().erratum_2_21_2(Feature::Absent).erratum_2_21_7(Feature::Absent).build();
let uart4 = Usart::uart().build();
let custom = Usart::builder().smartcard(Feature::Absent).synchronous(Feature::Present).build();   // any order
```

## Cells
All state of a model lives in cells. A cell is a field of type `State<T>` or `Stamp` in `Model`, or a register field
generated from the SVD ([Register fields](#register-fields)). A `Stamp` holds the instant of an event and has no
`DerefMut`: an action writes it only with `record()`, `record_after(d)`, or `record_after_edges(&clock, n)`
([time](time.md#stamps)).
- `State<T>` is a smart pointer: `Deref` reads the value, `DerefMut` writes it. `*self.tx_shift = Some(frame)` writes
  a cell, `self.rx_fifo.pop()` changes a container cell through `DerefMut`.
- The framework records every read through `Deref`, so it knows what each view depends on.
- A cell changes when its value at the commit of the instant differs from its value before. An action that pushes
  into a FIFO and pops the same item again leaves the cell unchanged.
- Model code writes a cell by assignment or by a method call through `DerefMut`. The framework guarantees that no
  other way of writing a cell, such as `std::mem::swap` or `std::mem::replace`, escapes the tracking.
- `#[default(expr)]` on a cell of `Model` sets its reset value; `expr` may read the parameters. Without the attribute
  the reset value is `T::default()`. A register field cell takes its reset value from the SVD, or from the
  register's reset method: `#[reset(REG)] fn ..(&self) -> u32`, which may read the parameters (the core's `VTOR`).
- `T` needs `PartialEq` (for "differs at the commit"), `Clone`, and `Serialize + DeserializeOwned` (the snapshot
  holds every cell); `Default` only for a cell without `#[default]`.
- `State<[T; N]>` is one cell like any other: it changes when any element differs at the commit. An array longer
  than 32 elements has no `Default` and no serde implementation in the standard libraries, so it takes
  `#[default(..)]`, and the framework serializes `State<[T; N]>` itself, for any `N`.
- `Each<I, State<T>>` holds one cell per index of a `PortIndex` type `I`, with the same index rule as port arrays
  ([ports](ports.md#port-arrays)): `self.block_bytes[c]` for a GPDMA `Channel`.

```rust
const LINES: usize = 125;                    // NVIC: interrupt lines 0 to 124

struct Model {
    #[default(KeyState::Locked)]
    key: State<KeyState>,
    #[default([false; LINES])]
    enabled: State<[bool; LINES]>,           // ISER and ICER write the same bits: one cell for all lines
    block_bytes: Each<Channel, State<u16>>,  // GPDMA: one cell per channel
}
```

### The order of actions in one instant
The actions of one model in one instant run in a fixed order: first the bus accesses, in the order of their master
ports in the machine description (the order of the interconnect inputs), then the hardware actions (reactions to
inputs and timelines, `progress`) in the order of their methods in the source. Each action sees the writes of the
earlier ones. At an instant after 0 ([timelines](../../../../../architecture/timelines.md#triggers-on-timelines)), a
trigger on a timeline that an earlier action of the instant changes at that instant runs once, after that action. A
`progress` call that brings cells up to date before a read is no hardware action of the instant: it
runs before the access it serves and covers only what ran before the instant
([transfers](transfers.md#progress-and-when-the-framework-calls-it)). No merge function combines two writes of one
cell, and no attribute overrides the order. The order gives the hardware's rule in the common cases:
- A latched flag that hardware sets while the bus clears it stays set: the hardware action runs after the clearing
  write.
- A FIFO that the bus pops while hardware pushes pops first: a read of the receive data register (`RDR`) in the
  instant a frame arrives takes the old item, and the new one stays.
- A model decision where the reference manual says nothing follows from the order too: a timer (TIM) slave-mode
  reset and a `CNT` write in the same instant leave the reset's value, because the reset runs after the write.

An access with an action occupies its interconnect output until the next edge of the output's clock against
the actions of other master ports and of later instants, and the interconnect arbitrates colliding actions on one
output into later instants. So two bus accesses with an action of different master ports reach one model in one
instant only through different outputs: at an alias (one target at two outputs), at a model
with several windows (the octo-SPI interface OCTOSPI, with its registers on one bus and its memory-mapped
window on another, the core on one and a DMA on the other), or at a middleware model at several positions (the
global TrustZone controller GTZC in front of several buses). The framework adds no occupancy per model: those
accesses run in the order of their master ports, and what that order changes in the model's state is a model
decision where the reference manual says nothing. Accesses without an action (storage fields) may also meet in one
instant through one output, in the arbitration order of the interconnect.

The accesses of one instruction are bus transfers of their own. The first is made at the instruction's instant.
Each store after it that has an action is posted: it reaches its target at the first edge of the output's clock
after the access before it, while the core goes on, so an `STM` that sets and then resets a pin drives a pulse of
one bus clock cycle. The core's next instruction starts after the last posted store has landed. A store to a
register whose write method can answer an error, a stall, or a latency isn't posted. A store without an action
(memory, a storage field) completes at the instruction's instant, even after a posted store of the instruction, and
so does a store to the core's own registers, which reaches no interconnect output. The loads of one instruction reach
their targets in its instant, in program order, each once.

Between models, nothing changes: another model sees the writes one instant later.

## Register fields
The macro generates one cell per register field that has no read method, grouped per register: `self.cr1.ue`,
`self.brr.brr`, `self.isr.tc`. A register array gives an indexed group: `self.cxcr[c].en`. A field array, one field
per line or pin of a register (`RTSR1.RT[n]`), gives an indexed cell: `self.rtsr1.rt[n]`. Both take the index type
of a [method on an array](#read-and-write-methods), such as EXTI's `Line` for `RT[n]` or GPIO's `PinNumber` for
`IDR.ID[n]`.
A field with a read method (`ISR.TXE`) has no cell: its read method is its one source of truth. A register with a
read method (`#[read(RDR)]`) has no field cells at all, and neither has a register whose fields all have read
methods: the framework keeps no word for it.

Only a read method takes a field's cell away. A field with neither method is storage: the generated code writes its
cell on a register write, following the field's access type from the SVD (a write-1-to-clear field clears its flag
cell). A field with only a write method keeps its cell; the method stores into it when it decides
([Read and write methods](#read-and-write-methods)). Model code writes any field cell, whatever its access type:
the access type is the rule for the bus. `*self.icache_sr.bsyendf = true` sets a read-only flag, which a bus write
leaves; a write-1-to-clear flag is set the same way, and a bus write of 1 clears it.

## Register accessors
A register has an accessor, `self.isr()`, when each of its fields is a cell or has a read method that takes only
`&self` (no `fx`, no request, and no index), at least one field has such a read method, and the register isn't an
array. The accessor reads the fields with read methods: `self.isr().txe()`. Model code reads cells directly:
`*self.cr1.txeie`.

```rust
fn tx_interrupt(&self) -> bool {
    *self.cr1.txeie && self.isr().txe()   // a cell, and a read method through the accessor
}
```

A register whose read depends on the access (a read method with a request argument) has no accessor: model code
reads the cells that hold the state (`self.enabled[line]`), not the register.

## Read and write methods
`#[read(REG.FIELD)]` and `#[write(REG.FIELD)]` mark the methods the bus calls for a field; `#[read(REG)]` and
`#[write(REG)]` mark them for a whole register. A register or a field has at most one read method, and a target at
most one write method; a second doesn't compile.
- A write method takes its write request: for a field, `FieldWrite<R, V>`, whose `req.written()` is the field's value
  and `req.register()` the whole written register; for a register, the register's write request (`SpiTxdrWrite`),
  whose `req.written()` is the whole register, typed. Both give the access's size, lanes, attributes, and master port;
  reading an attribute or the master port is a recorded read. A method that needs none of these takes no request
  (`fn pop(&mut self)`).
- A read method takes its read request: for a field, `FieldRead<R>`; for a register, the register's read request
  (`SpiTxdrRequest`, `NvicIserRequest`). Both give the access's size, lanes, attributes, and master port; reading an
  attribute or the master port is a recorded read. A method that needs none of these takes no request
  (`fn txe(&self)`).
- A method on a register or field array takes the element's index after the request
  (`#[write(CxCR[c].EN)] fn enable(&mut self, fx: &mut Effects, req: FieldWrite<GpdmaCxcr, bool>, c: Channel)`).
  The index is the `PortIndex` type the register list names for the array, such as GPDMA's `Channel` or GPIO's
  `PinNumber`, and `usize` where it names none, such as the NVIC's `ISER[n]`.
- The receiver decides the kind: `&self` makes a view, `&mut self` makes an action. A read with a side effect (the `RDR`
  pop) is a read action.
- A write method stores what it decides to store: the field's cell isn't written for it.
- The field write methods of one register write see the register's values from before the write, their own field's
  included, and the changes of the write take effect together, at the end of the register write. A register write
  method (`#[write(REG)]`) sees its own stores.
- A read action decides itself whether a debugger read has its side effect; the request says who reads.

The return type is one of:

| Return type | Meaning |
|---|---|
| `V` | the value, answered at once |
| `Result<V, E>` | the value, or the error answer `E` |
| `Reply<V, E>` | the value (`Reply::ok(v)`) or the error (`Reply::err(e)`), with latency, or a stall until a condition holds |
| `impl Timeline<Value = V>` | for a read view whose value changes with time: the bus reads it at the access instant |

`E` is the error type of the memory system (`<Armv8mAhb5 as MemorySystem>::Error`). The macro converts the
result into the memory system's response. `Reply` is in [memory access](memory-access.md),
timelines in [time](time.md#timelines).

```rust
type BusError = <Armv8mAhb5 as MemorySystem>::Error;

impl Model {
    #[read(ISR.TXE)]                                        // field read view: ISR.TXE has no cell
    fn txe(&self) -> bool {
        self.tx_shift.is_none()
    }

    #[read(RDR)]                                            // register read action: pops the FIFO
    fn pop(&mut self) -> u16 {
        self.rx_fifo.pop().unwrap_or(0)
    }

    #[write(BRR.BRR)]                                       // field write action
    fn write_brr(&mut self, fx: &mut Effects, req: FieldWrite<UsartBrr, u16>) {
        if *self.cr1.ue {
            fx.warn(UsartWarning::BrrWhileEnabled);         // USART-012: BRR writable only while UE = 0
        } else {
            *self.brr.brr = req.written();
        }
    }

    #[read(ISER[n])]                                        // NVIC: the read depends on the attributes
    fn iser(&self, req: NvicIserRequest, n: usize) -> u32 {
        let visible = |line: usize| req.attrs().secure() || self.is_non_secure(line);
        (0..32).filter(|&b| 32 * n + b < LINES)             // ISER3 holds lines 96 to 124 only
               .filter(|&b| self.enabled[32 * n + b] && visible(32 * n + b))
               .fold(0, |w, b| w | 1 << b)
    }

    #[write(KEYR.KEY)]                                      // FLASH: a wrong key answers a bus error
    fn unlock(&mut self, req: FieldWrite<FlashKeyr, u32>) -> Result<(), BusError> { /* .. */ }
}
```

Only the bus calls read and write methods. The macro moves them into a hidden trait, so model code that calls one
doesn't compile: `self.txe()` is an error (read `self.isr().txe()`), and so is `self.enable(..)`. Shared logic goes
into a plain helper method that both call.

A register whose access acts as the access to another register of the same model at a computed offset, such as
TIM's `DMAR` at `DCR.DBA` x 4, takes the attribute `#[alias(DMAR, offset = <expr>)]` on the model, such as
`#[alias(DMAR, offset = u32::from(*self.dcr.dba) * 4)]`. The framework forwards the access, and the target's own
read or write method runs as for a bus access.

## Access rules
`#[access(REG.FIELD, ...)]` marks a view that decides, from the access's attributes and the model's state, how a field
behaves for that access. The generated code applies the rule in front of the field's storage and its methods.

```rust
#[access(SECCFGR.SEC, PRIVCFGR.PRIV)]                       // one rule may cover several registers
fn secure_only(
    &self,
    attrs: &<Armv8mAhb5 as MemorySystem>::Attrs,
) -> RegisterAccess<<Armv8mAhb5 as MemorySystem>::Error> {
    if attrs.secure() { RegisterAccess::Allow } else { RegisterAccess::Hide }
}
```

The rule returns a `RegisterAccess<E>`, where `E` is the error type of the memory system the attributes come from:

- `Allow`: the access goes on to the storage or the method.
- `Hide`: the field reads 0, and a write to it is ignored.
- `Refuse(e)`: the access answers the error `e`, of the memory system's `Error` type.

A target is `REG.FIELD`, a field array `REG.FIELD` for all its elements, `REG` for every field of the register, or
`..` for every offset of the model's window, with or without a register. A rule over some fields of a register with a
register read or write method doesn't compile; it covers the whole register, or the methods move to the fields.

A window rule (`#[access(..)]`) decides an access to an offset that has no register too, which no other rule
reaches; a model has at most one. It runs before the rules of the register the access reaches: `Refuse(e)` and
`Hide` answer there, and `Allow` hands the access on to them. The Cortex-M core uses one for its private
peripheral bus, where an unprivileged access faults at every offset, a register or not, but `STIR` (DDI0553 rB.z §B8.2):

```rust
#[access(..)]
fn ppb_privilege(
    &self,
    attrs: &<Armv8mAhb5 as MemorySystem>::Attrs,
    offset: u32,
) -> RegisterAccess<<Armv8mAhb5 as MemorySystem>::Error> {
    if attrs.privileged() || offset == STIR_OFFSET {
        RegisterAccess::Allow                       // STIR's own rule checks CCR.USERSETMPEND
    } else {
        RegisterAccess::Refuse(BusError::Denied)
    }
}
```

A window rule takes the access's offset in the window after `attrs`.

A rule on a register array takes the index after `attrs`. The framework memoizes the rule like any view: a change of a
cell it reads decides the next access again.

## Effects
An action may take `fx: &mut Effects` as its first argument after `self`. `Effects` offers two things:
- `fx.warn(w)`: reports a model warning, such as a write the reference manual forbids; `w` is any
  `impl Into<Warning>`.
- `fx.value(&timeline)`: the timeline's value at the instant of the running action; its next change becomes the
  expiry of the action's result ([time](time.md#values-in-actions)). A model never reads the instant itself; it
  records one in a `Stamp` cell ([time](time.md#stamps)).

A model lists its own warnings in an enum of unit variants with `#[derive(ModelWarning)]`. The derive converts each
variant into the framework's `Warning`, as `Warning::Model { model, name }` with the enum's and the variant's names;
the framework's own warnings, such as a derivation cycle the guest closes ([ports](ports.md#wires)), are other variants
of `Warning` in the same list:

```rust
#[derive(ModelWarning)]
enum UsartWarning {
    BrrWhileEnabled,                                        // USART-012: a BRR write while UE = 1
}
```

A view or a read action may take `fx` to warn: the framework keeps its warnings with its memoized result and reports
them again on each read the memo serves, so a memoized read warns on every access and loses no warning. A view takes
`fx` only to warn, never for `fx.value`. The framework keeps a warning that a field's read view raises with that
field's bits, and reports it again only on a read whose lanes cover them. A view never reads the time: a view whose
value depends on time returns a timeline ([time](time.md)).

## Reset
A model resets itself, in an action. A hardware reset arrives as an input, such as a reset line from the reset and
clock controller (RCC) or the power controller (PWR), and the model's reaction calls the generated reset. From
outside, a model is never reset: the host, tools, and the harness build it again from its description.

A model with one reset kind calls `self.reset()`, which resets everything of the model. A model whose hardware has
several reset kinds lists them in its own enum with `#[derive(ResetKind)]`, marks what survives a kind with
`#[survives(kind, ..)]`, and calls `self.reset(kind)`:

```rust
#[derive(ResetKind)]
enum Reset { System, Backup }

struct Model {
    pub sys_rst: Sampled<Level>,                  // from RCC: the system reset
    pub backup_rst: Sampled<Level>,               // from RCC: the backup domain reset
    #[survives(System)]
    bkp: State<[u32; 32]>,                        // TAMP backup registers: kept over a system reset
}

#[on(sys_rst, when = change.is_rising())]
fn system_reset(&mut self) {
    self.reset(Reset::System);                    // everything except `bkp`
}

#[on(backup_rst, when = change.is_rising())]
fn backup_reset(&mut self) {
    self.reset(Reset::Backup);                    // everything
}
```

The enum may also have a single kind, so that `#[survives(kind)]` marks what that one reset keeps. The reset and
clock controller declares `enum Reset { System }`, and its backup domain control register (`RCC_BDCR`) and the reset
flags of `RCC_CSR` survive the system reset. A power-on reset is the model's build.

`#[survives(..)]` goes on a cell, a `#[continuous]` method, a port, or the transfer output. A generated field cell takes
it from the register list (`survives = System` on a field of a backup-domain register). A reset of a kind resets
everything not marked to survive it:
- cells: to their reset value (`#[default]`, the SVD reset value, or `T::default()`), through the tracked path like
  any other write;
- counters: to 0; where the hardware resets to another value, the model loads it after the reset
  ([time](time.md#counters));
- clocks: their phase restarts;
- inputs: they join again from their current value, so an already high level gives no edge;
- the model's running transfers: dropped, without a call of `progress`;
- the arbiter state of a transfer master.

No reset touches the items an output stream keeps for its receivers, or the accesses of other masters stalled on
the model; what happens to those is a decision in the model's spec.

## What the framework memoizes
The framework memoizes these results and computes them again only after a cell they read changed, or their expiry
passed:
- read methods of registers and fields, and read actions that wrote nothing ([time](time.md#latches));
- outputs (`pub fn`, [ports](ports.md#value-outputs));
- the views generated from `when` guards ([ports](ports.md#watch-guards-and-filters));
- `#[continuous]` methods ([time](time.md));
- access rules ([Access rules](#access-rules));
- the transfer a transfer master offers, `transfer()` ([transfers](transfers.md#transfermaster));
- a selector's key, `Selector::key` ([memory access](memory-access.md#selectors));
- the steps of pure memory access middleware, per place and position, and a cache's `block_latency`
  ([memory access](memory-access.md#the-middleware-traits)).

A plain helper method isn't memoized on its own: its reads count for the memoized method that calls it. A view
therefore depends only on cells, parameters, and inputs, and on nothing outside the model.

## Events in cells
A model never stores an anchor. It records an event in a cell, as an instant in a `Stamp` or as a count of an
anchored clock (a `#[continuous]` method's clock or a clock input), and builds its timelines from the recorded
events; the anchors of clocks and counters belong to the framework ([time](time.md#steps)).

```rust
struct Model {
    phase: State<Phase>,              // Phase::Computing: the computation runs
    done: Stamp,                      // its end, recorded with record_after at its start
}

fn computing_done(&self) -> impl Timeline<Value = bool> {
    match (&*self.phase, *self.done) {
        (Phase::Computing, Some(done)) => Step::now(false).then_at(done, true).left(),
        _ => Step::now(false).right(),
    }
}
```

## What doesn't compile

| Code | Why |
|---|---|
| `self.txe()` | the macro hides read and write methods; read `self.isr().txe()` |
| `self.iser(n)` | the read of `ISER` depends on the access; read the cells |
| `*self.synchronous = Feature::Absent` | parameters have no `DerefMut` |
| `Usart::builder().synchronous(Feature::Present).build()` | `smartcard`, a required parameter, is missing: no `build()` |
| `Usart::synchronous(Feature::Present)` | the description has no function per parameter; start at `Usart::builder()` |
