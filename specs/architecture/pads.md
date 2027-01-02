# Pads and nets

Crates: `sim`, `sim-model-bench`
Read first: [signals](signals.md)

A pin of a chip and a pin of another model meet at an external line, a net. More than one pin can drive or pull it, and
a pin reads a high only where the line is higher than its own threshold. A model with pins so holds a pad per pin, which
converts between the model's digital signals and what the net carries: a digital signal and its supply, or a voltage
that moves. The net is a model of the board, which joins what its pads do to one signal. The connections and the waves
of the [wiring](signals.md) deliver both ways.

```text
 pad's model ── drive, drive_voltage, release ──► PadOutput ──► net: the first driver, the first pull,
   ▲                                                            the board's pull, or what it had
   │ sample, edge, signal, voltage                                               │
   └─────── Pad: is the supply or the voltage above the threshold? ◄── PadInput ◄┘
```

## Concepts
- **Net** (`Net<N>`): an external line, a model with a name, which joins what its `N` pads do to one signal.
- **Waveform** (`Waveform`): what a net carries, a digital signal (`Digital`) or a voltage over time (`Analog`).
- **Voltage over time** (`Analog`): one voltage in whole µV, or a ramp, linear from one to another over a length and
  constant before and after. A ramp of no length is a step.
- **Pad** (`Pad`): the converter between a model's digital signals and a net, the same at both ends, with a supply and a
  threshold. What it does to the net is a `PadOutput`, and what the net gives it a `PadInput`.
