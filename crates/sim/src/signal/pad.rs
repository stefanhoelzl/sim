//! Pads and nets (specs/architecture/pads.md): what a pad does to a net, what the net gives its pads, the pad that
//! converts between them and a digital signal, and the net, the model of one external line.

use super::sealed::{AnyNet, Sealed};
use super::{Analog, Digital, Input, Level, Outputs, Value, Waveform};
use crate::time::Instant;

/// A voltage in microvolts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MicroVolts(u32);

impl MicroVolts {
    /// 0 V.
    pub const ZERO: Self = Self(0);

    /// `mv` millivolts.
    #[must_use]
    pub const fn from_mv(mv: u16) -> Self {
        // `From` is no const function; 65 535 000 fits 32 bits.
        Self(mv as u32 * 1_000)
    }

    /// `uv` microvolts.
    #[must_use]
    pub const fn from_uv(uv: u32) -> Self {
        Self(uv)
    }

    /// The voltage in microvolts.
    #[must_use]
    pub const fn as_uv(self) -> u32 {
        self.0
    }
}

/// What a released pad, or the board, does to a net that no pad drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pull {
    /// Nothing.
    None,
    /// It makes the net high, with the puller's supply.
    Up,
    /// It makes the net low, with the puller's supply.
    Down,
}

/// What a pad does to its net: it drives a signal or a voltage, or releases the net with a pull; and the pad's supply. A
/// [`Pad`] makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PadOutput {
    supply: MicroVolts,
    state: PadState,
}

/// What a pad does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PadState {
    /// It releases its net, with a pull.
    Released(Pull),
    /// It drives a signal or a voltage.
    Driven(Waveform),
}

impl Sealed for PadOutput {}

impl Value for PadOutput {}

/// What a net gives each of its pads: a signal or a voltage, and the supply behind it. A [`Net`] makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PadInput {
    supply: MicroVolts,
    signal: Waveform,
    source: Source,
}

/// Where a pad's input comes from: part of its value, so that a net's never equals another, and the first delivery to
/// a pad on a net always changes its input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Source {
    /// The pad's start.
    Start,
    /// The pad's own output, where it has no net.
    Own,
    /// A net.
    Net,
}

impl Sealed for PadInput {}

impl Value for PadInput {}

impl PadInput {
    /// The input that `output` alone decides, where it drives or pulls; `None` for a pad released with no pull.
    fn of(output: &PadOutput, source: Source) -> Option<Self> {
        let signal = match output.state {
            PadState::Driven(signal) => signal,
            PadState::Released(pull) => Waveform::Digital(Self::level_of(pull)?),
        };
        Some(Self {
            supply: output.supply,
            signal,
            source,
        })
    }

    /// The level that `pull` gives a net that no pad drives.
    const fn level_of(pull: Pull) -> Option<Digital> {
        match pull {
            Pull::None => None,
            Pull::Up => Some(Digital::HIGH),
            Pull::Down => Some(Digital::LOW),
        }
    }

    /// The input released at `at`: its level or its voltage from there on, and its supply.
    fn released(&self, at: Instant, source: Source) -> Self {
        Self {
            supply: self.supply,
            signal: match &self.signal {
                Waveform::Digital(signal) => Waveform::Digital(signal.level_from(at).into()),
                Waveform::Analog(voltage) => Waveform::Analog(Analog::hold(voltage.at(at))),
            },
            source,
        }
    }
}

