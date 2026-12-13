# Feature 4: signals and the wiring

Status: design note, drafted for the lead (2026-12-13); not yet agreed: every choice the human decides is in
[For the human](#for-the-human). Milestone: [connections](README.md). Concept: [signals](concept.md#signals),
[wiring](concept.md#wiring), [the core](concept.md#the-core). It builds on feature 3 ([clocks.md](clocks.md)) at
39c0e27c5, and takes the backlog item `A-model-connections` in part.

Oracle tests: 39c0e27c5 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt`
`bench/firmware/irqbench/expected.txt` `crates/sim-engine/tests/unit/instants.rs`

## Goal
Models of one chip connect by signals: a producer holds a waveform known ahead in an output and revises it at the
instant of one of its operations; the chip's connections, const data of the `Chip` type, deliver the revision at that
instant to each consumer of the same value type, which samples the waveform at its own instants and sees the value
from before an edge at its instant. The core is a consumer like every other: its clock is an input in the chip's
state. Done when:
- `sim::signal` holds the waveform trait, `Signal<T>`, `Output<T>`, `Input<T>`, `Level`, and the forms `Constant<T>`
  and `EdgeList`, and `sim::time::Clock` has `edges_before`, their texts word for word as the human agrees them
  ([Public API](#public-api));
- `Chip::CONNECTIONS` and `Connection` are in `sim::memory`; the bus delivers after each callback of a producing
  target, and `Bus::new` and `Bus::drive` along every connection ([Crate interfaces](#crate-interfaces));
- `CortexM` runs on the clock its chip's input holds, and `CortexMConfig` has no clock;
- the [tests](#tests-that-decide-done) pass on toy models, and the oracle tests with their data and assertions
  unedited, only the [lines below](#tests-that-change) changed as the human approves them;
- the 59 benchmarks stay within 2 % ([Speed](#speed)); `./x gate` passes.

Out, feature 5's ([below](#the-line-to-feature-5)): the agenda, a model waking by time, the run's end at the agenda's
head, the check on the callback path, the loop that replaces `CortexM::run_until`. Out of the milestone: analog
values, decoders, gating ([README](README.md#decisions)).

## How it works
```text
 bus access at t ──► Target.write: producer's callback ──► Output::revise(t, form)
                        │ after the callback, whatever it answered
                        ▼
            each Connection from the target: deliver(state, t)
                        │                 └──► consumer: Input::take ──► old signal: catch up to t
                        │ true: it took one                             new signal: read from t on
                        ▼
            each Connection from the consumer's target, at t (a cascade)

 host, between runs: Bus::drive(t, f) ──► f revises ──► every Connection in order, with cascades
 Bus::new ──► every Connection at instant 0: each input starts with its producer's signal
 CortexM::run_until ──► the CLOCK input: before(b), next_change(b) ──► one Budget per clock
```
- **A signal** is a form and the instant of its last revision; before that instant it answers the value just before
  it. A sample at `t` sees the value just before `t`; a change at `t` is seen from `t + 1 ps` on
  (`FAILED_APPROACHES.md`, "A transfer step made visible at its own instant"). So the order in which models run at one
  instant changes no result, with no commit phase ("A commit phase that goes slot by slot").
- **A revision** at `t`, the instant of the producer's operation, keeps the value before `t` and takes the new form
  from `t` on; changes later than `t` are in the form, known ahead (a frame's edges, a timer's pulses). A form equal to
  the current one is no revision, so a loop of models ends where nothing changes ("A trigger memo that reads no
  cells": changed is decided by value). An instant before the signal's last revision panics: the past never changes.
- **Delivery** is at the revision's instant, along the connections: after a callback of a target, the bus runs the
  connections from that target, and after each that delivered, those from its consumer's target. No scan over the
  chip ("Polled interrupt lines read by a scan"; "Interest decided by a scan per deadline"): a target with no
  connection runs nothing more. The instant is the one the callback's `Access` holds already ("An access's instant
  the optimizer can't drop").
- **A consumer** takes a revision in its own method, which the connection calls: `Input::take` gives back the old
  signal, with which the model brings itself up to `t` (a timer counts its old clock's edges), capturing at `t` what
  it needs ("A lazy value converted at read time with the current clock"); the input then holds the new signal, which
  the model reads at its own instants. The framework adds no synchronizer ("Framework synchronizers").
- **Forms are open** (the concept's decision): any type that implements `Waveform<T>`. A signal holds its form behind
  one reference-counted pointer: a revision allocates once and every input shares it. A form computes each instant of
  a clock's edge through `sim::time::Clock`. `EdgeList` is the level form on a clock's grid: a UART frame, a timer's
  output, a trigger's pulses, and a burst of a width table are each one list. A clock's signal is `Signal<Clock>`, its
  value the anchored clock in effect and its form `Constant<Clock>`; a divider is `Clock::divided`, a switch a
  revision to another source's anchored clock ("A clock mux over unanchored helper forms").
- **A level signal is no model state** ("Timeline forms for discrete state", R43): it is the interface between two
  models; a model's state stays in fields.
- **The core** reads its clock input at the boundary `b` a run starts at: it runs on `before(b)` and ends the run at
  the first boundary after `next_change(b)`. On a new clock its first cycle starts at that clock's first edge at or
  after the boundary (`first_at_or_after`), so each run's `Budget` holds one anchored clock; the wait is no cycle.

### The sample before an edge
`edges_before(t)` counts the edges after edge 0 whose instants lie before `t`, the cycles a sample at `t` has seen:
on one integer time line, `edges_through(t - 1 ps)`, and 0 at instant 0. At 48 MHz from 0 (edge 1 at 20 834 ps,
edge 2 at 41 667, edge 3 at 62 500; [clocks.md](clocks.md#how-a-clock-is-exact)):

| `t` | 20 833 | 20 834 | 20 835 | 41 667 | 41 668 | 62 500 | 62 501 |
|---|---|---|---|---|---|---|---|
| `edges_through(t)` | 0 | 1 | 1 | 2 | 2 | 3 | 3 |
| `edges_before(t)` | 0 | 0 | 1 | 1 | 2 | 2 | 3 |

So `edges_before(edge(n))` is `n - 1` for `n` from 1: a sample at an edge's instant doesn't see it. `EdgeList` and a
sampling consumer use it; feature 7's bench models count with `edges_through`, as the C model does
([sigbench-competitors.md](sigbench-competitors.md#time-and-clocks)).

## The line to feature 5
Feature 4 builds what happens at the instant of an operation that exists today: a bus callback (in a run or from host
code), a consumer's delivery, a host operation between runs, and reading any waveform at any time. A chip of feature 4
works where its models compute at accesses and revisions, as feature 2's C models do. Feature 5 adds what happens at an
instant nothing else reaches: the agenda's slots, a model waking by time, the run's end at the agenda's head, the check
on the callback path that ends a run (a slot moved earlier, a core input revised), the order at one instant (the
core's access before the models due), and the loop that replaces `CortexM::run_until`. It also measures a wake per
revision against a delivery that only updates the consumer's state and slot ([concept](concept.md#signals)); in
feature 4 a consumer's method does its work at delivery. If the slot update wins, a consumer catches up after the
revision, which needs a signal that keeps more of its past ([For the human](#for-the-human), 4): feature 5's change.
Until then, a callback that revises the core's clock during a run reaches the core at its next run; no chip of feature
4 does it, and no test.

## Public API
Drafts for the human, word for word; the examples are doctests, which the author makes compile without changing their
claims. Public API: the module `sim::signal` (`crates/sim/src/signal.rs`), `Clock::edges_before`, `CortexMConfig`, and
`CortexM::run_until`'s text.

```rust
//! Signals: what one model produces and others consume, as waveforms known ahead.
//!
//! A [`Signal`] of a value type `T` is a waveform of `T` known ahead: its future as far as its producer knows it. The
//! producer holds it in an [`Output`] and revises it at the instant of one of its operations: the waveform before that
//! instant stays, and a form, a type that implements [`Waveform`], replaces it from that instant on. A consumer holds
//! it in an [`Input`], takes each revision at the instant the producer made it, and evaluates the waveform at its own
//! instants. A sample at an instant sees the value just before it, as a flop samples the value from before its edge:
//! a change at `t` is seen from `t + 1 ps` on, and the order in which models run at one instant changes no result.
//! Every conversion between an instant and a clock's edges is a function of [`crate::time`].
//!
//! ```
//! use sim::signal::{Constant, Input, Level, Output, Waveform};
//! use sim::time::Instant;
//!
//! let ps = Instant::from_ps;
//! let mut line = Output::new(Constant(Level::High));
//! let mut input = Input::new(Constant(Level::High));
//! // A write at 1 000 ps drives the line low; a write that changes nothing is no revision.
//! assert!(line.revise(ps(1_000), Constant(Level::Low)));
//! assert!(!line.revise(ps(1_500), Constant(Level::Low)));
//! let old = input.take(&line).expect("a revision the input hasn't taken");
//! assert_eq!(old.before(ps(2_000)), Level::High);
//! // A sample at the revision's instant sees the value before it, the next picosecond the new one.
//! let signal = input.signal();
//! assert_eq!((signal.before(ps(1_000)), signal.before(ps(1_001))), (Level::High, Level::Low));
//! assert_eq!((signal.revised_at(), signal.next_change(ps(0))), (ps(1_000), Some(ps(1_000))));
//! assert!(input.take(&line).is_none());
//! ```

/// A waveform of the value type `T`: the value a sample sees at each instant, and where it changes.
///
/// A form of a signal is a type that implements it: [`Constant`] and [`EdgeList`] are sim's, and a model may add its
/// own. A form computes every instant of a clock's edge through [`Clock`](crate::time::Clock), never itself. The two
/// methods agree: the value changes at `t` where a sample at `t + 1 ps` sees another value than a sample at `t`.
///
/// ```
/// use sim::signal::{Level, Waveform};
/// use sim::time::Instant;
///
/// /// A level high from 5 ps on.
/// #[derive(Debug, PartialEq)]
/// struct Step;
///
/// impl Waveform<Level> for Step {
///     fn before(&self, t: Instant) -> Level {
///         if t.as_ps() > 5 { Level::High } else { Level::Low }
///     }
///     fn next_change(&self, t: Instant) -> Option<Instant> {
///         (t.as_ps() <= 5).then_some(Instant::from_ps(5))
///     }
/// }
///
/// let ps = Instant::from_ps;
/// assert_eq!((Step.before(ps(5)), Step.before(ps(6))), (Level::Low, Level::High));
/// assert_eq!((Step.next_change(ps(5)), Step.next_change(ps(6))), (Some(ps(5)), None));
/// ```
pub trait Waveform<T>: Debug + PartialEq + 'static {
    /// The value just before `t`: what a sample at `t` sees.
    fn before(&self, t: Instant) -> T;
    /// The first instant at or after `t` from which the value changes: the first change a sample at `t` doesn't see,
    /// which a sample a picosecond after it sees; `None` where the value never changes again.
    fn next_change(&self, t: Instant) -> Option<Instant>;
}

/// A digital level: a pin's, a flag's, or a line's between two models. `!` gives the other; `From<bool>` gives
/// `High` for `true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// Low, 0.
    Low,
    /// High, 1.
    High,
}

