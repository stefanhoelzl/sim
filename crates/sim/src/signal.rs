//! Signals: the values that one model of a chip produces and others consume.
//!
//! A signal is a value that changes at instants, of a value type ([`Value`]): [`Digital`], a line between two models,
//! such as an interrupt line, an enable, a trigger, or a clock; or, at a net, what a pad does to it ([`PadOutput`]) and
//! what it gives its pads ([`PadInput`]). Its producer holds its signals in its [`Outputs`] and
//! sets one during one of its operations: a bus callback, its wake-up at the instant of its slot in the chip's agenda
//! ([`Model`](crate::memory::Model)), or its reaction to a change of one of its inputs. The value a line holds when the
//! operation ends is what the chip's connections deliver, at the operation's instant, to the [`Input`] of each consumer
//! and to its reaction, as a [`Change`]: the instant, the signal before, and the signal after
//! ([`Connection`](crate::memory::Connection)). A signal equal to the input's is no change, and no reaction runs. The
//! edges that a signal has ahead, a clock's or a pulse's, are no changes; only another signal is. A reaction is an
//! operation too: the values it sets are delivered at the same instant, once every reaction to the changes before them
//! has run.
//!
//! A consumer of a clock counts its rises with [`Edges`], and wakes at them through its slot in the chip's agenda.
//!
//! A pin of the chip and a pin of an external model meet at a [`Net`], each by a [`Pad`]: it turns a model's digital
//! signal into what the pin does to the net, and what the net carries, a digital signal or a voltage ([`Waveform`]), into
//! a level.
//!
//! A sample at an instant sees the level from just before it, as a flop samples the value from before its edge: a
//! change at `t` is seen from `t + 1 ps` on, so that the order in which models run at one instant changes no result.
//! Every value is `Copy` and of a fixed size, so that a delivery allocates nothing.
//!
//! ```
//! use sim::signal::{Change, Digital, Input, Level, Outputs};
//! use sim::time::{Clock, CycleAt, Freq, Instant};
//!
//! let ps = Instant::from_ps;
//! // A producer sets a line during an operation; the value at the operation's end is the one delivered.
//! let mut outs = Outputs::<Digital, 2>::new([Digital::LOW; 2]);
//! outs.set(0, Digital::HIGH);
//! outs.set(0, Digital::LOW);
//! assert_eq!(outs.values(), [Digital::LOW, Digital::LOW]);
//! // An input that took no change holds its value from instant 0.
//! let input = Input::new(Digital::LOW);
//! let reset = Change { at: ps(0), before: Digital::LOW, after: Digital::LOW };
//! assert_eq!((input.sample(ps(9)), input.last()), (Level::Low, reset));
//! // A trigger is a pulse, high for one cycle: an edge for a consumer that takes the change at its start.
//! let clock = Clock::new(Freq::from_hz(48_000_000)?, ps(0));
//! let change = Change { at: ps(62_500), before: Digital::LOW, after: Digital::pulse(clock, CycleAt::new(3)) };
//! assert_eq!(change.edge(), Some(Level::High));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod analog;
mod digital;
mod pad;

use core::fmt::Debug;
use core::hash::{Hash, Hasher};
use core::num::NonZeroU64;
use core::ops::Not;

pub use analog::{Analog, Waveform};
pub use digital::{Digital, Rises, Word};
pub use pad::{MicroVolts, Net, Pad, PadInput, PadOutput, Pull};

use crate::time::{AccessInstant, Clock, CoreClock, CycleAt, Instant, Ratio};
use digital::Counted;

/// A value type of a signal: [`Digital`], and at a net [`PadOutput`] and [`PadInput`], which this trait is implemented
/// for alone.
pub trait Value: Copy + Debug + PartialEq + 'static + sealed::Sealed {}

/// What a producer's outputs are to the bus: [`Outputs`] and [`PinOutputs`], which this trait is implemented for alone.
pub trait OutputSet: 'static + sealed::Marked {}

/// Outputs that have lines of the value type `T`: [`Outputs`] of one type, [`PinOutputs`] of two, each numbered from 0.
/// The value type of a connection's consumer picks the kind of line.
pub trait Carries<T: Value>: OutputSet + sealed::Lines<T> {
    /// How many lines of the type it holds.
    const LINES: usize;
}

/// The seals of [`Value`], [`OutputSet`], [`Carries`], [`NetOf::Net`](crate::memory::NetOf::Net), and [`When`]: traits
/// no other crate can name.
pub(crate) mod sealed {
    use super::{Change, Input, Marks, Outputs, PadInput, PadOutput};
    use crate::time::Instant;

    /// Implemented by [`Instant`] and [`AccessInstant`](super::AccessInstant) alone.
    pub trait When: Copy + Into<Instant> {
        /// The count of `edges` then.
        fn count(self, edges: &super::Edges) -> u64;
    }

    /// A value of a signal.
    pub trait Sealed: Sized {
        /// [`Input::take`] of `input`.
        fn take(input: &mut Input<Self>, value: &Self, at: Instant) -> bool
        where
            Self: super::Value,
        {
            input.take_whole(value, at)
        }

