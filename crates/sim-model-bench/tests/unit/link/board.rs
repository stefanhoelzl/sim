//! The board of the link's tests: the chip of the GPIO model's tests with the link's peripheral, the four nets, the
//! external model, a pad per net that host code drives, and a scope, which keeps what each net carried.
//!
//! ```text
//!  chip: sender ──► gpio: mux ──► pins 0 to 3 ──► nets ──► responder (external)
//!          ▲          │  ▲ └─ registers  ▲        │ ▲ └──► scope
//!          └──────────┘  └───────────────┴────────┘ └───── host code's pads
//! ```

use sim::memory::{
    Board, Connection, Consumer, LineOf, Model, ModelId, NetOf, OnChip, PadOf, Producer, View,
};
use sim::signal::{Change, Digital, Input, Net, Outputs, Pad, PadInput, PadOutput, Pull};
use sim::time::Instant;
use sim_model_bench::link::{Responder, Sender};

use crate::gpio::desk::{Leaves, Mcu, PAD, Pin, Pins, SHIFTER, Sent, Serial, THRESHOLD, VDD, gpio};

/// The lines, by the net and the pin of port A. At its alternate function 0, a pin has the peripheral's signal of the
/// line.
pub(super) const CLOCK: usize = 0;
pub(super) const DATA: usize = 1;
pub(super) const ANSWER: usize = 2;
/// A GPIO in both cases.
pub(super) const SELECT: usize = 3;
pub(super) const LINES: usize = 4;

/// The peripheral's answer line, from pin 2.
struct Answer;

impl Consumer<Mcu<Sender>> for Answer {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SHIFTER));
    const INPUT: fn(&mut Mcu<Sender>) -> &mut Input<Digital> = |m| m.shifter.answer();
    const REACTION: fn(&mut Mcu<Sender>, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.shifter.on_answer(change.at);
}

impl Serial for Sender {
    const MODELS: &'static [Model<Mcu<Self>>] = &[
        gpio(),
        Model::at(&[SHIFTER], |m, view, at| m.shifter.wake(view, at)),
    ];
    const CONNECTIONS: &'static [Connection<Mcu<Self>>] = &[
        Connection::of::<Pins, 0, Answer>(),
        Connection::of::<Sent, 0, Leaves<0>>(),
        Connection::of::<Sent, 1, Leaves<1>>(),
    ];

    fn outputs(&mut self) -> &mut Outputs<Digital, 2> {
        self.outputs()
    }
}

/// What each net carried: per line, each change's instant and the signal after it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Scope {
    pads: [Pad; LINES],
    /// Whether it keeps the changes.
    pub(super) on: bool,
    pub(super) heard: [Vec<(Instant, Digital)>; LINES],
}

/// The board. `REVERSED`: its connections and its nets are listed in the reverse order.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Rack<const REVERSED: bool> {
    pub(super) mcu: Mcu<Sender>,
    nets: [Net<3>; LINES],
    pub(super) responder: Responder,
    /// The wake-ups of the external model.
    pub(super) wakes: u32,
    /// What host code does to each net, released at reset.
    pub(super) host: Outputs<PadOutput, LINES>,
    pub(super) scope: Scope,
}

impl<const R: bool> Rack<R> {
    /// The board at reset, the chip's core on `clock`.
    pub(super) fn new(clock: Digital) -> Self {
        let mut nets = [const { Net::new() }; LINES];
        nets[ANSWER] = Net::pulled(Pull::Down, VDD);
        Self {
            mcu: Mcu::with(Sender::new(), clock),
            nets,
            responder: Responder::new(VDD, THRESHOLD),
            wakes: 0,
            host: Outputs::new([PAD.release(Pull::None); LINES]),
            scope: Scope {
                pads: [PAD; LINES],
                on: true,
                heard: [const { Vec::new() }; LINES],
            },
        }
    }
}

const RESPONDER: &str = "responder";
const SCOPE: &str = "scope";

/// The net of line `N`, host code's pads, the external model's ends, and the scope's.
struct Wire<const N: usize>;
struct Host;
struct Answers;
struct Selected;
struct Clocked;
struct Given;
struct Shows<const N: usize>;

impl<const R: bool, const N: usize> NetOf<Rack<R>> for Wire<N> {
    type Net = Net<3>;
    const NAME: &'static str = ["clock", "data", "answer", "select"][N];
    const NET: fn(&mut Rack<R>) -> &mut Net<3> = |b| &mut b.nets[N];
}

