//! The core's interrupt lines in the chip's state (specs/architecture/interrupts.md, "Interrupt lines"): an input per
//! line, which a chip's connection [`Line`] drives, and a record of the moved lines, which the core takes before a run.
//!
//! ```text
//!  a model's output ──► Line<T> ──► the line's input ──► the record: moved, rose
//!                                                             │ before each run
//!                                                             ▼
//!                                                        Translate::input
//! ```
//!
//! The input keeps its last change only, so the connection's reaction notes each change in the record, at the change:
//! a rise stays noted where a fall follows it before the core's next run. An edge that a line's signal has ahead comes
//! with no change: the lines keep the instant of each line's next one, where a run ends, and note it before the next.

use core::marker::PhantomData;

use sim::Moved;
use sim::memory::{Connect, Producer, View};
use sim::signal::{Change, Digital, Input, Level, OutputSet};
use sim::time::Instant;

use crate::CortexMChip;

/// The most interrupts of a Cortex-M33 [100230 r1p0-08 §1.3 p.11].
pub(crate) const MAX: u16 = 480;

/// The words of a bit per line.
const WORDS: usize = MAX.div_ceil(32) as usize;

/// The interrupt lines of a core, which the chip's state holds ([`CortexMChip::LINES`]) and its connections [`Line`]
/// drive.
///
/// They are the inputs of the Cortex-M33's 480 lines, whatever the chip's count of interrupts, with the record of
/// those that moved since the core last ran.
///
/// A core learns a line's level by its changes alone, and the record is emptied as a core takes it: a core made on a
/// bus that another core ran on, or one whose state were reset later than at its construction, doesn't see a line that
/// is high already until it falls and rises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lines {
    inputs: [Input<Digital>; MAX as usize],
    /// Bit `m` of word `n`: line 32n + m moved since the core last took the record.
    moved: [u32; WORDS],
    /// As `moved`: it rose.
    rose: [u32; WORDS],
    /// Bit `n`: word `n` of `moved` isn't 0. 0 where no line moved.
    words: u32,
    /// The instant of each line's next edge that its signal has ahead and no change delivers; the last instant for
    /// none.
    edges: [Instant; MAX as usize],
    /// As `moved`: the line has a next edge.
    ahead: [u32; WORDS],
    /// The earliest of `edges`.
    next: Instant,
}