/// The form of a value that doesn't change: a level held, or a clock that keeps running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Constant<T>(pub T);

/// A level that toggles at listed edges of a clock: `first` before the first listed edge, the other level from it to
/// the next, and so on; with a period, the list again every `period` edges, for good. The edges are numbers of the
/// clock's edges from its edge 0. A UART frame, a timer's output, and a trigger's pulses are such lists.
///
/// ```
/// use core::num::NonZeroU64;
/// use sim::signal::{EdgeList, Level, Waveform};
/// use sim::time::{Clock, Freq, Instant};
///
/// // 48 MHz: edge 1 at 20 834 ps, edge 3 at 62 500 ps.
/// let clock = Clock::new(Freq::from_hz(48_000_000)?, Instant::from_ps(0));
/// // High from edge 1 to edge 3, every 4 edges: a pulse of 2 cycles in a period of 4.
/// let pulses = EdgeList::new(clock, Level::Low, &[1, 3], NonZeroU64::new(4)).ok_or("a list")?;
/// let at = |ps| pulses.before(Instant::from_ps(ps));
/// assert_eq!([at(20_834), at(20_835), at(62_500), at(62_501)], [Level::Low, Level::High, Level::High, Level::Low]);
/// assert_eq!(pulses.next_change(Instant::from_ps(20_835)), Some(Instant::from_ps(62_500)));
/// // Edge 5, the next period's first: 104 166 + 2/3 ps, at 104 167 ps.
/// assert_eq!(pulses.next_change(Instant::from_ps(62_501)), Some(Instant::from_ps(104_167)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EdgeList { /* private */ }

