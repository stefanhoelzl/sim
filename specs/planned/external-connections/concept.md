# External connections: wires, waves, and boards

Status: planning, the concept of the [external-connections milestone](README.md), direction agreed with the human
(2026-12-30), the Rust names a sketch, not built, not measured
Read first: [signals](../../architecture/signals.md), [the agenda](../../architecture/agenda.md); hardware facts:
[signals.md](../../hardware/stm32u585/ref/signals.md)

A pin of the MCU connects to models outside the chip: a flash, a sensor, a display, or a test partner. A wire between
them always carries levels or a voltage over time. A frame is a compact way to write those levels ahead, never a value
of its own on the wire, so firmware that toggles GPIOs and a hardware SPI drive the same wire, and the receiver can't
tell them apart. The scope is one MCU and any number of external models on one board.

```text
 MCU                                                board                         external model
 SPI ──Wave──► GPIO pad ──Drive──► net of the wire ──PinSignal──► flash: SpiDecoder on SCK and MOSI
 ODR ────────►    ▲                 │      ▲
                  └────PinSignal────┘      └──────────Drive────── flash: MISO
```

- **GPIO pad**: the GPIO model's part per pin. It selects the pin's source and says how the pin drives the wire.
- **net**: the model of one wire. It combines what every pin on the wire drives into what the wire carries.
- **SpiDecoder**: the library type with which a model reads SPI from its wires.

## Concepts
- **Wave** (`Wave`): a digital level over time, known ahead as far as its producer knows it.
- **Ramp** (`Ramp`): a voltage over time that is constant or changes linearly until an instant.
- **Pin signal** (`PinSignal`): what a wire carries: a wave, a ramp, or nothing.
- **Drive** (`Drive`): what one pin contributes to its wire: a pin signal, whether it is open drain, and a pull.
- **Net**: a model with one input per pin of its wire and one output, the wire's pin signal.
- **Decoder**: a type that a model owns to read a protocol from waves.
- **External model**: a model of the board outside the chip. It is a model like every other, with inputs, outputs, and
  a slot in the agenda; it only has no target on the chip's bus.
- **Board**: the chip, the external models, and the nets, with the connections between them.