        /// `change` where it is from a level to a level; none for any other, whose copy is whole.
        #[inline]
        fn levels(_: &Change<Self>) -> Option<Change<Self>> {
            None
        }
    }

    /// The outputs of a producer.
    pub trait Marked {
        /// The marks of the lines set since the last delivery.
        fn marked(&mut self) -> Marks<'_>;
    }

    /// The lines of a producer, of the values `T`.
    pub trait Lines<T> {
        /// The mark of the type's line 0; its other lines' follow.
        const FIRST: usize;
        /// The value of line `line`.
        fn line(&self, line: usize) -> &T;
    }

    /// A net of any count of pads, as its connections reach it: a [`Net`](super::Net).
    pub trait AnyNet: 'static {
        /// The count of its pads.
        const PADS: usize;
        /// The input of pad `pad`.
        fn pad(&mut self, pad: usize) -> &mut Input<PadOutput>;
        /// What it gives its pads.
        fn line(&mut self) -> &mut Outputs<PadInput, 1>;
        /// The reaction to a change of one of its pads at `at`.
        fn on_change(&mut self, at: Instant);
    }
}

/// A digital level, a [`Digital`]'s at an instant. `!` gives the other; `From<bool>` gives `High` for `true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// Low, 0.
    Low,
    /// High, 1.
    High,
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

impl Change<Digital> {
    /// The level to which the change itself moves the line, `None` where it doesn't: how an edge input, such as a
    /// trigger, a pin, or an interrupt line, sees a change.
    ///
    /// An edge of the signal before the change at its very instant is that signal's, and the change starts from the
    /// level after it.
    #[must_use]
    #[inline]
    pub fn edge(&self) -> Option<Level> {
        let after = self.after.level_from(self.at);
        (self.before.level_from(self.at) != after).then_some(after)
    }
}

/// A model's outputs, `N` lines, with a mark per line set since the last delivery; `W` words of 64 marks hold `N`.
///
/// A model holds one, in its state, for all the signals it produces, and sets its lines during its operations; a model
/// that drives pads too holds a [`PinOutputs`]. The value a line holds when an operation ends is the one the chip's
/// connections deliver, at the operation's instant: a value set and set back within one operation is no change. Two are
/// equal where their values are, whatever their marks.
#[derive(Clone, Debug)]
pub struct Outputs<T, const N: usize, const W: usize = 1> {
    values: [T; N],
    /// Bit `k` of word `w`: line `64 w + k` was set since the last delivery (specs/architecture/signals.md,
    /// "Decisions").
    marks: [MarkWord; W],
}

/// The marks of 64 lines, the lowest first, as the bytes that [`Marks`] reads them by.
type MarkWord = [u8; 8];

/// Marks line `line` in `marks`.
#[inline]
const fn mark(marks: &mut [MarkWord], line: usize) {
    let word = &mut marks[line / 64];
    *word = (u64::from_le_bytes(*word) | 1 << (line % 64)).to_le_bytes();
}

/// The one byte of a word of marks that has every line of `mask`, and those lines in it; `None` where they lie in more.
///
/// The compiler stores the mark of a constant line as that line's byte alone, and the host has no quick way from there
/// to a load of the whole word in the delivery right after it, which waits until the store is in the host's cache
/// (specs/architecture/signals.md, "Decisions").
#[inline]
fn one_byte(mask: u64) -> Option<(usize, u8)> {
    let byte = mask.trailing_zeros() / 8 % 8;
    let lines = u8::try_from(mask >> (8 * byte)).ok()?;
    Some((byte as usize, lines))
}

/// The marks of a producer's outputs, a bit per line set since the last delivery: the bus's.
#[derive(Debug)]
pub struct Marks<'a>(&'a mut [MarkWord]);

impl Marks<'_> {
    /// Whether a line of `mask` in word `word` is marked.
    #[inline]
    pub(crate) fn any(&self, word: usize, mask: u64) -> bool {
        self.0.get(word).is_some_and(|marks| {
            if let Some((byte, lines)) = one_byte(mask) {
                marks[byte] & lines != 0
            } else {
                u64::from_le_bytes(*marks) & mask != 0
            }
        })
    }

    /// The marked lines of `mask` in word `word`, whose marks go.
    #[inline]
    pub(crate) fn take(&mut self, word: usize, mask: u64) -> u64 {
        // #[gamma::skip(literal.int_increment, reason = "the bus takes no word past the marks: a connection's line is one of the outputs")]
        self.0.get_mut(word).map_or(0, |marks| {
            if let Some((byte, lines)) = one_byte(mask) {
                let taken = marks[byte] & lines;
                marks[byte] ^= taken;
                u64::from(taken) << (8 * byte)
            } else {
                let all = u64::from_le_bytes(*marks);
                *marks = (all & !mask).to_le_bytes();
                all & mask
            }
        })
    }

    /// Every mark goes.
    // #[gamma::skip(fn_value.unit, reason = "a stale mark commits an input that didn't change, which delivers nothing")]
    pub(crate) fn clear(&mut self) {
        // #[gamma::skip(stmt.delete_call, reason = "a stale mark commits an input that didn't change, which delivers nothing")]
        self.0.fill([0; 8]);
    }

    /// The address of the marks, by which two connections reach one producer's.
    pub(crate) const fn address(&self) -> *const MarkWord {
        self.0.as_ptr()
    }
}