impl EdgeList {
    /// The most edges a list holds.
    pub const MAX: usize = 32;
    /// The level of `clock` that is `first` before `edges[0]` and toggles at each of `edges`, repeated every `period`
    /// edges where it has one; `None` where `edges` aren't increasing, are more than [`EdgeList::MAX`], or, with a
    /// period, are odd in number or not all below it.
    #[must_use]
    pub fn new(clock: Clock, first: Level, edges: &[u64], period: Option<NonZeroU64>) -> Option<Self>;
}

/// A waveform of `T` known ahead: a form from the instant of its last revision on, and before that instant the value
/// just before it.
///
/// A signal answers for the instants from its last revision on as its producer made it: a sample at the revision's
/// instant sees the value from before it, and the form's from the next picosecond on. The waveform before the
/// revision was the previous signal's, which each consumer got back when it took the revision ([`Input::take`]).
/// Clones share the form; two signals are equal where their revisions' instants, their values before them, and their
/// forms are.
#[derive(Clone, Debug, PartialEq)]
pub struct Signal<T> { /* private */ }

impl<T: Copy + Debug + PartialEq + 'static> Signal<T> {
    /// The instant of its last revision; instant 0 for a signal never revised.
    #[must_use]
    pub fn revised_at(&self) -> Instant;
}

