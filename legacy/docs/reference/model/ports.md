# Ports

This page describes the ports of a model: its outputs, its inputs, the reactions that run when an input changes, port
arrays, connectors, and how a machine description wires ports together. It's for authors of peripheral models and
of machine descriptions. The examples come from the universal synchronous and asynchronous receiver-transmitter
(USART), the nested vectored interrupt controller (NVIC), the general-purpose direct memory access controller
(GPDMA), the timers (TIM), the extended interrupt and event controller (EXTI), and the analog-to-digital converter
(ADC).

Before you start:
- [Model](model.md): the `#[model]` module, cells, views, and actions.
- [Time](time.md): clocks, timelines, and reactions to timelines.

## Ports at a glance
A port is a `pub` item of `Model`. A `pub fn` is a value output; a `pub` field is a port whose type says its kind.

| Kind | Declared as | Model code |
|---|---|---|
| value output | `pub fn irq(&self) -> Level` | a view; the framework memoizes it |
| stream output | `pub results: Stream<u16>` | an action appends: `self.results.push(v)` |
| sampled input | `pub trg: Sampled<Level>` | `*self.trg`: the last sampled value |
| polled input | `pub vin: Polled<Analog>` | `*self.vin`: the source's timeline |
| clock input | `pub hclk: Polled<Clock>` | `*self.hclk`: the source's clock |
| clock input that reacts | `pub ker_ck: Sampled<Clock>` | `*self.ker_ck`: the sampled clock; `#[on(ker_ck)]` runs at a change of its form |
| connector | `pub dma_tx: Requester<DmaRequest>` | the input half through the field, the output half a `pub fn` |
| pin pair | `pub sda: Pin<Sampled<Level>>` | `*self.sda`: the resolved level; the drive a `pub fn sda(&self) -> Drive` |

```text
 USART1 Model                                           NVIC Model
 ┌──────────────────────────┐   wire                    ┌──────────────────────────────┐
 │ pub fn irq(&self) ───────┼──────────────────────────►│ pub irq: Each<Irq,           │
 │                          │  usart1.irq()             │          Polled<Level>>      │
 │                          │   .to(nvic.irq(61))       │ reads irq[n] where it decides│
 └──────────────────────────┘                           └──────────────────────────────┘
```

The picture shows one wire, from USART1's value output `irq`, a `pub fn`, to line 61 of the NVIC's polled input
array `irq`. The NVIC reads a line's level when it decides which exception to take; a polled line needs no reaction.

