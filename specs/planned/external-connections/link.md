# Feature 5: the bench protocol

Status: the human agreed the design and the [changes](#changes-after-the-design-review) after its review (2026-12-31);
done, its diff review's findings fixed

Milestone: [external-connections](README.md). Read first: [pads and nets](../../architecture/pads.md)

Oracle tests: `d876c1fcd` `crates/sim-model-bench/tests/` `bench/firmware/sigbench/`

## Goal
The proof that bit banging a protocol works against the same external model as a hardware peripheral. Done when:
- a peripheral and writes of GPIO's registers each exchange words with one external model, which hears equal words at
  equal instants, and whose answer reaches both; and firmware on the core does both, with equal words;
- the same holds where a frame is cut 1 ps before, at, and 1 ps after each edge of its clock;
- a frame that the peripheral sends costs the external model one wake-up per word;
- no benchmark's window rises over 2 %, and `./x gate` passes.

Out: any real protocol, a configurable word length or clock mode, interrupts, and a benchmark.

## The protocol
Four lines, called the link. Select is a GPIO in both cases, as chip selects often are; the external model tells a
frame by it alone.

| Line | Driven by | Rule |
|---|---|---|
| select | the chip | high for a frame of any number of words |
| clock | the chip | idles low; a word is 8 periods |
| data | the chip | bit `i`, the lowest first, starts at rise `i`; each side samples just before fall `i` |
| answer | the external model | bit 0 from select's rise on, then the same as data; released while select is low, with a pull-down of the board's |

```text
 select  ___/------------------------ ..
 clock   ______/--\__/--\__/--\__/--\ ..
 data    ______X  0  X  1  X  2  X  3 ..
                  ^     ^     ^     ^   sampled just before each fall
```

The external model answers the first word of a frame with 0xA5, and each further one with the complement of the word it
received before. So an answer depends on what the model heard, as a flash's does on its command.

An edge counts where select is high just before it, so no order of changes at one instant matters.

## Interface
No public API changes: `sim` has all it takes. The module `link` of `sim-model-bench` is for the project's tests:

```rust
/// The decoder: the words of a data line on the falls of a clock. Each end owns one and tells it of every change.
pub struct Reader { .. }                                       // its copy of the clock, and the bits of the word so far
impl Reader {
    pub const fn new() -> Self;                                // a clock that is low, no bit taken
    /// A word starts after `t`: no fall at or before `t` counts, nor one that a change at `t` makes.
    pub fn restart(&mut self, t: Instant);
    pub const fn taken(&self) -> u8;                           // the bits of the word so far
    /// Takes the falls up to `t`, each with the level that `data` gives just before it; the word that one completes.
    pub fn advance(&mut self, t: Instant, data: impl Fn(Instant) -> Level) -> Option<u8>;
    /// The same up to a change of the clock to `clock` at `t`, then the fall that the change itself makes.
    pub fn on_clock(&mut self, clock: Digital, t: Instant, data: impl Fn(Instant) -> Level) -> Option<u8>;
    pub fn completes(&self) -> Option<Instant>;                // the word's last fall, where the clock tells it
}

/// The peripheral. `DATA`: a write sends a byte at 1 MHz, the first rise half a bit later, and does nothing while busy;
/// a read gives the last byte received. `STATUS`: 1 while busy. `STOP`: a write takes the clock low, holds the data
/// line at its level, and ends the word: `DATA` keeps the byte from before it.
pub struct Sender { .. }

/// The external model: three pads that read, one that answers, and the last 8 words, each with its last fall's instant.
pub struct Responder { .. }
```

`data` is `|t| input.sample(t)` or `|t| pad.sample(t)`, so the decoder is one for a chip's signals and for pads.

## How it works
- **At a change of any line at `t`** where select is low just before `t`, the external model calls `restart(t)`. Then,
  as in every case, it takes the falls up to `t`, and the one that the clock's change makes. Select's fall drops no
  bits, since the clock may still fall at that instant. An input or a pad still answers for the instants before its
  last change, so nothing but the clock needs a copy.
- **One wake-up per word.** `completes` finds the rise before the word's last fall by its number on the clock's rises
  (`Digital::rises`). It walks the edges only on a clock of irregular rises or of periods of about 2 ps or less. A clock
  that firmware toggles tells no end, and each of its falls is a change.
- **The answer** goes out ahead where the clock is: `Digital::bits` on the clock's rises (`Digital::rises`), to the
  word's end, or to the clock's last rise where that comes first. On a held clock the model sets one level at each
  rise. On a clock of irregular rises it wakes at each. It sets the answer anew at each change of the clock, at
  select's rise, and at a word's end. With `n` bits sampled, and the clock high from there on, the level is bit `n`,
  and the later rises give bit `n + 1` onward. With the clock low, the level stays, and the next rise gives bit `n`.
- **While select is low** the external model has no wake-up and walks no edges, so a clock that runs on costs nothing.
- **A cut** is either select's fall, after which the peripheral clocks on unheard, or `STOP`. If the clock is high,
  `STOP` makes a fall, which counts, as it does by a pin.

## Mechanisms
None in `sim`. `Reader` is the first decoder; nothing is replaced or deleted.

## Tests
Every expected word and instant is worked out by hand.
- Two words in one frame, by the peripheral and by GPIO writes at the same instants: equal words, instants, and
  answers, on the nets and at the chip. Each test runs with the board's connections and its nets in `MODELS` in either
  order: the nets' order is the one that turns the external model's reactions around.
- Each of the 16 edges of a word, cut 1 ps before, at, and 1 ps after it, by select and by `STOP`, both ways; then a
  whole frame, which has to arrive unharmed. A `STOP` at a rise is two GPIO writes at that instant, the rise and the
  fall.
- Select rises 1 ps before, at, and 1 ps after each edge of a running clock, set ahead and toggled.
- In all of these, the answer net's level around every edge is equal both ways, not only the bytes.
- Firmware on the core exchanges two words by the peripheral, which it polls, and by toggling pins; it reads both
  answers.
- `Reader` against a list of every edge, by brute force: held, periodic, endless, and irregular clocks, and changes of
  the clock at random instants.
- A clock that ends within a word: the answer stops at its last rise. A clock given as the bits of a word. An endless
  clock with select low: no wake-up.
- The count of the external model's wake-ups: one per word. An exchange allocates nothing.
- The author measures a byte both ways once, in host instructions, and reports it. No existing test changes but for
  the `mod` line of `tests/unit/main.rs`. The new board uses the chip parts of `gpio/desk.rs` where they fit, and
  copies none.

## Risks
- **Each bit is sampled at its own fall**, so `advance` walks the edges of a word: 39 % of a peripheral's byte of 16 955
  host instructions (`spikes/link-toys.sh`). The human accepted the speed at 16 662, before the diff review's fixes.
- **The answer's first bit at a rise** fits the clock's rises, which `Digital::rises` gives. A protocol that shifts at
  falls, as SPI's mode 0, needs the falls the same way, so its feature adds that to `Digital`.

## Changes after the design review
Agreed by the human, 2026-12-31, and part of the text above. The reviewer built the exchange as a toy on `sim`'s bus,
nets, and pads. With these changes, 144 cuts and late selects give the same set ahead and toggled, in both orders of
the reactions.
1. **The answer shows bit 0 from select's rise on.** Why: where the clock is high at that instant, the next fall samples
   a bit that no rise put out.
2. **The board pulls the answer line down.** Why: a released line keeps its level, and a cut at a rise leaves another
   level by the peripheral than by GPIO writes.
3. **`restart` excludes the fall of a change at its instant, and `taken` is new.** Why: else a write that raises select
   and lowers the clock counts a bit in one order of the reactions, and not in the other.
4. **`STOP` holds the data line**, and `DATA` keeps the byte from before the word.
5. **More tests**: the nets' order, select's rise at each edge, and the answer line's level.
