# Spike: pads and nets

Status: report of the spike of feature 4 of the [milestone](README.md#features), throwaway code. The commits it names
are the patches of [spikes/pads.patch](spikes/pads.patch), each under its commit's hash; no branch holds them. They
apply to the code of feature 3, `35f460525`. `file:line` is at `bf78226d4`; `memory.rs`, `board.rs`, `view.rs`,
`signal.rs`, and `pad.rs` are `sim`'s, `pads.rs` is `sim-model-bench`'s. Read first: [the
concept](concept.md#pads-and-nets)

Pads and nets work as the concept draws them, and a chip or a board without pads pays next to nothing for them. A
bit-banged edge misses its target by far: 882 host instructions at best, against 175 plus 85 per pin. `IDR` reads at a
flag poll's target, 30, by plain bytes behind a guard, and an endless clock that nobody reads costs nothing.

## The numbers
Host instructions under callgrind (`spikes/pads-toys.sh`). "Bus" is an access on the bus alone, its loop's 127 included;
"guest" is a loop of guest code. "Both readers" are the external model's pad and the pin's own input.

| One write of `BSRR`'s kind | Bus: concept `cec976157` | A `ef061a8ce` | B `8d1b918f6` | D `f07eaa561` | E `5ef9c8745` | E2 `e2365d8ce` |
|---|---|---|---|---|---|---|
| no pin changes | 310 | 312 | 312 | 314 | 314 | 314 |
| 1 pin, no net | 394 | 394 | 394 | 394 | | |
| 1 pin, one reader, the external pad | 1 293 | 1 219 | 1 015 | 935 | 787 | |
| 1 pin, both readers | 1 520 | 1 446 | 1 148 | 1 081 | 922 | 780 |
| 16 pins, both readers | 15 050 | 13 866 | 9 149 | 9 022 | 7 267 | 5 520 |
| a byte and its clock, by the peripheral, both readers | 3 461 | 3 319 | 2 543 | 2 486 | 2 175 | 1 910 |

A net with no reader costs 856 for one pin and 5 716 for 16, at the first column. On the guest, a write that changes
nothing costs 416, a RAM store 19; one pin with both readers 1 183 at D and 882 at E2; 16 pins 9 123 and 5 622.
By writes, the peripheral's byte is 17 writes, so the peripheral is about 7 times cheaper (computed).

`./x bench`: no window rises over 0.11 % up to E2, and none over 0.85 % with G (`irqbench-systick-wfi`, cause not
examined). `sigbench-chain` falls by 0.36 % from D on.

| Bytes | | Bytes | |
|---|---|---|---|
| `Digital` | 64 | `Pad` | 272 |
| `PadOutput`, `PadInput` | 72 | `Net<2>` | 536 |
| `Input<PadInput>` | 224 | a pin on the chip, its output and its pad | 344 |

## 1. The cost of a bit-banged edge
**1 081 with the net as a model, 780 with a net that the bus resolves.** The split, at `bf78226d4`, where the `IDR` read
of G2 adds a few:

| Part | Net as a model | E2 |
|---|---|---|
| the toy's loop | 127 | 127 |
| the bus's route and access | 133 | 133 |
| the GPIO model's write and its pad's output | 112 | 112 |
| the delivery: the first wave's marks, the waves' loops | 362 | 203 |
| the net: its copy, its reaction, its resolution | about 125 | about 59 |
| the copies into the two reading pads | 126 | 74 |
| the reactions of the two pads, their marks included | about 109 | about 85 |
| Sum | 1 094 | 793 |

The write alone, with no pin changed, is above the 175 of the target. The toy without pads costs 964 on the spike's
delivery.

## 2. What makes it cheaper
| Change | Saves, 1 pin and 16 pins | Kind |
|---|---|---|
| A: a pad answers its edge in place, with no copy of the change (`pad.rs:450`) | 74, 1 184 | the pad's API |
| B: a reaction's view, slot, and marks are constants, compiled per consumer (`memory.rs:1044`) | 298, 4 717 | local to the bus |
| C `9cddedc39`: a level copied as its tag and level | 4, 64; the byte costs 150 more | local, dropped |
| D: the first wave's marks compiled per target (`memory.rs:2103`) | 67, 127 | local |
| E: the commit resolves the net from its pads' outputs, a connection per pad and reader (`memory.rs:882`) | 159, 1 755 | mechanism |
| E2: as E, one connection per pad to all readers (`memory.rs:909`) | 142, 1 747 | mechanism, board API |

- **Unchanged outputs** cost where a model sets them: 16 pins set to the values they have cost 3 745, about 215 each.
  The GPIO model compares its register's bits first (`pads.rs:203`). The comparison of supplies is one compare of 4
  bytes, so skipping it wasn't tried.
- **The floor of this delivery is about 316 per further pin** with two readers, and E2 is near it: 83 are the GPIO model
  and its pad, with no net; the rest resolves the net, compares and copies 72 bytes twice, and runs two reactions. Only
  a smaller value goes lower. The first spike saved 215 of 867 with a `Level`; with pads it isn't measured, and a line
  of levels can't carry a frame ahead. 85 per connected pin is out of reach.

## 3. How firmware reads `IDR`
**Plain bytes behind a guard, G `932d78292` with G2 `15175a579`.** The bus can't switch a range between plain and
callback at run time: the ranges are constants of the model's type (`view.rs:123`), and the translator reads them once
(`map.rs:150` of `sim-engine`). A guard needs no switch, 39 lines in `sim` and `sim-engine`: the routine that serves a
small range tests a word of the model's bytes before the load (`routine.rs:229`), and other than 0 is a miss, which runs
the callback. A change sets the guard; the first read after it, once every pin holds, stores the bytes and clears it.

Guest, per operation, its loop included; the same loop on RAM costs 22. The first four rows have the net as a model.
G2 keeps the port's levels up to the next edge ahead, in a') and c); without it, their frame costs 556 and 534.

