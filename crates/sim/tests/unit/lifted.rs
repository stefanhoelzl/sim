//! Two chips whose lists are longer than a few entries, each on a board (specs/architecture/signals.md, "Boards"): each
//! entry of a chip's lists logs its own index, and the board runs each of them as the chip alone does. The first chip
//! has the targets, the models, and the connections, on a board that adds nothing; the second the masters, the counts,
//! and the interceptors, on a board with a model of its own.

use sim::memory::{
    Access, AddressRange, Board, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Counted,
    Interceptor, Master, MemoryView, Model, ModelId, Producer, Shape, Step, Target, Transfer, View,
    Width,
};
use sim::signal::{Change, Digital, Edges, Input, Level, Outputs};
use sim::time::{Instant, SimDuration};

/// The lengths of the first chip's lists, each past 32 and no two equal.
const TARGETS: usize = 34;
const MODELS: usize = 35;
const CONNECTIONS: usize = 65;

/// What ran, with the entry's index: a target's read or write, a connection's reaction, a model's wake-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ran {
    Read(usize),
    Write(usize),
    Reaction(usize),
    Wake(usize),
}

/// A pair of lines per target, and an input per connection.
#[derive(Clone, Debug, PartialEq)]
struct Grid {
    lines: Vec<Outputs<Digital, 2>>,
    inputs: Vec<Input<Digital>>,
    log: Vec<Ran>,
}

/// Target `K`: a write sets its two lines.
struct Port<'a, const K: usize>(&'a mut Grid);

impl<const K: usize> MemoryView for Port<'_, K> {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        self.0.log.push(Ran::Read(K));
        Ok(0)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, value: u32) -> Result<(), BusFault> {
        self.0.log.push(Ran::Write(K));
        for line in 0..2 {
            self.0.lines[K].set(line, Level::from(value != 0).into());
        }
        Ok(())
    }
}

/// The base of target `k`.
#[expect(clippy::cast_possible_truncation, reason = "below TARGETS")]
const fn base(k: usize) -> u32 {
    4 * k as u32
}

const fn port<const K: usize>() -> Target<Grid> {
    Target {
        base: base(K),
        shape: Shape::of::<Port<'_, K>>(),
        read: |g, view, access| sim::memory::read(&mut Port::<K>(g), view, access),
        write: |g, view, access, value| sim::memory::write(&mut Port::<K>(g), view, access, value),
    }
}

/// The models' names: a letter each.
const NAMES: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHI";

const fn name(k: usize) -> &'static str {
    NAMES.split_at(k).1.split_at(1).0
}

const fn model<const K: usize>() -> Model<Grid> {
    Model::named(const { name(K) }, |g, _, _| g.log.push(Ran::Wake(K)))
}

/// The lines of target `K / 2`, and the input of connection `K`, whose reaction wakes model `K % MODELS` 500 ps later.
struct Lines<const K: usize>;
struct Sink<const K: usize>;

impl<const K: usize> Producer<GridChip> for Lines<K> {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(base(K / 2)));
    const OUTPUTS: fn(&mut Grid) -> &mut Self::Outputs = |g| &mut g.lines[K / 2];
}

impl<const K: usize> Consumer<GridChip> for Sink<K> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Name(name(K % MODELS)));
    const INPUT: fn(&mut Grid) -> &mut Input<Digital> = |g| &mut g.inputs[K];
    const REACTION: fn(&mut Grid, &mut View<'_>, Change<Digital>) = |g, view, change| {
        g.log.push(Ran::Reaction(K));
        view.wake_at(Some(change.at + SimDuration::from_ps(500)));
    };
}

macro_rules! ports {
    ($($k:literal)*) => { &[$(port::<$k>()),*] };
}
macro_rules! models {
    ($($k:literal)*) => { &[$(model::<$k>()),*] };
}
macro_rules! connections {
    ($($k:literal)*) => { &[$(Connection::of::<Lines<$k>, { $k % 2 }, Sink<$k>>()),*] };
}

struct GridChip;

impl Chip for GridChip {
    type State = Grid;
    const TARGETS: &'static [Target<Grid>] = ports!(
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33
    );
    const MODELS: &'static [Model<Grid>] = models!(
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34
    );
    const CONNECTIONS: &'static [Connection<Self>] = connections!(
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39
        40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64
    );
}

/// The chip on a board that adds nothing.
struct OnBoard;

impl Board for OnBoard {
    type Chip = GridChip;
    type State = Grid;
    const MODELS: &'static [Model<Grid>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] = &[];

    fn chip(state: &Grid) -> &Grid {
        state
    }

    fn chip_mut(state: &mut Grid) -> &mut Grid {
        state
    }
}

