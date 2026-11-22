# External interfaces

Crates: `sim-iface`, `sim-periph`, `sim-machine`, `sim-periph-stm32`, `sim-board-stm32u585`
Read first: [interface specs](../../docs/reference/interfaces/README.md)

The interfaces between the simulated board and the outside (UART, USB, Ethernet, I2C, SPI, CAN, analog, and
pins) have types. This file describes the built part: the value types in `sim-iface` that models use as the value
types of their ports, the pin nets of the machine, and the DMA request between internal models. The interface
mechanism itself, with nets, bundles, and bridges, is in [the planned external interfaces](../planned/external-interfaces.md),
[interface nets](../planned/interface-nets.md), and [internal interfaces](../planned/internal-interfaces.md).

```text
 interface spec ──► sim-iface value types ──► the ports of model fields (sim-periph)
   uart.md            Format, Symbol, Truncated, UartRx, UartDrive, Ready, decode, Received
   pin.md             Drive, DigitalLevel, Resolved (sim-periph, re-exported), Level
                        ──► pin nets (sim-machine: pin pairs, PinNet, HostPin)
 shared               BitTime, BusDrive, DmaRequest
```

The picture shows where the types come from: each interface spec defines the value types that `sim-iface` builds,
and the models use them as the value types of their ports. The pin values live in `sim-periph`, which the pin nets
of `sim-machine` resolve, and `sim-iface` re-exports them, so their paths are the same as the others'.

## Concepts
- **`BusDrive<S, R>`**: what a party of a bus net contributes. `Start(S)` starts a transfer, `Reply(R)` answers
  the request in flight, and `Abort` truncates the transfer in flight when the sender is reset, turned off, or
  powered off. Stream nets have no replies: `R` is `NoReply`, as in `UartDrive`, which is
  `BusDrive<Symbol, NoReply>`. `NoReply` is an empty enum that serializes, because a stream's items are snapshot
  state.
- **`BitTime`**: the exact duration of one bit or pattern quantum, the reciprocal of an exact rate (`Freq`).
  It's ordered by duration and compared exactly in `u128`.
- **UART types** (`uart.md`): `Format`, `Symbol`, `Truncated`, `UartRx` (a received item: `Symbol` or
  `Truncated`), `UartDrive`, `Ready` (the state of the flow-control lines), and the receiver helper `decode` with
  its result `Received`.
- **Pin types** (`pin.md`, the digital part): `Drive`, `DigitalLevel` with the resolution of the drives on a net,
  `Resolved`, and the line `Level`. `sim-periph` defines `Drive`, `DigitalLevel`, and `Resolved`, and its pin
  pair resolves them; `sim-iface` re-exports them.
- **`DmaRequest`**: the value of a DMA request line, a `Level` of its own type.

## How it works
### Exact bit positions
- `BitTime::of_clock(clock, cycles)`: `cycles` (a `NonZeroU32`) periods of `clock` per bit, for dividers and
  prescalers; a `FreqError` if the exact rate doesn't fit 64-bit fractions.
- `span(bits)`: `bits` times the bit time, computed in 128 bits and rounded once; `None` past the
  `SimDuration` range.
- `at(t0, bit)`: `t0 + span(bit)`, so positions never accumulate rounding; `None` past the `Instant` range.
- `at_fraction(t0, n, num, den)`: `t0 + (n + num/den)` bit times (`den` a `NonZeroU64`), exact as a fraction
  and rounded once, like `span`; `None` past the `Instant` range. A receiver computes `t0 = now - half a bit` with the same function, never by halving a rounded value.

### Models and pins
- A USART model sends through a stream output, `pub tx: Stream<UartDrive>`, and receives through a sampled stream
  input, `pub rx: Sampled<Stream<UartRx>>`, with one `#[on(rx)]` reaction for its items: each `Symbol` at its
  start-bit middle, and a `Truncated` for a character its sender aborted.
- The pin nets of `sim-machine` are generic over the resolution that `Drive` defines. A pin pair joins a net with
  `.to` (`pin.to(&net)`, `pin.to(&host)`). The GPIO model has a pin pair per pin,
  `pub pin: Each<PinNumber, Pin<Polled<Level>>>` with `pub fn pin(&self, n) -> impl Timeline<Value = Drive>`, and
  its `IDR` read is a view over the resolved levels.
- The USART and GPIO models keep their register behavior apart from the external side, so the nets replace only
  that side.

### DMA request and acknowledge
The internal interfaces are connectors and plain ports: `Requester<DmaRequest>` and `Handshake<DmaRequest>` for
DMA requests, `Reset` for resets, and `Stream<()>` for the core's events (`txev`, `rxev`) and the system reset
request (the core's `sysresetreq` to the reset controller's `request`).
- A requester holds a `Requester<DmaRequest>`: the request out, the acknowledges in. The DMA holds one
  `Handshake<DmaRequest>` per request line, and `.to` joins both ends in one call.
- The GPDMA appends an acknowledge to a line's handshake when a hardware-request beat for that line completes,
  after its write.
- An event requester, the TIM update DMA request, holds its request until it receives the acknowledge, as on
  silicon; an acknowledge takes effect before every action of the requester in its instant.
- A level requester, the USART's transmit and receive requests, needs no reaction to its acknowledges: its data
  access clears the condition.

## Limits
- No nets for UART, I2C, SPI, CAN, USB, Ethernet, or analog exist yet; their specs are in
  [the planned interfaces](../planned/interfaces/README.md), and their design is in [interface nets](../planned/interface-nets.md),
  [bus interface protocols](../planned/interface-protocols.md), and
  [analog waveform](../planned/analog-waveform.md).
- The internal interfaces as bundles (DMA handshake, reset, triggers, and wakeup) are in
  [internal interfaces](../planned/internal-interfaces.md#dma-handshake).
- The USART flow-control lines (`rts`, `cts`, of type `Ready`) aren't declared as ports: the USART spec keeps them
  as stubs.
- The log records and replays host input only for host pins and probe requests (the host-input log of
  [snapshots and replay](snapshots.md#replay)). Host input from other sources is in
  [time and pacing](../planned/interface-time.md).

## Decisions
- `sim-iface` holds value types only. Why: the nets and bundles build on the same types unchanged.
- The pin values live in `sim-periph`, re-exported by `sim-iface`. Why: the pin pair of `sim-periph` resolves them,
  and no path changes for a model.
- Every party computes bit positions from the exact rate and rounds them once. Why: every party computes the same instant.
- Event DMA requesters wait for an acknowledge; level requesters don't. Why: this is the silicon behavior.
