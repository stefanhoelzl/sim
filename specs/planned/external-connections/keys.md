# Feature 7: the keyboard and K5's pin matrix

Status: the human agreed the design and the [changes](#changes-after-the-design-review) after its review (2027-01-01);
done, its diff review's findings fixed

Milestone: [external-connections](README.md). Read first: [pads and nets](../../architecture/pads.md),
[the bench board](../../architecture/bench-board.md)

Oracle tests: `28fbf2849` `crates/sim-model-bench/` `bench/firmware/sigbench/` `tools/bench/`

## Goal
An external model acts by itself, at instants from a list: a keyboard that somebody types on, which firmware scans by
GPIO. K5 `chain` gets its key matrix back, cut in `b77eaee7c`, now on real pins, and the mix takes in K3 and the new K5.
Done when:
- sim, QEMU with `-icount`, and Renode print K5's line of before the cut, `0x323cc25f`, and equal lines of the mix;
- one wake-up of the keyboard per instant at which the list changes keys, and none between;
- no window of a benchmark with an unchanged ELF rises over 2 %, and `./x gate` passes.

Out: interrupts on a pin's edge, and a player of any recorded line ([Decisions](#decisions)).

## The keyboard
Four rows by six columns, a key at each crossing. Firmware takes one row high at a time. A key that is down passes the
row's high on to its column; the board pulls each column down, so that it reads low otherwise.

```text
 PA4..PA7  ──row 0..3──►  keyboard: the keys that are down  ──column 0..5──►  PA8..PA13
 PA14      ──play──────►  the list starts at the rise
```

A list gives the keys' changes as times from the start. A rise of the play line starts it with every key up, and a low
lets go of every key. Why a line: the list then starts when firmware is ready, on every simulator, and a call doesn't
depend on the instant it starts at. Play holds a level between its changes, as a GPIO does: an edge that its signal
has ahead starts nothing.

## Interface
Nothing new in `sim`. In `sim-model-bench`, for the project's tests, module `keyboard`:

```rust
/// A key that goes down or up, `after` the start of the list.
pub struct KeyChange { pub after: SimDuration, pub row: u8, pub column: u8, pub down: bool }

/// The external model: 5 pads that read, and 6 that drive a high or release.
pub struct Keyboard { .. }
impl Keyboard {
    /// Every key up, and `keys` in the order of their times.
    pub const fn new(supply: MicroVolts, threshold: MicroVolts, keys: &'static [KeyChange]) -> Self;
    pub const fn outputs(&mut self) -> &mut Outputs<PadOutput, 6>;
    pub const fn row(&mut self, row: usize) -> &mut Input<PadInput>;
    pub const fn play(&mut self) -> &mut Input<PadInput>;
    pub fn on_row(&mut self, view: &mut View<'_>, at: Instant);    // the reactions, and the wake-up
    pub fn on_play(&mut self, view: &mut View<'_>, at: Instant);
    pub fn wake(&mut self, view: &mut View<'_>, at: Instant);
}
```

## How it works
- **A column** is a high where a row with a key down on it is high, else released. The keyboard works it out from the
  rows, the play line, and the list, each as it is from the instant on. So the order of two changes at one instant
  changes nothing.
- **It wakes** at the list's next entry. A row whose signal is known ahead, such as a clock, also wakes it at each edge
  while a key on it is down.
- **The bench machine** gets the keyboard and 11 nets: the rows, the columns, and play.
- **The C model** has no events for it. Its port gets `SETCLR` and `IDR` beside `MODE`; the other registers stay a bus
  error. `IDR` gives the rows and play as `SETCLR` left them, the columns from them, from the time since play's rise,
  and from the list, and 0 elsewhere. A write of `SETCLR` counts at once, also for a read at its instant, since on
  Renode two accesses can share one. An entry of the list counts for a later read alone, as a sample in sim sees the
  level just before. The model doesn't ask whether `MODE` makes the pins outputs, as it doesn't for the UARTs.
- **K5** scans as before the cut, a row per millisecond at `TIM3`'s update, by one write of `SETCLR` and one read of
  `IDR`. The list's entry for scan n lies half a millisecond before it, so no simulator's timing decides what is read.
  K5's gate build makes 2 calls in place of 4, since each is twice as long.
- **The list** is in the kernel, in the C model, and in the Rust model. The traces fail where the two
  models' differ, and K5's self-check where its own differs in a key it reads, so no build file has to share it.
- **`MODE`** is now two kernels', so each sets its own pins' bits and keeps the others.
- **The mix** runs all six kernels in the study's shares before the cut. Calls per sequence: K1 127, K2 124, K3 7, K4 6,
  K5 12, K6 19. That is 8 761 events, each share within 0.4 points.

## Mechanisms
None in `sim`; nothing is replaced.

## Tests
- K5's line of before the cut, which QEMU and Renode gave then. The lines of K1 to K4 and K6 stay.
- The keyboard on a board of its own: a key down and up, two keys on one column, two rows high at once, a bouncing key,
  play falling within the list and rising again, and a row that carries a clock. Row, play, and list changes meet at one
  instant, 1 ps before, and 1 ps after. Each runs with the connections in both orders.
- Against a brute force that works out every column at every instant where something changes, on random lists and rows.
- The seeded traces get a scenario `keys`, the last one, that reads every row, so a difference of the two lists shows.
  It sets `MODE` first, and never reads `IDR` at the instant of a `SETCLR`, which no core can and where the models
  differ.
- The count of wake-ups. A warmed run allocates nothing.

Existing tests that change, agreed by the human:
- K5's and the mix's lines in `expected.txt`, K5's events (8 wraps of `TIM3` more per call), and their stored cycles;
- K3's stored cycles, by 3 cycles before its window, since its `init` now keeps the other pins' bits of `MODE`;
- the C model's test of the port: `SETCLR` and `IDR` answer, and other offsets stay a bus error;
- the count of traces, 64 to 72;
- the tools' check of the mix's lines takes in `serial` again, as before feature 6.

## Risks
- **The speed of the other benchmarks.** The reviewer's prototype, with 21 models for 9 and 66 connections for 33,
  raises K3's window by 0.07 %, and every other by 0.03 % at most.
- **K3, K5, and the mix are new programs**, and `./x bench` compares two trees only where all their programs are equal
  (`tools/bench/bench.py:201`). So the gate says "not comparable" against `main` from here to the milestone's end. The
  author therefore measures the 2 % before the firmware changes, with the keyboard and its nets on the machine and the
  old K5; a later feature compares with this one's commit.

## Decisions
The human's, 2027-01-01:
- The keyboard is the model that replays a list; there is no general player of recorded lines. Why: nothing in the
  milestone would use it.
- The study's `pin-edge`, a pin's edge with an interrupt, waits for the interrupts' benchmarks. K5 captures a timer's
  edges by polling, as before the cut.

## Changes after the design review
Agreed by the human, 2027-01-01, and part of the text above.
The reviewer's prototype prints `0x323cc25f` on sim, and on a host against a C
model with the note's rules, at 16 timings, some with accesses that share an instant as on Renode.
1. **The C model's `IDR` is written down bit by bit**, with what counts at one instant.
2. **Play holds a level between its changes.** Why: as for select of the bench protocol, and nothing needs more.
3. **Two more existing tests change**: K3's stored cycles, and the C model's test of the port.
4. **The list is written three times**, not shared by a header. Why: sharing it changes five build files of the tools.
5. **K5 makes 2 calls in the gate's build**, not 4.