/// The state after a read and a write of each target in turn, 1 000 ps apart, each with the wake-ups it leads to.
fn run<C: Chip<State = Grid>>() -> Grid {
    let mut bus = Bus::<C>::new(Grid {
        lines: vec![Outputs::new([Digital::LOW; 2]); TARGETS],
        inputs: vec![Input::new(Digital::LOW); CONNECTIONS],
        log: Vec::new(),
    });
    for k in 0..TARGETS {
        let word = Transfer::new(base(k), Width::W32).expect("an aligned word transfer");
        let at = 1_000 * (k as u64 + 1);
        assert!(bus.read(word, || Instant::from_ps(at)).is_ok());
        assert!(bus.write(word, 1, || Instant::from_ps(at)).is_ok());
        bus.wake(Instant::from_ps(at + 500));
    }
    bus.state().clone()
}

/// Every target, connection, and model of the chip runs on the board as on the chip alone, each at its own index: a
/// target's read, its write, the reactions of its lines' connections, and the wake-ups of the models they name, in the
/// list's order.
#[test]
fn each_entry_of_a_chip_s_lists_runs_on_a_board() {
    assert_eq!(
        [
            GridChip::TARGETS.len(),
            GridChip::MODELS.len(),
            GridChip::CONNECTIONS.len()
        ],
        [TARGETS, MODELS, CONNECTIONS]
    );
    assert_eq!(
        [
            <OnBoard as Chip>::TARGETS.len(),
            <OnBoard as Chip>::MODELS.len(),
            <OnBoard as Chip>::CONNECTIONS.len()
        ],
        [TARGETS, MODELS, CONNECTIONS]
    );
    let mut expected = Vec::new();
    for k in 0..TARGETS {
        expected.extend([Ran::Read(k), Ran::Write(k)]);
        let own: Vec<_> = [2 * k, 2 * k + 1]
            .into_iter()
            .filter(|connection| *connection < CONNECTIONS)
            .collect();
        expected.extend(own.iter().map(|connection| Ran::Reaction(*connection)));
        let mut woken: Vec<_> = own.iter().map(|connection| connection % MODELS).collect();
        woken.sort_unstable();
        expected.extend(woken.into_iter().map(Ran::Wake));
    }
    let (alone, on_board) = (run::<GridChip>(), run::<OnBoard>());
    assert_eq!(alone.log, expected);
    assert_eq!(on_board, alone);
}

/// The lengths of the second chip's lists, each past 32 and no two equal, and its targets: one per master, and a RAM.
const MASTERS: usize = 35;
const COUNTS: usize = 34;
const INTERCEPTORS: usize = 33;
/// The RAM, which every interceptor's range covers, and an address that no target has.
const RAM: u32 = 0x1000;
const NOWHERE: u32 = 0x2000;

/// What ran of the second chip, with the entry's index: a count's function, a master's two, an interceptor's catch-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Did {
    Count(usize),
    Wake(usize),
    Answer(usize),
    CatchUp(usize),
}

/// The second chip's state: a count per entry, and the log.
#[derive(Clone, Debug, PartialEq)]
struct Yard {
    counts: Vec<Edges>,
    log: Vec<Did>,
}

/// The registers of master `k`: a write wakes it 500 ps later.
const fn start(k: usize) -> Target<Yard> {
    Target {
        base: base(k),
        shape: Shape::of::<Port<'_, 0>>(),
        read: |_, _, _| Ok(0),
        write: |_, view, access, _| {
            view.wake_at(Some(access.instant() + SimDuration::from_ps(500)));
            Ok(())
        },
    }
}

/// The RAM: a word that reads 0.
const MEMORY: Target<Yard> = Target {
    base: RAM,
    shape: Shape::of::<Port<'_, 0>>(),
    read: |_, _, _| Ok(0),
    write: |_, _, _, _| Ok(()),
};

/// Master `K`: one transfer, which is refused; where it has an interceptor, its wake-up sets the range.
const fn master<const K: usize>() -> Master<Yard> {
    Master {
        target: base(K),
        wake: |yard, view, _| {
            yard.log.push(Did::Wake(K));
            if K < INTERCEPTORS {
                view.intercept(AddressRange {
                    start: RAM.into(),
                    end: u64::from(RAM) + 4,
                    read: true,
                    write: true,
                });
            }
            Transfer::new(NOWHERE, Width::W32).map(Step::Read)
        },
        answer: |yard, _, _, _| {
            yard.log.push(Did::Answer(K));
            None
        },
    }
}

const fn count<const K: usize>() -> Counted<Yard> {
    Counted {
        target: base(K),
        edges: |yard| {
            yard.log.push(Did::Count(K));
            &mut yard.counts[K]
        },
    }
}

