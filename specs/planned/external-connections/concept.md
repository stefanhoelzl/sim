# Waveforms, pads, and boards

Status: planning, the concept of the [external-connections milestone](README.md), agreed with the human (2026-12-30),
the Rust names a sketch, not built, not measured
Read first: [signals](../../architecture/signals.md), [the agenda](../../architecture/agenda.md); hardware facts:
[signals.md](../../hardware/stm32u585/ref/signals.md)

A pin of the MCU connects to models outside the chip: a flash, a sensor, a display, or a test partner. Inside a chip and
inside an external model, every digital signal is high and low over time. Between them lies a net with a pad at
each end, and only there a line can also be released or pulled. A frame is a compact way to write levels
ahead, never a value of its own, so firmware that toggles GPIOs and a hardware peripheral drive the same external
model, which can't tell them apart. The scope is one MCU and any number of external models on one board.

```text
 MCU                                               net               external model
 SPI ───┐
 UART ──┼── Digital ──► GPIO model: mux ─► pad ◄── PadInput ──► pad ◄── Digital ──► decoder
 timer ─┘                                  │ ▲
 ADC, DAC ◄── PadInput, PadOutput ─────────┘ └── each pad to the net: PadOutput
```

- **SPI, UART, timer**: protocol models. Each has one connection per signal to the GPIO model and knows no pin.
- **GPIO model**: the one model of all ports. It muxes the protocol models' signals to pins and holds a pad per pin.
- **pad**: the one converter between a digital signal and what the net carries, the same code at both ends.
- **ADC, DAC**: models of a voltage. They connect to the pad by the types of the net, unconverted.

## Concepts
- **Digital signal** (`Digital`): high and low over time, known ahead as far as its producer knows it. It is the value
  type of every digital signal inside a model or between the models of a chip, in place of `Level`, `Pulses`, and
  `Clock`. High and low stay as the values in it.
- **Analog signal** (`Analog`): a voltage over time, constant or linear.
- **Waveform** (`Waveform`): a digital or an analog signal, as a net carries it.
- **Supply**: the voltage of a digital high, that of the pad that drives the net or pulls it up. Low is 0 V.
- **Pad output** (`PadOutput`): what one pad does to its net: it drives a waveform, or it releases the net, with a
  pull-up, a pull-down, or none. It names the pad's supply.
- **Pad input** (`PadInput`): what the net gives each of its pads: its waveform and the supply behind it.
- **Pad**: the part of a model that turns a digital signal into a pad output and a pad input into a digital signal.
- **Net**: the model of one external line. It takes the output of each of its pads and gives them one input.
- **Decoder**: a type that a model owns to read a protocol from digital signals.
- **External model**: a model of the board outside the chip. It is a model like every other, with inputs, outputs, and
  a slot in the agenda; it only has no target on the chip's bus.
- **Board**: the chip, the external models, and the nets, with the connections between them.

A **wave** stays the bus's step of a delivery ([signals](../../architecture/signals.md#the-delivery-in-waves)).

