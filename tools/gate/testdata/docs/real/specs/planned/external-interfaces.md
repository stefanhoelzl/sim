# External interfaces

Status: signed off, not built
Item: `v2-uart-mechanism` for the mechanism and the UART, then the host-side backlog (v2 and v3)
Crates: `sim-iface`, `sim-machine`, `sim-periph`, `sim-periph-stm32`
Read first: [builder and ports](../architecture/builder-and-ports.md),
[machine description](../architecture/machine-description.md),
[external interfaces as built](../architecture/external-interfaces.md)

The simulated board behaves as closely as possible like "the real board is connected to my machine": USB through
USB/IP, UART as a virtual COM port, Ethernet as a virtual network device, and GPIO through a UI or API. Several
peripherals implement the same interface, and several tools consume it. An interface is a typed bundle of signals
that joins peripherals and endpoints through a net.

The design is in these files:
- this file: the shape, the abstraction levels, the pin multiplexing, the tool side, and the order of work;
- [interface-nets.md](interface-nets.md): the `Net` trait, parties, and the framework guarantees;
- [bus-behavior.md](bus-behavior.md): the common behavior of bus nets, stream nets, and state nets;
- [interface-time.md](interface-time.md): pacing, host input, and the limits of bus nets;
- [interface-protocols.md](interface-protocols.md) and [analog-waveform.md](analog-waveform.md): the per-interface
  decisions and the analog value;
- [internal-interfaces.md](internal-interfaces.md): signals between blocks inside the chip.

The built part (the shared types `BitTime` and `BusDrive`, the interface types of `sim-iface`, the pin types `Drive`
and `Resolved`, and host pins) is in [external interfaces as built](../architecture/external-interfaces.md). The
signed-off interface definitions are in `docs/reference/interfaces/`.

```text
 ┌──────────────────┐   contributions   ┌───────────────────┐   contributions   ┌──────────────┐
 │ peripheral model │ ────────────────► │ net               │ ◄──────────────── │ endpoint     │
 │ (offers a bundle)│ ◄──────────────── │ (framework object)│ ────────────────► │ (bridge,     │
 └──────────────────┘    deliveries     └─────────┬─────────┘    deliveries     │ device, tool)│
                                                   │                             └──────────────┘
                                                   ▼ taps: see everything, drive nothing
                                         ┌───────────────────┐
                                         │ recorder, trace   │
                                         └───────────────────┘
```

## Concepts
- Bundle: a named group of signals with fixed directions, defined once as a protocol. For example, `Uart` has `drive`
  (out, event), `start` (in, event), `rts` (out, state), and `cts` (in, state). The names are illustrative.
- Net: a framework object that joins the same bundle of up to `MAX_PARTIES` parties; see
  [interface-nets.md](interface-nets.md).
- Party: a peripheral or endpoint that offers a bundle on a net.
- Endpoint: everything on the other side of a peripheral, wired like any model: host bridges (virtual COM port, TAP
  device, USB/IP server, GPIO UI or API), simulated external devices (sensor, modem, second board), and test tools
  (scripts, captures). Peripheral and endpoint do not know each other's type.
- Tap: `tap(net, observer)` attaches any number of observers. They see every contribution and every delivery and
  drive nothing.
- Connector: a name for the board's physical connection point, with an interface type and its pins.

## How it works
### Shape
- A bundle is defined once as a protocol, without peripheral code. For a user-defined point-to-point bundle, the
  definition generates the device side and its mirror (all directions swapped). A framework interface is a net whose
  parties all have the same bundle.
- A peripheral implements an interface by offering a bundle (`#[derive(Interfaces)]`), with typed handlers on its
  inputs and sends on its outputs, as for ordinary ports.
- Delivery goes through the simulation (event queue, simulated timestamps), never by a direct call from a tool into a
  peripheral. Why: defined timing, record and replay, many-to-many, and decoupling.
- Every framework interface is a net with `MAX_PARTIES` (UART, USB, Ethernet: 2; I2C, SPI, MDIO, CAN, Pin: any).
  `connect(a, b)` joins two bundles of the same interface into one net. Connecting a further party to any member
  joins the same net, and more than `MAX_PARTIES` is a build error.