/// The net of `N` pads: a model with a name, which a board names and connects by a [`NetOf`](crate::memory::NetOf).
///
/// It carries what the first of its pads that drives gives it; where none drives, the first that pulls, else the
/// board's pull; where nothing pulls, it keeps the level or the voltage it had, and the supply. Its supply is that of the
/// pad, or of the board's pull, that decides. Where several pads drive, the first of them decides, and nothing reports
/// it.
///
/// ```
/// use sim::memory::{
///     Board, Bus, Chip, Connection, Consumer, LineOf, Model, ModelId, NetOf, OnChip, PadOf, Producer, Target,
/// };
/// use sim::signal::{
///     Digital, Input, Level, MicroVolts, Net, Outputs, Pad, PadInput, PadOutput, Pull, Waveform,
/// };
/// use sim::time::Instant;
///
/// /// The chip: a pin with a pull-up, which reads its net.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Mcu {
///     out: Outputs<PadOutput, 1>,
///     pin: Pad,
/// }
///
/// impl Chip for Mcu {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[];
/// }
///
/// /// The pin's two ends.
/// struct Out;
/// struct Pin;
///
/// impl Producer<Mcu> for Out {
///     type Outputs = Outputs<PadOutput, 1>;
///     const MODEL: Option<ModelId> = None;
///     const OUTPUTS: fn(&mut Mcu) -> &mut Self::Outputs = |m| &mut m.out;
/// }
///
/// impl Consumer<Mcu> for Pin {
///     type Value = PadInput;
///     const MODEL: Option<ModelId> = None;
///     const INPUT: fn(&mut Mcu) -> &mut Input<PadInput> = |m| m.pin.input();
/// }
///
/// /// The board: the chip, a button that host code presses, and the net between them.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Desk {
///     mcu: Mcu,
///     button: Outputs<PadOutput, 1>,
///     line: Net<2>,
/// }
///
/// struct Button;
/// struct Line;
///
/// impl Producer<Desk> for Button {
///     type Outputs = Outputs<PadOutput, 1>;
///     const MODEL: Option<ModelId> = None;
///     const OUTPUTS: fn(&mut Desk) -> &mut Self::Outputs = |b| &mut b.button;
/// }
///
/// impl NetOf<Desk> for Line {
///     type Net = Net<2>;
///     const NAME: &'static str = "line";
///     const NET: fn(&mut Desk) -> &mut Net<2> = |b| &mut b.line;
/// }
///
/// impl Board for Desk {
///     type Chip = Mcu;
///     type State = Self;
///     const MODELS: &'static [Model<Self>] = &[<Line as NetOf<Self>>::MODEL];
///     const CONNECTIONS: &'static [Connection<Self>] = &[
///         Connection::of::<OnChip<Out>, 0, PadOf<Line, 0>>(),
///         Connection::of::<Button, 0, PadOf<Line, 1>>(),
///         Connection::of::<LineOf<Line>, 0, OnChip<Pin>>(),
///     ];
///
///     fn chip(state: &Self) -> &Mcu {
///         &state.mcu
///     }
///
///     fn chip_mut(state: &mut Self) -> &mut Mcu {
///         &mut state.mcu
///     }
/// }
///
/// // A pad on 3.3 V, which reads a high from a supply above 1.65 V.
/// let pad = Pad::new(MicroVolts::from_mv(3_300), MicroVolts::from_mv(1_650));
/// let mcu = Mcu { out: Outputs::new([pad.release(Pull::Up)]), pin: pad };
/// let button = Outputs::new([pad.release(Pull::None)]);
/// let mut bus = Bus::<Desk>::new(Desk { mcu, button, line: Net::new() });
/// let ps = Instant::from_ps;
/// assert_eq!(bus.state().mcu.pin.sample(ps(999)), Level::High);
/// bus.advance(ps(1_000));
/// bus.drive(|b| b.button.set(0, pad.drive(Digital::LOW)));
/// let pin = &bus.state().mcu.pin;
/// assert_eq!((pin.edge(), pin.sample(ps(1_000))), (Some(Level::Low), Level::High));
/// assert_eq!(pin.sample(ps(1_001)), Level::Low);
/// assert_eq!(bus.state().line.signal(), Waveform::Digital(Digital::LOW));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Net<const N: usize> {
    pads: [Input<PadOutput>; N],
    line: Outputs<PadInput, 1>,
    /// The board's pull.
    pull: PadOutput,
}

impl<const N: usize> Net<N> {
    /// A net with no pull of the board's.
    #[must_use]
    pub const fn new() -> Self {
        Self::pulled(Pull::None, MicroVolts::ZERO)
    }

    /// A net with a pull of the board's, on `supply`.
    #[must_use]
    pub const fn pulled(pull: Pull, supply: MicroVolts) -> Self {
        let (level, from) = match PadInput::level_of(pull) {
            Some(level) => (level, supply),
            None => (Digital::LOW, MicroVolts::ZERO),
        };
        Self {
            pads: [Input::new(PadOutput {
                supply: MicroVolts::ZERO,
                state: PadState::Released(Pull::None),
            }); N],
            line: Outputs::new([PadInput {
                supply: from,
                signal: Waveform::Digital(level),
                source: Source::Net,
            }]),
            pull: PadOutput {
                supply,
                state: PadState::Released(pull),
            },
        }
    }

    /// The signal or the voltage it carries, for host code.
    #[must_use]
    pub const fn signal(&self) -> Waveform {
        self.line.values()[0].signal
    }

    /// The supply behind its signal: 0 V where nothing drove or pulled it yet.
    #[must_use]
    pub const fn supply(&self) -> MicroVolts {
        self.line.values()[0].supply
    }

    /// The input that decides: the first pad's that drives, else the first's that pulls, else the board's pull's.
    #[inline]
    fn decided(&self) -> Option<PadInput> {
        let mut pulled = None;
        for pad in &self.pads {
            let output = pad.signal();
            if let PadState::Driven(signal) = output.state {
                return Some(PadInput {
                    supply: output.supply,
                    signal,
                    source: Source::Net,
                });
            }
            pulled = pulled.or_else(|| PadInput::of(output, Source::Net));
        }
        pulled.or_else(|| PadInput::of(&self.pull, Source::Net))
    }
}