/// A producer's output: the signal it produces, which it revises at the instants of its operations.
///
/// A model holds one per signal it produces, in its state; the chip's connections deliver each revision to the
/// inputs of the signal's consumers at the revision's instant. A revision to a form equal to the signal's is none:
/// the waveform from its instant on stays, and no consumer gets it.
#[derive(Clone, Debug, PartialEq)]
pub struct Output<T> { /* private */ }

impl<T: Copy + Debug + PartialEq + 'static> Output<T> {
    /// The output of the signal of `form` from instant 0, the model's at reset.
    #[must_use]
    pub fn new(form: impl Waveform<T>) -> Self;
    /// Revises the signal at `at`, the instant of the model's operation: it keeps the value before `at` and takes
    /// `form` from `at` on. Whether it revised: `false` where `form` equals the signal's form.
    ///
    /// # Panics
    /// Where `at` is before the signal's last revision: the past never changes.
    pub fn revise(&mut self, at: Instant, form: impl Waveform<T>) -> bool;
    /// The signal.
    #[must_use]
    pub const fn signal(&self) -> &Signal<T>;
}

/// A consumer's input: its producer's signal, as the consumer took it at the last revision.
///
/// A model holds one per signal it consumes, in its state. At each revision's instant the chip's connection calls the
/// model, which takes the revision ([`Input::take`]): it gets back the signal it had, with which it brings itself up
/// to that instant, and reads the new one from there on. An input that no connection reaches keeps the signal it was
/// made with.
#[derive(Clone, Debug, PartialEq)]
pub struct Input<T> { /* private */ }

impl<T: Copy + Debug + PartialEq + 'static> Input<T> {
    /// The input of the signal of `form` from instant 0, the model's at reset.
    #[must_use]
    pub fn new(form: impl Waveform<T>) -> Self;
    /// The output's signal, where this input doesn't hold it yet: the input takes it and gives back the signal it
    /// held; `None` where it holds the output's already.
    pub fn take(&mut self, output: &Output<T>) -> Option<Signal<T>>;
    /// The signal.
    #[must_use]
    pub const fn signal(&self) -> &Signal<T>;
}
```

`Constant<T>`, `EdgeList`, and `Signal<T>` implement `Waveform` (`EdgeList` by its clock's `edges_before`,
`first_at_or_after`, and `edge`). **`Clock::edges_before`**, after `edges_through` (`time.rs:344`), with two lines
more in `Clock`'s example (`:276-277`):

```rust
    /// The edges after edge 0 whose instants lie before `t`: the cycles a sample at `t` has seen, since a sample sees
    /// the value from before an edge at its own instant. It is [`Clock::edges_through`] of the instant before `t`.
    #[must_use]
    pub fn edges_before(self, t: Instant) -> CycleCount;
