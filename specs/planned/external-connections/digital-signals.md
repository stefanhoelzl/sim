# Feature 1: digital signals

Status: the human agreed its public API, its mechanisms, and its edits of tests (2026-12-30), those of the
[design review](#changes-after-the-design-review) included; done, its diff review's findings fixed

Milestone: [external-connections](README.md). Evidence: the [spike](spike-report.md), whose variants G and M this
builds, G without its step F. It takes in feature 2, since `Digital` without the marks costs 4.8 % on `sigbench`.

Oracle tests: `3be01db3d` `crates/sim-model-bench/tests/benchmarks/` `crates/sim-model-bench/tests/data/sig-traces.txt`
`bench/firmware/sigbench/` `crates/sim-model-cortex-m/tests/unit/` `crates/sim/tests/unit/`

## Goal
One value type for every digital signal inside a chip, `Digital`, and a delivery that visits only the outputs that were
set. Done when:
- `Level` is no signal's type any more, only the high and low in a `Digital`; `Pulses` and `Output` are gone, and
  `sim::time::Clock` stays as the arithmetic of a grid of edges, no signal's type;
- the oracle tests pass with the changes under [Tests](#tests), the C model's traces and the benchmarks' verdicts with
  none;
- the core runs on a clock that stops, starts again, or ends, and takes an interrupt line that moves by itself;
- no benchmark's window rises over 2 % (the spike: `sigbench` -2.4 %), and `./x gate` passes.

Out: pads, nets, and boards; a consumer in `sigbench` that wakes itself for a signal known ahead.

## Public API
```rust
// sim::signal
/// High and low over time, known ahead as far as its producer knows it. Copy, Eq, Hash; its fields are private.
pub struct Digital { .. }
impl Digital {
    pub const LOW: Self;                                       // one level until the next change
    pub const HIGH: Self;
    pub const fn hold(level: Level) -> Self;                   // also From<Level>
    /// The endless clock that rises at each edge of `rises`, high for half of each period.
    pub fn clock(rises: Clock) -> Self;
    /// High for the one cycle of `clock` that starts at its edge `n`, low before and after: a trigger.
    pub fn pulse(clock: Clock, n: CycleAt) -> Self;
    /// `periods` periods, endless for `None`: period `k` leaves `idle` at tick `k * (active + rest)` and returns to it
    /// `active` ticks later.
    pub fn periodic(ticks: Clock, active: NonZeroU32, rest: NonZeroU32, periods: Option<NonZeroU32>, idle: Level)
        -> Self;
    /// The bits of `word`, bit 0 first: bit `i` starts at tick `i * per_bit`; `before` holds until bit 0, `then` after
    /// the last.
    pub fn bits(ticks: Clock, per_bit: NonZeroU32, word: Word, before: Level, then: Level) -> Self;

    pub fn level_before(&self, t: Instant) -> Level;           // an edge at `t` isn't in it
    pub fn level_from(&self, t: Instant) -> Level;             // an edge at `t` is in it
    pub fn next_edge(&self, t: Instant) -> Option<(Instant, Level)>;   // the first after `t`, and the level from it on
    pub fn rises(&self) -> Rises;                              // its rising edges as a clock, for a core's budget
}

/// 1 to 64 bits. Copy, Eq, Hash.
pub struct Word { .. }
impl Word {
    pub const fn new(bits: u64, len: u8) -> Option<Self>;      // the lowest `len`; `None` for a `len` outside 1 to 64
}

/// The rising edges of a signal.
pub enum Rises {
    None,                                                      // one level
    Clock { clock: Clock, count: Option<NonZeroU32> },         // from edge 0 of `clock`, endless for `None`
    Irregular,                                                 // the bits of a word: no clock has them
}

impl Change<Digital> {
    /// The level to which the change itself moves the line, `None` where it doesn't: how an edge input, such as a
    /// trigger, a pin, or an interrupt line, sees a change.
    pub fn edge(&self) -> Option<Level>;
}

impl Edges {                                                   // the rises of a clock input, counted across its changes
    pub fn new(signal: Digital, start: Instant) -> Self;       // was `Clock`
    /// Goes on with the rises of the signal after the change that lie after its instant: a switch of clocks makes none.
    pub fn change(&mut self, change: Change<Digital>);
    // `count`, `at`, and `every` as today: over a level none, over an ending signal those it has
}

impl<T: Value> Input<T> {
    pub fn signal(&self) -> &T;                                // in place; `value` stays, a copy
    pub fn sample(&self, t: Instant) -> T::Sample;             // for `Digital`, the `Level` just before `t`
}

/// A model's outputs, `N` lines, with a mark per line set since the last delivery; `W` words of 64 marks hold `N`.
pub struct Outputs<T, const N: usize, const W: usize = 1> { .. }
impl<T: Value, const N: usize, const W: usize> Outputs<T, N, W> {
    pub fn new(values: [T; N]) -> Self;                        // doesn't compile where `N` is over `64 * W`
    pub fn set(&mut self, line: usize, value: T);              // panics for a `line` at or past `N`
    pub fn values(&self) -> &[T];
    pub fn marks(&mut self) -> Marks<'_>;                      // the bus's
}
```

Crate interface, as `Chip` and `Connect` are today:
```rust
/// The outputs of one model: the one place that names them.
pub trait Producer<C: Chip> {
    type Outputs: OutputSet;                                   // sealed, for `Outputs<T, N, W>` alone: its `T` and `N`
    const BASE: Option<u32>;                                   // its target; `None` where only host code sets it
    const OUTPUTS: fn(&mut C::State) -> &mut Self::Outputs;
}
```
`Connect` and `Interrupt` get `type From: Producer` and `const LINE: usize` in place of `FROM` and `OUTPUT`;
`CortexMChip::CLOCK` takes `Digital`. The bus gets a producer's marks from its connections, so `Chip` lists nothing new.

## How it works
- **Edge input or clock input.** The consumer picks: `Change::edge` with `next_edge`, or `Edges`. An edge of the old
  signal at the change's instant counts in both. A rise of the new signal at that same instant is an edge for an edge
  input, isn't counted by `Edges`, as today, and is a cycle for a core whose now is that instant, as today.
- **An input's past.** An input keeps the whole signal before its last change, as today, not one level as the spike's
  step F did: a decoder that takes a cut frame asks for levels at earlier instants.
- **Delivery.** `Outputs::set` marks its line. After an operation the bus takes the producer's marks and visits only the
  connections of marked lines, through const tables that the wiring computes; `Bus::new` and `Bus::drive` visit all. The
  list of connections stays sorted by producer. `Outputs` compares and hashes without its marks.
- **The core.** With no edge left, `CortexM` uses no cycles, and its now goes on with its chip's time to the run's end.
  `Lines` keeps each line's next edge, and a run ends at the earliest. `Bits` or single `Hold`s as the core's clock are
  out: a `Budget` holds one periodic clock. `CortexM` panics for `Rises::Irregular`, an `invariant-not-enforced` entry,
  since no chip wires one.

## Mechanisms
| New | Replaces, and deletes |
|---|---|
| `Digital` | `Level`, `Pulses`, and `Clock` as values of signals; `Output::pulse`, `Change::pulses` |
| `Outputs` with marks, `Producer` | `Output`, its count of sets, `Input`'s count seen, `pending`, `Connect::FROM` and `OUTPUT` |

Every producer with a target uses `Outputs`, also with one output, where marks cost 33 host instructions more: one
mechanism, not a choice per producer.

## Tests
- `Digital`'s questions and `Edges` against a list of every tick, for every form.
- A switch of clocks with a jump of the level: no rise in `Edges`, an edge in `Change::edge`.
- The core: the spike's five tests, the train of pulses checked at each of its eight rises, and a reset on a level.
- An input's levels before its last change, where the signal before it moved by itself: a frame cut short.
- Compile tests: a line past the producer's outputs, more outputs than marks. Both are new compile-time assertions.
- `output-changes-by-set` gets a new text: an `Outputs` replaced in place loses its marks.

Edits of existing tests, types and calls apart, in the oracle paths, `crates/sim/tests/compile/`,
`crates/sim-model-cortex-m/tests/`, `crates/sim-engine/tests/unit/`, and the inline tests of `sim`:
- `two_pulses_of_one_write_are_one_change_and_none_is_lost` expects one pulse and takes a new name;
- `a_count_across_the_wrap_gives_the_pulses_between` goes with the count, and
  `a_level_turns_over_and_comes_from_a_bool_and_each_type_from_its_output` loses its conversions from an output;
- K6's clock block and `a_drive_delivers_along_every_connection` read a pulse, not a count: K6 counts in its own field,
  with a pulse shorter than the 10 ps between its writes, and expects the same 2;
- `a_callback_that_sets_no_output_delivers_nothing` expects fewer accesses,
  `a_set_output_that_holds_its_value_reaches_no_reaction` 1 in place of 2 (the human, 2026-12-30, from the author's
  question), and `an_output_changed_without_a_set_panics` goes with `pending`;
- `connection_of_two_types.rs` goes, since one value type is left; feature 4 brings it back with the nets' types;
- `an_input_no_connection_reaches_keeps_its_value` samples a level in place of a clock, and
  `equal_values_are_equal_and_hash_alike_whatever_their_sets` loses its part on the count seen (the human, 2026-12-30,
  after the build).

## Risks
- **A clock change into the core** cost 626 host instructions against 200. Ticks at twice the clock explain at most 236
  of the rise, and `Digital::clock` avoids them by keeping `rises` itself. It had no
  target. Built, a wake-up that changes the clock costs 1 332 in all, against 1 249 before; the human accepted 1 376
  (2026-12-30), before the last fixes.
- **An interrupt line's change** cost 325 against 188, and no benchmark has one: the author measured the
  spike's toys `core-line` and `core-clock`. Built, a wake-up that moves a line costs 1 398, against 1 237 before; the
  human accepted this (2026-12-31).
- **Outputs of two types in one model**, as the GPIO model's, need two producers of one base: feature 4 adds this.
  Until then the wiring takes one producer per base, which `Bus::new` checks in a debug build.
- **`Lines`** holds 480 inputs of 208 bytes, about 100 KB: once per core, not on a hot path.

## Changes after the design review
Agreed by the human, 2026-12-30:
- `Digital::rises` with `Rises`: the core couldn't get its clock out of a `Digital`.
- `Word`: `Digital::bits` had six parameters, and the lint allows five.
- `Producer` in place of `Connect::OUTPUTS` and `Chip::MARKS`: a line past the outputs couldn't be refused at compile
  time, and marks and outputs named apart could differ, which would lose changes.
- An input keeps the signal before its last change, 64 bytes more than in the spike's variant G.
- The edits of tests beyond the first two, the two compile-time assertions, and no target for the core's clock change.