impl<T: PartialEq, const N: usize, const W: usize> PartialEq for Outputs<T, N, W> {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

impl<T: Eq, const N: usize, const W: usize> Eq for Outputs<T, N, W> {}

impl<T: Hash, const N: usize, const W: usize> Hash for Outputs<T, N, W> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.values.hash(state);
    }
}

impl<T: Value, const N: usize, const W: usize> Outputs<T, N, W> {
    /// The outputs of `values`, the model's at reset, none marked. More lines than `W` words of 64 marks hold don't
    /// compile.
    #[must_use]
    pub const fn new(values: [T; N]) -> Self {
        // compile-time: each line has a mark, so that a set line is delivered (specs/architecture/signals.md,
        // "Decisions").
        const {
            assert!(
                N <= 64 * W,
                "a model's outputs have a mark each: 64 per word"
            );
        }
        Self {
            values,
            marks: [[0; 8]; W],
        }
    }

    /// Sets line `line` to `value`, during one of the model's operations, and marks it.
    ///
    /// # Panics
    ///
    /// For a `line` at or past `N`.
    #[inline]
    pub const fn set(&mut self, line: usize, value: T) {
        // invariant-not-enforced: output-changes-by-set (specs/architecture/signals.md): only this mark tells the bus
        // that the line's value may have changed; an `Outputs` replaced in place has none.
        self.values[line] = value;
        mark(&mut self.marks, line);
    }

    /// The values, by line.
    #[must_use]
    pub const fn values(&self) -> &[T] {
        &self.values
    }

    /// The marks of the lines set since the last delivery: the bus's.
    pub const fn marks(&mut self) -> Marks<'_> {
        Marks(&mut self.marks)
    }
}

impl<T: Value, const N: usize, const W: usize> sealed::Lines<T> for Outputs<T, N, W> {
    const FIRST: usize = 0;

    #[inline]
    fn line(&self, line: usize) -> &T {
        &self.values[line]
    }
}

impl<T: Value, const N: usize, const W: usize> sealed::Marked for Outputs<T, N, W> {
    #[inline]
    fn marked(&mut self) -> Marks<'_> {
        self.marks()
    }
}

impl<T: Value, const N: usize, const W: usize> OutputSet for Outputs<T, N, W> {}

impl<T: Value, const N: usize, const W: usize> Carries<T> for Outputs<T, N, W> {
    const LINES: usize = N;
}

/// The outputs of a model with both kinds: `N` signals into the chip and `M` pads to nets, each numbered from 0, with a
/// mark per line set since the last delivery; `W` words of 64 marks hold `N + M`.
///
/// It is to a model with pins what [`Outputs`] is to any other: a model holds one, and a value set and set back within
/// one operation is no change. Two are equal where their values are, whatever their marks.
///
/// ```
/// use sim::signal::{Digital, MicroVolts, Pad, PinOutputs, Pull};
///
/// let pad = Pad::new(MicroVolts::from_mv(3_300), MicroVolts::from_mv(1_650));
/// let mut outs = PinOutputs::<1, 2>::new([Digital::LOW], [pad.release(Pull::None); 2]);
/// outs.set_signal(0, Digital::HIGH);
/// outs.set_pad(1, pad.drive(Digital::LOW));
/// assert_eq!(outs.signals(), [Digital::HIGH]);
/// assert_eq!(outs.pads(), [pad.release(Pull::None), pad.drive(Digital::LOW)]);
/// ```
#[derive(Clone, Debug)]
pub struct PinOutputs<const N: usize, const M: usize, const W: usize = 1> {
    signals: [Digital; N],
    pads: [PadOutput; M],
    /// The marks as in [`Outputs`], the signals' first, then the pads'.
    marks: [MarkWord; W],
}

impl<const N: usize, const M: usize, const W: usize> PinOutputs<N, M, W> {
    /// The outputs of `signals` and `pads`, the model's at reset, none marked. More of both than `W` words of 64 marks
    /// hold don't compile.
    #[must_use]
    pub const fn new(signals: [Digital; N], pads: [PadOutput; M]) -> Self {
        // compile-time: each line has a mark, so that a set line is delivered (specs/architecture/signals.md,
        // "Decisions").
        const {
            assert!(
                N + M <= 64 * W,
                "a model's outputs have a mark each: 64 per word"
            );
        }
        Self {
            signals,
            pads,
            marks: [[0; 8]; W],
        }
    }

    /// Sets signal `line` to `value`, during one of the model's operations, and marks it.
    ///
    /// # Panics
    ///
    /// For a `line` at or past `N`.
    #[inline]
    pub const fn set_signal(&mut self, line: usize, value: Digital) {
        // invariant-not-enforced: output-changes-by-set (specs/architecture/signals.md): as `Outputs::set`.
        self.signals[line] = value;
        mark(&mut self.marks, line);
    }

