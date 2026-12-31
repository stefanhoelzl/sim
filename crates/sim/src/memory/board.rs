//! Boards (specs/architecture/signals.md, "Boards"): one chip, external models, and nets on one bus.
//!
//! Every [`Board`] is a [`Chip`]: its targets, masters, counts, and interceptors are the chip's, its models the chip's,
//! then the board's, and its connections both lists sorted by producer. The compiler makes each function over the board's state from the chip's
//! entry: a function generic over the board and the entry's place in its list, which reaches the chip's state and calls
//! the entry, a constant, so that the call folds away.
//!
//! ```text
//!  the chip's lists ──► an entry over the board's state each ([`Lifted`]) ──┐
//!                                                                          ├──► the board's lists as a chip's
//!  the board's own lists ──────────────────────────────────────────────────┘
//! ```

use core::fmt::Debug;
use core::marker::PhantomData;

use super::{
    Access, All, BusFault, Bytes, Chip, Connection, Consumer, Counted, End, Ids, Interceptor,
    MAX_CONNECTIONS, MAX_TARGETS, Master, Model, ModelId, PLACES, Producer, Step, Target, View,
    stepped,
};
use crate::signal::sealed::AnyNet;
use crate::signal::{self, Edges, Input, Marks, Outputs, PadInput, PadOutput};
use crate::time::Instant;

/// A chip, external models, and nets as one machine. Every `Board` is a [`Chip`], so [`Bus<B>`](super::Bus) and
/// `CortexM<B>` run it.
///
/// The chip knows no board. An external model is a model outside the chip, and a net is an external line, itself a
/// model, which joins what its pads do to one signal ([`NetOf`]); both have a name ([`Model::named`]), and their state
/// is the board's. The board's connections join them with each other, with host code's outputs, and with the chip's own
/// ends, named through [`OnChip`]. [`MAX_TARGETS`] and [`MAX_CONNECTIONS`] bound the models and the connections of the
/// chip and the board together. A temporary crate interface, until the public API for building machines.
///
/// ```
/// use sim::memory::{
///     Board, Bus, Chip, Connection, Consumer, Model, ModelId, OnChip, Producer, Target, View,
/// };
/// use sim::signal::{Change, Digital, Input, Outputs};
/// use sim::time::{Instant, SimDuration};
///
/// /// The chip: a pin that drives a line, and one that reads one.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Pins {
///     out: Outputs<Digital, 1>,
///     sense: Input<Digital>,
/// }
///
/// impl Chip for Pins {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[];
/// }
///
/// /// The two ends that the chip's author gives a board's.
/// struct Out;
/// struct Sense;
///
/// impl Producer<Pins> for Out {
///     type Outputs = Outputs<Digital, 1>;
///     const MODEL: Option<ModelId> = None;
///     const OUTPUTS: fn(&mut Pins) -> &mut Self::Outputs = |p| &mut p.out;
/// }
///
/// impl Consumer<Pins> for Sense {
///     type Value = Digital;
///     const MODEL: Option<ModelId> = None;
///     const INPUT: fn(&mut Pins) -> &mut Input<Digital> = |p| &mut p.sense;
/// }
///
/// /// The board: the chip, and an external model that gives a change of its line back 500 ps later.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Loop {
///     pins: Pins,
///     line: Input<Digital>,
///     answer: Outputs<Digital, 1>,
/// }
///
/// struct Line;
/// struct Answer;
///
/// impl Consumer<Loop> for Line {
///     type Value = Digital;
///     const MODEL: Option<ModelId> = Some(ModelId::Name("echo"));
///     const INPUT: fn(&mut Loop) -> &mut Input<Digital> = |b| &mut b.line;
///     const REACTION: fn(&mut Loop, &mut View<'_>, Change<Digital>) =
///         |_, view, change| view.wake_at(Some(change.at + SimDuration::from_ps(500)));
/// }
///
/// impl Producer<Loop> for Answer {
///     type Outputs = Outputs<Digital, 1>;
///     const MODEL: Option<ModelId> = Some(ModelId::Name("echo"));
///     const OUTPUTS: fn(&mut Loop) -> &mut Self::Outputs = |b| &mut b.answer;
/// }
///
/// impl Board for Loop {
///     type Chip = Pins;
///     type State = Self;
///     const MODELS: &'static [Model<Self>] =
///         &[Model::named("echo", |b, _, _| b.answer.set(0, *b.line.signal()))];
///     const CONNECTIONS: &'static [Connection<Self>] = &[
///         Connection::of::<OnChip<Out>, 0, Line>(),
///         Connection::of::<Answer, 0, OnChip<Sense>>(),
///     ];
///
///     fn chip(state: &Self) -> &Pins {
///         &state.pins
///     }
///
///     fn chip_mut(state: &mut Self) -> &mut Pins {
///         &mut state.pins
///     }
/// }
///
/// let low = Input::new(Digital::LOW);
/// let pins = Pins { out: Outputs::new([Digital::LOW]), sense: low };
/// let mut bus = Bus::<Loop>::new(Loop { pins, line: low, answer: Outputs::new([Digital::LOW]) });
/// bus.advance(Instant::from_ps(1_000));
/// bus.drive(|b| b.pins.out.set(0, Digital::HIGH));
/// assert_eq!(bus.head(), Some(Instant::from_ps(1_500)));
/// bus.wake(Instant::from_ps(1_500));
/// let sense = &bus.state().pins.sense;
/// assert_eq!((sense.value(), sense.last().at), (Digital::HIGH, Instant::from_ps(1_500)));
/// ```
pub trait Board: Sized + 'static {
    /// The chip.
    type Chip: Chip;
    /// The state struct, which holds the chip's state, the external models, and the nets.
    type State: Clone + Debug + PartialEq + 'static;
    /// The external models and the nets, each with a name that no model of the chip has. A [`Model::at`] doesn't
    /// compile here, since the targets are the chip's.
    const MODELS: &'static [Model<<Self as Board>::State>];
    /// The board's own connections, in any order.
    const CONNECTIONS: &'static [Connection<Self>];
    /// The chip's state.
    fn chip(state: &<Self as Board>::State) -> &<Self::Chip as Chip>::State;
    /// The chip's state, to change it.
    fn chip_mut(state: &mut <Self as Board>::State) -> &mut <Self::Chip as Chip>::State;
}

