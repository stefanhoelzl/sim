# External interfaces

Crates: `sim-iface`, `sim-periph`, `sim-machine`, `sim-periph-stm32`, `sim-board-stm32u585`
Read first: [interface specs](../../docs/reference/interfaces/README.md)

The interfaces between the simulated board and the outside (UART, USB, Ethernet, I2C, SPI, CAN, analog, and
pins) are typed. This file describes the built part: the value types in `sim-iface` that models use as port
kinds, the pin nets of the machine, and the DMA acknowledge between internal models. The interface mechanism
itself, with nets, bundles, and bridges, is in [the planned external interfaces](../planned/external-interfaces.md),
[interface nets](../planned/interface-nets.md), and [internal interfaces](../planned/internal-interfaces.md).

```text
 interface spec ──► sim-iface value types ──► port kinds (sim-periph) of model fields
   uart.md            Format, Symbol, Truncated, UartDrive, Ready, decode, Received
   pin.md             Drive, DigitalLevel, Resolved, Level
                        ──► pin nets (sim-machine: PinPort, PinNet)
 shared               BitTime, BusDrive
```

## Concepts
- **`BusDrive<S, R>`**: what a party of a bus net contributes. `Start(S)` starts a transfer, `Reply(R)` answers
  the request in flight, and `Abort` truncates the transfer in flight when the sender is reset, disabled, or
  powered off. Stream nets have no replies: `R` is `Infallible`, as in `UartDrive`.
- **`BitTime`**: the exact duration of one bit or pattern quantum, the reciprocal of an exact rate (`Freq`).
  It is ordered by duration and compared exactly in `u128`.
- **UART types** (`uart.md`): `Format`, `Symbol`, `Truncated`, `UartDrive`, `Ready` (the state of the
  flow-control lines), and the receiver helper `decode` with its result `Received`.
- **Pin types** (`pin.md`, the digital part): `Drive`, `DigitalLevel` with the resolution of the drives on a net,
  `Resolved`, and the line `Level`.

## How it works
### Exact bit positions
- `BitTime::of_clock(clock, cycles)`: `cycles` periods of `clock` per bit, for dividers and prescalers.
- `span(bits)`: `bits` times the bit time, computed in 128 bits and rounded once.
- `at(t0, bit)`: `t0 + span(bit)`, so positions never accumulate rounding.
- `at_fraction(t0, n, num, den)`: `t0 + (n + num/den)` bit times, exact as a fraction and rounded once, like
  `span`. A receiver computes `t0 = now - half a bit` with the same function, never by halving a rounded value.

### Models and pins
- A USART model sends with an `Output<UartDrive>` field and receives through `#[on(..)]` reactions that take a
  `Symbol` and a `Truncated`.
- The pin nets of `sim-machine` (`PinPort`, `PinNet`) are generic over the resolution that `Drive` defines in
  `sim-iface`. The GPIO model reads `Input<Resolved>` and drives one `Step<Drive>` output per pin.
- The USART and GPIO models keep their register behavior apart from the external side, so the nets replace only
  that side.

### DMA request acknowledge
The internal interfaces use the simple port kinds: `Level` for DMA requests and resets, `Strobe` for triggers.
- The GPDMA has a `Strobe` output `ack` per request line. It fires when a hardware-request beat for that line
  completes, after its write.
- An event requester, the TIM update DMA request, holds its `Level` request until its `upd_dma_ack`
  input receives the acknowledge, as on silicon.
- A level requester, the USART transmit and receive requests, leaves `ack` unconnected: its data access clears
  the condition.
- The board wires `ack` of each line back to its requester.

## Limits
- No nets for UART, I2C, SPI, CAN, USB, Ethernet, or analog are built; their specs are in
  [the planned interfaces](../planned/interfaces/README.md), and their design is in [interface nets](../planned/interface-nets.md),
  [bus interface protocols](../planned/interface-protocols.md), and
  [analog waveform](../planned/analog-waveform.md).
- The internal interfaces as bundles (DMA handshake, reset, triggers, and wakeup) are in
  [internal interfaces](../planned/internal-interfaces.md#dma-handshake).
- The USART flow-control lines (`line_rts`, `line_cts`, of kind `Ready`) are not declared as ports.

## Decisions
- `sim-iface` holds value types only. Why: the nets and bundles build on the same types unchanged.
- Bit positions are computed from the exact rate and rounded once. Why: every party computes the same instant.
- Event DMA requesters wait for an acknowledge; level requesters do not. Why: this is the silicon behavior.