    /// Sets what pad `pad` does to its net to `value`, during one of the model's operations, and marks it.
    ///
    /// # Panics
    ///
    /// For a `pad` at or past `M`.
    #[inline]
    pub const fn set_pad(&mut self, pad: usize, value: PadOutput) {
        // invariant-not-enforced: output-changes-by-set (specs/architecture/signals.md): as `Outputs::set`.
        self.pads[pad] = value;
        mark(&mut self.marks, N + pad);
    }

    /// The signals, by line.
    #[must_use]
    pub const fn signals(&self) -> &[Digital] {
        &self.signals
    }

    /// What each pad does to its net.
    #[must_use]
    pub const fn pads(&self) -> &[PadOutput] {
        &self.pads
    }
}

impl<const N: usize, const M: usize, const W: usize> PartialEq for PinOutputs<N, M, W> {
    fn eq(&self, other: &Self) -> bool {
        self.signals == other.signals && self.pads == other.pads
    }
}

impl<const N: usize, const M: usize, const W: usize> Eq for PinOutputs<N, M, W> {}

impl<const N: usize, const M: usize, const W: usize> Hash for PinOutputs<N, M, W> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.signals, self.pads).hash(state);
    }
}

impl<const N: usize, const M: usize, const W: usize> sealed::Lines<Digital>
    for PinOutputs<N, M, W>
{
    const FIRST: usize = 0;

    #[inline]
    fn line(&self, line: usize) -> &Digital {
        &self.signals[line]
    }
}

impl<const N: usize, const M: usize, const W: usize> sealed::Lines<PadOutput>
    for PinOutputs<N, M, W>
{
    const FIRST: usize = N;

    #[inline]
    fn line(&self, line: usize) -> &PadOutput {
        &self.pads[line]
    }
}

impl<const N: usize, const M: usize, const W: usize> sealed::Marked for PinOutputs<N, M, W> {
    #[inline]
    fn marked(&mut self) -> Marks<'_> {
        Marks(&mut self.marks)
    }
}

impl<const N: usize, const M: usize, const W: usize> OutputSet for PinOutputs<N, M, W> {}

impl<const N: usize, const M: usize, const W: usize> Carries<Digital> for PinOutputs<N, M, W> {
    const LINES: usize = N;
}

impl<const N: usize, const M: usize, const W: usize> Carries<PadOutput> for PinOutputs<N, M, W> {
    const LINES: usize = M;
}

/// A consumer's input: its producer's signal as the chip's connection delivered it, and the last change it took.
///
/// A model holds one per signal it consumes, in its state; only the chip's connections change it, and an input that no
/// connection reaches keeps the value it was made with. It knows its past back to its last change, and the whole signal
/// before that change. Two inputs are equal where their last changes and the signals before them are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Input<T> {
    /// The last change.
    last: Change<T>,
    /// The signal before every change at the last change's instant.
    earlier: T,
}

impl<T: Value> Input<T> {
    /// The input of `value`, the model's at reset: its last change at instant 0, from `value` to `value`.
    #[must_use]
    pub const fn new(value: T) -> Self {
        Self {
            last: Change {
                at: Instant::from_ps(0),
                before: value,
                after: value,
            },
            earlier: value,
        }
    }

    /// The signal after the last change, a copy; [`Input::signal`] is it in place.
    #[must_use]
    pub const fn value(&self) -> T {
        self.last.after
    }

    /// The signal after the last change, in place.
    #[must_use]
    pub const fn signal(&self) -> &T {
        &self.last.after
    }

    /// The last change the input took; [`Input::new`]'s, where it took none.
    #[must_use]
    pub const fn last(&self) -> Change<T> {
        self.last
    }

    /// The last change, in place.
    pub(crate) const fn last_ref(&self) -> &Change<T> {
        &self.last
    }

    /// The signal before every change at the last change's instant, in place.
    pub(crate) const fn earlier(&self) -> &T {
        &self.earlier
    }

    /// Takes `value` at `at` where it differs from the input's: whether it did. The bus's, through a connection
    /// (`changes-in-order`: `at` is at or after the last change's instant).
    #[inline]
    pub(crate) fn take(&mut self, value: &T, at: Instant) -> bool {
        T::take(self, value, at)
    }

    /// [`Input::take`] of any value.
    fn take_whole(&mut self, value: &T, at: Instant) -> bool {
        // Compared and copied in place: a signal copied out first costs a move per field, twice.
        let last = &mut self.last;
        if *value == last.after {
            return false;
        }
        if at != last.at {
            self.earlier = last.after;
        }
        last.before = last.after;
        last.after = *value;
        last.at = at;
        true
    }
}

impl Input<Digital> {
    /// The [`Level`] that a sample at `t` sees, the one just before `t`: of the signal after the last change for a `t`
    /// after its instant, else of the signal the input held before that instant, before every change at it.
    #[must_use]
    pub fn sample(&self, t: Instant) -> Level {
        if t > self.last.at {
            self.last.after.level_before(t)
        } else {
            self.earlier.level_before(t)
        }
    }
}