impl<const N: usize> Default for Net<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> AnyNet for Net<N> {
    const PADS: usize = N;

    #[inline]
    fn pad(&mut self, pad: usize) -> &mut Input<PadOutput> {
        &mut self.pads[pad]
    }

    #[inline]
    fn line(&mut self) -> &mut Outputs<PadInput, 1> {
        &mut self.line
    }

    #[inline]
    fn on_change(&mut self, at: Instant) {
        let value = match self.decided() {
            Some(value) => value,
            None => self.line.values()[0].released(at, Source::Net),
        };
        self.line.set(0, value);
    }
}

/// A pad: the converter between a model's digital signals and a net, the same at both ends.
///
/// A model holds one per pin, in its state, and connects its [`input`](Pad::input) to the net. What it does to the net
/// is a [`PadOutput`], [`Pad::drive`]'s, [`Pad::drive_voltage`]'s, or [`Pad::release`]'s, in the model's outputs. A high
/// of the net reads as high where the supply behind it is above the pad's threshold, else as low; a voltage reads as
/// high where it is above the threshold itself, whatever its supply. Each question compares them anew. A pad with no net
/// reads its own output, which the model gives it by [`Pad::reads_own`].
///
/// ```
/// use sim::signal::{Digital, Level, MicroVolts, Pad, Pull};
/// use sim::time::Instant;
///
/// let ps = Instant::from_ps;
/// // A pin on 3.3 V with no net: its pull-up at reset, then a low that it drives itself.
/// let mut pin = Pad::new(MicroVolts::from_mv(3_300), MicroVolts::from_mv(1_650));
/// assert!(pin.reads_own(&pin.release(Pull::Up), ps(0)));
/// assert_eq!((pin.sample(ps(1)), pin.edge(), pin.holds(ps(1))), (Level::High, None, true));
/// assert!(pin.reads_own(&pin.drive(Digital::LOW), ps(1_000)));
/// assert_eq!((pin.sample(ps(1_000)), pin.edge()), (Level::High, Some(Level::Low)));
/// assert_eq!((pin.holds(ps(1_000)), pin.holds(ps(1_001))), (false, true));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pad {
    net: Input<PadInput>,
    supply: MicroVolts,
    threshold: MicroVolts,
}

impl Pad {
    /// A pad on `supply`. A net's high reads as high where its supply is above `threshold`, else as low.
    #[must_use]
    pub const fn new(supply: MicroVolts, threshold: MicroVolts) -> Self {
        Self {
            net: Input::new(PadInput {
                supply: MicroVolts::ZERO,
                signal: Waveform::Digital(Digital::LOW),
                source: Source::Start,
            }),
            supply,
            threshold,
        }
    }

    /// The output that drives `signal`.
    #[must_use]
    #[inline]
    pub const fn drive(&self, signal: Digital) -> PadOutput {
        PadOutput {
            supply: self.supply,
            state: PadState::Driven(Waveform::Digital(signal)),
        }
    }

    /// The output that drives a voltage; [`drive`](Pad::drive) stays the one for a digital signal. The pad's supply
    /// doesn't limit it.
    #[must_use]
    #[inline]
    pub const fn drive_voltage(&self, voltage: Analog) -> PadOutput {
        PadOutput {
            supply: self.supply,
            state: PadState::Driven(Waveform::Analog(voltage)),
        }
    }

    /// The output that releases the net, with `pull`.
    #[must_use]
    #[inline]
    pub const fn release(&self, pull: Pull) -> PadOutput {
        PadOutput {
            supply: self.supply,
            state: PadState::Released(pull),
        }
    }

    /// The input from the net, for [`Consumer::INPUT`](crate::memory::Consumer::INPUT).
    #[inline]
    pub const fn input(&mut self) -> &mut Input<PadInput> {
        &mut self.net
    }

    /// Gives a pad without a net its own output, set at `at`: whether its input changed. Does nothing on a net.
    ///
    /// The model calls it after each output of the pad that it sets, and once per pad when it makes its state, so that
    /// a pin with no net reads the pull it has at reset.
    #[inline]
    pub fn reads_own(&mut self, output: &PadOutput, at: Instant) -> bool {
        let now = self.net.signal();
        if now.source == Source::Net {
            return false;
        }
        let value = match PadInput::of(output, Source::Own) {
            Some(value) => value,
            None => now.released(at, Source::Own),
        };
        self.net.take(&value, at)
    }