/// The chip's producer or consumer `T` as an end of a board's connection.
#[derive(Clone, Copy, Debug)]
pub struct OnChip<T>(PhantomData<T>);

impl<B: Board, P: Producer<B::Chip>> Producer<B> for OnChip<P> {
    type Outputs = P::Outputs;
    const MODEL: Option<ModelId> = P::MODEL;
    const OUTPUTS: fn(&mut StateOf<B>) -> &mut Self::Outputs =
        |state| (P::OUTPUTS)(B::chip_mut(state));
}

impl<B: Board, K: Consumer<B::Chip>> Consumer<B> for OnChip<K> {
    type Value = K::Value;
    const MODEL: Option<ModelId> = K::MODEL;
    const INPUT: fn(&mut StateOf<B>) -> &mut Input<Self::Value> =
        |state| (K::INPUT)(B::chip_mut(state));
    const REACTION: fn(&mut StateOf<B>, &mut View<'_>, signal::Change<Self::Value>) =
        |state, view, change| (K::REACTION)(B::chip_mut(state), view, change);
}

/// A net of the board `B`, named by a type of the board's author: its place in the state, and its name.
///
/// The board lists [`MODEL`](NetOf::MODEL) among its models. A connection into [`PadOf`] gives the net what a pad does
/// to it, one from [`LineOf`] gives a pad what the net carries ([`Net`](crate::signal::Net) has an example).
pub trait NetOf<B: Chip>: 'static {
    /// The net's type, a [`Net`](crate::signal::Net) of its count of pads.
    type Net: AnyNet;
    /// The name of its model, one that no other model of the board has.
    const NAME: &'static str;
    /// The net in the board's state.
    const NET: fn(&mut B::State) -> &mut Self::Net;
    /// Its model, for the board's list.
    const MODEL: Model<B::State> = Model::named(Self::NAME, |_, _, _| {});
}

/// The consumer that takes what a pad does to the net `T`, as the net's pad `P`; one past the net's pads doesn't
/// compile. Where several pads decide alike, the one of the lowest `P` does.
#[derive(Clone, Copy, Debug)]
pub struct PadOf<T, const P: usize>(PhantomData<T>);