## How it works
### Digital signals
Outputs, inputs, changes, and connections stay as they are for [signals](../../architecture/signals.md#concepts). What
is added is that the value says how the level goes on after the change.

```rust
pub enum Digital {
    /// One level, until the next change: a GPIO write, an interrupt line, a chip select, a stopped clock.
    Hold(Level),
    /// `periods` periods, or endless ones: a chip's clock, SCK of a frame, a PWM, a trigger. Period `k` leaves `idle`
    /// at edge `k * (active + rest)` of `ticks`, and returns to it `active` edges later.
    Clock { ticks: Clock, active: NonZeroU32, rest: NonZeroU32, periods: Option<NonZeroU32>, idle: Level },
    /// `len` bits of `word`, the lowest first: a data line's frame, a UART character with its start and stop bits. Bit
    /// `i` starts at edge `i * per_bit` of `ticks`; `before` holds until bit 0, `then` after the last bit. A
    /// constructor refuses a `len` outside 1 to 64.
    Bits { ticks: Clock, per_bit: NonZeroU32, word: u64, len: u8, before: Level, then: Level },
}
```

The forms are private to the type; its constructors are in [feature 1's note](digital-signals.md#public-api).

- **Two questions** are all a reader asks: the level just before `t`, and the next edge after `t`, with its level. Both
  are functions of the framework, in `sim::time` where they convert between edges and instants. No model computes them.
- **A change at `t`** replaces the signal after `t`. A frame cut short by a disable is a `Hold` at that instant.
- **An edge of the old signal at `t` itself counts**, since it was published before the change, and a model that woke
  for it at `t` has acted on it: wake-ups at an instant come before the core's accesses at it. A model that didn't
  wake takes that edge when it takes the change, so both see the same.
- **An edge at the change** is the difference between the old signal's level at `t` and the new one's from `t` on. A
  GPIO write that raises SCK is such an edge. Only an edge input counts it ([Clocks and
  triggers](#clocks-and-triggers)).
- **Any digital signal** is a sequence of `Hold`s, so the forms limit no protocol. `Clock` and `Bits` make the common
  cases cheap. A replayed capture is published piece by piece by the model that replays it.

### Clocks and triggers
- **A clock** is an endless `Clock`, and its consumer counts rising edges. A stopped or gated clock is a `Hold`, which
  has none.
- **A clock input** counts only the rises that a signal has itself, so that a switch from one clock to another makes no
  tick that neither has. **An edge input**, such as a trigger, a pin, or an interrupt line, also counts the edge at a
  change. A timer that counts a bit-banged pin does so at an edge input.
- **The core** takes its clock as a digital signal too. A `Hold` stops it until the next change; a run then has no edge
  to end at, and the core stands still while the chip's time goes on. The core takes no bit-banged clock and no `Bits`,
  since a run's budget holds one periodic clock.
- **A trigger** is a line that is active for one cycle of its producer and idle again. Two triggers at one instant are
  one, as on a real line. A periodic trigger is one endless `Clock`, for which its consumer wakes itself. The vendor
  documents don't state the width of a timer's trigger ([signals.md](../../hardware/stm32u585/ref/signals.md), 5).
- **An interrupt line** may rise later by itself, where its producer knows the instant. The core ends its run at that
  edge as at a change.

### Several lines
Each line is a signal of its own; no type bundles them. A peripheral sets its clock line to 8 periods and its data line
to 8 bits in one operation, and a select is a third line, driven by the peripheral or by a GPIO. The result doesn't
depend on which line's change a consumer takes first at an instant: every sample at `t` sees each line's level just
before `t`, and a reaction computes its next wake-up again from the lines as they are then.

```text
 one operation of the peripheral at t     the same frame by GPIO writes
 clock  Clock, 8 periods, idle Low        Hold(High), Hold(Low), Hold(High), ...   one operation per write
 data   Bits, 8 bits                      Hold(bit 0), Hold(bit 1), ...
```

### Decoders
There is one decoder per protocol, a plain type of a library that the consumer owns with its configuration and its
decode state, for example the bits of the word so far. It reads digital signals and knows nothing of their producer. The
decoder of a protocol with a clock, a data line, and a select works so:
1. At each change of a line at `t`, it first takes every sampling edge up to `t` from the values before the change, then
   an edge that the change itself makes. Each takes the data line's level just before the edge.
2. It then finds the instant at which the word completes, as far as the clock is known ahead, and the model puts it into
   its slot. On a frame known ahead that is one wake-up per word; on a bit-banged clock there is none, since each edge
   is a change.
3. At the wake-up it takes the remaining edges and gives the word.

A reconfiguration, such as a write of a UART's baud rate, first takes the edges up to its instant with the old
configuration. A decoder's result carries everything the consumer can observe: a UART symbol carries its data, framing
error, noise, parity error, and break, so a baud mismatch gives a framing error, never a clean frame.

### Answers on a clock
The external model that answers sees the clock line ahead, and publishes its word as `Bits` on that clock's ticks, bit
by bit at the shifting edges. Where the clock line is a `Hold`, it publishes one `Hold` at each shifting edge. Where the
clock line changes in a frame, it publishes the rest of its word anew. A model whose next word depends on the word it
received, as a flash's does on its command, decides at the last sampling edge, before the shifting edge that follows.
The controller reads the answer with the same decoder, and the clock line through an input as every reader does, since
its output keeps no earlier value.

### Pads and nets
```rust
pub enum Waveform { Digital(Digital), Analog(Analog) }
pub struct PadOutput { supply: MicroVolts, state: PadState }
pub enum PadState { Released(Pull), Driven(Waveform) }
pub struct PadInput { supply: MicroVolts, waveform: Waveform }
pub enum Pull { None, Up, Down }
```

- **The net** adds no time. It gives the waveform and the supply of the pad that drives. Where none drives, a pull
  decides, a pad's or the board's, which is a parameter of the net, with its supply.
- **A released net with no pull** keeps the level or voltage that it had at the release, an edge at that instant
  included, and its supply. Every reader sees the same, whenever it reads.
- **The pad reads the net**, not its own output, so that firmware sees the level the net has.
- **A pin with no net** has a pad that reads its own output.
- **An external model** has a pad per pin, so that its decoders and its logic see only digital signals.

For example, a button pulls its line to ground, and the MCU's pin is an input with a pull-up:

| Button | Button's pad output | MCU's pad output | Net |
|---|---|---|---|
| open | `Released(None)` | `Released(Up)` | high |
| pressed | `Driven`, low | `Released(Up)` | low |

### Conversions between digital and analog
A digital signal has no voltage. Only a conversion needs one: the supply comes with the net's input, and the thresholds
are parameters of the reading pad.

| Reader | Net carries `Digital` | Net carries `Analog` |
|---|---|---|
| a pad, for the digital signals behind it | the signal, where the supply is above the upper threshold | high above the upper threshold, low below the lower one, the last level in between |
| an ADC, a comparator | the supply for high, 0 V for low | the voltage |

- **A supply too weak for a pad**, such as a 1.8 V output at a 3.3 V input, never reads as high: between the thresholds,
  the pad keeps its last level, and below the lower one, it reads low. The pad compares once per change.
- **On an analog signal**, a pad computes the next crossing of a threshold, wakes there, and gives a `Hold`.
- **An ADC** computes the voltage just before an instant from either form, so a running clock on the net costs no
  change per edge.
- A comparator or an analog watchdog computes its crossing ahead and wakes once.
- A pad in analog mode gives low to the digital models whatever the net carries [RM0456 r7 §13.3.12 p.629].

An `Analog` holds two voltages, integers in microvolts, and two instants. It is linear between them and keeps the second
voltage after its end; a constant voltage is one between equal ones. A sine or a recorded signal is a sequence of them
from its source model, one wake-up per piece. A plant, such as a motor or an RC filter, is a model that reads its pin
and publishes an analog signal. Sample and hold, the resolution, and the conversion's length are the ADC's model.

### The GPIO model
One model holds all ports, since a signal can reach pins of several ports, and an input signal comes from the pin that
firmware selects. A route is the model's own mux, not a change of the wiring
([signals](../../architecture/signals.md#decisions)). The chip so has one connection per signal of a protocol model, and
the board one per pin, in place of one per pair of a pin and its alternate function, whose count the milestone review
estimates above `MAX_CONNECTIONS`.

### Only what changed
A model keeps its outputs together (`Outputs`), numbered, with a mark per output that an operation set. After the
operation, the bus visits only the connections of marked outputs, through const tables that lead from an output to them.
One changed output of 300 costs 535 host instructions, against 15 534 where the bus compares every output
([spike](spike-report.md)).

### Boards
The board is the unit that a bus runs: one state with the chip's models, the external models, and the nets; one
agenda; and one list of connections, the chip's own and the board's. So an external model wakes at its exact instant,
and its change reaches the chip in the same delivery as an internal one. The wiring is const data that the compiler
checks.

What stands in the way in `sim::memory`, for the board's feature to settle, after a spike of the merged lists:
- `Connect::FROM` and `Connect::TO` name a model by its target's base, which an external model doesn't have. With `TO`
  `None` a reaction gets a view with no slot, and its changes start no further wave.
- A changed input of a consumer with no target counts as the core's and ends the core's run (`commit_wave`).
- A model with no target that sets an output in its wake-up delivers nothing: its range of connections is empty
  (`wake_instant`).
- A model names one target. The GPIO model has the registers of every port.
- A target's connections are one constant range of one sorted list (`Leaf::FROM`). The GPIO model's come from the chip
  and from the board, so the two lists have to be merged and sorted at compile time.
- `Target`, `Model`, and `Connection` hold functions over the chip's own state. A board needs them over the board's
  state, without the chip's author writing them twice.

Host code drives a net between runs through a model of the board, by `Bus::drive`, and reads every net at any time.

## Guarantees
- A receiver gives the same results at the same instants for a frame published ahead and for the same levels
  published edge by edge.
- The order of the connections changes no result, as for [signals](../../architecture/signals.md#guarantees).
- A delivery allocates nothing: every value is `Copy` and of a fixed size.
- A chip with no net pays nothing for nets.

## Performance
The [spike](spike-report.md) measured the first two on toys and `./x bench`; the pads and `IDR` aren't measured.
- **A `Digital` for every signal.** It holds a `Clock`, 48 bytes alone, where a `Level` is one byte, and each input
  keeps three values. Alone it costs `sigbench` 4.8 %; with marks on the set outputs and levels read in place,
  `sigbench` is 2.4 % below the base.
- **A bit-banged edge** costs 867 host instructions through a net to two readers, about 273 per changed input, without
  pads, supplies, and pulls; with a `Level` it is 652. The target of about 85 per changed connected pin
  ([targets](../targets.md), pattern E) is out of reach of this delivery. Feature 4 measures it with pads, and the human
  then relaxes the target or asks for a faster path.
- **A read of GPIO's `IDR`.** The level at a read's instant changes with no change event while a signal runs. Either
  the read has a callback, far above the target of a flag poll (pattern A), or the pad wakes at each edge and stores
  the byte. The second costs at every edge of a running clock that nobody reads, and `FAILED_APPROACHES.md` ("Lone
  pins as consumers of their drive") records about 14 k host instructions per write for a mechanism like it in the
  previous implementation. The choice needs a measurement on a pin scan, on a frame, and on an endless clock that nobody
  reads.

## Limits
- One MCU per board. Two cores that run firmware can each change a pin at any instruction, so neither may run far
  ahead of the other, and the run loop drives one core. The nets stay the same when a later design adds this.
- One pad drives a net at a time. Open drain and pads that drive against each other come with the first protocol that
  needs them, I2C. Until then the net gives one fixed result, the same on every run.
- A net that changes twice at one instant shows its readers both changes, a pulse of no width.
- A voltage above what a pin tolerates reads as high. No damage is modeled.
- No circuit simulation: loading, resistor dividers, and rise times belong to an external model, or aren't modeled.
- No trace of a net's changes. It is a debugging feature that must cost nothing while off.

## Decisions
The human's are in the [milestone](README.md#decisions). The choices of this design:
- No frame as a value, and no bundle of lines. Why: with a frame type, a bit-banged line needs an adapter, as it did in
  the previous implementation; the sampling rule already makes lines that change together consistent.
- No conversion in the wiring: decoders are the consumer's, and pads convert. Why: an output and its input always have
  one type. This replaces `SignalDecoder<F, T>`.
- A net is a model. Why: fan-in is a model inside a chip too; there is no second mechanism.
- A released net keeps its level, not each reader its last read. Why: two readers would otherwise disagree, by when
  each read last.
- `Waveform` holds `Digital` or `Analog`, and a digital line carries `Digital` alone. Why: no model behind a pad has to
  handle a voltage, and a DAC wired to an interrupt line doesn't compile.
- Analog values are integer microvolts. Why: every host computes the same ADC code, where a float through libm may
  differ.
- `Analog` comes with their first user. Why: a mechanism enters when a feature needs it.

The design before this one, waveforms of open forms with static decoders, is `specs/planned/external-connections.md` at
`d38d1bf91`; its decisions are in `specs/planned/connections/concept.md` at `7363a2d4d`.