    /// The level that a sample at `t` sees, the one just before `t`: a change at `t` is seen from `t + 1 ps` on.
    #[must_use]
    #[inline]
    pub fn sample(&self, t: Instant) -> Level {
        self.read(self.before(t), |signal| signal.level_before(t))
    }

    /// The voltage that a sample at `t` sees, the one 1 ps before `t`; at instant 0, the one before every change at it.
    ///
    /// A digital signal is at its supply where it is high, and at 0 V where it is low. So [`Pad::sample`] is high exactly
    /// where this voltage is above the threshold.
    ///
    /// ```
    /// use sim::signal::{Digital, MicroVolts, Pad};
    /// use sim::time::Instant;
    ///
    /// let ps = Instant::from_ps;
    /// let mut pin = Pad::new(MicroVolts::from_mv(1_800), MicroVolts::from_mv(900));
    /// pin.reads_own(&pin.drive(Digital::HIGH), ps(1_000));
    /// assert_eq!(pin.voltage(ps(1_000)), MicroVolts::ZERO);
    /// assert_eq!(pin.voltage(ps(1_001)), MicroVolts::from_mv(1_800));
    /// ```
    #[must_use]
    pub fn voltage(&self, t: Instant) -> MicroVolts {
        let input = self.before(t);
        match &input.signal {
            Waveform::Digital(signal) => match signal.level_before(t) {
                Level::High => input.supply,
                Level::Low => MicroVolts::ZERO,
            },
            Waveform::Analog(voltage) => voltage.before(t),
        }
    }

    /// The input that answers for the picosecond before `t`.
    #[inline]
    fn before(&self, t: Instant) -> &PadInput {
        if t > self.net.last_ref().at {
            self.net.signal()
        } else {
            self.net.earlier()
        }
    }

    /// Whether every sample from `t` on sees the level that a sample at `t` does, until the input changes again.
    #[must_use]
    #[inline]
    pub fn holds(&self, t: Instant) -> bool {
        let last = self.net.last_ref();
        if t > last.at {
            let level = self.read(&last.after, |signal| signal.level_before(t));
            return self.keeps(&last.after, level, t, None);
        }
        let level = self.read(self.net.earlier(), |signal| signal.level_before(t));
        // A sample at the change's instant sees the signal before it, so that one has no edge left there.
        let until = t == last.at || self.keeps(self.net.earlier(), level, t, Some(last.at));
        until && self.keeps(&last.after, level, last.at, None)
    }

    /// The edge that the last change itself made, against the level just before that change, as
    /// [`Change::edge`](super::Change::edge); `None` where it made none, such as a change of supply that crosses no
    /// threshold, and while the signal before the change's instant is the pad's start: a line that idles high makes no
    /// edge at reset.
    #[must_use]
    #[inline]
    pub fn edge(&self) -> Option<Level> {
        if self.net.earlier().source == Source::Start {
            return None;
        }
        let last = self.net.last_ref();
        let before = self.read(&last.before, |signal| signal.level_from(last.at));
        let after = self.read(&last.after, |signal| signal.level_from(last.at));
        (before != after).then_some(after)
    }

    /// The signal that the pad reads, for the models and decoders behind it.
    #[must_use]
    #[inline]
    pub fn signal(&self) -> Digital {
        let input = self.net.signal();
        match &input.signal {
            Waveform::Digital(signal) if self.strong(input) => *signal,
            Waveform::Digital(_) => Digital::LOW,
            Waveform::Analog(voltage) => voltage.above(self.threshold),
        }
    }

    /// Whether a high of `input`, a digital one, reads as high.
    #[inline]
    fn strong(&self, input: &PadInput) -> bool {
        input.supply > self.threshold
    }

    /// The level that `of` gives of the signal that `input` reads as: low where a digital one's supply is too weak.
    #[inline]
    fn read(&self, input: &PadInput, of: impl Fn(&Digital) -> Level) -> Level {
        match &input.signal {
            Waveform::Digital(signal) if self.strong(input) => of(signal),
            Waveform::Digital(_) => Level::Low,
            Waveform::Analog(voltage) => of(&voltage.above(self.threshold)),
        }
    }

    /// Whether `input` reads as `level` from `t` on, up to `end` or for good.
    #[inline]
    fn keeps(&self, input: &PadInput, level: Level, t: Instant, end: Option<Instant>) -> bool {
        let keeps = |signal: &Digital| {
            let edge = signal.next_edge(t);
            signal.level_from(t) == level
                && edge.is_none_or(|(edge, _)| end.is_some_and(|end| edge >= end))
        };
        match &input.signal {
            Waveform::Digital(signal) if self.strong(input) => keeps(signal),
            Waveform::Digital(_) => level == Level::Low,
            Waveform::Analog(voltage) => keeps(&voltage.above(self.threshold)),
        }
    }
}