impl<B: Chip, T: NetOf<B>, const P: usize> Consumer<B> for PadOf<T, P> {
    type Value = PadOutput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(T::NAME));
    const INPUT: fn(&mut B::State) -> &mut Input<PadOutput> = {
        // compile-time: the pad is one of the net's, so that a commit reaches its input (specs/architecture/pads.md,
        // "Guarantees").
        assert!(
            P < T::Net::PADS,
            "a pad of a net is one of its count of pads"
        );
        |state| (T::NET)(state).pad(P)
    };
    const REACTION: fn(&mut B::State, &mut View<'_>, signal::Change<PadOutput>) =
        |state, _, change| (T::NET)(state).on_change(change.at);
}

/// The producer of what the net `T` gives its pads, line 0.
#[derive(Clone, Copy, Debug)]
pub struct LineOf<T>(PhantomData<T>);

impl<B: Chip, T: NetOf<B>> Producer<B> for LineOf<T> {
    type Outputs = Outputs<PadInput, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(T::NAME));
    const OUTPUTS: fn(&mut B::State) -> &mut Self::Outputs = |state| (T::NET)(state).line();
}

/// The state of the board `B`.
type StateOf<B> = <B as Board>::State;

/// The entries of a [`Row`].
pub(super) const ROW: usize = 32;

/// The entry `ROW * H + L` of each of the chip's lists over the state of the board `B`: two parameters, since a stable
/// one takes no sum.
struct Lifted<B, const H: usize, const L: usize>(PhantomData<B>);

impl<B: Board, const H: usize, const L: usize> Lifted<B, H, L> {
    const AT: usize = ROW * H + L;

    const TARGET: Option<Target<StateOf<B>>> = if Self::AT < <B::Chip as Chip>::TARGETS.len() {
        let Target { base, shape, .. } = <B::Chip as Chip>::TARGETS[Self::AT];
        Some(Target {
            base,
            shape,
            read: Self::read,
            write: Self::write,
        })
    } else {
        None
    };

    const MODEL: Option<Model<StateOf<B>>> = if Self::AT < <B::Chip as Chip>::MODELS.len() {
        Some(Model {
            ids: <B::Chip as Chip>::MODELS[Self::AT].ids,
            wake: Self::wake,
        })
    } else {
        None
    };

    const MASTER: Option<Master<StateOf<B>>> = if Self::AT < <B::Chip as Chip>::MASTERS.len() {
        Some(Master {
            target: <B::Chip as Chip>::MASTERS[Self::AT].target,
            wake: Self::wake_master,
            answer: Self::answer,
        })
    } else {
        None
    };

    const COUNT: Option<Counted<StateOf<B>>> = if Self::AT < <B::Chip as Chip>::COUNTS.len() {
        Some(Counted {
            target: <B::Chip as Chip>::COUNTS[Self::AT].target,
            edges: Self::edges,
        })
    } else {
        None
    };

    const INTERCEPTOR: Option<Interceptor<StateOf<B>>> =
        if Self::AT < <B::Chip as Chip>::INTERCEPTORS.len() {
            Some(Interceptor {
                target: <B::Chip as Chip>::INTERCEPTORS[Self::AT].target,
                catch_up: Self::catch_up,
            })
        } else {
            None
        };

    /// The connection: its places are the board's too, since the board's targets are the chip's, and its models the
    /// chip's first. A consumer that is a master has another slot, behind the board's models.
    const CONNECTION: Option<Connection<B>> = if Self::AT < <B::Chip as Chip>::CONNECTIONS.len() {
        let of = <B::Chip as Chip>::CONNECTIONS[Self::AT];
        Some(Connection {
            from: of.from,
            line: of.line,
            rank: of.rank,
            to: of.to,
            consumer: of.consumer,
            commit: Self::commit,
            marks: Self::marks,
            react: <Self as End<B>>::react,
            step: stepped::<B, Self>,
            input: Self::input,
        })
    } else {
        None
    };

    #[inline]
    fn read(state: &mut StateOf<B>, view: &mut View<'_>, access: Access) -> Result<u32, BusFault> {
        (const { <B::Chip as Chip>::TARGETS[Self::AT].read })(B::chip_mut(state), view, access)
    }

