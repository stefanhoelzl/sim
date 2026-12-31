# Feature 4: pads and nets

Status: the human agreed the choices of the spike, the public API, and the
[changes](#changes-after-the-design-review) after the design review (2026-12-31); done, its diff
review's findings fixed

Milestone: [external-connections](README.md). Evidence: the [spike](pads-report.md), whose variants A, B, D, and S this
builds, with a net that is a model and `IDR` read by a callback.

Oracle tests: `35f460525` `crates/sim-model-bench/tests/benchmarks/` `crates/sim-model-bench/tests/data/sig-traces.txt`
`bench/firmware/sigbench/`

## Goal
A pin of the chip and a pin of an external model meet at a net, by the same pad at both ends. Done when:
- firmware that toggles pins and a peripheral that sends a frame give an external model the same edges;
- a pin can release its net, with a pull-up, a pull-down, or none, and firmware reads the level the net has;
- an output too weak for its reader never reads as a high;
- one write that changes one pin costs at most 1 200 host instructions on the guest, and one that changes 16 at most
  9 200, with a net and two readers per pin; a read of `IDR` while all pins hold at most 300;
- no benchmark's window rises over 2 %, and `./x gate` passes.

Out: `Waveform` and `Analog`, which come with feature 8; pads that drive against each other; a wake-up that stores into
several targets' bytes, which nothing needs once `IDR` has a callback.

## Public API
```rust
// sim::signal
/// A voltage in microvolts.
pub struct MicroVolts(..);
impl MicroVolts { pub const ZERO: Self; pub const fn from_mv(mv: u16) -> Self; }

/// What pulls a net that no pad drives.
pub enum Pull { None, Up, Down }

/// What a pad does to its net: it drives a signal or releases it; and its supply. Private fields; a `Pad` makes it.
pub struct PadOutput { .. }
/// What a net gives each of its pads: a signal, and the supply behind it. Private fields; a `Net` makes it.
pub struct PadInput { .. }

/// The converter between a model's digital signals and a net, the same at both ends.
pub struct Pad { .. }
impl Pad {
    /// A pad on `supply`. A net's high reads as high where its supply is above `threshold`, else as low.
    pub const fn new(supply: MicroVolts, threshold: MicroVolts) -> Self;
    pub const fn drive(&self, signal: Digital) -> PadOutput;
    pub const fn release(&self, pull: Pull) -> PadOutput;

    pub const fn input(&mut self) -> &mut Input<PadInput>;     // for `Consumer::INPUT`
    /// Gives a pad without a net its own output, set at `at`; whether its input changed. Does nothing on a net. A chip
    /// calls it once per pad when it makes its state, too, so that a pin with no net reads its reset pull.
    pub fn reads_own(&mut self, output: &PadOutput, at: Instant) -> bool;

    pub fn sample(&self, t: Instant) -> Level;                 // the level just before `t`
    pub fn holds(&self, t: Instant) -> bool;                   // `sample` gives this level from `t` to the next change
    /// The edge that the last change itself made, against the level just before that change, as `Change::edge`. `None`
    /// while the signal before the change's instant is the start value: a line that idles high makes no edge at reset.
    pub fn edge(&self) -> Option<Level>;
    pub fn signal(&self) -> Digital;                           // for the models and decoders behind the pad
}

/// One external line with `N` pads, a model.
pub struct Net<const N: usize> { .. }
impl<const N: usize> Net<N> {
    pub const fn new() -> Self;
    pub const fn pulled(pull: Pull, supply: MicroVolts) -> Self;   // with a pull of the board's
    pub const fn signal(&self) -> Digital;                     // what it carries, for host code
    pub const fn supply(&self) -> MicroVolts;                  // 0 V where nothing drove or pulled it yet
}
impl<const N: usize> Default for Net<N> { .. }                 // `Net::new()`

/// The outputs of a model with both kinds: `N` signals into the chip and `M` pads to nets, each numbered from 0.
pub struct PinOutputs<const N: usize, const M: usize, const W: usize = 1> { .. }
impl<const N: usize, const M: usize, const W: usize> PinOutputs<N, M, W> {
    pub const fn new(signals: [Digital; N], pads: [PadOutput; M]) -> Self;   // `N + M` over `64 * W` doesn't compile
    pub const fn set_signal(&mut self, line: usize, value: Digital);
    pub const fn set_pad(&mut self, pad: usize, value: PadOutput);
    pub const fn signals(&self) -> &[Digital];
    pub const fn pads(&self) -> &[PadOutput];
}

/// Outputs that have lines of the type `T`; sealed. `OutputSet` loses `Value` and `LINES` to it.
pub trait Carries<T: Value>: OutputSet { const LINES: usize; }

// `Value` loses `Sample`, and `sample` is in `impl Input<Digital>`.

// sim::memory
/// A net of a board, named by a type of the board's author.
pub trait NetOf<B: Chip>: 'static {
    type Net;                                                  // a `Net<N>`, by a sealed bound
    const NAME: &'static str;
    const NET: fn(&mut B::State) -> &mut Self::Net;
    const MODEL: Model<B::State> = ..;                         // its entry in `Board::MODELS`
}
/// The consumer: pad `P` of the net `T`; one past the net's pads doesn't compile.
pub struct PadOf<T, const P: usize>(..);
pub struct LineOf<T>(..);                                      // the producer: what `T` gives its pads, line 0

// `Connection::of` takes `P: Producer<C, Outputs: Carries<K::Value>>`: the consumer's type picks the kind of line.
```

A board's author so connects pin 5 and a flash's clock pad:
```rust
impl NetOf<Desk> for Sck { type Net = Net<2>; const NAME: &str = "sck"; const NET: .. = |b| &mut b.sck; }

const MODELS: .. = &[Model::named("flash", ..), <Sck as NetOf<Self>>::MODEL];
const CONNECTIONS: .. = &[
    Connection::of::<OnChip<Pins>, 5, PadOf<Sck, 0>>(),   Connection::of::<LineOf<Sck>, 0, OnChip<Pin<5>>>(),
    Connection::of::<FlashPads, 0, PadOf<Sck, 1>>(),      Connection::of::<LineOf<Sck>, 0, FlashSck>(),
];
```

## How it works
- **The net** takes the first pad that drives; else the first that pulls, else the board's pull; else it keeps the level
  and the supply it had ([concept](concept.md#pads-and-nets)).
- **A pad compares supplies** in each question, and keeps no result. Why: all inputs of a wave change before the first
  reaction, so a kept result would be stale for a reaction that samples another pad, by the order of the connections.
- **A pad without a net** has an input with a private mark, the start value's or that of `reads_own`, so it never equals
  a net's. The delivery of `Bus::new` so always replaces it on a net, and the chip's author writes nothing for either
  case but the calls of `reads_own`.
- **A pull-down** gives the net the puller's supply.
- **A decoder** that needs the signal before a change keeps its own copy of `signal()`.
- **`IDR` is a register with a read callback**, as any other. The GPIO model keeps a word of levels per port and a mask
  of the pins whose level it may not have. A change of a pin sets its bit in the mask and computes nothing. A read at
  `t` samples only the pins in the mask, and takes out those that hold. So a clock that nobody reads costs nothing. The
  mask starts with every bit set. The model doesn't keep the next edge, which costs 16 pins 9 526.
- **The bench GPIO model**, in `sim-model-bench`, has two ports of 16 pins with a mode, a pull, and a mux per pin, and
  one connection per signal of the chip. A write compares its register's bits first and sets only the pins that change.
- **The delivery** compiles a reaction's view, slot, and marks per consumer, and the first wave's marks per target.

## Mechanisms
| New | Replaces, and deletes |
|---|---|
| `Pad`, `PadOutput`, `PadInput`, `Net`, `NetOf` | the hand-written net of feature 3's board test |
| `PinOutputs`, `Carries` | `OutputSet::Value` and `OutputSet::LINES` |
| `sample` in `impl Input<Digital>` | `Value::Sample` |
| constants per consumer and per target in the delivery | the run-time lookup of the same |

## Tests
- Each row of the button's table in the [concept](concept.md#pads-and-nets), and a net released at an edge.
- A supply below, at, and above the reader's threshold, with a level and with a word that moves; a change of supply
  alone, which makes no edge.
- A reset pull with no net, and with a net of equal value; a line that idles high from reset makes no edge.
- Two changes at one instant: each edge is seen once, and a read at the instant sees the level before both.
- A byte by the peripheral and by GPIO writes: the external model hears the same edges, worked out by hand.
- `IDR`, through translated code, 1 ps before, at, and 1 ps after each edge of a frame and of an endless clock; by word,
  halfword, and byte; and a read at a change's own instant.
- The mux gives the chip the pin that firmware selects, on both ports; a pin with no net reads its own output.
- A net of three pads; the result is the same in either order of the connections; a delivery allocates nothing.
- Compile tests: a pad's output into a `Digital` input; more outputs than marks; a line past `LINES` of its kind; a
  pad past the net's.
- The author measures the targets of the [goal](#goal) once with the spike's toys and reports them. Existing tests keep
  their expectations; `.stderr` files that quote changed lines are made anew.

## Risks
- **`IDR` in a tight wait loop** costs about 10 times the plain load. A guarded byte
  ([report](pads-report.md#3-how-firmware-reads-idr)) can replace the callback later with no change of this API.
- **Not in the spike**: `Pad::holds`, and the private fields of `PadOutput` and `PadInput`.
- **`irqbench-systick-wfi`** rose by 0.85 % in the spike's variants with the guard, which this doesn't build.

## Changes after the design review
Agreed by the human, 2026-12-31, and part of the text above. The reviewer built the API as a toy on the
pinned Rust: the parts it used compile, and `Pad::holds` matched brute force on 303 750 cases.
1. **The reset pull.** The chip calls `reads_own` once per pad when it makes its state; else a pin with no net ignores
   its pull until its first write. An input made by `reads_own` carries a private mark, so it never equals a net's. Why:
   with equal values no change arrives, and the pad stays without a net and makes false edges.
2. **`edge` follows `Change::edge`**: it compares with the level just before this change, not before the instant. Why:
   else a change of supply alone repeats an edge, and the second of two changes at one instant is lost.
3. **No edge at the first delivery**: `edge` gives `None` while the signal before the instant is the start value. Why:
   a line that idles high otherwise counts as a rise.
4. **A pad number past the net doesn't compile**: `PadOf` checks it against the net's count of pads. Why: it panics in
   `Bus::new` today.
5. **`Value::Sample` goes**, and `sample` moves to `impl Input<Digital>`. Why: a net's value has no useful sample.
6. **No band between two thresholds**: `Pad::new(supply, threshold)`, where a supply at or below `threshold` reads low.
   The lower threshold comes with `Analog`, in feature 8. Why: only a test uses the band, and it needs a signal made up
   for the pad and a second path in every question.
7. **`Pad::on_net` goes**, agreed on the author's question while the feature is in work. Why: with one threshold and the
   private mark, it has nothing left to do.
8. **`Net::signal` is `const`, and `Net` has a `Default`**, agreed after the diff review. Why: `supply` beside it is
   `const`, and a type with a `new` of no arguments has a `Default`.

The reviewer measured 1 183, 9 123, and 289 host instructions for this form, before these changes, against the targets
of 1 200, 9 200, and 300. The finished code takes 1 181, 9 091, and 290.
