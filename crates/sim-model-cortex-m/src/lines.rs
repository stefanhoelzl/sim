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
//! a rise stays noted where a fall follows it before the core's next run.

use core::marker::PhantomData;

use sim::Moved;
use sim::memory::{Connect, View};
use sim::signal::{Change, Input, Level, Output};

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
    inputs: [Input<Level>; MAX as usize],
    /// Bit `m` of word `n`: line 32n + m moved since the core last took the record.
    moved: [u32; WORDS],
    /// As `moved`: it rose.
    rose: [u32; WORDS],
    /// Bit `n`: word `n` of `moved` isn't 0. 0 where no line moved.
    words: u32,
}

impl Lines {
    /// Every line low, none moved.
    #[expect(
        clippy::new_without_default,
        reason = "the agreed public API has `new` alone (`CortexMChip::LINES`)"
    )]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            inputs: [Input::new(Level::Low); MAX as usize],
            moved: [0; WORDS],
            rose: [0; WORDS],
            words: 0,
        }
    }

    /// The input of line `n`.
    fn input(&mut self, n: u16) -> &mut Input<Level> {
        &mut self.inputs[usize::from(n)]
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

    /// Names each line that moved since the last call to `input`, with how it moved, and empties the record: a level
    /// that one core took reaches no other core ([`Lines`]). Where none moved, one word's test.
    #[inline]
    pub(crate) fn hand_over(&mut self, input: &mut dyn FnMut(u32, Moved)) {
        // #[gamma::skip(cond.always_true, reason = "a shortcut: the loop behind it tests the same word")]
        if self.words != 0 {
            self.hand_over_moved(input);
        }
    }

    /// [`Self::hand_over`] where a line moved: out of the run loop's line.
    #[cold]
    #[inline(never)]
    fn hand_over_moved(&mut self, input: &mut dyn FnMut(u32, Moved)) {
        while self.words != 0 {
            let word = self.words.trailing_zeros();
            self.words &= self.words - 1;
            self.drain(word, input);
        }
    }

    /// [`Self::hand_over`] of word `word` of the record.
    fn drain(&mut self, word: u32, input: &mut dyn FnMut(u32, Moved)) {
        let mut moved = core::mem::take(&mut self.moved[word as usize]);
        let rose = core::mem::take(&mut self.rose[word as usize]);
        while moved != 0 {
            let bit = moved.trailing_zeros();
            moved &= moved - 1;
            let n = 32 * word + bit;
            let how = match self.inputs[n as usize].value() {
                Level::High => Moved::Rose,
                Level::Low if rose & 1 << bit != 0 => Moved::Pulsed,
                Level::Low => Moved::Fell,
            };
            input(n, how);
        }
    }
}

/// An interrupt line of the core of the chip `C`: which interrupt it is, and the model's output that drives it. The
/// chip lists its connection, [`Line`].
///
/// Each number has one connection: sources that share an interrupt are one output of a model.
pub trait Interrupt<C: CortexMChip> {
    /// The interrupt's number, 0 for exception 16, below the chip's [`CortexMChip::INTERRUPTS`].
    const NUMBER: u16;
    /// The base of the producer's target; `None` for one that only host code sets
    /// ([`Bus::drive`](sim::memory::Bus::drive)).
    const FROM: Option<u32>;
    /// The producer's output in the chip's state.
    const OUTPUT: fn(&C::State) -> &Output<Level>;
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
/// use sim::memory::{Bus, Chip, Connection, Shape, Target};
/// use sim::signal::{Input, Level, Output};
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
///     clock: Input<Clock>,
///     button: Output<Level>,
///     lines: Lines,
/// }
///
/// struct Button;
///
/// impl Interrupt<MyChip> for Button {
///     const NUMBER: u16 = 5;
///     const FROM: Option<u32> = None;
///     const OUTPUT: fn(&MyChip) -> &Output<Level> = |c| &c.button;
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
///     const CLOCK: fn(&Self) -> &Input<Clock> = |c| &c.clock;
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
/// let clock = Input::new(Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0)));
/// let (button, lines) = (Output::new(Level::Low), Lines::new());
/// let mut bus = Bus::<MyChip>::new(MyChip { flash: Flash, ram: Ram, clock, button, lines });
/// bus.view_mut(0).ok_or("the flash has a view")?.copy_from_slice(&flash);
/// let mut core = CortexM::new(CortexMConfig { vtor: 0, halting_debug: true }, bus, Translator::new()?);
/// // The program enables interrupt 5 and loops; the button's press is taken in the next run.
/// core.run_until(Instant::from_ps(1_000_000));
/// assert_eq!(core.stop(), None);
/// core.drive(|c| c.button.set(Level::High));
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
    type Value = Level;
    // Both assertions show where the chip lists the connection, also under `cargo check`: `Connection::of` reads `FROM`
    // in the chip's constant.
    const FROM: Option<u32> = {
        let _ = Checked::<C, T>::LINES;
        T::FROM
    };
    const OUTPUT: fn(&C::State) -> &Output<Level> = T::OUTPUT;
    const INPUT: fn(&mut C::State) -> &mut Input<Level> =
        |state| Checked::<C, T>::LINES(state).input(T::NUMBER);
    const REACTION: fn(&mut C::State, &mut View<'_>, Change<Level>) =
        |state, _, change| Checked::<C, T>::LINES(state).note(T::NUMBER, change.after);
}

#[cfg(test)]
mod tests {
    use super::{Level, Lines, Moved};

    /// What the record of `moves` hands over, each line with its last level.
    fn handed(moves: &[(u16, Level)]) -> Vec<(u32, Moved)> {
        let mut lines = Lines::new();
        for &(n, level) in moves {
            lines.note(n, level);
        }
        let mut seen = Vec::new();
        let mut hand = |n, moved| seen.push((n, moved));
        lines.hand_over(&mut hand);
        // The record is empty: the second call names no line again.
        lines.hand_over(&mut hand);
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
}