    #[expect(
        clippy::inline_always,
        reason = "measured: in its own line a write of a register copies its record, and membench-registers-status rises \
                  by 11 %"
    )]
    #[inline(always)]
    fn write(
        state: &mut StateOf<B>,
        view: &mut View<'_>,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        (const { <B::Chip as Chip>::TARGETS[Self::AT].write })(
            B::chip_mut(state),
            view,
            access,
            value,
        )
    }

    fn wake(state: &mut StateOf<B>, view: &mut View<'_>, at: Instant) {
        (const { <B::Chip as Chip>::MODELS[Self::AT].wake })(B::chip_mut(state), view, at);
    }

    fn wake_master(state: &mut StateOf<B>, view: &mut View<'_>, at: Instant) -> Option<Step> {
        (const { <B::Chip as Chip>::MASTERS[Self::AT].wake })(B::chip_mut(state), view, at)
    }

    fn answer(
        state: &mut StateOf<B>,
        view: &mut View<'_>,
        at: Instant,
        answer: Result<u32, BusFault>,
    ) -> Option<Step> {
        (const { <B::Chip as Chip>::MASTERS[Self::AT].answer })(
            B::chip_mut(state),
            view,
            at,
            answer,
        )
    }

    #[inline]
    fn edges(state: &mut StateOf<B>) -> &mut Edges {
        (const { <B::Chip as Chip>::COUNTS[Self::AT].edges })(B::chip_mut(state))
    }

    fn catch_up(state: &mut StateOf<B>, bytes: &mut Bytes<'_>, through: Instant) {
        (const { <B::Chip as Chip>::INTERCEPTORS[Self::AT].catch_up })(
            B::chip_mut(state),
            bytes,
            through,
        );
    }

    fn commit(state: &mut StateOf<B>, at: Instant) -> bool {
        (const { <B::Chip as Chip>::CONNECTIONS[Self::AT].commit })(B::chip_mut(state), at)
    }

    fn marks(state: &mut StateOf<B>) -> Marks<'_> {
        (const { <B::Chip as Chip>::CONNECTIONS[Self::AT].marks })(B::chip_mut(state))
    }

    fn input(state: &mut StateOf<B>) -> usize {
        (const { <B::Chip as Chip>::CONNECTIONS[Self::AT].input })(B::chip_mut(state))
    }
}

impl<B: Board, const H: usize, const L: usize> End<B> for Lifted<B, H, L> {
    const TO: Option<ModelId> = <B::Chip as Chip>::CONNECTIONS[Self::AT].to;

    #[inline]
    fn react(state: &mut StateOf<B>, view: &mut View<'_>) {
        (const { <B::Chip as Chip>::CONNECTIONS[Self::AT].react })(B::chip_mut(state), view);
    }
}

/// The entries `ROW * H` on of each of the chip's lists over the state of the board `B`, none past a list's end.
struct Row<B, const H: usize>(PhantomData<B>);

/// The constant `$item` of [`Lifted`] at each entry `$l` of the row `H`.
macro_rules! entries {
    ($item:ident: $($l:literal)*) => { [$(Lifted::<B, H, $l>::$item),*] };
}

/// The reference to the constant `$item` of [`Row`] at each row `$h`.
macro_rules! rows {
    ($item:ident: $($h:literal)*) => { [$(&Row::<B, $h>::$item),*] };
}

impl<B: Board, const H: usize> Row<B, H> {
    const TARGETS: [Option<Target<StateOf<B>>>; ROW] = entries!(TARGET: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14
        15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31);
    const MODELS: [Option<Model<StateOf<B>>>; ROW] = entries!(MODEL: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15
        16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31);
    const MASTERS: [Option<Master<StateOf<B>>>; ROW] = entries!(MASTER: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14
        15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31);
    const COUNTS: [Option<Counted<StateOf<B>>>; ROW] = entries!(COUNT: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14
        15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31);
    const INTERCEPTORS: [Option<Interceptor<StateOf<B>>>; ROW] = entries!(INTERCEPTOR: 0 1 2 3 4 5 6 7 8 9 10 11 12
        13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31);
    const CONNECTIONS: [Option<Connection<B>>; ROW] = entries!(CONNECTION: 0 1 2 3 4 5 6 7 8 9 10 11 12 13
        14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31);
}