## How it works
### Waves
`Wave`, `Drive`, and `PinSignal` join the value types of a [signal](../../architecture/signals.md#concepts). An output
holds one, an input takes it as a `Change` at an instant, and the bus delivers it as any signal's change. What is
added is only that the value says how the level goes on after the change.

```rust
pub enum Wave {
    /// One level, until the next change: a GPIO write, a chip select, an idle line.
    Hold(Level),
    /// `periods` periods, or endless ones: SCK of a frame, a PWM, a clock output. Period `k` leaves `idle` at edge
    /// `k * (active + rest)` of `ticks`, and returns to it `active` edges later.
    Clock { ticks: Clock, active: NonZeroU32, rest: NonZeroU32, periods: Option<NonZeroU32>, idle: Level },
    /// `len` bits of `word`, the lowest first: a data line's frame, a UART character with its start and stop bits. Bit
    /// `i` starts at edge `i * per_bit` of `ticks`; `before` holds until bit 0, `then` after the last bit.
    Bits { ticks: Clock, per_bit: NonZeroU32, word: u64, len: u8, before: Level, then: Level },
}
```

- **Two questions** are all a reader asks: the level just before `t`, and the next edge after `t`, with its level. Both
  are functions of the framework, in `sim::time` where they convert between edges and instants. No model computes them.
- **A change at `t`** replaces the wave from `t` on. A frame cut short by a disable is a `Hold` at that instant. The
  past never changes: `Input::sample` answers an instant at or before the change with the value from before it.
- **An edge at the change** itself is the difference between the level just before `t` on the old wave and the level
  from `t` on the new one. A GPIO write that raises SCK is such an edge.
- **Any digital signal** is a sequence of `Hold`s, so the forms limit no protocol. `Clock` and `Bits` make the common
  cases cheap. A replayed capture is published piece by piece by the model that replays it.

### Several lines
Each line is a wire of its own; no type bundles them. An SPI peripheral sets SCK to 8 periods and MOSI to 8 bits in one
operation, and a chip select is a third wire, driven by the peripheral or by a GPIO. The result doesn't depend on
which line's change a consumer takes first at an instant: every sample at `t` sees each line's level just before `t`,
and a reaction computes its next wake-up again from the lines as they are then.

```text
 one operation of the SPI at t           the same frame by GPIO writes
 SCK   Clock, 8 periods, idle Low        Hold(High), Hold(Low), Hold(High), ...   one operation per write
 MOSI  Bits, 8 bits                      Hold(bit 7), Hold(bit 6), ...
```

### Decoders
There is one decoder per protocol, a plain type of a library that the consumer owns with its configuration and its
decode state, for example the bits of the word so far. It reads waves and knows nothing of their producer.
`SpiDecoder` serves as the example:
1. At each change of SCK, MOSI, or the chip select at `t`, it first takes every sampling edge before `t`, from the
   values before the change, then an edge of SCK at `t`. Each takes the data line's level just before the edge.
2. It then finds the instant at which the word completes, as far as SCK is known ahead, and the model puts it into its
   slot. On a frame known ahead that is one wake-up per word; on a bit-banged clock there is none, since each edge
   is a change.
3. At the wake-up it takes the remaining edges and gives the word.

A reconfiguration, such as a write of a USART's baud rate, first takes the edges up to its instant with the old
configuration. A decoder's result carries everything the consumer can observe: a UART symbol carries its data, framing
error, noise, parity error, and break, so a baud mismatch gives a framing error, never a clean frame.

### Answers on a clock
The external model that answers on MISO sees SCK ahead, and publishes its word as `Bits` on SCK's ticks, bit by bit at
the shifting edges. Where SCK is a `Hold`, it publishes one `Hold` at each shifting edge. Where SCK changes in a
frame, it publishes the rest of its word anew. A target whose next word depends on the word it received, as a flash's
does on its command, decides at the last sampling edge, before the shifting edge that follows. The controller reads
MISO with the same `SpiDecoder`, on its own SCK.

### Pins and nets
```rust
pub enum PinSignal { Released, Digital(Wave), Analog(Ramp) }
pub struct Drive { signal: PinSignal, open_drain: bool, pull: Option<Level> }
```

- **Open drain:** the highs of a digital wave release the wire, so that an I2C frame is one wave too.
- **Pulls:** a pull decides only where every pin releases the wire. A pull resistor on the board is a parameter of the
  net.
- **The net** adds no time. One driving pin's signal passes through unchanged. Where several drive at once and more
  than one changes over time, the net publishes the level as a `Hold` and wakes at the next edge of any of them.
- **The pad reads the net**, not its own drive, so that firmware sees a line that another pin holds low.
- **Conflicts:** where pins drive against each other, a low wins over a high, a digital level over a voltage, and the
  lower of two voltages. Opposed pulls give low. The net keeps the instant of its first conflict, which host code reads.
- **A released wire with no pull** has no true level. A reader keeps the last level or voltage it read, so the result is
  the same on every run.
- **A pin with no wire** has no net: the pad reads its own drive and pull.

### Digital and analog on one pin
| Reader | Wire carries a wave | Wire carries a ramp |
|---|---|---|
| ADC, comparator | the net's supply voltage for high, 0 V for low | the voltage just before the instant |
| GPIO, EXTI, SPI, UART | the wave | the pad's level, from its thresholds and hysteresis |

- A voltage is an integer in microvolts. A `Ramp` holds two voltages and two instants, and keeps the second voltage
  after its end.
- The pad converts, not the wire. On a ramp, the pad computes the next crossing of its threshold, wakes there, and
  gives a `Hold` to the peripherals behind it, so that no decoder sees a voltage.
- A comparator or an analog watchdog computes its crossing the same way and wakes once.
- A sine or a recorded signal is a sequence of ramps from its source model, one wake-up per piece. A plant, such as a
  motor or an RC filter, is a model that reads a wave and publishes a ramp.
- Sample and hold, the resolution, and the conversion's length are the ADC's model.

### Boards
The board is the unit that a bus runs: one state with the chip's models, the external models, and the nets; one agenda;
and one list of connections, the chip's own and the board's. So an external model wakes at its exact instant, and its
change reaches the chip in the same waves as an internal one. The wiring is const data that the compiler checks.

Two things in `sim::memory` stand in the way, and feature 2 settles them:
- `Connect::FROM` and `Connect::TO` name a model by its target's base. An external model has none, and with `TO` `None`
  a reaction gets a view with no slot and its changes start no further wave. Connections need a name for a model
  with no target.
- `Chip`'s lists hold functions over the chip's own state. A board needs the lists of its chip over the board's state,
  without the chip's author writing them twice.

Host code drives a wire between runs through a model of the board, by `Bus::drive`, and reads every wire at any time.

## Guarantees
- A receiver gives the same results at the same instants for a frame published ahead and for the same levels
  published edge by edge.
- The order of the connections changes no result, as for [internal signals](../../architecture/signals.md#guarantees).
- A delivery allocates nothing: every value is `Copy` and of a fixed size.
- A chip with no wire pays nothing.

## Performance
Nothing is measured. Feature 3 measures these before their mechanism stays:
- **A bit-banged edge.** A change costs about 130 host instructions per consumer for a `Level`
  ([signals](../../architecture/signals.md#performance)). An edge passes a net and reaches at least two readers, and a
  `Wave` holds a `Clock`, 48 bytes alone. The target is about 85 per changed connected pin
  ([targets](../targets.md), pattern E).
- **A read of GPIO's `IDR`.** The level at a read's instant changes with no change event while a wave runs. Either the
  read has a callback, far above the target of a flag poll (pattern A), or the pad wakes at each edge and
  stores the byte. The choice needs a measurement on a pin scan and on a frame.

## Limits
- One MCU per board. Two cores that run firmware can each change a pin at any instruction, so neither may run far
  ahead of the other, and the run loop drives one core. The wires stay the same when a later design adds this.
- No circuit simulation: loading, resistor dividers, and rise times belong to an external model, or aren't modeled.
- No gating of a `Clock` signal inside a chip: its edges don't stop while its gate is off.
- No trace of a wire's changes. It is a debugging feature that must cost nothing while off.

## Decisions
The human's are in the [milestone](README.md#decisions). The choices of this design:
- No frame on a wire, and no bundle of lines. Why: with a frame type, a bit-banged line needs an adapter, as it did in
  the previous implementation; the sampling rule already makes lines that change together consistent.
- No conversion in the wiring: decoders are the consumer's. Why: every pin has one type, so nothing needs converting
  between an output and an input. This replaces `SignalDecoder<F, T>`.
- A net is a model. Why: fan-in is a model inside a chip too; there is no second mechanism.
- Digital and analog share one wire type. Why: firmware switches one physical pin between them.
- Analog values are integer microvolts. Why: every host computes the same ADC code, where a float through libm may
  differ.
- `Analog` comes with its first user. Why: a mechanism enters when a feature needs it.

The design before this one, waveforms of open forms with static decoders, is `specs/planned/external-connections.md` at
`d38d1bf91`; its decisions are in `specs/planned/connections/concept.md` at `7363a2d4d`.
