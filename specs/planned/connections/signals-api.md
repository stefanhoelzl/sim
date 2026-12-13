# Feature 4: the API drafts of signals and the wiring

Superseded (2026-12-13): the human narrowed the milestone to internal connections with change events
([concept](concept.md#decisions)); this note is rewritten for the new scope.

Status: drafts for the human, word for word, of [signals.md](signals.md#public-api)'s public API and crate interfaces.
Milestone: [connections](README.md).

The texts below are what the author builds, word for word as the human agrees them; the examples are doctests, which
the author makes compile without changing their claims. A signal is generic over its form, `Signal<T, F>` with
`F: Waveform<T>` ([Decisions](signals.md#decisions)). Where the design behind a text is explained, it is in
[signals.md](signals.md#how-it-works).

## Public API

### The module sim::signal
`crates/sim/src/signal.rs`:

```rust
//! Signals: what one model produces and others consume, as waveforms known ahead.
//!
//! A [`Signal`] of a value type `T` is a waveform of `T` known ahead: its future as far as its producer knows it. The
//! producer holds it in an [`Output`] and revises it at the instant of one of its operations: the waveform before that
//! instant stays, and a form, a value of a type `F` that implements [`Waveform`], replaces it from that instant on. A
//! consumer holds it in an [`Input`], takes each revision at the instant the producer made it, and evaluates the
//! waveform at its own instants. A sample at an instant sees the value just before it, as a flop samples the value from
//! before its edge: a change at `t` is seen from `t + 1 ps` on, and the order in which models run at one instant
//! changes no result. Every conversion between an instant and a clock's edges is a function of [`crate::time`].
//!
//! A form is a value of fixed size: a revision copies it into the producer's output, and a delivery copies the signal
//! into each consumer's input, so that neither allocates. The form is part of the type: an output and the inputs it
//! reaches name the same `T` and the same `F`, as `Output<Level, EdgeList>` and `Input<Level, EdgeList>`.
//!
//! ```
//! use sim::signal::{Constant, Input, Level, Output, Waveform};
//! use sim::time::Instant;
//!
//! let ps = Instant::from_ps;
//! let mut line: Output<Level, Constant<Level>> = Output::new(Constant(Level::High));
//! let mut input: Input<Level, Constant<Level>> = Input::new(Constant(Level::High));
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
/// own, which the inputs of its consumers name. A form is `Copy`, a value of fixed size that owns no memory elsewhere,
/// so that a revision and a delivery copy it and allocate nothing. A form computes every instant of a clock's edge
/// through [`Clock`](crate::time::Clock), never itself. The two methods agree: the value changes at `t` where a sample
/// at `t + 1 ps` sees another value than a sample at `t`.
///
/// ```
/// use sim::signal::{Level, Waveform};
/// use sim::time::Instant;
///
/// /// A level high from 5 ps on.
/// #[derive(Clone, Copy, Debug, PartialEq)]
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
pub trait Waveform<T>: Copy + Debug + PartialEq + 'static {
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
/// clock's edges from its edge 0. A UART frame, a timer's output, and a trigger's pulses are such lists; an empty list
/// holds `first`, so that an output whose level is sometimes held and sometimes toggles has one form.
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
/// // An empty list holds its level.
/// let held = EdgeList::new(clock, Level::High, &[], None).ok_or("a list")?;
/// assert_eq!((held.before(Instant::from_ps(62_501)), held.next_change(Instant::from_ps(0))), (Level::High, None));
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

/// A waveform of `T` known ahead: a form `F` from the instant of its last revision on, and before that instant the
/// value just before it.
///
/// A signal answers for the instants from its last revision on as its producer made it: a sample at the revision's
/// instant sees the value from before it, and the form's from the next picosecond on. The waveform before the
/// revision was the previous signal's, which each consumer got back when it took the revision ([`Input::take`]).
/// A signal is a value of fixed size, and a copy holds its own form; two signals are equal where their revisions'
/// instants, their values before them, and their forms are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal<T, F> { /* private */ }

impl<T: Copy + Debug + PartialEq + 'static, F: Waveform<T>> Signal<T, F> {
    /// The instant of its last revision; instant 0 for a signal never revised.
    #[must_use]
    pub fn revised_at(&self) -> Instant;
}

/// A producer's output: the signal it produces, which it revises at the instants of its operations.
///
/// A model holds one per signal it produces, in its state; the chip's connections deliver each revision to the
/// inputs of the signal's consumers at the revision's instant. A revision to a form equal to the signal's is none:
/// the waveform from its instant on stays, and no consumer gets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output<T, F> { /* private */ }

impl<T: Copy + Debug + PartialEq + 'static, F: Waveform<T>> Output<T, F> {
    /// The output of the signal of `form` from instant 0, the model's at reset.
    #[must_use]
    pub fn new(form: F) -> Self;
    /// Revises the signal at `at`, the instant of the model's operation: it keeps the value before `at` and takes
    /// `form` from `at` on. Whether it revised: `false` where `form` equals the signal's form.
    ///
    /// # Panics
    /// Where `at` is before the signal's last revision: the past never changes.
    pub fn revise(&mut self, at: Instant, form: F) -> bool;
    /// The signal.
    #[must_use]
    pub const fn signal(&self) -> &Signal<T, F>;
}

/// A consumer's input: its producer's signal, as the consumer took it at the last revision.
///
/// A model holds one per signal it consumes, in its state; it names its producer's value type and form, so that an
/// `Input<Level, EdgeList>` takes only from an `Output<Level, EdgeList>`. At each revision's instant the chip's
/// connection calls the model, which takes the revision ([`Input::take`]): it gets back the signal it had, with which
/// it brings itself up to that instant, and reads the new one from there on. An input that no connection reaches keeps
/// the signal it was made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input<T, F> { /* private */ }

impl<T: Copy + Debug + PartialEq + 'static, F: Waveform<T>> Input<T, F> {
    /// The input of the signal of `form` from instant 0, the model's at reset.
    #[must_use]
    pub fn new(form: F) -> Self;
    /// The output's signal, where this input doesn't hold it yet: the input copies it and gives back the signal it
    /// held; `None` where it holds the output's already.
    pub fn take(&mut self, output: &Output<T, F>) -> Option<Signal<T, F>>;
    /// The signal.
    #[must_use]
    pub const fn signal(&self) -> &Signal<T, F>;
}
```

`Constant<T>` implements `Waveform<T>`, `EdgeList` implements `Waveform<Level>` (by its clock's `edges_before`,
`first_at_or_after`, and `edge`), and `Signal<T, F>` implements `Waveform<T>`.

### Clock::edges_before
After `edges_through` (`time.rs:344`), with two lines more in `Clock`'s example (`:276-277`):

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

### CortexMConfig and CortexM::run_until
**`CortexMConfig`** (`sim-model-cortex-m/src/lib.rs:40-49`) loses `clock`; its doc becomes "The options of a
Cortex-M33; its clock is an input in the chip's state ([`CortexMChip::CLOCK`])." `CortexM`'s example (`:71-114`)
gives `MyChip` a field `clock: Input<Clock, Constant<Clock>>`, made `Input::new(Constant(clock))` of the 160 MHz clock
anchored at 0, and `impl CortexMChip for MyChip { const CLOCK: fn(&Self) -> &Input<Clock, Constant<Clock>> = |c|
&c.clock; }`; its config is `CortexMConfig { vtor: 0, halting_debug: true }`. **`CortexM::run_until`** (`:171-173`):

```rust
    /// Runs the core until `t`: returns the instant it reached, the edge of its cycle count at or after `t` (the
    /// overshoot of the last instruction), or `t` for a stopped core, also one that stops in this run. A sleeping core
    /// spends the time and stays asleep. The core runs on the clock its clock input holds just before the instruction
    /// boundary a run starts at; where the input changes, the run ends at the first boundary after the change, and the
    /// core's first cycle on the new clock starts at that clock's first edge at or after the boundary.
```

## Crate interfaces
Temporary crate interfaces until the public API for building machines, as `Target` is.

### Chip::CONNECTIONS and Connection
**`Chip::CONNECTIONS`** (`memory.rs:343-348`), with a default, so that no chip of today changes, and **`Connection`**,
beside `Target`:

```rust
    /// The connections between the chip's models, none by default. A connection whose `from` or `to` names no
    /// target's base doesn't compile.
    const CONNECTIONS: &'static [Connection<Self::State>] = &[];

/// A connection of a chip: from a producer's output to a consumer's input of the same value type and form, and how
/// the chip delivers a revision along it.
///
/// `deliver` gets the chip's state `S` and the revision's instant and calls the consumer, which takes the revision
/// from its input ([`Input::take`](crate::signal::Input::take)) and answers whether there was one; an output reaches
/// only an input of its own value type and form, since `deliver` doesn't compile otherwise. `from` and `to` name the
/// producer and the consumer by the bases of their targets in [`Chip::TARGETS`], `None` for a model with no target.
/// After a callback of a target, the bus delivers along each connection from it, and after each delivery that took a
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
///     switch: Output<Level, Constant<Level>>,
///     lamp: Input<Level, Constant<Level>>,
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

### Bus
`Bus::new` (`memory.rs:974-984`) adds "and delivers along every connection at instant 0, so that each input starts
with its producer's signal"; `Bus::read` and `Bus::write` (`:1063-1120`) add "After a callback, the bus delivers along
the connections from its target at the access's instant ([`Connection`])"; `Bus::state_mut` adds "A revision made
through it reaches no consumer: host code revises through [`Bus::drive`]". New:

```rust
    /// Host code's operation on the chip at `at`, between runs: `drive` changes the state, revising outputs as a model
    /// does; then the bus delivers along every connection in the description's order, each with the deliveries from
    /// its consumer, at `at`.
    pub fn drive(&mut self, at: Instant, drive: impl FnOnce(&mut C::State));
```

### CortexMChip
In `sim-model-cortex-m`, the bound of `CortexM<C>` in place of `Chip`:

```rust
/// A chip a Cortex-M33 runs on: its state holds the core's inputs, which the chip's connections reach as any model's.
///
/// A temporary crate interface, until the public API for building machines.
pub trait CortexMChip: Chip {
    /// The core's clock input in the chip's state.
    const CLOCK: fn(&Self::State) -> &Input<Clock, Constant<Clock>>;
}
```

### TestMachine
`TestMachine` (`cpu_only.rs:42-46`) is a `CortexMChip`, and `reset(clock: Freq)` makes the state with its clock input
constant at `clock` anchored at 0; `CpuOnly` and `BenchMachine` gain a field `clock: Input<Clock, Constant<Clock>>`,
and `machine_with_clock` (`cpu_only.rs:165-181`) passes its frequency to `reset`.