/// The lists of the board `B` as a chip's, computed by the compiler.
///
/// A stable array can't take its length from a trait's constant, so each list is the start of an array of the least of
/// a few sizes that holds it: most of a bound's padding would only cost the compiler time and the program its bytes.
struct Merged<B>(PhantomData<B>);

/// The reference to `$list`, an array of the least size that holds `$len` entries, the last size the bound; only that
/// one is computed.
macro_rules! fitted {
    ($len:expr, $bound:expr, $list:expr) => {
        match $len {
            0 => &[],
            1..=16 => &{
                let list: [_; 16] = $list;
                list
            },
            17..=64 => &{
                let list: [_; 64] = $list;
                list
            },
            65..=256 => &{
                let list: [_; 256] = $list;
                list
            },
            _ => &{
                let list: [_; $bound] = $list;
                list
            },
        }
    };
}

/// The `count` entries of a board's list, at least one: the chip's, those of `chip`'s rows that are there, then the
/// board's `own`, and copies of the first behind them.
pub(super) const fn joined<T: Copy, const N: usize>(
    chip: &[&[Option<T>; ROW]],
    own: &[T],
    count: usize,
) -> [T; N] {
    let mut all = [entry(chip, own, count, 0); N];
    let mut k = 1;
    while k < count {
        all[k] = entry(chip, own, count, k);
        k += 1;
    }
    all
}

/// The entry `k` of the `count` of a board's list ([`joined`]).
const fn entry<T: Copy>(chip: &[&[Option<T>; ROW]], own: &[T], count: usize, k: usize) -> T {
    match chip[k / ROW][k % ROW] {
        Some(entry) => entry,
        None => own[k + own.len() - count],
    }
}

/// The first `count` of `all` sorted by their producers' ranks by counting them, each producer's in their order.
pub(super) const fn sorted<C: Chip, const N: usize>(
    all: [Connection<C>; N],
    count: usize,
) -> [Connection<C>; N] {
    // At `rank` the count of the connections of the ranks below it, then the place of the next one of its rank.
    let mut places = [0; PLACES + 2];
    let mut k = 0;
    while k < count {
        places[all[k].rank as usize + 1] += 1;
        k += 1;
    }
    let mut rank = 1;
    while rank < places.len() {
        places[rank] += places[rank - 1];
        rank += 1;
    }
    let mut list = all;
    let mut k = 0;
    while k < count {
        let place = &mut places[all[k].rank as usize];
        list[*place] = all[k];
        *place += 1;
        k += 1;
    }
    list
}