```

```rust
/// assert_eq!(clock.edges_before(Instant::from_ps(62_500)), CycleCount::new(2));
/// assert_eq!(clock.edges_before(Instant::from_ps(62_501)), CycleCount::new(3));
```

**`CortexMConfig`** (`sim-model-cortex-m/src/lib.rs:40-49`) loses `clock`; its doc becomes "The options of a
Cortex-M33; its clock is an input in the chip's state ([`CortexMChip::CLOCK`])." `CortexM`'s example (`:71-114`)
gives `MyChip` a field `clock: Input<Clock>`, made `Input::new(Constant(clock))` of the 160 MHz clock anchored at 0,
and `impl CortexMChip for MyChip { const CLOCK: fn(&Self) -> &Input<Clock> = |c| &c.clock; }`; its config is
`CortexMConfig { vtor: 0, halting_debug: true }`. **`CortexM::run_until`** (`:171-173`):

```rust
    /// Runs the core until `t`: returns the instant it reached, the edge of its cycle count at or after `t` (the
    /// overshoot of the last instruction), or `t` for a stopped core, also one that stops in this run. A sleeping core
    /// spends the time and stays asleep. The core runs on the clock its clock input holds just before the instruction
    /// boundary a run starts at; where the input changes, the run ends at the first boundary after the change, and the
    /// core's first cycle on the new clock starts at that clock's first edge at or after the boundary.
```

## Crate interfaces
Temporary crate interfaces until the public API for building machines, as `Target` is. **`Chip::CONNECTIONS`**
(`memory.rs:343-348`), with a default, so that no chip of today changes, and **`Connection`**, beside `Target`:

```rust
    /// The connections between the chip's models, none by default. A connection whose `from` or `to` names no
    /// target's base doesn't compile.
    const CONNECTIONS: &'static [Connection<Self::State>] = &[];

/// A connection of a chip: from a producer's output to a consumer's input of the same value type, and how the chip
/// delivers a revision along it.
///
/// `deliver` gets the chip's state `S` and the revision's instant and calls the consumer, which takes the revision
/// from its input ([`Input::take`](crate::signal::Input::take)) and answers whether there was one; an output reaches
/// only an input of its own value type, since `deliver` doesn't compile otherwise. `from` and `to` name the producer
/// and the consumer by the bases of their targets in [`Chip::TARGETS`], `None` for a model with no target. After a
/// callback of a target, the bus delivers along each connection from it, and after each delivery that took a
/// revision, along each connection from its consumer, all at the access's instant. Each input has one producer.
///
/// ```
/// use sim::memory::{Bus, Chip, Connection, Target};
/// use sim::signal::{Constant, Input, Level, Output, Waveform};
/// use sim::time::Instant;
///
/// /// A switch, which host code flips, and a lamp, which counts the revisions of its line it took.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Board {
///     switch: Output<Level>,
///     lamp: Input<Level>,
///     taken: u32,
/// }
///
/// impl Chip for Board {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[];
///     const CONNECTIONS: &'static [Connection<Self>] = &[Connection {
///         from: None,
///         to: None,
///         deliver: |b: &mut Board, _| {
///             let taken = b.lamp.take(&b.switch).is_some();
///             b.taken += u32::from(taken);
///             taken
///         },
///     }];
/// }
///
/// let (ps, low, high) = (Instant::from_ps, Constant(Level::Low), Constant(Level::High));
/// let mut bus = Bus::<Board>::new(Board { switch: Output::new(low), lamp: Input::new(low), taken: 0 });
/// // The bus delivered at instant 0: the lamp holds the switch's signal.
/// assert_eq!(bus.state().taken, 1);
/// bus.drive(ps(500), |b| _ = b.switch.revise(ps(500), high));
/// let line = bus.state().lamp.signal();
/// assert_eq!((line.before(ps(500)), line.before(ps(501))), (Level::Low, Level::High));
/// // A drive that leaves the line as it is revises nothing.
/// bus.drive(ps(900), |b| _ = b.switch.revise(ps(900), high));
/// assert_eq!(bus.state().taken, 2);
/// ```
pub struct Connection<S> {
    /// The base of the producer's target; `None` for a producer with no target, whose revisions only host code
    /// delivers ([`Bus::drive`]).
    pub from: Option<u32>,
    /// The base of the consumer's target; `None` for a consumer with no target, such as the core's inputs.
    pub to: Option<u32>,
    /// The delivery: whether the consumer took a revision.
    pub deliver: fn(&mut S, Instant) -> bool,
}
```

**`Bus`**: `Bus::new` (`memory.rs:974-984`) adds "and delivers along every connection at instant 0, so that each input
starts with its producer's signal"; `Bus::read` and `Bus::write` (`:1063-1120`) add "After a callback, the bus
delivers along the connections from its target at the access's instant ([`Connection`])"; `Bus::state_mut` adds "A
revision made through it reaches no consumer: host code revises through [`Bus::drive`]". New:

```rust
    /// Host code's operation on the chip at `at`, between runs: `drive` changes the state, revising outputs as a model
    /// does; then the bus delivers along every connection in the description's order, each with the deliveries from
    /// its consumer, at `at`.
    pub fn drive(&mut self, at: Instant, drive: impl FnOnce(&mut C::State));
