# Pads and nets

Crates: `sim`, `sim-model-bench`
Read first: [signals](signals.md)

A pin of a chip and a pin of another model meet at an external line, a net. More than one pin can drive or pull it, and
a pin reads a high only where the line's supply is higher than its own threshold. A model with pins so holds a pad per
pin, which converts between the model's digital signals and what the net carries. The net is a model of the board, which
joins what its pads do to one signal. The connections and the waves of the [wiring](signals.md) deliver both ways.

```text
 pad's model ── drive, release ──► PadOutput ──► net: the first driver, the first pull,
   ▲                                             the board's pull, or its own level
   │ sample, edge, signal                                         │
   └───── Pad: is the supply above the threshold? ◄── PadInput ◄──┘
```

## Concepts
- **Net** (`Net<N>`): an external line, a model with a name, which joins what its `N` pads do to one signal.
- **Pad** (`Pad`): the converter between a model's digital signals and a net, the same at both ends, with a supply and a
  threshold. What it does to the net is a `PadOutput`, and what the net gives it a `PadInput`.
- **Outputs of two kinds** (`PinOutputs`): the outputs of a model with pins ([signals](signals.md#concepts)).
- **Decoder**: a type that a model owns to read a protocol from digital signals. It knows nothing of who drives them.

## How it works
- **What a pad does** is one value, `Pad::drive` of a signal or `Pad::release` with a `Pull`, each with the pad's
  supply. A model with pins holds a `Pad` per pin and sets the values in its outputs.
- **A net** takes the first of its pads that drives; else the first that pulls, else the board's pull (`Net::pulled`);
  else it keeps the level it has from the instant on, and its supply. It gives its pads the signal and the supply of
  the pad or the pull that decides, a pull-down's too. A net that nothing drove or pulled yet is low at 0 V.
- **On a board** a type names a net (`NetOf`): its place in the state, its name, and its model for `Board::MODELS`.
  `PadOf<T, P>` consumes what a pad does, as pad `P` of the net `T`, and `LineOf<T>` produces what the net carries.
- **What a pad reads.** A high is high where its supply is higher than the pad's threshold, else low. Each question
  compares the supplies in place, and the pad keeps no result. `Pad::sample` gives the level just before an instant,
  `Pad::holds` tells whether every later sample sees that level while the input doesn't change, and `Pad::signal` gives
  the signal for the models behind the pad. `Pad::edge` is the edge that the last change itself made, as `Change::edge`:
  a change of supply alone makes one only where it crosses the threshold.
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
- A pad past its net's count doesn't compile.
- A pad reads the same whichever of a wave's reactions runs first.

## Performance
- On a guest's store into the GPIO model of `sim-model-bench`, with a net and two reading pads per pin, three waves, in
  host instructions: 1 085 for a store that changes one pin, and 8 995 for one that changes 16. A load of the input
  register and a test of a bit of it cost 281 while all pins hold.
- A byte exchanged with the external model of `sim-model-bench`'s module `link`, by accesses on the bus, both ends
  included, in host instructions: 16 952 by the peripheral, a write and a read of `DATA`, of which the steps along
  the clock's edges are 6 696; and 32 260 by 16 writes of GPIO's registers and 8 reads of the input register.

## Limits
- A net carries a digital signal and a supply, no analog value.
- Where two pads drive one net, the first of them decides, and nothing reports it.

## Decisions
- A pad is the same type at both ends of a net, and its supply travels with its signal. Why: whether a high counts
  depends on the reader's threshold, which only the reading pad knows.
- A pad compares the supplies in each question. Why: all inputs of a wave change before the first reaction, so a result
  kept by a reaction is stale for one that samples another pad, by the order of the connections.
- The mark of a pad's own input is private. Why: a pad finds out that it has a net from the delivery of `Bus::new`, and
  the chip's author writes nothing for either case but the calls of `Pad::reads_own`.
- An input register reads by a callback, not by bytes that wake-ups store. Why: a clock on a pin then costs nothing per
  edge, and one port's change stores into no other target's bytes.
- The port's other registers read by a callback too. Why: a target with both bytes and a read callback turns
  `Bus::READS_CHANGE` on, and every load of the machine then tests for changed code, up to 5.9 % of a window.