impl Lines {
    /// Every line low, none moved.
    #[expect(
        clippy::new_without_default,
        reason = "the agreed public API has `new` alone (`CortexMChip::LINES`)"
    )]
    #[expect(
        clippy::large_stack_arrays,
        reason = "about 100 KB, once per core, moved into the chip's state (the note's risk, accepted: \
                  specs/architecture/interrupts.md, \"Interrupt lines\")"
    )]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            inputs: [Input::new(Digital::LOW); MAX as usize],
            moved: [0; WORDS],
            rose: [0; WORDS],
            words: 0,
            edges: [Instant::MAX; MAX as usize],
            ahead: [0; WORDS],
            next: Instant::MAX,
        }
    }

    /// The input of line `n`.
    fn input(&mut self, n: u16) -> &mut Input<Digital> {
        &mut self.inputs[usize::from(n)]
    }

    /// The connection's reaction to line `n`'s `change`: notes the edges that the signal before it had up to its
    /// instant and the edge of the change itself, and looks ahead on the signal after it.
    fn take(&mut self, n: u16, change: &Change<Digital>) {
        self.pass(n, &change.before, change.at);
        if let Some(level) = change.edge() {
            self.note(n, level);
        }
        self.look_ahead(n, &change.after, change.at);
    }

    /// Notes the edges of line `n`'s `signal` from its next one through `t`. Edges alternate, so that two of them, a
    /// rise and a fall, note as much as any more.
    fn pass(&mut self, n: u16, signal: &Digital, t: Instant) {
        let first = self.edges[usize::from(n)];
        if first > t {
            return;
        }
        self.note(n, signal.level_from(first));
        if let Some((_, level)) = signal.next_edge(first).filter(|&(at, _)| at <= t) {
            self.note(n, level);
        }
    }

    /// Line `n`'s next edge is the first of `signal` after `t`; the earliest of all the lines' with it.
    fn look_ahead(&mut self, n: u16, signal: &Digital, t: Instant) {
        let (edge, bit) = (usize::from(n), 1 << (n % 32));
        let next = signal
            .next_edge(t)
            .map_or(Instant::MAX, |(instant, _)| instant);
        let before = core::mem::replace(&mut self.edges[edge], next);
        // #[gamma::skip(cond.always_false, reason = "a shortcut: the same edge changes no bit and no earliest")]
        if next == before {
            return;
        }
        let word = &mut self.ahead[usize::from(n / 32)];
        if next == Instant::MAX {
            *word &= !bit;
        } else {
            *word |= bit;
        }
        // The earliest one moved on: a search over the lines that have one.
        if before == self.next && next > before {
            self.next = lines_of(self.ahead)
                .fold(Instant::MAX, |next, n| next.min(self.edges[usize::from(n)]));
        }
        self.next = self.next.min(next);
    }

    /// Notes the edges of every line's signal up to the core's `now`: out of the run loop's line.
    #[cold]
    #[inline(never)]
    fn pass_all(&mut self, now: Instant) {
        for n in lines_of(self.ahead) {
            if self.edges[usize::from(n)] <= now {
                let signal = self.inputs[usize::from(n)].value();
                self.pass(n, &signal, now);
                self.look_ahead(n, &signal, now);
            }
        }
    }

    /// Notes that line `n` moved to `level`.
    fn note(&mut self, n: u16, level: Level) {
        let (word, bit) = (n / 32, 1 << (n % 32));
        self.words |= 1 << word;
        self.moved[usize::from(word)] |= bit;
        if level == Level::High {
            self.rose[usize::from(word)] |= bit;
        }
    }

    /// Names each line that moved since the last call to `input`, with how it moved up to the core's `now`, and empties
    /// the record: a level that one core took reaches no other core ([`Lines`]). Where none moved, a compare and one
    /// word's test. The instant of the next edge of a line that no change delivers, where the core's run ends; the last
    /// instant for none.
    #[inline]
    pub(crate) fn hand_over(&mut self, now: Instant, input: &mut dyn FnMut(u32, Moved)) -> Instant {
        if self.next <= now {
            self.pass_all(now);
        }
        // #[gamma::skip(cond.always_true, reason = "a shortcut: the loop behind it tests the same word")]
        if self.words != 0 {
            self.hand_over_moved(now, input);
        }
        self.next
    }

    /// [`Self::hand_over`] where a line moved: out of the run loop's line.
    #[cold]
    #[inline(never)]
    fn hand_over_moved(&mut self, now: Instant, input: &mut dyn FnMut(u32, Moved)) {
        while self.words != 0 {
            let word = self.words.trailing_zeros();
            self.words &= self.words - 1;
            self.drain(word, now, input);
        }
    }

    /// [`Self::hand_over`] of word `word` of the record.
    fn drain(&mut self, word: u32, now: Instant, input: &mut dyn FnMut(u32, Moved)) {
        let mut moved = core::mem::take(&mut self.moved[word as usize]);
        let rose = core::mem::take(&mut self.rose[word as usize]);
        while moved != 0 {
            let bit = moved.trailing_zeros();
            moved &= moved - 1;
            let n = 32 * word + bit;
            let how = match self.inputs[n as usize].signal().level_from(now) {
                Level::High => Moved::Rose,
                Level::Low if rose & 1 << bit != 0 => Moved::Pulsed,
                Level::Low => Moved::Fell,
            };
            input(n, how);
        }
    }
}

/// The lines whose bits are set in `words`.
fn lines_of(words: [u32; WORDS]) -> impl Iterator<Item = u16> {
    (0..).step_by(32).zip(words).flat_map(|(first, word)| {
        core::iter::successors(Some(word), |bits| Some(bits & bits.wrapping_sub(1)))
            .take_while(|&bits| bits != 0)
            .zip(core::iter::repeat(first))
            .filter_map(|(bits, first)| {
                u16::try_from(bits.trailing_zeros())
                    .ok()
                    .map(|bit| first + bit)
            })
    })
}

/// An interrupt line of the core of the chip `C`: which interrupt it is, and the model's output that drives it. The
/// chip lists its connection, [`Line`].
///
/// Each number has one connection: sources that share an interrupt are one output of a model.
pub trait Interrupt<C: CortexMChip> {
    /// The interrupt's number, 0 for exception 16, below the chip's [`CortexMChip::INTERRUPTS`].
    const NUMBER: u16;
    /// The producer.
    type From: Producer<C, Outputs: OutputSet<Value = Digital>>;
    /// The line of the producer's outputs, by its index.
    const LINE: usize;
}

