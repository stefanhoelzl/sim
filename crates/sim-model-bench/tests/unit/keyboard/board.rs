//! The board of the keyboard's tests: host code drives the rows and the play line, a pad each; the keyboard drives the
//! columns, which the board pulls down; and a scope keeps what the columns carried. The chip has no part in it.
//!
//! ```text
//!  host code ──► nets: row 0 to 3, play ──► keyboard ──► nets: column 0 to 5 ──► scope
//! ```

use sim::memory::{
    Board, Chip, Connection, Consumer, LineOf, Model, ModelId, NetOf, PadOf, Producer, Target, View,
};
use sim::signal::{Change, Input, MicroVolts, Net, Outputs, Pad, PadInput, PadOutput, Pull};
use sim_model_bench::keyboard::{KeyChange, Keyboard};

use crate::gpio::desk::{PAD, THRESHOLD, VDD};

/// The lines that host code drives: the rows, then play.
pub(super) const PLAY: usize = 4;
pub(super) const LINES: usize = 5;
pub(super) const COLUMNS: usize = 6;

/// The supply of the board's pulls, not the keyboard's, so that it tells a column released from one driven low.
pub(super) const BOARD: MicroVolts = MicroVolts::from_mv(1_800);

/// A chip with nothing in it.
#[derive(Debug)]
pub(super) struct Nothing;

impl Chip for Nothing {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
}

/// The columns that are high, a bit each, from an instant in ps on, per change of one.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Scope {
    pads: [Pad; COLUMNS],
    /// A new one holds room for a test's changes, so that none allocates.
    pub(super) seen: Vec<(u64, u8)>,
}

/// The board. `REVERSED`: its connections and its models are listed in the reverse order.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Desk<const REVERSED: bool> {
    chip: (),
    pub(super) host: Outputs<PadOutput, LINES>,
    lines: [Net<1>; LINES],
    pub(super) columns: [Net<1>; COLUMNS],
    keyboard: Keyboard,
    /// The wake-ups of the keyboard.
    pub(super) wakes: u32,
    pub(super) scope: Scope,
}

impl<const R: bool> Desk<R> {
    /// The board at reset, host code's pads at `host`.
    pub(super) fn new(keys: &'static [KeyChange], host: &[PadOutput; LINES]) -> Self {
        Self {
            chip: (),
            host: Outputs::new(*host),
            lines: [const { Net::new() }; LINES],
            columns: [const { Net::pulled(Pull::Down, BOARD) }; COLUMNS],
            keyboard: Keyboard::new(VDD, THRESHOLD, keys),
            wakes: 0,
            scope: Scope {
                pads: [PAD; COLUMNS],
                seen: Vec::with_capacity(4_096),
            },
        }
    }
}

const KEYBOARD: &str = "keyboard";
const SCOPE: &str = "scope";

struct Host;
struct Line<const N: usize>;
struct Column<const N: usize>;
struct Keys;
struct Row<const N: usize>;
struct Play;
struct Shows<const N: usize>;

impl<const R: bool> Producer<Desk<R>> for Host {
    type Outputs = Outputs<PadOutput, LINES>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Desk<R>) -> &mut Self::Outputs = |b| &mut b.host;
}

impl<const R: bool, const N: usize> NetOf<Desk<R>> for Line<N> {
    type Net = Net<1>;
    const NAME: &'static str = ["row0", "row1", "row2", "row3", "play"][N];
    const NET: fn(&mut Desk<R>) -> &mut Net<1> = |b| &mut b.lines[N];
}

impl<const R: bool, const N: usize> NetOf<Desk<R>> for Column<N> {
    type Net = Net<1>;
    const NAME: &'static str = [
        "column0", "column1", "column2", "column3", "column4", "column5",
    ][N];
    const NET: fn(&mut Desk<R>) -> &mut Net<1> = |b| &mut b.columns[N];
}

impl<const R: bool> Producer<Desk<R>> for Keys {
    type Outputs = Outputs<PadOutput, COLUMNS>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(KEYBOARD));
    const OUTPUTS: fn(&mut Desk<R>) -> &mut Self::Outputs = |b| b.keyboard.outputs();
}

impl<const R: bool, const N: usize> Consumer<Desk<R>> for Row<N> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(KEYBOARD));
    const INPUT: fn(&mut Desk<R>) -> &mut Input<PadInput> = |b| b.keyboard.row(N);
    const REACTION: fn(&mut Desk<R>, &mut View<'_>, Change<PadInput>) =
        |b, view, change| b.keyboard.on_row(view, change.at);
}