impl sealed::Sealed for Digital {
    /// A change from a level to a level, as most are, compares and copies the levels, two of a signal's 64 bytes.
    #[inline]
    fn take(input: &mut Input<Self>, value: &Self, at: Instant) -> bool {
        let last = &mut input.last;
        let (Some(before), Some(after)) = (last.after.held(), value.held()) else {
            return input.take_whole(value, at);
        };
        if before == after {
            return false;
        }
        let before = Self::hold(before);
        if at != last.at {
            input.earlier = before;
        }
        *last = Change {
            at,
            before,
            after: Self::hold(after),
        };
        true
    }

    #[inline]
    fn levels(change: &Change<Self>) -> Option<Change<Self>> {
        let (Some(before), Some(after)) = (change.before.held(), change.after.held()) else {
            return None;
        };
        Some(Change {
            at: change.at,
            before: Self::hold(before),
            after: Self::hold(after),
        })
    }
}

impl Value for Digital {}

/// The other level.
impl Not for Level {
    type Output = Self;

    fn not(self) -> Self {
        match self {
            Self::Low => Self::High,
            Self::High => Self::Low,
        }
    }
}

/// `High` for `true`, `Low` for `false`.
impl From<bool> for Level {
    fn from(high: bool) -> Self {
        if high { Self::High } else { Self::Low }
    }
}

/// The rises of a clock input counted from a start, across the clock's changes.
///
/// By them a consumer of a clock wakes at edge `n` of the count ([`Edges::at`]) or every `k` edges ([`Edges::every`]),
/// through its slot in the chip's agenda.
///
/// An edge here is a rise of the signal: a level has none, and a signal that ends has as many as it says. The count is
/// of the edges whose instants lie after the start. A change of the clock at `c` ([`Edges::change`]) keeps the edges
/// counted at or before `c` on the clock before it, and counts the edges after `c` on the clock after it, on that
/// clock's own grid: a timer on a switched clock counts the old clock's edges up to the switch and the new one's after
/// it. A jump of the level at the change is no edge. An instant is its edge's instant, the exact value rounded up
/// ([`Clock`]). A change divides once; the instant of an edge of the count multiplies.
///
/// ```
/// use core::num::NonZeroU64;
/// use sim::signal::{Change, Digital, Edges};
/// use sim::time::{Clock, Freq, Instant};
///
/// let ps = Instant::from_ps;
/// let mhz48 = Digital::clock(Clock::new(Freq::from_hz(48_000_000)?, ps(0)));
/// // A timer started at 1 000 ps on 48 MHz, an edge every 20 833 1/3 ps from 0: its first edge at 20 834 ps.
/// let mut edges = Edges::new(mhz48, ps(1_000));
/// assert_eq!((edges.at(1), edges.at(3)), (Some(ps(20_834)), Some(ps(62_500))));
/// assert_eq!((edges.count(ps(62_499)), edges.count(ps(62_500))), (2, 3));
/// // Every 2 edges: the first after 41 667 ps whose number is even, edge 4.
/// let two = NonZeroU64::new(2).ok_or("2 is not 0")?;
/// assert_eq!(edges.every(two, ps(41_667)), Some(ps(83_334)));
/// // At 50 000 ps the clock switches to 120 MHz, an edge every 8 333 1/3 ps from 0: two edges counted on 48 MHz, then
/// // 120 MHz's after 50 000 ps, its edge 6 at 50 000 ps not among them.
/// let mhz120 = Digital::clock(Clock::new(Freq::from_hz(120_000_000)?, ps(0)));
/// edges.change(Change { at: ps(50_000), before: mhz48, after: mhz120 });
/// assert_eq!((edges.count(ps(50_000)), edges.at(2), edges.at(3)), (2, None, Some(ps(58_334))));
/// assert_eq!(edges.every(two, ps(50_000)), Some(ps(66_667)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy)]
pub struct Edges {
    /// The rises of the signal since the last change, or since the start.
    rises: Counted,
    /// How many of `rises` lie at or before the last change, or the start: the number of the first one counted.
    first: u64,
    /// The edges counted at or before the last change.
    counted: u64,
    /// The instant of the last change, or of the start.
    since: Instant,
    /// The constants of the core's clock that asks, which [`Edges::count`] answers from at an access: derived, and no part
    /// of the count's value.
    constants: Constants,
}

/// The constants by which a count is asked at the cycles of one stretch of a core's clock: at cycle `n` it is `base` and
/// the ratio's edges, modulo 2^64.
#[derive(Clone, Copy, Debug)]
struct Constants {
    /// The whole picoseconds of the stretch's edge 0, all that the bus compares; [`Constants::NEVER`] for none.
    edge_0: u64,
    /// The stretch's [`CoreClock::period`], which with `edge_0` is the stretch where it is above 0, for a ratio of one to
    /// one, `n` edges in `n` cycles; [`CoreClock::NO_PERIOD`] where the constants answer no access so.
    period: u64,
    base: u64,
    ratio: Ratio,
    /// The stretch; `None` where the count goes by the instant ([`Edges::follow`]), or for none.
    core: Option<CoreClock>,
}