const fn interceptor<const K: usize>() -> Interceptor<Yard> {
    Interceptor {
        target: base(K),
        catch_up: |yard, _, _| yard.log.push(Did::CatchUp(K)),
    }
}

macro_rules! entries {
    ($of:ident: $($k:literal)*) => { &[$($of::<$k>()),*] };
}
macro_rules! starts {
    ($($k:literal)*) => { &[$(start($k)),*, MEMORY] };
}

struct YardChip;

impl Chip for YardChip {
    type State = Yard;
    const TARGETS: &'static [Target<Yard>] = starts!(
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34
    );
    const MASTERS: &'static [Master<Yard>] = entries!(master:
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34
    );
    const COUNTS: &'static [Counted<Yard>] = entries!(count:
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33
    );
    const INTERCEPTORS: &'static [Interceptor<Yard>] = entries!(interceptor:
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32
    );
}

/// The second chip's board: the chip's state, and a model of its own, which a line of host code's wakes.
#[derive(Clone, Debug, PartialEq)]
struct Site {
    yard: Yard,
    bell: Outputs<Digital, 1>,
    heard: Input<Digital>,
    /// The instants in ps at which the board's model woke.
    woke: Vec<u64>,
}

struct Bell;
struct Guard;

impl Producer<Site> for Bell {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Site) -> &mut Self::Outputs = |site| &mut site.bell;
}

impl Consumer<Site> for Guard {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Name("guard"));
    const INPUT: fn(&mut Site) -> &mut Input<Digital> = |site| &mut site.heard;
    const REACTION: fn(&mut Site, &mut View<'_>, Change<Digital>) =
        |_, view, change| view.wake_at(Some(change.at + SimDuration::from_ps(250)));
}

impl Board for Site {
    type Chip = YardChip;
    type State = Self;
    const MODELS: &'static [Model<Self>] = &[Model::named("guard", |site, _, at| {
        site.woke.push(at.as_ps());
    })];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Bell, 0, Guard>()];

    fn chip(state: &Self) -> &Yard {
        &state.yard
    }

    fn chip_mut(state: &mut Self) -> &mut Yard {
        &mut state.yard
    }
}

/// The lengths of a chip's lists that a board takes as they are.
const fn lengths<C: Chip>() -> [usize; 4] {
    [
        C::TARGETS.len(),
        C::MASTERS.len(),
        C::COUNTS.len(),
        C::INTERCEPTORS.len(),
    ]
}

/// The bus over `state` after a read and a write of master `k`'s registers at 1 000 ps, and the wake-ups to 1 500 ps.
fn started<C: Chip>(state: C::State, k: usize) -> Bus<C> {
    let mut bus = Bus::<C>::new(state);
    let word = Transfer::new(base(k), Width::W32).expect("an aligned word transfer");
    let at = Instant::from_ps(1_000);
    assert!(bus.read(word, || at).is_ok());
    assert!(bus.write(word, 1, || at).is_ok());
    bus.wake(Instant::from_ps(1_500));
    bus
}

/// Every master, count, and interceptor of the chip runs on the board as on the chip alone, each at its own index: the
/// count at a read of its target, the master's wake-up and its transfer's answer, and the catch-up of the range it set.
/// The masters' slots follow the one of the board's own model, which wakes only once its line moves.
#[test]
fn each_master_count_and_interceptor_of_a_chip_runs_on_a_board_with_a_model_of_its_own() {
    let all = [MASTERS + 1, MASTERS, COUNTS, INTERCEPTORS];
    assert_eq!([lengths::<YardChip>(), lengths::<Site>()], [all; 2]);
    assert_eq!(<Site as Chip>::MODELS.len(), 1);
    let yard = Yard {
        counts: vec![Edges::new(Digital::LOW, Instant::from_ps(0)); COUNTS],
        log: Vec::new(),
    };
    for k in 0..MASTERS {
        let expected: Vec<_> = [
            (k < COUNTS).then_some(Did::Count(k)),
            Some(Did::Wake(k)),
            Some(Did::Answer(k)),
            (k < INTERCEPTORS).then_some(Did::CatchUp(k)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let alone = started::<YardChip>(yard.clone(), k);
        assert_eq!(alone.state().log, expected, "master {k}");
        let site = Site {
            yard: yard.clone(),
            bell: Outputs::new([Digital::LOW]),
            heard: Input::new(Digital::LOW),
            woke: Vec::new(),
        };
        let mut on_board = started::<Site>(site, k);
        assert_eq!(&on_board.state().yard, alone.state(), "master {k}");
        assert_eq!(on_board.state().woke, [], "master {k}");
        on_board.drive(|site| site.bell.set(0, Digital::HIGH));
        on_board.wake(Instant::from_ps(2_000));
        assert_eq!(on_board.state().woke, [1_750], "master {k}");
    }
}