impl<const R: bool> Producer<Rack<R>> for Host {
    type Outputs = Outputs<PadOutput, LINES>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Rack<R>) -> &mut Self::Outputs = |b| &mut b.host;
}

impl<const R: bool> Producer<Rack<R>> for Answers {
    type Outputs = Outputs<PadOutput, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(RESPONDER));
    const OUTPUTS: fn(&mut Rack<R>) -> &mut Self::Outputs = |b| b.responder.outputs();
}

impl<const R: bool> Consumer<Rack<R>> for Selected {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(RESPONDER));
    const INPUT: fn(&mut Rack<R>) -> &mut Input<PadInput> = |b| b.responder.select();
    const REACTION: fn(&mut Rack<R>, &mut View<'_>, Change<PadInput>) =
        |b, view, change| b.responder.on_select(view, change.at);
}

impl<const R: bool> Consumer<Rack<R>> for Clocked {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(RESPONDER));
    const INPUT: fn(&mut Rack<R>) -> &mut Input<PadInput> = |b| b.responder.clock();
    const REACTION: fn(&mut Rack<R>, &mut View<'_>, Change<PadInput>) =
        |b, view, change| b.responder.on_clock(view, change.at);
}

impl<const R: bool> Consumer<Rack<R>> for Given {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(RESPONDER));
    const INPUT: fn(&mut Rack<R>) -> &mut Input<PadInput> = |b| b.responder.data();
    const REACTION: fn(&mut Rack<R>, &mut View<'_>, Change<PadInput>) =
        |b, _, change| b.responder.on_data(change.at);
}

impl<const R: bool, const N: usize> Consumer<Rack<R>> for Shows<N> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(SCOPE));
    const INPUT: fn(&mut Rack<R>) -> &mut Input<PadInput> = |b| b.scope.pads[N].input();
    const REACTION: fn(&mut Rack<R>, &mut View<'_>, Change<PadInput>) = |b, _, change| {
        let scope = &mut b.scope;
        if scope.on {
            scope.heard[N].push((change.at, scope.pads[N].signal()));
        }
    };
}

/// The connections of line `N`, the last one the external model's.
const fn line<const R: bool, const N: usize>() -> [Connection<Rack<R>>; 5]
where
    Pin<N>: Consumer<Mcu<Sender>, Value = PadInput>,
{
    [
        Connection::of::<OnChip<Pins>, N, PadOf<Wire<N>, 0>>(),
        Connection::of::<Host, N, PadOf<Wire<N>, 1>>(),
        Connection::of::<LineOf<Wire<N>>, 0, OnChip<Pin<N>>>(),
        Connection::of::<LineOf<Wire<N>>, 0, Shows<N>>(),
        match N {
            CLOCK => Connection::of::<LineOf<Wire<CLOCK>>, 0, Clocked>(),
            DATA => Connection::of::<LineOf<Wire<DATA>>, 0, Given>(),
            ANSWER => Connection::of::<Answers, 0, PadOf<Wire<ANSWER>, 2>>(),
            _ => Connection::of::<LineOf<Wire<SELECT>>, 0, Selected>(),
        },
    ]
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

impl<const R: bool> Rack<R> {
    const WIRES: [[Connection<Self>; 5]; LINES] = [
        line::<R, 0>(),
        line::<R, 1>(),
        line::<R, 2>(),
        line::<R, 3>(),
    ];
}

impl<const R: bool> Board for Rack<R> {
    type Chip = Mcu<Sender>;
    type State = Self;
    const MODELS: &'static [Model<Self>] = &ordered(
        [
            Model::named(RESPONDER, |b: &mut Self, view, at| {
                b.wakes += 1;
                b.responder.wake(view, at);
            }),
            <Wire<CLOCK> as NetOf<Self>>::MODEL,
            <Wire<DATA> as NetOf<Self>>::MODEL,
            <Wire<ANSWER> as NetOf<Self>>::MODEL,
            <Wire<SELECT> as NetOf<Self>>::MODEL,
            Model::named(SCOPE, |_, _, _| {}),
        ],
        R,
    );
    const CONNECTIONS: &'static [Connection<Self>] = &ordered(
        {
            let mut all = [Self::WIRES[0][0]; 5 * LINES];
            let mut k = 0;
            while k < all.len() {
                all[k] = Self::WIRES.as_flattened()[k];
                k += 1;
            }
            all
        },
        R,
    );

    fn chip(state: &Self) -> &Mcu<Sender> {
        &state.mcu
    }

    fn chip_mut(state: &mut Self) -> &mut Mcu<Sender> {
        &mut state.mcu
    }
}