/// The connection of the model's output that `T` names to its interrupt line of the core.
///
/// A chip lists it as `Connection::of::<Line<T>>()` in [`Chip::CONNECTIONS`](sim::memory::Chip::CONNECTIONS), at its
/// producer's place in the list's order.
///
/// A [`NUMBER`](Interrupt::NUMBER) at or above the chip's [`INTERRUPTS`](CortexMChip::INTERRUPTS) doesn't compile, nor
/// does a line of a chip whose [`LINES`](CortexMChip::LINES) is `None`. The architecture ignores a line past its count
/// of interrupts, which so no `Line` has.
///
/// ```
/// use sim::memory::{Bus, Chip, Connection, Producer, Shape, Target};
/// use sim::signal::{Digital, Input, Outputs};
/// use sim::time::{Clock, Freq, Instant};
/// use sim_arch_armv8m::Fpu;
/// use sim_engine::Translator;
/// use sim_model_bench::memory::{Flash, Ram};
/// use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig, Interrupt, Line, Lines};
///
/// /// A chip whose interrupt 5 is a button that host code presses.
/// #[derive(Clone, Debug, PartialEq)]
/// struct MyChip {
///     flash: Flash<0x400>,
///     ram: Ram<0x400>,
///     clock: Input<Digital>,
///     host: Outputs<Digital, 1>,
///     lines: Lines,
/// }
///
/// /// Host code's outputs, a producer with no target: the button.
/// struct Host;
///
/// impl Producer<MyChip> for Host {
///     type Outputs = Outputs<Digital, 1>;
///     const BASE: Option<u32> = None;
///     const OUTPUTS: fn(&mut MyChip) -> &mut Self::Outputs = |c| &mut c.host;
/// }
///
/// struct Button;
///
/// impl Interrupt<MyChip> for Button {
///     const NUMBER: u16 = 5;
///     type From = Host;
///     const LINE: usize = 0;
/// }
///
/// impl Chip for MyChip {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[
///         Target {
///             base: 0,
///             shape: Shape::of::<Flash<0x400>>(),
///             read: |c, view, access| sim::memory::read(&mut c.flash, view, access),
///             write: |c, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
///         },
///         Target {
///             base: 0x2000_0000,
///             shape: Shape::of::<Ram<0x400>>(),
///             read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
///             write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
///         },
///     ];
///     const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line<Button>>()];
/// }
///
/// impl CortexMChip for MyChip {
///     const CLOCK: fn(&Self) -> &Input<Digital> = |c| &c.clock;
///     const FPU: Fpu = Fpu::NONE;
///     const INTERRUPTS: u16 = 8;
///     const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|c| &mut c.lines);
/// }
///
/// // The vector table: the stack, the reset handler at 0x100, and interrupt 5, exception 21, at 0x200, Thumb.
/// let mut flash = vec![0; 0x400];
/// flash[0..4].copy_from_slice(&0x2000_0400_u32.to_le_bytes());
/// flash[4..8].copy_from_slice(&0x101_u32.to_le_bytes());
/// flash[4 * 21..4 * 22].copy_from_slice(&0x201_u32.to_le_bytes());
/// // At 0x100: ldr r1, [pc, #4]; movs r0, #0x20; str r0, [r1]; b .; NVIC_ISER0's address. At 0x200: bkpt.
/// for (k, h) in [0x4901_u16, 0x2020, 0x6008, 0xE7FE, 0xE100, 0xE000].into_iter().enumerate() {
///     flash[0x100 + 2 * k..0x102 + 2 * k].copy_from_slice(&h.to_le_bytes());
/// }
/// flash[0x200..0x202].copy_from_slice(&0xBE00_u16.to_le_bytes());
/// let clock = Input::new(Digital::clock(Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0))));
/// let (host, lines) = (Outputs::new([Digital::LOW]), Lines::new());
/// let mut bus = Bus::<MyChip>::new(MyChip { flash: Flash, ram: Ram, clock, host, lines });
/// bus.view_mut(0).ok_or("the flash has a view")?.copy_from_slice(&flash);
/// let mut core = CortexM::new(CortexMConfig { vtor: 0, halting_debug: true }, bus, Translator::new()?);
/// // The program enables interrupt 5 and loops; the button's press is taken in the next run.
/// core.run_until(Instant::from_ps(1_000_000));
/// assert_eq!(core.stop(), None);
/// core.drive(|c| c.host.set(0, Digital::HIGH));
/// core.run_until(Instant::from_ps(2_000_000));
/// assert_eq!(core.stop().map(|stop| stop.pc), Some(0x200));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Line<T>(PhantomData<T>);

/// The lines of the chip `C`, in its state.
type LinesOf<C> = fn(&mut <C as sim::memory::Chip>::State) -> &mut Lines;

/// The interrupt `T` of the chip `C`, checked.
struct Checked<C, T>(PhantomData<(C, T)>);

impl<C: CortexMChip, T: Interrupt<C>> Checked<C, T> {
    /// The lines of `C`, which hold `T`'s.
    const LINES: LinesOf<C> = {
        // compile-time: the interrupt is one of the core's (specs/architecture/interrupts.md, "Interrupt lines").
        assert!(
            T::NUMBER < C::INTERRUPTS,
            "the core has no interrupt of this number"
        );
        // compile-time: the chip's state holds the line's input (as above).
        C::LINES.expect("the chip names no interrupt lines")
    };
}