impl<B: Board> Merged<B> {
    /// The rows of the chip's lists, as many as the bounds take.
    const CHIP_TARGETS: &'static [&'static [Option<Target<StateOf<B>>>; ROW]; MAX_TARGETS / ROW] =
        &rows!(TARGETS: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    const CHIP_MODELS: &'static [&'static [Option<Model<StateOf<B>>>; ROW]; MAX_TARGETS / ROW] =
        &rows!(MODELS: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    const CHIP_MASTERS: &'static [&'static [Option<Master<StateOf<B>>>; ROW]; MAX_TARGETS / ROW] =
        &rows!(MASTERS: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    const CHIP_COUNTS: &'static [&'static [Option<Counted<StateOf<B>>>; ROW]; MAX_TARGETS / ROW] =
        &rows!(COUNTS: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    const CHIP_INTERCEPTORS: &'static [&'static [Option<Interceptor<StateOf<B>>>; ROW];
                 MAX_TARGETS / ROW] = &rows!(INTERCEPTORS: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    const CHIP_CONNECTIONS: &'static [&'static [Option<Connection<B>>; ROW];
                 MAX_CONNECTIONS / ROW] = &rows!(CONNECTIONS: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
        22 23 24 25 26 27 28 29 30 31);

    /// The chip's targets, checked as the chip's own, so that an error of the chip's has its message.
    const TARGETS: &'static [Target<StateOf<B>>] = {
        let _ = All::<B::Chip>::LAYOUT;
        let len = <B::Chip as Chip>::TARGETS.len();
        fitted!(len, MAX_TARGETS, joined(Self::CHIP_TARGETS, &[], len))
    };

    /// The chip's masters, checked as the chip's own. Their slots follow the board's models.
    const MASTERS: &'static [Master<StateOf<B>>] = {
        let _ = All::<B::Chip>::MODELS;
        let len = <B::Chip as Chip>::MASTERS.len();
        fitted!(len, MAX_TARGETS, joined(Self::CHIP_MASTERS, &[], len))
    };

    /// The chip's counts, checked as the chip's own.
    const COUNTS: &'static [Counted<StateOf<B>>] = {
        let _ = All::<B::Chip>::COUNTS;
        let len = <B::Chip as Chip>::COUNTS.len();
        fitted!(len, MAX_TARGETS, joined(Self::CHIP_COUNTS, &[], len))
    };

    /// The chip's interceptors, checked as the chip's own.
    const INTERCEPTORS: &'static [Interceptor<StateOf<B>>] = {
        let _ = All::<B::Chip>::INTERCEPTORS;
        let len = <B::Chip as Chip>::INTERCEPTORS.len();
        fitted!(len, MAX_TARGETS, joined(Self::CHIP_INTERCEPTORS, &[], len))
    };

    /// The models of the chip and of the board: at most [`MAX_TARGETS`], the board's each with a name.
    const MODEL_COUNT: usize = {
        let _ = All::<B::Chip>::MODELS;
        let (chip, own) = (<B::Chip as Chip>::MODELS.len(), <B as Board>::MODELS);
        // compile-time: a model's slot is a leaf of the agenda's tree, its index 16 bits (specs/architecture/agenda.md,
        // "Decisions").
        assert!(
            chip + own.len() <= MAX_TARGETS,
            "a board has at most 512 models, its chip's among them"
        );
        let mut k = 0;
        while k < own.len() {
            // compile-time: the targets are the chip's, and so are their models (specs/architecture/signals.md,
            // "Boards").
            assert!(
                matches!(own[k].ids, Ids::Name(_)),
                "a board's model has a name"
            );
            k += 1;
        }
        chip + own.len()
    };

    const MODELS: &'static [Model<StateOf<B>>] = fitted!(
        Self::MODEL_COUNT,
        MAX_TARGETS,
        joined(Self::CHIP_MODELS, <B as Board>::MODELS, Self::MODEL_COUNT)
    );

    /// The connections of the chip and of the board: at most [`MAX_CONNECTIONS`].
    const CONNECTION_COUNT: usize = {
        let _ = All::<B::Chip>::WIRING;
        let count = <B::Chip as Chip>::CONNECTIONS.len() + <B as Board>::CONNECTIONS.len();
        // compile-time: the list fits the waves' sets of MAX_CONNECTIONS bits (specs/architecture/signals.md,
        // "Decisions").
        assert!(
            count <= MAX_CONNECTIONS,
            "a board has at most 1024 connections, its chip's among them"
        );
        count
    };

    /// The connections, the chip's and the board's of one producer in this order.
    const CONNECTIONS: &'static [Connection<B>] = fitted!(
        Self::CONNECTION_COUNT,
        MAX_CONNECTIONS,
        sorted(
            joined(
                Self::CHIP_CONNECTIONS,
                <B as Board>::CONNECTIONS,
                Self::CONNECTION_COUNT
            ),
            Self::CONNECTION_COUNT
        )
    );
}

impl<B: Board> Chip for B {
    type State = StateOf<B>;
    const TARGETS: &'static [Target<StateOf<B>>] = Merged::<B>::TARGETS
        .split_at(<B::Chip as Chip>::TARGETS.len())
        .0;
    const CONNECTIONS: &'static [Connection<B>] = Merged::<B>::CONNECTIONS
        .split_at(Merged::<B>::CONNECTION_COUNT)
        .0;
    const MODELS: &'static [Model<StateOf<B>>] =
        Merged::<B>::MODELS.split_at(Merged::<B>::MODEL_COUNT).0;
    const MASTERS: &'static [Master<StateOf<B>>] = Merged::<B>::MASTERS
        .split_at(<B::Chip as Chip>::MASTERS.len())
        .0;
    const COUNTS: &'static [Counted<StateOf<B>>] = Merged::<B>::COUNTS
        .split_at(<B::Chip as Chip>::COUNTS.len())
        .0;
    const INTERCEPTORS: &'static [Interceptor<StateOf<B>>] = Merged::<B>::INTERCEPTORS
        .split_at(<B::Chip as Chip>::INTERCEPTORS.len())
        .0;
}