- Hubs and switches remain components where the real system has them (USB hub, Ethernet switch), not a wiring
  workaround.
- Board files wire interfaces: `[[connect]] a = "usart1.line", b = "vcom0.line"` and `[[tap]] on = …, to = …`.
- Mechanism in models and descriptions:
  - A model holds each interface as one framework field of the generated `#[interface]` type (for example
    `uart: Uart`), with its in and out ports inside, like `Timer`. Reactions name the port path. Serde and reset need
    no extra rules.
  - Point-to-point interfaces (exactly two parties, such as UART) connect with `a.uart().to(b.uart())`, and the
    builder creates the matching net.
  - Multi-party buses (I2C, CAN, SPI with several devices) use an explicit net object:
    `let bus = I2cBus::new(); a.i2c().join(&bus);`. The types forbid `to` there.
  - Each interface port belongs to at most one net.
  - The bus net joins the pin nets of its lines through the GPIO alternate function automatically (the pin view), so
    pin taps and `PinRecorder` see the real bits.
  - A net object may carry a name, taps (protocol traces), and, designed for but not specified, fault injection.
  - Open interfaces behave as on hardware with nothing connected: a UART TX goes nowhere, and an I2C controller sees
    NACK.

### Abstraction level per interface
Interfaces stay at a low level, the level at which the firmware-visible behavior is complete. Higher levels are
built on top as adapters or endpoints, never by raising the interface level.

| Interface | Level | Crosses |
|---|---|---|
| UART | frame | a character (7, 8, or 9 bits) with the sender's line settings, break, RTS and CTS levels; the frame duration at the baud rate; parity and framing errors on mismatched settings |
| GPIO | pin net | per pin the drivers (push-pull high or low, open-drain low, pull up or down, hi-Z) and the resolved level; conflicts are reported |
| Ethernet | MAC frame | frames and link state (up or down, speed, duplex); the PHY management bus (MDIO) is separate |
| USB | transaction | start-of-frame, SETUP, IN, and OUT with data, ACK, NAK, and STALL, bus reset, suspend, and resume |

- Higher levels on top: the USB/IP bridge contains a small host-controller model (transfers to transactions, NAK
  retry, toggles). Virtual COM is a byte stream over UART frames. TAP and pcap work over MAC frames.
- Electrical detail is not modeled: rise times, drive strength, and USB differential signaling.
- The framework ships the interfaces for the common cases. Users define their own with the same mechanism
  (`#[interface]` bundles, endpoints) without framework changes. Framework interfaces use the same public API and are
  not privileged.
- The U585 has no Ethernet MAC. Ethernet on U585 boards comes from external chips (for example a W5500 on SPI),
  modeled as their own component with an SPI interface towards the MCU and an Ethernet interface towards the bridge.

### Pin multiplexing
- Signals go through the pins: boards are wired like their schematic (virtual COM on PA9 and PA10, an LED on PA5).
  The GPIO model owns each pin's mode and alternate function. The framework routes a peripheral's interface signals
  to a pin only while the firmware selects that function there; otherwise they are lost, as on silicon, with a trace
  entry such as "TX frame dropped: PA9 not set to USART1".
- Signals keep their interface level on the pin (UART characters, not bits). Routing changes only on configuration
  writes, so the cost per signal is negligible. The alternate-function tables come from vendor data.
- A pin carries whatever its configuration puts there: the level in GPIO mode, characters in UART mode, and so on.
  Decoders (for example bit-banged UART to characters) are adapters on top. There is no bypass path; one mechanism
  only.

### Tool side
1. Named connectors: the board file declares the board's connectors as printed on the real board, each with a name,
   an interface type, and its pins. "VCP" is a UART on PA9 and PA10, "USB" is a USB device on PA11 and PA12, "LED1"
   is GPIO PA5, "BUTTON" is GPIO PC13, and "ARDUINO" is a pin group. Tools attach to connectors by name. Permanently
   mounted parts (on-board sensors, the external Ethernet chip) are wired in the board file.
2. Self-description: a machine lists its connectors, their interface types, and what is attached or observing, so
   that UIs and scripts need no board-specific code.