impl Constants {
    /// The last picosecond: a stretch from there on has no access but at it.
    const NEVER: u64 = u64::MAX;

    /// Those of no stretch.
    const NONE: Self = Self::none(Self::NEVER);

    /// Those of a stretch from `edge_0` whose accesses go by the instant.
    const fn none(edge_0: u64) -> Self {
        Self {
            edge_0,
            period: CoreClock::NO_PERIOD,
            base: 0,
            ratio: Ratio::ONE_TO_ONE,
            core: None,
        }
    }

    /// The count at the stretch's cycle `n`.
    #[inline]
    fn count(&self, n: CycleAt) -> u64 {
        self.base.wrapping_add(self.ratio.through(n))
    }
}

/// When a count is asked for: an [`Instant`], or an access's, [`AccessInstant`]. No other type is one.
pub trait When: sealed::When {}

impl When for Instant {}
impl When for AccessInstant<'_> {}

impl sealed::When for Instant {
    #[inline]
    fn count(self, edges: &Edges) -> u64 {
        edges.count_at(self)
    }
}

impl sealed::When for AccessInstant<'_> {
    #[inline]
    fn count(self, edges: &Edges) -> u64 {
        // #[gamma::skip(cond.always_false, reason = "the fast path, whose general path gives the same")]
        if edges.is_one_to_one_at(self) {
            return edges.constants.base.wrapping_add(self.cycle().get());
        }
        edges.count_by_value(self)
    }
}

/// By the counting alone, the constants of a core's clock apart.
impl PartialEq for Edges {
    fn eq(&self, other: &Self) -> bool {
        self.counting() == other.counting()
    }
}

impl Eq for Edges {}

/// As the equality, so that equal counts show alike.
impl Debug for Edges {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Edges")
            .field("rises", &self.rises)
            .field("first", &self.first)
            .field("counted", &self.counted)
            .field("since", &self.since)
            .finish_non_exhaustive()
    }
}

/// As the equality.
impl Hash for Edges {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.counting().hash(state);
    }
}

impl Edges {
    /// The edges of `signal` after `start`, none counted.
    #[must_use]
    pub fn new(signal: Digital, start: Instant) -> Self {
        Self::on(&signal, start, 0)
    }

    /// The edges of `signal` after `since`, `counted` before them.
    fn on(signal: &Digital, since: Instant, counted: u64) -> Self {
        let rises = Counted::of(signal);
        Self {
            first: rises.through(since),
            rises,
            counted,
            since,
            constants: Constants::NONE,
        }
    }

    /// The edges counted whose instants lie at or before `t`, a `t` at or after the last change: the count keeps no
    /// edge from before it. A debug build panics for a `t` before it.
    ///
    /// In a callback `t` is the access's instant as it is, `edges.count(access.instant())`.
    #[must_use]
    #[inline]
    pub fn count(&self, t: impl When) -> u64 {
        // invariant-not-enforced: count-after-change (specs/architecture/agenda.md): the count keeps no edge from
        // before the last change.
        debug_assert!(
            Into::<Instant>::into(t) >= self.since,
            "Edges::count takes an instant at or after the last change"
        );
        t.count(self)
    }

    /// The count at the instant `t`.
    fn count_at(&self, t: Instant) -> u64 {
        self.counted + (self.rises.through(t) - self.first)
    }

    /// The count at an access of any core: by the constants where their stretch is the access's, the whole value
    /// compared, else at its instant.
    #[inline(never)]
    fn count_by_value(&self, at: AccessInstant<'_>) -> u64 {
        // #[gamma::skip(cond.always_false, reason = "the count at the cycle's instant is that by the constants: it only costs")]
        if self
            .constants
            .core
            .as_ref()
            .is_some_and(|core| core.is(at.core()))
        {
            self.constants.count(at.cycle())
        } else {
            // By its instant goes an access before the bus made the constants of its stretch, one where the clocks' pair
            // has none, and one at an `Instant`, a master's transfer or host code's, which never has any. Measured: without the hint, sigbench-periodic +0.2 %, by the registers of a count so.
            // #[gamma::skip(stmt.delete_call, reason = "a hint to the compiler: it only costs")]
            core::hint::cold_path();
            self.count_at(at.into())
        }
    }

    /// Whether the count's constants are of the access's stretch and one to one with it, so that [`Edges::count`] adds the
    /// cycle to `base`, with no call. Two words are the stretch where its period and edge 0 are both whole picoseconds;
    /// for any other the core's `period` is 0, no constants'.
    #[inline]
    pub(crate) fn is_one_to_one_at(&self, at: AccessInstant<'_>) -> bool {
        let (made, core) = (&self.constants, at.core());
        made.period == core.period() && made.edge_0 == core.edge_0()
    }

    /// Before a callback at `at` that asks the count: the constants of the access's stretch, where the count's are of a
    /// stretch from another picosecond, or none. One from the same picosecond keeps them, and [`Edges::count`], which
    /// compares the whole value, answers its accesses by the instant.
    #[inline]
    pub(crate) fn follow_at(&mut self, at: AccessInstant<'_>) {
        if !self.is_followed_at(at) {
            self.reach(at);
        }
    }

