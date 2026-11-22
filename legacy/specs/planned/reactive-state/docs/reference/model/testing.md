# Testing a model

Planned: published to `docs/reference/model/` by phase 3 of the planned design `A-reactive-state`. The
publishing phase rewrites the links that leave `docs/reference/model/` to their published location and drops this
line.

This page describes how to test a peripheral model with `Harness`: building a harness around one model or several,
placing them, driving their inputs and registers, reading their outputs, and running the reference configuration.
It's for authors of peripheral models and of their requirement tests of test layer L3. A harness is a regular
machine, so a model under test runs with the same tracking, sampling, interconnect, and timing as on a board.

Before you start:
- [Model](model.md): the description, cells, and read and write methods.
- [Ports](ports.md): outputs, inputs, connectors, and `.to`.
- [Transfers](transfers.md): what the reference configuration changes for a transfer master.
- [Testing](../../../../../architecture/testing.md): the test layers and where L3 requirement tests belong.

## The harness machine
A harness builds a regular machine with a test core (`TestCore`) in slot 0 and the parts the test places. The
harness adds the test core itself; a test never names it.

The picture shows the machine a harness builds: the test bus connects the test core's master port and the master
ports of the placed models to every placed part; the test core drives the unconnected inputs of the placed models
from its sources and records their unconnected outputs.

```text
 ┌─ machine (Machine::build_with) ─────────────────────────────────────────────┐
 │                                                                             │
 │  slot 0: TestCore                                                           │
 │   master port ──► test bus ──► every placed part (.at): registers, memory   │
 │   sources, clocks, streams ──► the unconnected inputs of placed models      │
 │   recorders ◄── the unconnected outputs of placed models                    │
 │                                                                             │
 │  slot 1..: the placed models; their master ports on the test bus too        │
 └─────────────────────────────────────────────────────────────────────────────┘
```

- **`TestCore`**: a core whose executor stays idle. The run loop jumps from one event or deadline to the next, so a
  harness advances in simulated time without running instructions.
- The test core's master ports issue the test's register reads and writes: `P0` unless `h.on(port)` names another.
  They go through the real interconnect, with its latency and stalls, like accesses of a core.