```

The leaves `ReadLeaf` and `WriteLeaf` (`memory.rs:787-847`) deliver after the target's callback, before its answer's
`?`, along the target's connections, a constant of the chip's type per target as the layout is (`Leaf::<C, N>`,
`:709-715`); a chip of no connection compiles to today's leaves. **`CortexMChip`**, in `sim-model-cortex-m`, the bound
of `CortexM<C>` in place of `Chip`:

```rust
/// A chip a Cortex-M33 runs on: its state holds the core's inputs, which the chip's connections reach as any model's.
///
/// A temporary crate interface, until the public API for building machines.
pub trait CortexMChip: Chip {
    /// The core's clock input in the chip's state.
    const CLOCK: fn(&Self::State) -> &Input<Clock>;
}
```

`CortexM` (`lib.rs:115-123`) keeps, in place of its fixed `clock`, the clock it runs on, that clock renumbered from its
segment's first edge, and the cycles at the segment's start; `now` (`:241-243`) is the segment's edge of the cycles
since. `run_until` (`:174-192`) runs one budget per clock, reading the input through `C::CLOCK`.
**`TestMachine`** (`cpu_only.rs:42-46`) is a `CortexMChip`, and `reset(clock: Freq)` makes the state with its clock
input constant at `clock` anchored at 0; `CpuOnly` and `BenchMachine` gain a field `clock: Input<Clock>`, and
`machine_with_clock` (`cpu_only.rs:165-181`) passes its frequency to `reset`.

## Tests that decide done
- **The forms** (`crates/sim/tests/unit/signals.rs`): `Constant`, `EdgeList`, and `Signal` against a reference in the
  test that samples each picosecond, over windows around a list's edges, for 160 MHz, 48 MHz, and 32.768 kHz clocks
  anchored at 0 and at an odd instant, lists with and without a period and an edge 0: `before(t)` equals the
  reference, and `next_change(t)` is the least `e >= t` with `before(e) != before(e + 1)`; `EdgeList::new`'s `None`
  cases (unsorted, 33 edges, an odd count, an edge at the period).
- **`edges_before`**, in feature 3's arithmetic test: the table above, and `edges_before(t) == edges_through(t - 1)`
  for every clock and edge that test takes, 0 at instant 0.
- **Revisions**: a revision at `r` answers the old value at and before `r` and the new form after it; two at one
  instant keep the value before it; one to an equal form returns `false`, and `take` gives `None`; one before the last
  panics; `take` gives back the signal the input held.
- **The sample before an edge** (`crates/sim/tests/unit/connections.rs`, toy models as targets of toy chips): a flop
  model whose input changes at one of its own clock's edges sees it at its next edge; two flops in a chain on one
  clock change one cycle apart; the waveforms are the same for both orders of the chip's connections.
- **One producer, many consumers**: a write to the producer reaches three consumers at the access's instant, each
  holding the same signal; a write that revises nothing calls each consumer once, and none takes a revision; a read
  callback that revises delivers; a callback that revises and then faults delivers.
- **Cascades and loops**: a revision cascades through a consumer that revises its own output, at the same instant;
  two models whose outputs feed each other, as two UARTs' lines do, end where nothing changes.
- **Host code**: `Bus::new` delivers at instant 0; `Bus::drive` delivers a producer with no target.
- **Compile tests** (`crates/sim/tests/compile/fail/`): `connection_of_two_types.rs`, an `Output<Level>` taken into
  an `Input<Clock>` in `deliver`; `connection_from_no_target.rs` and `connection_to_no_target.rs`.
- **The core as a consumer** (`crates/sim-model-cortex-m/tests/unit/clock_input.rs`, with its exact reference): a
  toy chip whose target records each access's instant, as in `crates/sim-engine/tests/unit/instants.rs`; its clock
  driven by `Bus::drive` from 160 MHz to 48 MHz and back between runs, at the core's instant, an earlier one, and one
  within the next run: each access on the old clock through the first boundary after the change and on the new clock
  from its first edge at or after that boundary, and the reached instants and `cycles()`; a core whose input never
  changes runs as today.
- The oracle tests pass unedited but for the lines below.

### Tests that change
Drafted by the author uncommitted, taken over by the lead, agreed by the human; no value or assertion changes:
- `CortexMConfig` loses `clock`, and the chip gains its input and `CortexMChip`:
  `crates/sim-model-cortex-m/src/breakpoints.rs:89` and `:238`, `tests/unit/instants.rs:87` and `:156`,
  `tests/unit/main.rs:73-74` and `:179`, `tests/unit/machine.rs:48`, `tests/unit/run.rs:241`.
- `TestMachine::reset` takes the clock: `crates/sim-model-bench/tests/benchmarks/u585p.rs:44-48` (an oracle file: its
  state gains the input) and the callers of `reset()` in `crates/sim-model-bench/src/` and `tests/unit/`.
- The `.stderr` of `crates/sim/tests/compile/fail/chip_*.rs` where a constant of the connections joins the notes on
  `Bus::new`'s path; the `mod` lines of the new test files.

## Speed
- **The 59 benchmarks** use no connection: their chips compile to today's leaves, and `run_until` reads the clock input
  once per run (two calls of its form and a comparison of two clocks), never per access or instruction. **Target:** the
  59 windows within 2 %, as the gate's speed check reports; a miss is a design finding.
- **A revision**, estimated: 150 to 300 host instructions (the form's allocation, the comparison with the current form,
  the old one's release), and per consumer 10 to 20 for `take` beside the consumer's own work; a callback of a
  producing target that revised nothing costs a call and a comparison per connection from it. The author reports
  both in callgrind instructions on a toy chip with one and three consumers; feature 7 measures them on the kernels
  ([targets](README.md#targets)).
- `EdgeList` and a sampling consumer divide by the clock's numerator once per sample, per model operation, never per
  access ("A u128 division per clock conversion").

## Risks
- `memory.rs:806` and `:837`: the callback's `?` returns on a fault; delivery runs before it, since a callback may
  revise and then refuse.
- `memory.rs:928-938`: the access's instant is computed for the callback already; delivery reads it from the `Access`,
  so a target without connections computes nothing more.
- Cascades recurse along the connections, as deep as the longest chain; models that revise to a new form at every
  delivery in a loop never end, a model's bug as a ring oscillator is a circuit's.
- One producer per input and a `deliver` that reaches the right models aren't checked, as a target's functions
  aren't (`memory.rs:355-365`); the public API for building machines checks them.
- A signal answers exactly only from its last revision: a consumer that doesn't catch up at delivery reads a wrong
  past ([The line to feature 5](#the-line-to-feature-5)).
- `Rc` makes a chip with signals not `Send`: `crates/sim-vectors/src/parallel.rs:21-41` builds each machine in its
  thread; the author confirms that no machine crosses threads.
- `cpu_only.rs:48-55`: `CpuOnly` derives `Copy` and `Default`, which a state with an input can't keep.
- `sim-model-cortex-m/src/lib.rs:174-192`: `run_until` splits at a change of its input; feature 3's 48 MHz and
  120 MHz runs have an input that never changes, and run as they do.
- Feature 7's bench rule acts on a trigger at its source event's instant
  ([sigbench-competitors.md](sigbench-competitors.md#time-and-clocks)): the consumer reads the trigger's edges with
  `next_change` and acts at their instants; a sample at its own edge would add a cycle.

## Mechanisms added, each with what it replaces
`sim::signal`, `Chip::CONNECTIONS` with the bus's delivery after a callback, and `Bus::drive` are new beside the
targets; nothing of sim did this. `Clock::edges_before` is new. `CortexMChip::CLOCK`, the core's clock input, replaces
`CortexMConfig::clock` and `CortexM`'s fixed clock. Nothing else.

## What it deletes
`CortexMConfig::clock` and its line in `CortexM::new` (`lib.rs:146`); `CortexM`'s fixed `clock` (`:118-119`); the
`Copy` and `Default` derives of `CpuOnly`.

## For the human
Each choice the human agrees or changes, the recommendation first:
1. **Forms behind a pointer**: `Signal<T>` holds its form as a reference-counted trait object; forms stay open with
   one type parameter, at an allocation per revision. Alternative: `Signal<T, F>` generic over its form, no
   allocation, but a consumer names its producer's form; or a closed enum of forms, against the concept's open forms.
2. **`Rc`**: a chip with signals isn't `Send`. Alternative: `Arc`, an atomic count per take.
3. **The trait's methods**: `before(t)` the value just before `t`; `next_change(t)` the first change at or after
   `t`, which a sample at `t` doesn't see. Alternative: the first instant at which a sample sees another value, a
   picosecond after the change.
4. **A signal keeps its past back to its last revision only**; consumers catch up when they take a revision.
   Alternative: keep earlier signals, so that a consumer reads the past later, as feature 5's slot update would need;
   feature 5 decides it on its measurement.
5. **Changed by value**: a revision to an equal form is none. Alternative: every revision delivers, and a loop of
   models never ends.
6. **The forms**: `Level`, `Constant<T>`, and one level form on a clock's grid, `EdgeList`, of at most 32 edges and
   an optional period; a clock is `Signal<Clock>` of `Constant<Clock>`. Alternative: a form for a frame and one for
   pulses.
7. **`edges_before`**, as feature 3 assigned. Alternative: none, since it is `first_at_or_after(t)` less one where
   edge 0 lies before `t`.
8. **A connection is one output to one input**: a `deliver` function the chip writes, its ends named by their
   targets' bases; the bus delivers after a callback along its target's connections and cascades through the
   consumer's. Alternative: the chip's list of models now (feature 5 adds one for the agenda), naming models, not
   targets; or one function per producer for all its consumers.
9. **A consumer does its work at delivery**, in its method the connection calls; feature 5 measures the delivery
   that only updates state and slot.
10. **Host code revises through `Bus::drive`**, which delivers along every connection; `Bus::new` delivers at
    instant 0. Alternative: inputs made with their producer's signal by the chip's reset, and a drive that names its
    producer.
11. **The core's inputs are in the chip's state** (`CortexMChip::CLOCK`), wired as any model's; `CortexMConfig`
    loses `clock`, `TestMachine::reset` takes it, and the oracle file `u585p.rs` changes. Alternative: the input
    inside `CortexM`, made from `CortexMConfig::clock`, no chip changing, wired by a second mechanism, a chip
    constant naming the output the core reads.
12. **The core's first cycle on a new clock** starts at that clock's first edge at or after the boundary, so a
    `Budget` keeps one anchored clock. Alternative: a first cycle from the boundary to the new clock's next edge,
    shorter than a period, which `Budget` can't hold without a change of its own.
13. **A revision before the last one panics.** Alternative: its instant raised to the last one's.
14. **Public API**: `sim::signal`, `edges_before`, `CortexMConfig`, and `run_until`'s text; **crate interfaces**:
    `Connection`, `Chip::CONNECTIONS`, `Bus::drive`, the delivery texts of `Bus`, `CortexMChip`, and `TestMachine`.
