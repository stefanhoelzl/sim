//! A chip whose lists are longer than a few entries, on a board that adds nothing (specs/architecture/signals.md,
//! "Boards"): each entry of the chip's lists logs its own index, and the board runs each of them as the chip alone does.

use sim::memory::{
    Access, Board, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, MemoryView, Model,
    ModelId, Producer, Shape, Target, Transfer, View, Width,
};
use sim::signal::{Change, Digital, Input, Level, Outputs};
use sim::time::{Instant, SimDuration};

/// The lengths of the chip's lists, each past 32 and no two equal.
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