| Program | a) callback asks 16 pads | a') callback keeps the levels, G2 | b) bytes by wake-ups | c) guarded bytes, G2 |
|---|---|---|---|---|
| a flag poll, or a scan with a read per pin, all pins hold | 645 | 287 | 24 | 30 |
| reads during a frame known ahead | 752 | 303 | 95 | 285 |
| reads of a running clock | 812 | 316 | 114 | 370 |
| an endless clock of 1 MHz that nobody reads, per µs | 0 | 0 | 4 426 | 0 |
| a write and a read in turn (key matrix), E2 | 1 523 | 1 281 | 1 032 | 1 430 |
| an edge that nobody reads, E2 | 880 | 913 | 1 010 | 919 |

Each is exact on hand-worked levels 1 ps before, at, and 1 ps after each edge (`tests/unit/pads.rs:357`). The tests read
c) through the bus and the guard, not through translated code. b) loses on a clock: 2 200 per edge.

## 4. Outputs of two value types
**One mark array over both, S `bf78226d4`** (`signal.rs:261`): `PinOutputs<N, M>` holds `N` signals and `M` pads. A
connection finds its line by the consumer's value type (`memory.rs:822`), so the model stays one `Producer`, and
`Producer::SET` and its key go. `./x bench` is equal to the one with sets, and an edge isn't dearer, 895 against 913.
Two named models would add a wave and an input per edge; that is reasoned, not measured. The chip's own connections cost
nothing while their lines don't change. A peripheral's byte with no net costs 1 178, two changed connections, so at most
434 for each, the making of the signals and the pads' work included.

## 5. A wake-up that stores into several targets
**`View::target(k, f)`** (`view.rs:277`, `e8cf8c240`), only in a wake-up, 73 lines; `./x bench` stays within 0.06 %.
Only b) needs it in a wake-up. c) needs the same reach in one reaction: a peripheral's signal reaches a pin of another
port that has no net. The spike doesn't have it, and its guard is wrong there, by reading, with no test; a connection
per port and signal avoids it.

## 6. The shape of the API
```rust
// A GPIO model: a pad per pin, one producer.
pads: [Pad; 32], outs: PinOutputs<2, 32>,        // Pad::new(VDD, (low, high))
outs.set_pad(pin, pads[pin].drive(signal));      // or .release(Pull::Up)
|m, view, change| { m.gpio.pads[P].on_net(change.at); m.gpio.moved(view, P, change.at) }   // Pin<P>'s reaction
pads[pin].sample(t); pads[pin].edge_from(t); pads[pin].signal();
// An external model: the same Pad; its reaction asks pad.edge().
// A board, net as a model: a name, a place, a model entry, and two connections per pad.
impl NetOf<Desk> for Sck { type Net = Net<2>; const NAME: &str = "sck"; const NET: .. = |b| &mut b.sck; }
Connection::of::<OnChip<Pins>, 5, PadOf<Sck, 0>>(), Connection::of::<LineOf<Sck>, 0, OnChip<Pin<5>>>(), ..
// A board, E2: the outputs and the inputs of its pads, and one connection per pad.
impl JointOf<Desk> for Sck { const NET: .. = |b| &mut b.sck; const PADS: .. = &[|b| .., |b| ..]; }
impl JointReaders<Desk> for Sck { type Readers = (OnChip<Pin<5>>, Hears); }
Connection::joint::<Sck, OnChip<Pins>, 5>(), Connection::joint::<Sck, Says, 0>(),
```
The net is one ready type for `N` pads either way. `JointReaders` takes two readers; more need a macro over tuples.

- **Needed**: the constructors of the types, `Pull`, and of `Pad` `drive`, `release`, `on_net`, `sample`, `edge_from`,
  `edge`, and `signal`.
- **Superfluous**: `Waveform` while it has one form, and a sample type for pad values.
- **Missing**: how a pad learns that it has no net. The spike delivers a sentinel, `PadInput::NO_NET` (`pad.rs:98`).

## Statements of the concept that are wrong
- "The pad wakes at each edge and stores the byte" is wrong at the edge: a read at `t` sees the level before `t`, and
  wake-ups run before it. The byte is stored 1 ps later, but at once for the core's own write (`pads.rs:230`).
- "Between the thresholds, the pad keeps its last level" and "compares once per change": a weak signal that moves reads
  high until its first low, which the pad computes at the change (`pad.rs:301`).
- "A net is a model" is a choice, not a need: E2 has no such model and costs 300 less per edge.
- A change of supply alone is a change for every reader: a pin that turns from released to driven low wakes them.
- The supply of a net that nothing drove yet is open; the spike takes 0 V.

## Open
- The human's: the target of an edge, the net as a model or resolved by the bus, and the guard in the model API.
- The 23 compile tests of `sim` that differ from their `.stderr` quote lines of `memory.rs` that the spike changed; each
  program still fails with its error. The other tests of `sim`, `sim-model-cortex-m`, and `sim-model-bench` pass.
- A guard is a word that firmware can read in the spike; a real port needs one outside its registers. A miss by the
  guard leaves `rdx` changed, against the routine's contract; whether a site of a load minds isn't checked.
- A halfword or byte read of `IDR`, a net of three pads, and E2 with levels in place of signals aren't measured.