- At `build()`, the test core gets a source or a recorder for every unconnected port of a placed model
  ([Ports of the test core](#ports-of-the-test-core)).

Because the harness is a machine, the machine's checks apply: a wrong description fails with the same `BuildError`.

## One model
`Harness::of(d)?` builds a harness for one model from its description `d`: it places the model's registers at
address 0 and builds. A description isn't `Clone`, and the harness takes it by value; take the port handles a test
needs before.

```rust
let usart1 = Usart::usart().build();
let irq = usart1.irq();                          // a port handle, taken before the harness takes the description
let mut h = Harness::of(usart1)?;
h.access(Request::write(CR1, 0x0000_0001));      // UE: the model is at 0, so an offset is its address
let changes = h.history(irq);
```

## Several models and memory
`Harness::default()` starts an empty harness; the test places each part at an address and wires the models with
each other before it builds. A model without registers has no window: the test adds it with `.join(d)`. The example
joins the general-purpose direct memory access controller (GPDMA) and USART1 with their DMA request and acknowledge:

```rust
const GPDMA: u32 = 0x4002_0000;
const USART1: u32 = 0x4001_3800;

let gpdma = Gpdma::default();
let usart1 = Usart::usart().build();
let irq = usart1.irq();
usart1.dma_tx().to(gpdma.req(25));               // wiring between models: the test's own

let mut h = Harness::default()
    .at(GPDMA, gpdma)
    .at(USART1, usart1)
    .at(0x2000_0000, Memory::new(4096))          // a plain memory for the transfers
    .build()?;                                   // irq and the other unconnected ports get the test core's
h.access(Request::write(USART1 + CR1, 0x0000_0001));
let changes = h.history(irq);                    // USART1's irq: a recorder of the test core
```

| Builder method | Effect |
|---|---|
| `Harness::default()` | starts an empty harness with its test core |
| `.at(addr, placeable)` | places at `addr` a model's registers (its description) or a memory (`Memory::new(bytes)`) |
| `.with(range, middleware)` | puts a middleware position (`ramcfg.s1()`) in front of the parts in `range` |
| `.join(d)` | adds a model without registers, such as a supply wired with `.to` to a placed model: `Harness::default().at(PWR, pwr).join(supply).build()?` |
| `.per_beat()` | builds in the reference configuration ([Equivalence tests](#equivalence-tests)) |
| `.build()?` | builds the machine, or returns the first `BuildError`; overlapping placements are one |

`Memory::new(bytes)` takes any multiple of 4 bytes. An address that no placement covers answers as an unmapped
access, a bus error, so a test makes a bus error with a gap between placements.

`Harness::of(d)` is `Harness::default().at(0, d).build()`. Every master on the test bus reaches every placed part;
a test that needs a master to reach only some targets writes a real machine description and builds it with
`Machine::build`.

## Ports of the test core
At `build()`, each port of a placed model that the test left unconnected gets a port of the test core. The test
reaches it through the model's port handle, taken before the harness took the description:

| Port of the model | Gets | The test uses |
|---|---|---|
| value input | a source, starting at the type's default | `h.drive(port, v)` |
| clock input (`Polled<Clock>` or `Sampled<Clock>`) | a clock source | `h.clock(port, freq)` |
| stream input | a stream source | `h.push(port, item)` |
| value or stream output | a recorder | `h.output(port)`, `h.history(port)` |
| clock output | a recorder | `h.output(&hclk)`, the current frequency; `h.history(&hclk)`, every change with its instant; each an `Option<Freq>`, `None` for a stopped clock |
| pin pair | a party on the pin | `h.drive(&pin, drive)`; `h.output(&pin)`, its `Resolved`; exact change instants through a pin tap |
| connector | its mirror end | `h.partner(port)` |

The value types follow the port: a test drives a `Level` input only with a `Level` or a timeline of `Level`, and a
type mismatch doesn't compile ([ports](ports.md#wiring-in-the-machine-description)).

## The running harness
The running harness offers short forms of the machine's methods and of its test core's ports.

| Group | Methods | What they do |
|---|---|---|
| registers | `access(req)`, `on(port)` | `access` makes one access, `Request::read(addr)` or `Request::write(addr, data)`, through the test core's port `P0`, or through the port `on(port)` names; it completes before `access` returns and returns its `Reply` |
| registers | `peek` | reads a register through its read views only, never through a read action |
| bus | `accesses(range)` | every access by any master to `range` since the build, each with its instant, master, address, size, and written value (`None` for a read) |
| inputs | `drive(port, v)` | drives a source with a value or a timeline |
| inputs | `clock`, `push` | sets a clock source; pushes an item to a stream source |
| inputs | `partner` | the mirror end of a connector of the model, for a test that plays the partner |
| outputs | `output`, `history` | the current value of an output; every change of a recorder with its instant |
| time | `advance`, `advance_to`, `now`, `same_instant` | runs for a `SimDuration`, runs to an `Instant`, the current `Instant`, several stimuli in one instant |
| machine | `warnings`, `snapshot`, `restore` | the kept warnings in order, the models' and the framework's (`&[Warning]`); the machine's snapshot and its restore |
| inspection | `inspect` | reads the model's private state ([Inspecting the model](#inspecting-the-model)) |

- An access that answers with latency or a stall completes before `access` returns; the harness's time is then
  the completion instant.
- `same_instant` runs its stimuli in one instant: the model's actions run in their fixed order
  ([model](model.md#the-order-of-actions-in-one-instant)), and the outputs change once, at the commit. It returns
  the replies of its accesses in their order, once all have completed; an access with an action that reaches an
  interconnect output an earlier one still occupies waits, and the interconnect's policy orders the waiting ones
  (`HarnessBuilder::arbitration`, round-robin without it). The harness's time is then the last completion. A test
  that expects a new pin level reads it at least one cycle after the change, or inside `same_instant`.

## Inspecting the model
`h.inspect(|m: &Model| ..)` hands the closure a read-only reference to the model. It's the inspection seam for a
value no register and no output shows, such as hidden state. The model's private state, its cells, is readable only
inside the model's module and its child modules, such as its `tests` module.

```rust
// in `mod usart`'s `tests` module, with `use super::*`
let shifting = h.inspect(|m: &Model| *m.tx_shift);   // hidden state: the frame in the shift register
```

A test reads registers and outputs first; `inspect` is for what they don't show.

## A requirement test
An L3 requirement test drives one model through its registers, without firmware and with exact timing. Its name
carries its requirement ID. The baud rate register (`BRR`) of a universal synchronous and asynchronous
receiver-transmitter (USART) is writable only while the USART is off:

```rust
const CR1: u32 = 0x00;
const BRR: u32 = 0x0C;

/// USART-012-brr-while-enabled: BRR is writable only while UE = 0.
#[test]
fn usart_012_brr_while_enabled() -> Result<(), BuildError> {
    let mut h = Harness::of(Usart::usart().build())?;
    h.access(Request::write(BRR, 0x0683));
    h.access(Request::write(CR1, 0x0000_0001));  // UE = 1
    h.access(Request::write(BRR, 0x0045));       // ignored, with a warning

    assert_eq!(h.access(Request::read(BRR)), Reply::ok(0x0683));
    assert_eq!(h.warnings(), [Warning::from(UsartWarning::BrrWhileEnabled)]);
    Ok(())
}
```

`h.access` returns a `Reply<u32, BusError>`, so the test compares it with `Reply::ok(v)` or `Reply::err(e)`.
`h.warnings()` holds `Warning` values: the test converts its model's warning with `Warning::from`, the conversion
`#[derive(ModelWarning)]` generates ([model](model.md#effects)).

A timing requirement reads the change of an output from its recorder: `history` gives every change with its instant,
so the test compares exact instants, not only the final value.

## Equivalence tests
`.per_beat()` builds the harness in the reference configuration (a `BuildOptions` setting): the framework runs every
transfer beat by beat and calls the master's `progress` after every beat. The default configuration runs transfers in
bulk and calls `progress` only at the framework's points
([transfers](transfers.md#progress-and-when-the-framework-calls-it)).

An equivalence test runs the same script twice, once with `.per_beat()` and once without, and compares what the
firmware could see: register reads, output histories, warnings, and the instants of each. A difference shows a model
whose `progress` doesn't bring its cells up to date the same way in steps as at once.

```rust
// setup(): the test's own function; it creates the descriptions, wires them, and returns
// Harness::default().at(GPDMA, gpdma).at(USART1, usart1).at(0x2000_0000, Memory::new(4096))
let mut bulk = setup().build()?;
let mut reference = setup().per_beat().build()?;

assert_eq!(script(&mut bulk), script(&mut reference));   // script: the register stimulus,
                                                         // returning its reads and the histories
```

## Limits
- The test core executes no instructions; a test of a core model runs firmware on a board instead
  ([testing](../../../../../architecture/testing.md)).
- `inspect` reads; nothing in the harness writes a model's cells. A test sets state through registers and inputs.