impl<const R: bool> Consumer<Desk<R>> for Play {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(KEYBOARD));
    const INPUT: fn(&mut Desk<R>) -> &mut Input<PadInput> = |b| b.keyboard.play();
    const REACTION: fn(&mut Desk<R>, &mut View<'_>, Change<PadInput>) =
        |b, view, change| b.keyboard.on_play(view, change.at);
}

impl<const R: bool, const N: usize> Consumer<Desk<R>> for Shows<N> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(SCOPE));
    const INPUT: fn(&mut Desk<R>) -> &mut Input<PadInput> = |b| b.scope.pads[N].input();
    const REACTION: fn(&mut Desk<R>, &mut View<'_>, Change<PadInput>) = |b, _, change| {
        // The keyboard gives levels alone, never a signal with an edge ahead.
        let high = |pad: &Pad| pad.signal().level_from(change.at) == sim::signal::Level::High;
        let pads = b.scope.pads.iter().enumerate();
        let shown = pads.fold(0, |all, (k, pad)| all | u8::from(high(pad)) << k);
        b.scope.seen.push((change.at.as_ps(), shown));
    };
}

/// `all`, in the reverse order where `reversed`.
const fn ordered<T: Copy, const N: usize>(all: [T; N], reversed: bool) -> [T; N] {
    let mut out = all;
    let mut k = 0;
    while k < N && reversed {
        out[k] = all[N - 1 - k];
        k += 1;
    }
    out
}

impl<const R: bool> Board for Desk<R> {
    type Chip = Nothing;
    type State = Self;
    const MODELS: &'static [Model<Self>] = &ordered(
        [
            Model::named(KEYBOARD, |b: &mut Self, view, at| {
                b.wakes += 1;
                b.keyboard.wake(view, at);
            }),
            <Line<0> as NetOf<Self>>::MODEL,
            <Line<1> as NetOf<Self>>::MODEL,
            <Line<2> as NetOf<Self>>::MODEL,
            <Line<3> as NetOf<Self>>::MODEL,
            <Line<PLAY> as NetOf<Self>>::MODEL,
            <Column<0> as NetOf<Self>>::MODEL,
            <Column<1> as NetOf<Self>>::MODEL,
            <Column<2> as NetOf<Self>>::MODEL,
            <Column<3> as NetOf<Self>>::MODEL,
            <Column<4> as NetOf<Self>>::MODEL,
            <Column<5> as NetOf<Self>>::MODEL,
            Model::named(SCOPE, |_, _, _| {}),
        ],
        R,
    );
    const CONNECTIONS: &'static [Connection<Self>] = &ordered(
        [
            Connection::of::<Host, 0, PadOf<Line<0>, 0>>(),
            Connection::of::<Host, 1, PadOf<Line<1>, 0>>(),
            Connection::of::<Host, 2, PadOf<Line<2>, 0>>(),
            Connection::of::<Host, 3, PadOf<Line<3>, 0>>(),
            Connection::of::<Host, PLAY, PadOf<Line<PLAY>, 0>>(),
            Connection::of::<LineOf<Line<0>>, 0, Row<0>>(),
            Connection::of::<LineOf<Line<1>>, 0, Row<1>>(),
            Connection::of::<LineOf<Line<2>>, 0, Row<2>>(),
            Connection::of::<LineOf<Line<3>>, 0, Row<3>>(),
            Connection::of::<LineOf<Line<PLAY>>, 0, Play>(),
            Connection::of::<Keys, 0, PadOf<Column<0>, 0>>(),
            Connection::of::<Keys, 1, PadOf<Column<1>, 0>>(),
            Connection::of::<Keys, 2, PadOf<Column<2>, 0>>(),
            Connection::of::<Keys, 3, PadOf<Column<3>, 0>>(),
            Connection::of::<Keys, 4, PadOf<Column<4>, 0>>(),
            Connection::of::<Keys, 5, PadOf<Column<5>, 0>>(),
            Connection::of::<LineOf<Column<0>>, 0, Shows<0>>(),
            Connection::of::<LineOf<Column<1>>, 0, Shows<1>>(),
            Connection::of::<LineOf<Column<2>>, 0, Shows<2>>(),
            Connection::of::<LineOf<Column<3>>, 0, Shows<3>>(),
            Connection::of::<LineOf<Column<4>>, 0, Shows<4>>(),
            Connection::of::<LineOf<Column<5>>, 0, Shows<5>>(),
        ],
        R,
    );

    fn chip(state: &Self) -> &() {
        &state.chip
    }

    fn chip_mut(state: &mut Self) -> &mut () {
        &mut state.chip
    }
}