    /// Whether the count's constants, or that it has none, are of a stretch from the picosecond of the access's, so that
    /// [`Edges::follow_at`] does nothing.
    #[inline]
    pub(crate) fn is_followed_at(&self, at: AccessInstant<'_>) -> bool {
        self.constants.edge_0 == at.core().edge_0()
    }

    /// [`Edges::follow_at`] at an access of a stretch from another picosecond. None are made at an [`Instant`]'s
    /// access, host code's, which would keep them from a core that starts at instant 0.
    #[cold]
    #[inline(never)]
    fn reach(&mut self, at: AccessInstant<'_>) {
        if *at.core() != CoreClock::PICOSECONDS {
            self.follow(at.core());
        }
    }

    /// Makes the constants of the stretch `core`. A crate interface.
    ///
    /// Before edge 0 of the count's clock the count stands still and the ratio doesn't, so the constants must hold for
    /// every access of the stretch, on whatever core: only a clock whose edge 0 lies at or before the stretch's has any,
    /// and only an endless one. The rises of a level, a word, or a clock that ends are counted by the instant.
    /// A count whose clock starts in the middle of a stretch goes by the instant until the core's clock next changes; on
    /// a chip that starts a peripheral's clock source after the core's last change, for good.
    #[doc(hidden)]
    pub fn follow(&mut self, core: &CoreClock) {
        let started = |clock: &Clock| {
            let zero = clock.edge(CycleAt::ZERO);
            zero.is_some_and(|zero| zero.as_ps() <= core.edge_0())
        };
        let clock = self.rises.endless().filter(started);
        let ratio = clock.and_then(|clock| Ratio::of(core.clock(), clock));
        self.constants = match ratio {
            None => Constants::none(core.edge_0()),
            Some((ratio, whole)) => Constants {
                edge_0: core.edge_0(),
                period: match core.period() {
                    period if period > 0 && ratio.is_one_to_one() => period,
                    _ => CoreClock::NO_PERIOD,
                },
                // The count at an access is `counted` and the edges from `first` through the last one at or before it,
                // whose number is `whole` and the ratio's; so many, and one.
                base: (self.counted.wrapping_add(whole))
                    .wrapping_add(1)
                    .wrapping_sub(self.first),
                ratio,
                core: Some(*core),
            },
        };
    }

    /// The stretch whose constants the count has: the bus's tests' seam.
    #[cfg(test)]
    pub(crate) const fn stretch(&self) -> Option<CoreClock> {
        self.constants.core
    }

    /// What the count is, without the constants that derive from it and a core's clock.
    const fn counting(&self) -> (Counted, u64, u64, Instant) {
        (self.rises, self.first, self.counted, self.since)
    }

    /// The instant of edge `n` of the count, the `n`-th edge after the start: at edge `n`. `None` for an edge counted
    /// at or before the last change, edge 0 among them, or past the last instant or the last edge.
    #[must_use]
    pub fn at(&self, n: u64) -> Option<Instant> {
        let after = n.checked_sub(self.counted)?.checked_sub(1)?;
        self.rises.at(self.first.checked_add(after)?)
    }

    /// The instant of the first edge after `t` whose number in the count is a multiple of `k`: every `k` edges. `None`
    /// past the last instant or the last edge.
    #[must_use]
    pub fn every(&self, k: NonZeroU64, t: Instant) -> Option<Instant> {
        let k = k.get();
        self.at((self.count(t) / k).saturating_add(1).saturating_mul(k))
    }

    /// Goes on with the rises of the signal after the change that lie after its instant: a switch of clocks makes none.
    /// The edges at or before the instant stay counted on the signal before it.
    pub fn change(&mut self, change: Change<Digital>) {
        *self = Self::on(&change.after, change.at, self.count(change.at));
    }
}

#[cfg(test)]
mod tests {
    use super::sealed::Sealed as _;
    use super::{Digital, Input, Level, Outputs};
    use crate::time::{Clock, CycleAt, Freq, Instant};

    /// Two outputs are equal where their values are, and hash alike: the marks of the lines set take no part.
    #[test]
    fn equal_values_are_equal_and_hash_alike_whatever_their_sets() {
        let mut set = Outputs::<Digital, 1>::new([Digital::LOW]);
        set.set(0, Digital::LOW);
        let fresh = Outputs::<Digital, 1>::new([Digital::LOW]);
        assert_eq!((&set, hash_of(&set)), (&fresh, hash_of(&fresh)));
        assert!(set.marks().any(0, 1) && !set.marks().any(0, 2));
        assert_eq!((set.marks().take(0, 3), set.marks().take(0, 3)), (1, 0));
    }