impl<C: CortexMChip, T: Interrupt<C>> Connect<C> for Line<T> {
    type Value = Digital;
    type From = T::From;
    // Both assertions show where the chip lists the connection, also under `cargo check`: `Connection::of` reads `LINE`
    // in the chip's constant.
    const LINE: usize = {
        let _ = Checked::<C, T>::LINES;
        T::LINE
    };
    const INPUT: fn(&mut C::State) -> &mut Input<Digital> =
        |state| Checked::<C, T>::LINES(state).input(T::NUMBER);
    const REACTION: fn(&mut C::State, &mut View<'_>, Change<Digital>) =
        |state, _, change| Checked::<C, T>::LINES(state).take(T::NUMBER, &change);
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU32;

    use sim::time::{Clock, CycleAt, Freq};

    use super::{Change, Digital, Input, Instant, Level, Lines, Moved};

    /// What the record of `moves` hands over, each line with its last level.
    fn handed(moves: &[(u16, Level)]) -> Vec<(u32, Moved)> {
        let mut lines = Lines::new();
        for &(n, level) in moves {
            lines.note(n, level);
        }
        let mut seen = Vec::new();
        let mut hand = |n, moved| seen.push((n, moved));
        lines.hand_over(sim::time::Instant::from_ps(0), &mut hand);
        // The record is empty: the second call names no line again.
        lines.hand_over(sim::time::Instant::from_ps(0), &mut hand);
        seen
    }

    /// Each line is handed over by its own number, at the words' edges too; the inputs stay low here, so one that
    /// rose has fallen again.
    #[test]
    fn a_line_is_handed_over_by_its_number() {
        for n in [0, 31, 32, 63, 64, 479] {
            let seen = handed(&[(n, Level::High)]);
            assert_eq!(seen, [(n.into(), Moved::Pulsed)]);
        }
    }

    /// A pulse of one line isn't its neighbors'.
    #[test]
    fn a_pulse_is_its_own_line_s() {
        let seen = handed(&[(4, Level::Low), (5, Level::High), (6, Level::Low)]);
        let each = [(4, Moved::Fell), (5, Moved::Pulsed), (6, Moved::Fell)];
        assert_eq!(seen, each);
    }

    /// What line 5 hands over at `now` after `changes`, each a signal from an instant on, from low.
    fn moved(changes: &[(u64, Digital)], now: u64) -> Vec<(u32, Moved)> {
        let mut lines = Lines::new();
        let mut before = Digital::LOW;
        for &(at, after) in changes {
            let at = Instant::from_ps(at);
            // The bus's commit, then the connection's reaction.
            *lines.input(5) = Input::new(after);
            lines.take(5, &Change { at, before, after });
            before = after;
        }
        let mut seen = Vec::new();
        lines.hand_over(Instant::from_ps(now), &mut |n, moved| seen.push((n, moved)));
        seen
    }

    /// The clock of 100 GHz, a tick every 10 ps, from `at` on.
    fn ticks(at: u64) -> Clock {
        let freq = Freq::from_hz(100_000_000_000).expect("a frequency");
        Clock::new(freq, Instant::from_ps(at))
    }

    /// A pulse ahead from 20 to 30 ps, taken back before the core's next run, by a change at its rise, in it, at its
    /// fall, or after it: the edges it had by then were on the line, so that its interrupt pends.
    #[test]
    fn a_pulse_ahead_that_a_change_follows_before_the_hand_over_is_noted() {
        let pulse = Digital::pulse(ticks(20), CycleAt::ZERO);
        for at in [20, 25, 30, 40] {
            let seen = moved(&[(10, pulse), (at, Digital::LOW)], 50);
            assert_eq!(seen, [(5, Moved::Pulsed)], "{at}");
        }
        assert_eq!(moved(&[(10, pulse), (19, Digital::LOW)], 50), []);
    }

    /// A line that is high as the core learns it, and falls at 20 ps, rises at 30, and falls at 40 before the next
    /// hand-over: its rise is noted, not its first edge alone.
    #[test]
    fn a_high_line_that_falls_and_rises_and_falls_ahead_has_pulsed() {
        let one = NonZeroU32::MIN;
        let twice = Digital::periodic(ticks(20), one, one, NonZeroU32::new(2), Level::High);
        let mut lines = Lines::new();
        let change = |at, before, after| Change {
            at: Instant::from_ps(at),
            before,
            after,
        };
        lines.take(5, &change(0, Digital::LOW, Digital::HIGH));
        *lines.input(5) = Input::new(Digital::HIGH);
        let mut seen = Vec::new();
        lines.hand_over(Instant::from_ps(1), &mut |n, moved| seen.push((n, moved)));
        *lines.input(5) = Input::new(twice);
        lines.take(5, &change(10, Digital::HIGH, twice));
        lines.hand_over(Instant::from_ps(45), &mut |n, moved| seen.push((n, moved)));
        assert_eq!(seen, [(5, Moved::Rose), (5, Moved::Pulsed)]);
    }
}
