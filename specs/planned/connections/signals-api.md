# Feature 4: the API drafts of signals

Status: drafts for the human, word for word, of [signals.md](signals.md#public-api)'s module `sim::signal`.
Milestone: [connections](README.md). The wiring, the bus's texts, and the core are in
[signals-wiring-api.md](signals-wiring-api.md).

The texts below are what the author builds, word for word as the human agrees them; the examples are doctests, which
the author makes compile without changing their claims. Where the design behind a text is explained, it is in
[signals.md](signals.md#how-it-works).

## Public API

### The module sim::signal
`crates/sim/src/signal.rs`:

```rust
//! Signals: the values that one model of a chip produces and others consume.
//!
//! A signal is a value that changes at instants, of one of three value types ([`Value`]): a [`Level`], such as an
//! interrupt line, an enable, or a reset; [`Pulses`], the running count of a trigger's pulses; or a
//! [`Clock`](crate::time::Clock). Its producer holds it in an [`Output`] and sets its value during one of its
//! operations: a bus callback, or its reaction to a change of one of its inputs. The value the output holds when the
//! operation ends is what the chip's connections deliver, at the operation's instant, to the [`Input`] of each consumer
//! and to its reaction, as a [`Change`]: the instant, the value before, and the value after
//! ([`Connect`](crate::memory::Connect)). A value equal to the input's is no change, and no reaction runs. A clock's
//! edges are no changes; only another clock is. A reaction is an operation too: the values it sets are delivered at
//! the same instant, once every reaction to the changes before them has run.
//!
//! A sample at an instant sees the value from just before it, as a flop samples the value from before its edge: a
//! change at `t` is seen from `t + 1 ps` on, so that the order in which models run at one instant changes no result.
//! Every value is `Copy` and of a fixed size, so that a delivery allocates nothing.
//!
//! ```
//! use sim::signal::{Change, Input, Level, Output, Pulses};
//! use sim::time::Instant;
//!
//! // A producer sets its output during an operation; the value at the operation's end is the one delivered.
//! let mut line = Output::new(Level::Low);
//! line.set(Level::High);
//! line.set(!line.value());
//! assert_eq!(Level::from(line), Level::Low);
//! // An input that took no change holds its value from instant 0.
//! let input = Input::new(Level::Low);
//! let reset = Change { at: Instant::from_ps(0), before: Level::Low, after: Level::Low };
//! assert_eq!((input.value(), input.last()), (Level::Low, reset));
//! // Two pulses in one operation are one change, which carries both.
//! let mut trigger = Output::new(Pulses::ZERO);
//! trigger.pulse();
//! trigger.pulse();
//! let change = Change { at: Instant::from_ps(0), before: Pulses::ZERO, after: trigger.value() };
//! assert_eq!(change.pulses(), 2);
//! ```

/// A value type of a signal: [`Level`], [`Pulses`], or [`Clock`](crate::time::Clock), the three this trait is
/// implemented for.
pub trait Value: Copy + Debug + PartialEq + 'static + sealed::Sealed {}

/// A digital level: a line's between two models, such as an interrupt line, an enable, or a reset; a trigger is
/// [`Pulses`]. `!` gives the other; `From<bool>` gives `High` for `true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// Low, 0.
    Low,
    /// High, 1.
    High,
}

/// A trigger's pulses, as a running count: a timer's update into another timer or into a converter, for example.
///
/// A pulse is no level set and cleared, which within one operation would be no change: the producer adds each pulse to
/// its output's count ([`Output::pulse`]), and a change carries how many came since the input's last change
/// ([`Change::pulses`]), two in one operation included. The count wraps at 2^32; fewer pulses than that come between
/// two changes, since each operation that adds one delivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pulses { /* private */ }

impl Pulses {
    /// No pulse: the count at reset.
    pub const ZERO: Self;
    /// The count `n` pulses later, wrapping.
    #[must_use]
    pub const fn after(self, n: u32) -> Self;
    /// The pulses from `earlier` to this count, wrapping.
    #[must_use]
    pub const fn since(self, earlier: Self) -> u32;
}

/// A change of a signal: its instant, the value before it, and the value after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Change<T> {
    /// The instant of the producer's operation that set the value.
    pub at: Instant,
    /// The value the input held before the change.
    pub before: T,
    /// The value from the change on.
    pub after: T,
}

/// A producer's output: the value of the signal it produces, which it sets during its operations.
///
/// A model holds one per signal it produces, in its state. The value it holds when an operation ends is the one the
/// chip's connections deliver, at the operation's instant: a value set and set back within one operation is no
/// change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Output<T> { /* private */ }

impl<T: Value> Output<T> {
    /// The output of `value`, the model's at reset.
    #[must_use]
    pub const fn new(value: T) -> Self;
    /// Sets the value, during one of the model's operations.
    pub fn set(&mut self, value: T);
    /// The value.
    #[must_use]
    pub const fn value(&self) -> T;
}

impl Output<Pulses> {
    /// Adds one pulse to the count, during one of the model's operations.
    pub fn pulse(&mut self);
}

impl Change<Pulses> {
    /// How many pulses came with the change: `after` since `before`.
    #[must_use]
    pub const fn pulses(&self) -> u32;
}

/// A consumer's input: its producer's value as the chip's connection delivered it, and the last change it took.
///
/// A model holds one per signal it consumes, in its state; only the chip's connections change it, and an input that no
/// connection reaches keeps the value it was made with. It knows its past back to its last change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Input<T> { /* private */ }

impl<T: Value> Input<T> {
    /// The input of `value`, the model's at reset: its last change at instant 0, from `value` to `value`.
    #[must_use]
    pub const fn new(value: T) -> Self;
    /// The value after the last change.
    #[must_use]
    pub const fn value(&self) -> T;
    /// The last change the input took; [`Input::new`]'s, where it took none.
    #[must_use]
    pub const fn last(&self) -> Change<T>;
    /// The value a sample at `t` sees, the value just before `t`: the value after the last change for a `t` after its
    /// instant, else the value the input held before that instant, before every change at it.
    #[must_use]
    pub fn sample(&self, t: Instant) -> T;
}
```

`Level`, `Pulses`, and `Clock` implement `Value` and `From<Output<T>>` of their own type, which gives the output's
value; `Level` implements `Not` and `From<bool>`.