## Value outputs
A value output is a `pub fn` of `Model` that takes `&self`, and an index for a port array
([Port arrays](#port-arrays)). It returns the wire's value type.

```rust
# macro_rules! usart_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CR1 @ 0x00 reset 0x0 { RXNEIE @ 5 rw; TXEIE @ 7 rw; }
#             ISR @ 0x1C reset 0xC0 { RXNE @ 5 ro; TXE @ 7 ro; }
#         } }
#     };
# }
# macro_rules! gpdma_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CXSR[16] @ 0x60 stride 0x80 index Channel reset 0x0 { TCF @ 8 ro; HTF @ 9 ro; }
#             CXCR[16] @ 0x64 stride 0x80 index Channel reset 0x0 { TCIE @ 8 rw; HTIE @ 9 rw; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = usart_regs)]
# mod usart {
#     use sim_periph::{Level, State};
#     pub struct Usart {}
#     struct Model {
#         rx_count: State<u8>,
#         tx_shift: State<Option<u16>>,
#     }
#     impl Model {
#         #[read(ISR.RXNE)]
#         fn rxne(&self) -> bool { *self.rx_count > 0 }
#         #[read(ISR.TXE)]
#         fn txe(&self) -> bool { self.tx_shift.is_none() }
#         fn tx_interrupt(&self) -> bool { *self.cr1.txeie && self.isr().txe() }
pub fn irq(&self) -> Level {                           // USART: one output
    Level::from(self.tx_interrupt() || (*self.cr1.rxneie && self.isr().rxne()))
}
#     }
# }
# #[sim_regs_macro::model(regs = gpdma_regs)]
# mod gpdma {
#     use sim_periph::{Level, PortNumber};
#     pub type Channel = PortNumber<0, 15>;
#     pub struct Gpdma {}
#     struct Model {}
#     impl Model {

pub fn irq(&self, c: Channel) -> Level {               // GPDMA: one output per channel
    let (sr, cr) = (&self.cxsr[c], &self.cxcr[c]);
    Level::from((*sr.tcf && *cr.tcie) || (*sr.htf && *cr.htie))
}
#     }
# }
# fn main() {}
```

- A value output is a view: the framework memoizes it and computes it again only after a cell it read changed
  ([memoization](model.md#what-the-framework-memoizes)).
- A receiver that reacts to it gets the change at the commit of the instant: only the net change per instant, so a
  level raised and lowered in one instant is no change.
- The value type needs `PartialEq + Clone`.
- An output returns a value that changes with time as a timeline, such as `Step<Level>` ([time](time.md)).
- Several drivers on one wire combine through the resolution of the value type ([Wires](#wires)).

## Stream outputs
A stream output is a `pub` field of type `Stream<T>`: a count of items over time, with the item per index. It carries
counted occurrences: acknowledges, frames, and data items.

```rust
# #[sim_regs_macro::model]
# mod adc {
#     use sim_periph::Stream;
#     pub struct Adc {}
struct Model {
    pub results: Stream<u16>,          // ADC conversion results for a partner that takes them directly
}

# impl Model {
fn converted(&mut self, sample: u16) {
    self.results.push(sample);         // only an action appends
}
# }
# }
# fn main() {}
```

A model only appends to a stream; it never removes items. The framework keeps each item until every receiver that
watches the stream has sampled it.

## Port arrays
`Each<I, T>` is an array of ports, sized by its index type `I`. A value output array is a `pub fn` with an index
parameter of type `I`. The same `Each<I, State<T>>` holds one cell per index ([cells](model.md#cells)). `I`
implements `PortIndex`, in one of three forms:
- Named ports: an enum of unit variants with `#[derive(PortIndex)]`. Its variant names become the names on the port
  handles.
- Numbered ports: `PortNumber<FIRST, LAST>`, the numbers as in the reference manual, both ends included.
  `n.number()` returns the number as a `usize`, and `usize::from(n)` converts it.
- One port: `()`, where a trait asks for an index type and the model has only one (a transfer master with one
  index, a middleware at one position).

```rust
# #[sim_regs_macro::model]
# mod nvic {
#     use sim_periph::{Each, Level, Polled, PortNumber};
#     use sim_regs_macro::PortIndex;
#     pub struct Nvic {}
#[derive(PortIndex)]
pub enum Event { Update, Cc1, Cc2, Cc3, Cc4, Trigger, Break }   // TIM

pub type Irq = PortNumber<0, 124>;       // NVIC interrupt lines
pub type CcChannel = PortNumber<1, 4>;   // TIM CH1..CH4

struct Model {                           // NVIC: reads a line's level where it decides, no reaction
    pub irq: Each<Irq, Polled<Level>>,
}

# impl Model {
pub fn event(&self, e: Event) -> Level {   // TIM: one output per event
    // ..
#   Level::from(e == Event::Update)
}
# }
# }
# fn main() {}
```

Where a parameter sets the number of ports (GPIO `pins`:
port <!-- vale Google.FirstPerson = NO -->I<!-- vale Google.FirstPerson = YES --> has 8), `I` covers the family's
maximum. Wiring an index that the parameter doesn't implement fails the machine build.

## Inputs
An input is a `pub` field of `Model`. It has `Deref` and no `DerefMut`: model code reads it and never writes it.

### Sampled inputs
`Sampled<T>` works like a synchronizer. `#[sampled(clock = <expr>, edges = k)]` names the receiver's clock and the edge
that delivers the value.
- The input captures a changed value at the first edge of the clock after the change and delivers it at the `k`-th
  edge, `k >= 1`. The input catches a pulse that covers at least one edge and misses a pulse between two edges.
- `*self.trg` is the last delivered value. A delivered value equal to the previous one causes no reaction.
- A stopped clock delays the sampling.
- `clock` takes any timeline expression over `self`, such as a clock input or a view that returns a `Clock` and may
  switch between clocks. Without the attribute, the input samples on the root clock with `edges = 1`.
- `T` needs `PartialEq + Clone + Default + Serialize + DeserializeOwned`, or is `Clock`: `*self.clk` is then the
  anchored clock, stopped until its first delivery.
- When an input's source reads that input, the join evaluates the source with the input at its default, and the
  input holds that value: an inverter wired to its own input reads `High` at its input and `Low` at its output after
  the build. The join's first sampling takes the source's value with no reaction, and the loop runs from there.

```rust
# #[sim_regs_macro::model]
# mod adc {
#     use sim_periph::{Anchored, Clock, Level, Polled, Sampled};
#     pub struct Adc {}
struct Model {
    pub ker_ck: Polled<Clock>,
    #[sampled(clock = self.kernel_clock(), edges = 2)]
    pub trg: Sampled<Level>,                     // ADC external trigger
}

# impl Model {
fn kernel_clock(&self) -> Anchored<Clock> {
    *self.ker_ck
}
# }
# }
# fn main() {}
```

A sampled stream input is a `Sampled<Stream<T>>` field: each sampling delivers the items since the last one.

### Polled inputs
`Polled<T>` has no synchronizer: `*self.vin` is the source's timeline, and the model asks it for a value when it needs
one. A polled input causes no reaction.

```rust
# #[sim_regs_macro::model]
# mod adc {
#     use serde::{Deserialize, Serialize};
#     use sim_periph::Effects;
#     use sim_periph::{Each, Instant, Polled, PortNumber, Timeline};
#     /// A stand-in of the planned analog value: a constant voltage in mV.
#     #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#     pub struct Analog(u16);
#     impl Timeline for Analog {
#         type Value = Analog;
#         fn value_at(&self, _: Instant) -> Analog { *self }
#         fn next_change(&self, _: Instant) -> Option<Instant> { None }
#     }
#     pub type Channel = PortNumber<0, 19>;
#     pub struct Adc {}
#     struct Model {
pub vin: Each<Channel, Polled<Analog>>,          // ADC analog inputs IN0..IN19
#     }
#     impl Model {
#         fn next_channel(&self) -> Channel { Channel::try_from(0).unwrap() }

fn start_conversion(&mut self, fx: &mut Effects) {
    let ch = self.next_channel();
    let level = fx.value(&*self.vin[ch]);
    // ..
#   let _ = level;
}
#     }
# }
# fn main() {}
```

A clock input is a `Polled<Clock>`: `*self.hclk` is the source's clock, and the model derives its own clocks from it
([time](time.md)). A clock input that must react is a `Sampled<Clock>`, sampled on the root clock with `edges = 1`:
its reaction runs at a change of the clock's form (a rate, a stop, a start, a new anchor), never per cycle, and the
model reads its timing from the sampled anchored clock, `fx.value(&*self.ker_ck)`.

### Unconnected inputs
An input without a wire reads `T::default()`. A pin in no net is the exception: it resolves its own drive, its pull or
its output, like a wire with one party, so the input data register (`IDR`) of an unconnected GPIO pin reads its pull
([The pin pair](#the-pin-pair)). `Machine::unconnected()` lists every unconnected input.

## Reactions
`#[on(input)]` marks an action that runs at a sampling instant of the input where its value changed. For an input
array, `#[on(input[n])]` names the index, and the action takes it as `n`.

```rust
# macro_rules! exti_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             RTSR1 @ 0x00 reset 0x0 { RT[16] @ 0:1 rw index Line; }
#             FTSR1 @ 0x04 reset 0x0 { FT[16] @ 0:1 rw index Line; }
#             RPR1 @ 0x0C reset 0x0 { RPIF[16] @ 0:1 rw index Line; }
#             FPR1 @ 0x10 reset 0x0 { FPIF[16] @ 0:1 rw index Line; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = exti_regs)]
# mod exti {
#     use sim_periph::{Change, Each, Level, LevelChange, PortNumber, Sampled};
#     pub type Line = PortNumber<0, 15>;
#     pub struct Exti {}
#     struct Model {
#         pub line: Each<Line, Sampled<Level>>,
#     }
#     impl Model {
#         fn edge_selected(&self, n: Line, change: &Change<Level>) -> bool {
#             (change.is_rising() && *self.rtsr1.rt[n]) || (change.is_falling() && *self.ftsr1.ft[n])
#         }
#[on(line[n], when = self.edge_selected(n, change))] // EXTI: a line whose edge detection selects the change
fn edge(&mut self, n: Line, change: &Change<Level>) {
    if change.is_rising() { *self.rpr1.rpif[n] = true } else { *self.fpr1.fpif[n] = true }
}
#     }
# }
# #[sim_regs_macro::model]
# mod filter {
#     use sim_periph::{Sampled, State, Stream};
#     pub struct Filter {}
#     struct Model {
#         pub samples: Sampled<Stream<u16>>,
#         sum: State<u32>,
#         enabled: State<bool>,
#     }
#     impl Model {
#         fn filter_enabled(&self) -> bool { *self.enabled }
#         fn accumulate(&mut self, sample: u16) { *self.sum += u32::from(sample) }

#[on(samples, when = self.filter_enabled())]         // a filter fed by the ADC's `results` stream:
fn filtered(&mut self, items: &[u16]) {              // `pub samples: Sampled<Stream<u16>>`
    for &sample in items {
        self.accumulate(sample);
    }
}
#     }
# }
# fn main() {}
```

The framework passes the parameters by name, each one optional, in this order:

| Parameter | Type | Value |
|---|---|---|
| `fx` | `&mut Effects` | warnings and the instant ([model](model.md#effects)) |
| the index | `I` of the array | the port that changed |
| `change` | `&Change<T>` | the change of a value input |
| `items` | `&[T]` | the items of a stream input since its last sampling |

`Change<T>` has `from()` and `to()`. The framework records a read of it like a read of a cell. Extension traits add
helpers per value type; the framework's trait for `Change<Level>` adds `is_rising()` and `is_falling()`. A model
may define its own extension trait for its own value type.

The same `#[on(..)]` reacts to a timeline of the model's own ([time](time.md)).

### Watch guards and filters
`when = <expr>` states when the input matters. The expression is a boolean over `self`, the index, and, if needed,
`change`; the macro wraps it into a generated view that the framework memoizes.

- The framework watches an input with `#[on]` and no `when` at every change, and an input without `#[on]` never.
- Where the guard is false without reading `change`, the input isn't watched: the framework samples nothing for it.
- Where the guard reads `change`, it filters each change: the action runs only for a change that passes. A read of
  `change` inside a called method counts too. For a `bool` or `Level` source that knows its next changes in
  advance, the framework schedules only the changes that pass, and a filter that no change passes costs nothing.
- An input that joins the watch set starts from its current value: an asserted level is visible at the next
  sampling edge, without a reaction, and an edge detector sees no edge from before the join.

```rust
# macro_rules! adc_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CFGR1 @ 0x0C reset 0x0 {
#                 EXTEN @ 10:2 rw values { Disabled = 0, Rising = 1, Falling = 2, Both = 3 };
#             }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = adc_regs)]
# mod adc {
#     use sim_periph::Effects;
#     use sim_periph::{Change, Level, LevelChange, Sampled, State};
#     type ExtEn = Cfgr1Exten;
#     pub struct Adc {}
#     struct Model {
#         pub trg: Sampled<Level>,
#         conversions: State<u32>,
#     }
#     impl Model {
#         fn start_conversion(&mut self, _fx: &mut Effects) { *self.conversions += 1 }
#[on(trg, when = self.edge_triggered(change))]
fn trigger(&mut self, fx: &mut Effects) {
    self.start_conversion(fx);
}

fn edge_triggered(&self, change: &Change<Level>) -> bool {
    match *self.cfgr1.exten {
        ExtEn::Disabled => false,                // change not read: trg isn't watched
        ExtEn::Rising => change.is_rising(),
        ExtEn::Falling => change.is_falling(),
        ExtEn::Both => true,
    }
}
#     }
# }
# #[sim_regs_macro::model]
# mod gpdma {
#     use sim_iface::DmaRequest;
#     use sim_periph::Effects;
#     use sim_periph::{Change, Each, PortNumber, Sampled, State};
#     pub type Line = PortNumber<0, 125>;
#     pub struct Gpdma {}
#     struct Model {
#         pub req: Each<Line, Sampled<DmaRequest>>,
#         selected: State<Option<usize>>,
#     }
#     impl Model {
#         fn selected(&self, n: Line) -> bool { *self.selected == Some(n.number()) }

#[on(req[n], when = self.selected(n))]           // GPDMA: only lines an enabled channel selects
fn request(&mut self, fx: &mut Effects, n: Line, change: &Change<DmaRequest>) { /* .. */ }
#     }
# }
# fn main() {}
```

## Connectors
A connector is a pair of ports in one field: an input half and an output half. A connector type implements
`Connector`:

```rust
pub trait Connector {
    type In;                          // read through the field; #[on(name)] reacts to it
    type Out;                         // the pub fn with the field's name, or a Stream in the field
    type Mirror: Connector;           // the other end
}
```

`.to` joins a connector only with its mirror, and wires both directions in one call; the one other join is a pin
with an observer's level input ([The pin pair](#the-pin-pair)). A model author may define
connectors of their own.

### The DMA handshake
`Requester<R>` and `Handshake<R>` are the two ends of a DMA request:

| Connector | `In` | `Out` | Used by |
|---|---|---|---|
| `Requester<R>` | `Sampled<Stream<Ack>>` | `R` | the peripheral that requests |
| `Handshake<R>` | `Sampled<R>` | `Stream<Ack>` | the DMA, one per request line |

```rust
# macro_rules! usart_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             CR3 @ 0x08 reset 0x0 { DMAT @ 7 rw; }
#             ISR @ 0x1C reset 0xC0 { TXE @ 7 ro; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = usart_regs)]
# mod usart {
#     use sim_iface::DmaRequest;
#     use sim_periph::model::Requester;
#     use sim_periph::{Anchored, Clock, Level, Polled, State};
#     pub struct Usart {}
#     struct Model {
#         pub ker_ck: Polled<Clock>,
#         tx_shift: State<Option<u16>>,
// USART: the request out, the acknowledges in
#[sampled(clock = self.kernel_clock())]
pub dma_tx: Requester<DmaRequest>,
#     }
#     impl Model {
#         fn kernel_clock(&self) -> Anchored<Clock> { *self.ker_ck }
#         #[read(ISR.TXE)]
#         fn txe(&self) -> bool { self.tx_shift.is_none() }

pub fn dma_tx(&self) -> DmaRequest {             // the output half: same name as the field
    DmaRequest::from(Level::from(*self.cr3.dmat && self.isr().txe()))
}
#     }
# }
# #[sim_regs_macro::model]
# mod gpdma {
#     use sim_iface::DmaRequest;
#     use sim_periph::model::Handshake;
#     use sim_periph::{Clock, Each, Polled, PortNumber};

// GPDMA: the request in, the acknowledges out, one handshake per request line
pub type Line = PortNumber<0, 125>;
#     pub struct Gpdma {}
#     struct Model {
#         pub hclk: Polled<Clock>,
#[sampled(clock = *self.hclk, edges = 1)]
pub req: Each<Line, Handshake<DmaRequest>>,
#     }
#     impl Model {
#         #[on_noted(req)]
#         fn requested(&mut self, note: sim_periph::model::noted::Note<DmaRequest>) { let _ = note; }
#     }
# }
# fn main() {}
```

A peripheral that sees each service through the access itself, such as the USART through its transmit data register
(`TDR`) write, needs no `#[on]` on its `Requester`.

### The pin pair
The pin pair is the one built-in bundle: a party's drive and the pin's level, joined into one resolved wire shared by
every party on the pin. It follows the connector rule on that one shared wire: the input half is a `pub` field of
type `Pin<Sampled<Level>>` or `Pin<Polled<Level>>`, and the output half is a `pub fn` of the same name that returns
the party's `Drive`.

```rust
# #[sim_regs_macro::model]
# mod eeprom {
#     use sim_iface::Drive;
#     use sim_periph::{Level, Pin, Sampled, State};
#     pub struct Eeprom {}
struct Model {                                   // an EEPROM on the board's I2C bus
    pub sda: Pin<Sampled<Level>>,                // the input half: the resolved level, synchronized
#   acknowledging: State<bool>,
}

# impl Model {
#     fn holds_sda_low(&self) -> bool { *self.acknowledging }
pub fn sda(&self) -> Drive {                     // the output half: same name as the field
    if self.holds_sda_low() { Drive::Strong(Level::Low) } else { Drive::Released }
}
# }
# }
# fn main() {}
```

`*self.sda` reads the resolved level, which includes the party's own drive. The handle `eeprom.sda()` names both
halves, and `.to` between two pins joins them into one wire. `.to` from a pin to a plain `Sampled<Level>` or
`Polled<Level>` input adds that input to the wire as an observer, which reads the resolved level and never drives.

A pin in no net, a lone pin, resolves its own drive, its pull or its output, like a wire with one party. A lone pin
with a polled input half and no tap resolves its level only at four points: a read of its level, a tap added to it,
the start, and a reset of its model. A floating lone pin, one that a party drove and then released with no pull,
reads the level of its last resolution.

Pin pairs sit on the pads: the GPIO ports and the parts on the board. A peripheral of the chip, such as the
inter-integrated circuit interface (I2C), reaches a pad through the GPIO's alternate function mux
([Multiplexers](#multiplexers)). The pin's value types, its resolution, and the use of pins in a model, with the
I2C example, are in the [pin interface](../interfaces/pin.md#usage).

## Wiring in the machine description
The description of a model is its part in the machine description. Its port handles are methods that the macro
generates, named after the ports.

```rust
# use sim_periph_stm32::{gpdma::Gpdma, tim::{Event, Tim}, usart::Usart};
# #[sim_regs_macro::model]
# mod nvic {
#     use sim_periph::{Each, Level, Polled, PortNumber};
#     pub type Irq = PortNumber<0, 124>;
#     pub struct Nvic {}
#     struct Model {
#         pub irq: Each<Irq, Polled<Level>>,
#     }
# }
# use nvic::Nvic;
# fn main() {
# let (usart1, tim2, gpdma, nvic) = (Usart::usart().build(), Tim::default(), Gpdma::default(), Nvic::default());
// usart1: Usart, tim2: Tim, gpdma: Gpdma, nvic: Nvic: descriptions the composite holds
usart1.irq().to(nvic.irq(61));                   // value output to a polled input
usart1.dma_tx().to(gpdma.req(25));               // connector: request and acknowledge in one call
tim2.event(Event::Update).to(nvic.irq(45));      // a named port
# }
```

- A handle of a numbered port takes the plain number (`gpdma.req(25)`); a handle of a named port takes the enum
  variant.
- `.to` connects an output to an input of the same value type; a type mismatch doesn't compile.
- Fan-out is several `.to` calls from one output.

### Wires
- Several outputs wired to one input form one wire. The value type's resolution combines them (pin levels with pull
  and open drain, where a strong low drive wins); a value type without a resolution fails the build with
  `BuildError::MultipleDrivers`.
- A number outside the port's range, by its type or by the model's parameters, fails the build with a `BuildError`.
- What models derive from each other's outputs within an instant has no cycle. A cycle that the wiring makes is a
  `BuildError` of the machine build wherever the build can see it. A cycle that the guest closes at run time, by
  writing a mux's selection cells, is a simulation event: the machine reports a framework `Warning` in the same list
  as the models' warnings (`Machine::take_warnings`, `h.warnings()` in a harness,
  [model](model.md#effects)), and the derivation keeps the value it had before the closing write.
- An unconnected input reads `T::default()` ([Unconnected inputs](#unconnected-inputs)).

## Multiplexers
A mux is an ordinary model with polled inputs and a value output; the framework has no mux mechanism. GPIO alternate
functions, the line selection of the extended interrupt and event controller (EXTI), and the input selection of the
comparators (COMP) and operational amplifiers (OPAMP) are such models: the output is a view over the selection cells
and the polled inputs, so a selection change switches the output at its commit. With polled inputs only, a mux
adds no sampling and no delay; where the hardware delays a switch, the mux model keeps the delay in a cell
([time](time.md)). The [pin interface](../interfaces/pin.md#alternate-functions-i2c-through-gpio) shows the GPIO
alternate function mux between I2C1 and a pad.