    /// The bus takes the marked lines of a mask and no others, whether the mask's lines lie in one byte of the marks or in
    /// more, and the marks of the others stay.
    #[test]
    fn the_marks_of_a_mask_s_lines_are_taken_alone() {
        let marked = [0, 7, 8, 20, 63, 64, 127];
        let set = [1 | 1 << 7 | 1 << 8 | 1 << 20 | 1 << 63, 1 | 1 << 63];
        let masks = [
            0,
            1,
            0x80,
            0xFF,
            0x180,
            0xFF00,
            0x1F_0000,
            0xF0_0100,
            1 << 63,
            3 << 62,
            u64::MAX,
        ];
        for (lines, word) in masks.into_iter().flat_map(|lines| [(lines, 0), (lines, 1)]) {
            let mut outs = Outputs::<Digital, 128, 2>::new([Digital::LOW; 128]);
            for line in marked {
                outs.set(line, Digital::HIGH);
            }
            let mut bus = outs.marks();
            assert_eq!(bus.any(word, lines), set[word] & lines != 0, "{lines:#x}");
            assert_eq!(bus.take(word, lines), set[word] & lines, "{lines:#x}");
            assert!(!bus.any(word, lines), "{lines:#x}");
            assert_eq!(bus.take(word, u64::MAX), set[word] & !lines, "{lines:#x}");
            assert_eq!(bus.take(1 - word, u64::MAX), set[1 - word], "{lines:#x}");
        }
    }

    /// The hash of `value` by the standard hasher.
    fn hash_of(value: &impl core::hash::Hash) -> u64 {
        use core::hash::Hasher;
        let mut hasher = std::hash::DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    /// Outputs of other values are unequal and hash apart.
    #[test]
    fn outputs_of_other_values_are_unequal_and_hash_apart() {
        let (low, high) = (
            Outputs::<Digital, 1>::new([Digital::LOW]),
            Outputs::<Digital, 1>::new([Digital::HIGH]),
        );
        assert_ne!(low, high);
        assert_ne!(hash_of(&low), hash_of(&high));
    }

    /// Inputs whose last change or earlier value differs are unequal and hash apart: equality and hash are by the last
    /// change and the earlier value of an input.
    #[test]
    fn inputs_of_other_changes_are_unequal_and_hash_apart() {
        let ps = Instant::from_ps;
        let new = Input::new(Digital::LOW);
        let mut changed = Input::new(Digital::LOW);
        assert!(changed.take(&Digital::HIGH, ps(10)));
        let mut back = changed;
        assert!(back.take(&Digital::LOW, ps(20)));
        // The same last change, High at 20, after Low and after High: their earlier values differ.
        let mut from_low = Input::new(Digital::LOW);
        assert!(from_low.take(&Digital::HIGH, ps(20)));
        let mut from_high = Input::new(Digital::HIGH);
        assert!(from_high.take(&Digital::LOW, ps(20)));
        assert!(from_high.take(&Digital::HIGH, ps(20)));
        let pairs = [
            (new, changed),
            (new, back),
            (changed, back),
            (from_low, from_high),
        ];
        assert!(
            pairs
                .iter()
                .all(|(one, other)| one != other && hash_of(one) != hash_of(other))
        );
    }

    /// A change taken is the same by the levels alone as by the whole signals, from and to levels and lines that move, at
    /// a new instant and at the last change's; and a change is one of levels where both its signals are.
    #[test]
    fn a_change_of_levels_is_taken_as_one_of_whole_signals() {
        let clock = Clock::new(Freq::MAX, Instant::from_ps(0));
        let pulse = Digital::pulse(clock, CycleAt::new(3));
        let levels = [Digital::LOW, Digital::HIGH];
        let values = [levels[0], levels[1], Digital::clock(clock), pulse];
        // Each start with each two values after it: bits 0 and 1, 2 and 3, and 4 and 5.
        for k in 0..64 {
            let [from, first, second] = [k % 4, k / 4 % 4, k / 16].map(|at: usize| values[at]);
            let (mut one, mut whole) = (Input::new(from), Input::new(from));
            for (value, at) in [(first, 0), (second, 10), (first, 10), (second, 20)] {
                let at = Instant::from_ps(at);
                assert_eq!(one.take(&value, at), whole.take_whole(&value, at));
                assert_eq!(one, whole);
                let last = one.last();
                let held = levels.contains(&last.before) && levels.contains(&last.after);
                assert_eq!(Digital::levels(&last), held.then_some(last));
            }
        }
    }

    /// A sample at an instant sees the value from before every change at it: after a change at 10, a change at 20
    /// leaves the value before 20 the one of 10, and a second change at 20 keeps it.
    #[test]
    fn a_sample_at_an_instant_of_changes_sees_the_value_before_them() {
        let ps = Instant::from_ps;
        let mut input = Input::new(Digital::LOW);
        assert!(input.take(&Digital::HIGH, ps(10)));
        assert_eq!(
            (input.sample(ps(10)), input.sample(ps(11))),
            (Level::Low, Level::High)
        );
        assert!(input.take(&Digital::LOW, ps(20)));
        assert_eq!(
            (input.sample(ps(20)), input.sample(ps(21))),
            (Level::High, Level::Low)
        );
        assert!(input.take(&Digital::HIGH, ps(20)));
        assert_eq!(
            (input.sample(ps(20)), input.sample(ps(21))),
            (Level::High, Level::High)
        );
    }
}