3. One control API with several front ends: the operations (run and stop, attach and detach, read and drive pins,
   memory access, and so on) are defined once as a Rust API. Front ends are thin translation layers without logic of
   their own.
   - The first front end is Python in-process through PyO3 (`import sim`), which releases the GIL while running. It
     is its own crate. It may contain PyO3-generated unsafe code but no hand-written unsafe code, with a layer-rule
     entry when built.
   - A later front end is an out-of-process server for multi-client tools (a separate GPIO UI, IDE integration, tools
     in other languages, remote use). Its protocol is JSON-RPC; see [usage model](usage.md).
   - Rust tests call the API directly in-process.

#### Attach and detach while running
Attach and detach work like plugging a cable: a USB plug-in, opening or closing a terminal, attaching a sensor. They
are host inputs, timestamped in simulated time and recorded for replay; see [time and pacing](interface-time.md).

## Guarantees
- A framework interface definition (the signals, directions, value types, and semantics that a peripheral and its
  partners must implement) is protected spec data: the human signs it off before implementation, and a change needs
  human approval. User-defined interfaces outside the framework are not covered.
- The framework guarantees for nets are in [interface-nets.md](interface-nets.md#guarantees).

## Limits
- Reply-capable bus partners answer by the protocol's reply deadline in simulated time. Host-backed parties NAK,
  stretch, or defer. Store-and-forward bridges, such as an I2C mux or a USB hub, get a request at its request time
  point and stretch or NAK; bit repeaters are not reproduced exactly. Pin nets give no lookahead, so multi-board
  setups run in one scheduler. Details: [time and pacing](interface-time.md#limits-of-bus-nets).
- Deferred interfaces: Octo and Quad SPI memory, audio serial, SD and MMC, USB-C PD, camera, and display.
- Not separate interfaces: clocks and crystals (clock kind), reset pin and supply (pin and analog net), and debug
  (probe and GDB).

## Steps
The interface list, in discussion order: GPIO and pin, UART, I2C, SPI, Analog (shared by ADC, DAC, comparators, and
op-amps), USB, Ethernet, and CAN (including CAN FD). Every definition is signed off in `docs/reference/interfaces/`:
[pin](../../docs/reference/interfaces/pin.md), [UART](../../docs/reference/interfaces/uart.md),
[I2C](interfaces/i2c.md), [SPI](interfaces/spi.md),
[analog](interfaces/analog.md), [USB](interfaces/usb.md),
[Ethernet and MDIO](interfaces/ethernet.md), and [CAN](interfaces/can.md).

1. v1: the generic host-input inbox with synchronization points and the input log (GDB is the first user), pacing
   (`Option<SpeedLimit>`), and the Rust control API as the only external entry. The v1 USART and GPIO models have the
   register behavior as specified. Their external side stays minimal, with no external partners beyond what tests
   need, and the register behavior is kept separate from the external side, so that v2 replaces only the external
   side.
2. v2 mechanism and UART: the interface bundles (`#[interface]`, connect, tap), the `Net` trait with the bus and state
   nets, and the virtual COM bridge as the first host side. The mechanism moves to the rustdoc of `sim-iface` and
   `sim-machine`.
3. v2 buses: SPI and I2C, then CAN, then USB and Ethernet. Each moves its net to `sim-iface` and its user text to
   `docs/`.
4. v2 host side: pin nets with alternate-function routing, board-file connectors (typed by interfaces), the virtual
   COM bridge, the GPIO UI, the PyO3 module, and the USB and Ethernet models. v3: the server and the TAP and USB/IP
   bridges; see [host bridges](host-bridges.md).

## Decisions
- Every interface is a net with `MAX_PARTIES`, and every party has the same bundle. Why: one wiring rule covers
  point-to-point links and multi-party buses, and hubs stay components where the real system has them.
- Interfaces stay at the low level; higher levels are adapters. Why: the firmware-visible behavior is complete at
  the low level, and a higher level would hide it.
- All signals go through the pins. Why: boards are wired like their schematic, and signals are lost as on silicon
  when the function is not selected.
- One control API, thin front ends. Why: the operations are defined once, and front ends have no logic that could
  differ.
- ctypes is rejected for the Python front end. Why: it needs a hand-written C ABI, raw pointers, and manual type
  translation.
- Interface definitions are signed off by the human before implementation. Why: a peripheral and its partners must
  implement the same signals, directions, and semantics.