- **Outputs of two kinds** (`PinOutputs`): the outputs of a model with pins ([signals](signals.md#concepts)).
- **Decoder**: a type that a model owns to read a protocol from digital signals. It knows nothing of who drives them.

## How it works
- **What a pad does** is one value, `Pad::drive` of a signal, `Pad::drive_voltage` of a voltage, or `Pad::release` with
  a `Pull`, each with the pad's supply. A model with pins holds a `Pad` per pin and sets the values in its outputs.
- **A net** takes the first of its pads that drives; else the first that pulls, else the board's pull (`Net::pulled`);
  else it keeps the level or the voltage it has from the instant on, and its supply. It gives its pads the waveform and
  the supply of the pad or the pull that decides, a pull-down's too. A net that nothing drove or pulled yet is low at
  0 V.
- **On a board** a type names a net (`NetOf`): its place in the state, its name, and its model for `Board::MODELS`.
  `PadOf<T, P>` consumes what a pad does, as pad `P` of the net `T`, and `LineOf<T>` produces what the net carries.
- **What a pad reads.** A high is high where its supply is higher than the pad's threshold, else low. Each question
  compares the supplies in place, and the pad keeps no result. `Pad::sample` gives the level just before an instant,
  `Pad::holds` tells whether every later sample sees that level while the input doesn't change, and `Pad::signal` gives
  the signal for the models behind the pad. `Pad::edge` is the edge that the last change itself made, as `Change::edge`:
  a change of supply alone makes one only where it crosses the threshold.
- **A voltage as a level.** A pad reads a voltage as high where it's higher than the threshold, whatever its supply. A
  ramp crosses one threshold at most once, so the pad makes a `Digital` of one edge of it, known ahead: at the first ps
  at which the voltage, rounded to a whole µV toward the ramp's start, is on the other side. The models behind the pad
  take that edge as any other, and no pad needs a wake-up. A crossing past the last instant is a level and no edge. For
  example, a ramp from 0 V to 3.3 V in 1 ms is high for a threshold of 1.65 V from 0.5 ms and 304 ps on.
- **The voltage of a line.** `Pad::voltage` gives what an ADC reads at an instant, the voltage 1 ps before it: a digital
  signal's supply where it's high, and 0 V where it's low. `Pad::sample` is high exactly where that voltage is higher
  than the threshold. The models `Source` and `Adc` of `sim-model-bench` (module `voltage`) drive a net through a list
  of points, a ramp and a wake-up each, and read it as a code of 12 bits.
- **A pad with no net** reads its own output, which its model gives it by `Pad::reads_own`: after each output that it
  sets, and once when it makes its state, so that a pin reads the pull it has at reset. An input carries a private mark
  of where it comes from, the pad's start, its own output, or a net, so that a net's input never equals another. The
  delivery of `Bus::new` so always replaces it, and `Pad::reads_own` does nothing from there on.
- **No edge at reset.** `Pad::edge` gives none while the signal before the change's instant is the pad's start, so a
  line that idles high makes no rise.
- **The registers of a port** can each be a read callback, as in the GPIO model of `sim-model-bench` (module `gpio`),
  whose targets hold no bytes. The configuration and the output data read from the model's fields. For the input
  register the model keeps a word of levels per port and a mask of the pins whose level it may not have. A pin's change
  sets its bit in the mask, and a read samples the pins in the mask alone and takes out those that hold their level. A
  clock that nobody reads so costs nothing.

### Decoders
A protocol's decoder, such as `Reader` of `sim-model-bench` (module `link`), reads the lines of a clocked protocol. Its
model tells it of every change of a line at `t`. It first takes the sampling edges up to `t`, by the signals before the
change, then the edge that the change itself makes; each takes the data line's level just before it. It keeps a copy of
the clock alone, since an input or a pad still answers for the instants up to its last change. So the order in which a
model takes two lines' changes at one instant changes no word.

```text
 change of a line at t ──► edges up to t ──► the change's own edge ──► the word, or its last edge
                                 ▲                     ▲                            │
                                 └── the data line, ───┘                            ▼
                                     just before each                        the model's slot
```

- **One wake-up per word.** The decoder finds the word's last fall by the number of the rise before it
  (`Digital::rises`), where a clock tells it ahead, and the model puts that instant into its slot. On a clock of
  irregular rises, or one so fast that a rise and a fall may share an instant, it walks the edges. A clock that firmware
  toggles tells none, and each of its edges is a change. A frame of a peripheral and the same levels written pin by pin
  so give equal words at equal instants.
- **An answer** goes out ahead on the clock's rises (`Digital::rises`), to the word's end or the clock's last rise. On a
  clock that firmware toggles the model sets one level at each rise, and on one of irregular rises it wakes at each.
- **A frame** starts at the rise of select, and an edge counts where select is high just before it. While select is low,
  the external model has no wake-up and walks no edges, so a clock that runs on costs it nothing.

A decoder of a line with no clock, such as `Receiver` of `sim-model-bench` (module `board::uart`), takes its samples by
time alone after a fall ([the bench UARTs](bench-board.md#the-uarts-in-sim)).

## Guarantees
- An external model gives the same results at the same instants for a frame that a peripheral sets ahead and for the
  same levels that firmware writes pin by pin.
- A pad past its net's count doesn't compile.
- A pad reads the same whichever of a wave's reactions runs first.

## Performance
- On a guest's store into the GPIO model of `sim-model-bench`, with a net and two reading pads per pin, three waves, in
  host instructions: 1 172 for a store that changes one pin, and 9 582 for one that changes 16. A load of the input
  register and a test of a bit of it cost 197 while all pins hold.
- A byte exchanged with the external model of `sim-model-bench`'s module `link`, by accesses on the bus, both ends
  included, in host instructions: 16 760 by the peripheral, a write and a read of `DATA`; and 33 601 by 16
  writes of GPIO's registers and 8 reads of the input register.

## Limits
- A net that changes twice at one instant shows its readers both changes, a pulse of no width.
- A voltage higher than a pin tolerates reads as high, and nothing reports it.
- The GPIO model of `sim-model-bench` has no analog mode: a pin that an ADC reads gives its level too.
- Where two pads drive one net, the first of them decides, and nothing reports it: voltages don't mix, and a pad puts no
  load on its net.
- No voltage is below 0 V, and a curve, such as a sine, is a list of ramps, a wake-up of its source for each.
- A model that acts at a change of its pad, and not at an edge that lies ahead, takes levels only, no ramp: the select
  line of the bench protocol, and the keyboard's play.
- `Receiver` takes only lines whose edges lie on a bench cycle, since it rounds a change up to one. An edge of a ramp
  between two cycles can give another byte than the same edge by a level.

## Decisions
- Released lines, pulls, and voltages exist only at pads and nets. Why: no model behind a pad has to handle them, and a
  voltage wired to an interrupt line doesn't compile.
- No frame as a value, and no type that bundles lines. Why: with one, a bit-banged line needs an adapter; each line is a
  signal of its own, and a sample sees every line just before its instant, so lines that change together agree.
- Decoders are the consumer's and pads convert; a connection converts nothing. Why: an output and its input always have
  one type.
- A protocol's model connects to the GPIO model alone, which leads its signals to pins by its own mux and has the
  chip's connections to nets; an ADC reads its net by a pad of its own. Why: so the chip does it, and a signal has one
  connection, not one per pin that it can reach.
- A net is a model, not a step of the bus's delivery. Why: it's the one mechanism for fan-in, in a chip and outside;
  resolving nets in the delivery saves about 300 host instructions per edge.
- A released net keeps its level, not each reader the level that it read last. Why: two readers would otherwise
  disagree, by when each read.
- A voltage is a whole number of µV. Why: every host computes the same code of an ADC, where a float may differ.
- Where two pads drive one net, the first decides. Why: open drain and pads that drive against each other come with the
  first protocol that needs them, I2C.
- A pad is the same type at both ends of a net, and its supply travels with its signal. Why: whether a high counts
  depends on the reader's threshold, which only the reading pad knows.
- A pad compares the supplies in each question. Why: all inputs of a wave change before the first reaction, so a result
  kept by a reaction is stale for one that samples another pad, by the order of the connections.
- A pad has one threshold, not an upper and a lower one with the last level kept in between. Why: that level depends on
  the past, and one kept by a reaction would depend on the order of the connections, as a comparison's result does. The
  second threshold of a real pin filters noise, and a line here has none unless its source makes it. A voltage that
  swings in between a real pin's two thresholds so makes edges that the chip wouldn't see.
- A ramp holds its length, not its end. Why: a ramp that ends past the last instant keeps its slope.
- `Pad::voltage` at `t` is the voltage 1 ps before `t`. Why: it then agrees with `Pad::sample` at every instant.
- The mark of a pad's own input is private. Why: a pad finds out that it has a net from the delivery of `Bus::new`, and
  the chip's author writes nothing for either case but the calls of `Pad::reads_own`.
- An input register reads by a callback, not by bytes that wake-ups store. Why: a clock on a pin then costs nothing per
  edge, and one port's change stores into no other target's bytes. Bytes behind a guard would make a poll cheaper, for a
  second mechanism ([the spikes](#evidence)).
- The port's other registers read by a callback too. Why: a target with both bytes and a read callback turns
  `Bus::READS_CHANGE` on, and every load of the machine then tests for changed code, up to 5.9 % of a window.

## Evidence
The measurements behind these decisions, and the variants that lost, are at commit `6fec02ba8`, in
`specs/planned/external-connections/`: `pads-report.md` for nets, pads, and `IDR`; `analog.md` for voltages; `link.md`
for the decoder; and `spikes/` for the scripts.
