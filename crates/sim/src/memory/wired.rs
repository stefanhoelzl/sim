//! The delivery's own tests, which reach the bus's region and the wiring's helpers: every answer of a target with
//! connections, an access and a drive over a region shorter than the layout (`region-is-the-layout`), and the helpers
//! the compiler runs on a chip's list and on a board's.

use super::board::{ROW, joined, sorted};
use super::{
    Access, Board, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Ids, MAX_CONNECTIONS,
    MAX_TARGETS, MemoryView, Model, ModelId, NO_CONNECTION, NO_PLACE, NetOf, Producer, Shape,
    Target, TargetId, Transfer, View, Width, Wiring, consumer_of, extended, index_of, placed,
    rank_of, set_of,
};
use crate::signal::{Change, Digital, Input, Level, MicroVolts, Net, Outputs, Pull};
use crate::time::Instant;

/// The lever's base and the lamp's.
const LEVER: u32 = 0x100;
const LAMP: u32 = 0x200;

/// A producer of 16 bytes: its word at 0 sets its line on a write, high for a value other than 0, and turns it over on
/// a read; its word at 4 stores a write's value into its own word at 8, sets the line by the value's bit 0, and refuses
/// where its bit 1 is set, and a read turns the line over and refuses; from 8, plain bytes.
#[derive(Clone, Debug, PartialEq)]
struct Lever {
    line: Outputs<Digital, 1>,
}

impl MemoryView for Lever {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0x10;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 8,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        self.line.set(
            0,
            (!self.line.values()[0].level_from(access.instant().into())).into(),
        );
        if access.offset() == 4 {
            return Err(BusFault::new());
        }
        Ok(0)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if access.offset() == 0 {
            self.line.set(0, Level::from(value != 0).into());
            return Ok(());
        }
        view.store(8, Width::W32, value)
            .expect("the word lies in the view");
        self.line.set(0, Level::from(value & 1 != 0).into());
        if value & 2 != 0 {
            return Err(BusFault::new());
        }
        Ok(())
    }
}

/// A consumer of a word of plain bytes, which holds the count of its reactions, and a word whose callbacks refuse.
#[derive(Clone, Debug, PartialEq)]
struct Lamp {
    line: Input<Digital>,
    count: u32,
}

impl MemoryView for Lamp {
    const SIZE: u32 = 8;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 4,
        end: 8,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The rig's state: the lever, the lamp, and a tap of the lever's line with no model.
#[derive(Clone, Debug, PartialEq)]
struct Rig {
    lever: Lever,
    lamp: Lamp,
    tap: Input<Digital>,
}

/// The lever's outputs: its line.
struct FromLever;

impl<C: Chip<State = Rig>> Producer<C> for FromLever {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(LEVER));
    const OUTPUTS: fn(&mut Rig) -> &mut Self::Outputs = |r| &mut r.lever.line;
}

/// The lever's line into the lamp, whose reaction counts in its word.
struct ToLamp;

impl Consumer<RigChip> for ToLamp {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(LAMP));
    const INPUT: fn(&mut Rig) -> &mut Input<Digital> = |r| &mut r.lamp.line;
    const REACTION: fn(&mut Rig, &mut View<'_>, Change<Digital>) = |r, view, _| {
        r.lamp.count += 1;
        let _ = view.store(0, Width::W32, r.lamp.count);
    };
}

/// The lever's line into the tap, a consumer with no model.
struct ToTap;

impl Consumer<RigChip> for ToTap {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Rig) -> &mut Input<Digital> = |r| &mut r.tap;
}

/// The rig: the lever at [`LEVER`], the lamp at [`LAMP`].
struct RigChip;

impl Chip for RigChip {
    type State = Rig;
    const TARGETS: &'static [Target<Rig>] = &[
        Target {
            base: LEVER,
            shape: Shape::of::<Lever>(),
            read: |r: &mut Rig, view, access| super::read(&mut r.lever, view, access),
            write: |r: &mut Rig, view, access, value| {
                super::write(&mut r.lever, view, access, value)
            },
        },
        Target {
            base: LAMP,
            shape: Shape::of::<Lamp>(),
            read: |r: &mut Rig, view, access| super::read(&mut r.lamp, view, access),
            write: |r: &mut Rig, view, access, value| {
                super::write(&mut r.lamp, view, access, value)
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromLever, 0, ToLamp>(),
        Connection::of::<FromLever, 0, ToTap>(),
    ];
}

/// The rig's bus at reset.
fn rig() -> Bus<RigChip> {
    Bus::new(Rig {
        lever: Lever {
            line: Outputs::new([Digital::LOW]),
        },
        lamp: Lamp {
            line: Input::new(Digital::LOW),
            count: 0,
        },
        tap: Input::new(Digital::LOW),
    })
}

/// The word transfer at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// The instant of `ps` picoseconds.
fn ps(ps: u64) -> impl Fn() -> Instant {
    move || Instant::from_ps(ps)
}

/// The lever's change, by its target and whether it is recorded.
fn lever(change: Option<super::Change>) -> Option<(TargetId, bool)> {
    change.map(|change| (change.target(), change.recorded()))
}

/// Each answer of a write to a target with connections: a delivery whose reaction stored, recorded; the same level
/// again, none; a plain store of its own bytes, the transfer's; a store of its own bytes elsewhere with no delivery,
/// recorded; a callback that refuses after it delivered, a fault whose record holds the reaction's stores.
#[test]
fn a_target_with_connections_answers_each_write() {
    let mut bus = rig();
    let id = TargetId::holding::<RigChip>(LEVER).expect("the lever's id");
    let (recorded, plain) = (Some((id, true)), Some((id, false)));
    assert_eq!(bus.write(word(LEVER), 1, ps(10)).map(lever), Ok(recorded));
    assert_eq!(
        (bus.changed(), bus.now()),
        (&(0x200..0x204), Instant::from_ps(10))
    );
    assert_eq!(bus.write(word(LEVER), 1, ps(20)).map(lever), Ok(None));
    assert_eq!(bus.write(word(LEVER + 8), 5, ps(30)).map(lever), Ok(plain));
    assert_eq!(
        bus.write(word(LEVER + 4), 1, ps(40)).map(lever),
        Ok(recorded)
    );
    assert_eq!(
        (bus.changed(), bus.now()),
        (&(0x108..0x10C), Instant::from_ps(10))
    );
    assert_eq!(bus.write(word(LEVER + 4), 2, ps(50)), Err(BusFault::new()));
    assert_eq!(bus.changed(), &(0x108..0x204));
    assert_eq!(
        (bus.state().lamp.count, bus.fetch(LAMP, Width::W32)),
        (2, Ok(2))
    );
}

/// Each answer of a read: a delivery whose reaction stored, recorded; a callback that refuses after it delivered, a
/// fault; a plain load, no change; a read and a write past its window, a fault; and the lamp's refusals.
#[test]
fn a_target_with_connections_answers_each_read() {
    let mut bus = rig();
    let id = TargetId::holding::<RigChip>(LEVER).expect("the lever's id");
    let read = bus.read(word(LEVER), ps(60));
    assert_eq!(
        read.map(|(value, change)| (value, lever(change))),
        Ok((0, Some((id, true))))
    );
    assert_eq!(bus.read(word(LEVER + 4), ps(70)), Err(BusFault::new()));
    assert_eq!(bus.read(word(LEVER + 8), ps(80)), Ok((0, None)));
    assert_eq!(bus.read(word(LEVER + 0x10), ps(90)), Err(BusFault::new()));
    assert_eq!(bus.read(word(LAMP + 4), ps(90)), Err(BusFault::new()));
    assert_eq!(bus.write(word(LAMP + 4), 1, ps(90)), Err(BusFault::new()));
    assert_eq!(
        bus.write(word(LEVER + 0x10), 1, ps(90)),
        Err(BusFault::new())
    );
    let state = bus.state();
    assert_eq!(
        (state.lamp.count, state.tap.last().at),
        (2, Instant::from_ps(70))
    );
    assert_eq!(bus.fetch(LAMP, Width::W32), Ok(2));
}

/// Where the region ends before the layout (`region-is-the-layout`), a bug of sim, an access to a target with
/// connections faults before its callback, and a drive delivers nothing: no input changes.
#[test]
fn over_a_region_shorter_than_the_layout_nothing_is_delivered() {
    let mut bus = rig();
    bus.region = Box::new([0; 3]);
    assert_eq!(bus.write(word(LEVER), 1, ps(10)), Err(BusFault::new()));
    assert_eq!(bus.read(word(LEVER), ps(10)), Err(BusFault::new()));
    bus.drive(|r| r.lever.line.set(0, Digital::HIGH));
    let state = bus.state();
    assert_eq!(
        (state.lamp.line.value(), state.tap.value(), state.lamp.count),
        (Digital::LOW, Digital::LOW, 0)
    );
}

/// The helpers the compiler runs on a chip's list: a target by its base, a range of connections extended, a
/// producer's rank, and whether a consumer is placed; a connection made and copied at run time.
#[test]
fn the_wiring_s_helpers_find_rank_and_extend() {
    let targets = RigChip::TARGETS;
    assert_eq!(
        [LEVER, LAMP, 0x300].map(|base| index_of(targets, base)),
        [Some(0), Some(1), None]
    );
    assert_eq!((extended((0, 0), 3), extended((1, 3), 3)), ((3, 4), (1, 4)));
    assert_eq!(
        [None, Some(LAMP), Some(0x300)].map(|base| rank_of::<RigChip>(base.map(ModelId::Target))),
        [0, 2, usize::MAX]
    );
    assert_eq!(
        [None, Some(LAMP), Some(0x300)].map(|base| placed::<RigChip>(base.map(ModelId::Target))),
        [true, true, false]
    );
    let (lamp, tap) = (
        Connection::<RigChip>::of::<FromLever, 0, ToLamp>(),
        Connection::<RigChip>::of::<FromLever, 0, ToTap>(),
    );
    assert_eq!((lamp.consumer, tap.consumer), (1, u16::MAX));
    assert_eq!(
        [Some(ModelId::Target(LAMP)), None].map(consumer_of::<RigChip>),
        [(1, (0x10, 4)), (u16::MAX, (0, 0))]
    );
    #[expect(
        clippy::clone_on_copy,
        reason = "the hand-written Clone, which a copy doesn't call"
    )]
    let copy = lamp.clone();
    assert_eq!(
        format!("{copy:?}"),
        "Connection { from: Some(Target(256)), to: Some(Target(512)), .. }"
    );
}

/// A chip of `T` targets, `M` models, at most as many, and `C` connections of host code's into the core, each entry
/// with its own index: a target and its model by their base, a connection by its line.
struct Long<const T: usize, const M: usize, const C: usize>;

/// The step between the bases of a [`Long`] chip's targets.
const STEP: u32 = 0x10;

/// The bases of a [`Long`] chip's targets.
const BASES: &[u32; MAX_TARGETS] = &{
    let mut bases = [0; MAX_TARGETS];
    let mut k = 1;
    while k < bases.len() {
        bases[k] = bases[k - 1] + STEP;
        k += 1;
    }
    bases
};

/// The wake-up of a [`Long`] chip's models.
fn idle(_: &mut Rig, _: &mut View<'_>, _: Instant) {}

impl<const T: usize, const M: usize, const C: usize> Chip for Long<T, M, C> {
    type State = Rig;
    const TARGETS: &'static [Target<Rig>] = &{
        let mut all = [RigChip::TARGETS[0]; T];
        let mut k = 0;
        while k < T {
            all[k].base = BASES[k];
            k += 1;
        }
        all
    };
    const MODELS: &'static [Model<Rig>] = &{
        let mut all = [Model::at(&[], idle); M];
        let mut k = 0;
        while k < M {
            all[k] = Model::at(BASES.split_at(k).1.split_at(1).0, idle);
            k += 1;
        }
        all
    };
    const CONNECTIONS: &'static [Connection<Self>] = &{
        let of = RigChip::CONNECTIONS[1];
        let mut all = [Connection {
            from: None,
            line: 0,
            rank: 0,
            to: None,
            consumer: of.consumer,
            commit: of.commit,
            marks: of.marks,
            react: of.react,
            step: of.step,
            input: of.input,
        }; C];
        let mut k = 0;
        while k < C {
            all[k].line = k;
            k += 1;
        }
        all
    };
}

/// A [`Long`] chip on a board that adds nothing.
struct OnBoard<const T: usize, const M: usize, const C: usize>;

impl<const T: usize, const M: usize, const C: usize> Board for OnBoard<T, M, C> {
    type Chip = Long<T, M, C>;
    type State = Rig;
    const MODELS: &'static [Model<Rig>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] = &[];

    fn chip(state: &Rig) -> &Rig {
        state
    }

    fn chip_mut(state: &mut Rig) -> &mut Rig {
        state
    }
}

impl<const T: usize, const M: usize, const C: usize> OnBoard<T, M, C> {
    /// The base of each target, that of each model's target, and the line of each connection in the board's lists as a
    /// chip's, read by the compiler, so that no entry's functions are built.
    const READ: ([u32; T], [u32; M], [usize; C]) = {
        let (targets, models, connections) = (
            <Self as Chip>::TARGETS,
            <Self as Chip>::MODELS,
            <Self as Chip>::CONNECTIONS,
        );
        assert!(targets.len() == T && models.len() == M && connections.len() == C);
        let mut read = ([0; T], [0; M], [0; C]);
        let mut k = 0;
        while k < T {
            read.0[k] = targets[k].base;
            k += 1;
        }
        let mut k = 0;
        while k < M {
            if let Ids::Targets(bases) = models[k].ids {
                read.1[k] = bases[0];
            }
            k += 1;
        }
        let mut k = 0;
        while k < C {
            read.2[k] = connections[k].line;
            k += 1;
        }
        read
    };

    /// Each entry of the board's lists is the chip's at its index.
    fn check() {
        let (targets, models, connections) = &Self::READ;
        assert_eq!(targets[..], BASES[..T]);
        assert_eq!(models[..], BASES[..M]);
        assert!(connections.iter().copied().eq(0..C), "{connections:?}");
    }
}

/// A chip's lists on a board keep each entry at its index, at the edges of the sizes the board's arrays come in and at
/// the bounds.
#[test]
fn a_chip_s_lists_on_a_board_keep_each_entry_s_index() {
    OnBoard::<0, 0, 0>::check();
    OnBoard::<1, 1, 1>::check();
    OnBoard::<17, 16, 64>::check();
    OnBoard::<64, 17, 65>::check();
    OnBoard::<65, 64, 16>::check();
    OnBoard::<256, 65, 17>::check();
    OnBoard::<257, 256, 257>::check();
    OnBoard::<258, 257, 256>::check();
    OnBoard::<MAX_TARGETS, MAX_TARGETS, MAX_CONNECTIONS>::check();
    // The board gives the chip's state, and its models' wake-up does nothing.
    let mut rig = rig().state().clone();
    idle(&mut rig, &mut View::of(&mut []), Instant::from_ps(0));
    let same = OnBoard::<1, 1, 1>::chip_mut(&mut rig).clone();
    assert_eq!(OnBoard::<1, 1, 1>::chip(&rig), &same);
}

/// A board's list as the compiler joins it: the chip's two entries, then the board's three, and copies of the first
/// behind them; the board's alone; and a chip's entries past its first row.
#[test]
fn a_board_s_list_is_the_chip_s_then_its_own() {
    let (mut row, none) = ([None; ROW], [None; ROW]);
    [row[0], row[1]] = [Some(7), Some(8)];
    assert_eq!(
        joined(&[&row, &none], &[1, 2, 3], 5),
        [7, 8, 1, 2, 3, 7, 7, 7]
    );
    assert_eq!(
        joined(&[&none, &none], &[1, 2, 3], 3),
        [1, 2, 3, 1, 1, 1, 1, 1]
    );
    let mut full = [Some(4); ROW];
    full[ROW - 1] = Some(5);
    let list: [_; ROW + 3] = joined(&[&full, &row], &[9], ROW + 3);
    assert_eq!(list[ROW - 2..], [4, 5, 7, 8, 9]);
}

/// A board's connections as the compiler sorts them, by their producers' ranks, those of one rank in the order they
/// came; the entry past the count stays.
#[test]
fn a_board_s_connections_are_sorted_by_producer() {
    let lamp = Connection::<RigChip>::of::<FromLever, 0, ToLamp>();
    let list = [(3, 0), (3, 1), (1024, 2), (0, 3), (3, 4), (2, 5), (1, 6)]
        .map(|(rank, line)| Connection { line, rank, ..lamp });
    assert_eq!(
        sorted(list, 6).map(|connection| (connection.rank, connection.line)),
        [(0, 3), (2, 5), (3, 0), (3, 1), (3, 4), (1024, 2), (1, 6)]
    );
}

/// The marks of a target whose connections go from lines of two words, the higher word first in the list: the words in
/// their order, each with its lines and the place of its first head; the heads by line; and each line's connections
/// chained in the list's order. A target after it with no connection has no word.
#[test]
fn the_wiring_s_marks_hold_each_line_s_connections() {
    let lamp = Connection::<RigChip>::of::<FromLever, 0, ToLamp>();
    let list = [130, 3, 130, 1, 3].map(|line| Connection { line, ..lamp });
    let mut wiring = Wiring::EMPTY;
    wiring.from[0] = (0, 5);
    let (wiring, places) = wiring.with_marks(&list, 0, (0, 0));
    let (wiring, after) = wiring.with_marks(&list, 1, places);
    assert_eq!((places, after), ((2, 3), (2, 3)));
    assert_eq!(wiring.marked[..2], [(0, 2), (2, 2)]);
    assert_eq!(
        [0, 1].map(|k: usize| {
            let entry = wiring.words[k];
            (entry.word, entry.lines, entry.heads)
        }),
        [(0, 0b1010, 0), (2, 0b100, 2)]
    );
    assert_eq!(wiring.heads[..3], [3, 1, 0]);
    assert_eq!(
        wiring.next[..5],
        [2, 4, NO_CONNECTION, NO_CONNECTION, NO_CONNECTION]
    );
}

/// The marks of a target with a connection from each line up to its last, in another order in the list than the lines':
/// the heads are by line, as where a line between has none, and a line's two connections are chained in the list's order.
#[test]
fn the_marks_of_lines_without_a_gap_hold_each_line_s_connections() {
    let lamp = Connection::<RigChip>::of::<FromLever, 0, ToLamp>();
    let list = [2, 0, 1, 0].map(|line| Connection { line, ..lamp });
    let mut wiring = Wiring::EMPTY;
    wiring.from[0] = (0, 4);
    let (wiring, places) = wiring.with_marks(&list, 0, (0, 0));
    assert_eq!((places, wiring.words[0].lines), ((1, 3), 0b111));
    assert_eq!(wiring.heads[..3], [1, 2, 0]);
    assert_eq!(wiring.next[..2], [NO_CONNECTION, 3]);
}

/// On a chip with connections, each access starts the record empty: after a recorded change, an access that faults
/// before any delivery, past the lever's window, leaves it empty, so that the core finds no stores there.
#[test]
fn an_access_that_faults_before_a_delivery_records_nothing() {
    let mut bus = rig();
    bus.write(word(LEVER), 1, ps(10))
        .expect("the lever takes the write");
    assert_eq!(bus.changed(), &(0x200..0x204));
    assert_eq!(bus.read(word(LEVER + 0x10), ps(20)), Err(BusFault::new()));
    assert_eq!(bus.changed(), &(0..0));
}

/// The rig's chip whose lever backs no bytes: its leaf needs none of the region before its callback.
struct BareChip;

/// The bare lever's line into the lamp, and into the tap, which makes its accesses end runs.
struct BareLine<const TAP: bool>;

impl<const TAP: bool> Consumer<BareChip> for BareLine<TAP> {
    type Value = Digital;
    const MODEL: Option<ModelId> = if TAP {
        None
    } else {
        Some(ModelId::Target(LAMP))
    };
    const INPUT: fn(&mut Rig) -> &mut Input<Digital> = if TAP {
        |r| &mut r.tap
    } else {
        |r| &mut r.lamp.line
    };
}

/// The bare lever's window: a word of callbacks, no bytes.
struct Bare;

impl MemoryView for Bare {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

impl Chip for BareChip {
    type State = Rig;
    const TARGETS: &'static [Target<Rig>] = &[
        Target {
            base: LEVER,
            shape: Shape::of::<Bare>(),
            read: |_, view, access| super::read(&mut Bare, view, access),
            write: |r: &mut Rig, view, access, value| {
                r.lever.line.set(0, Level::from(value != 0).into());
                super::write(&mut Bare, view, access, value)
            },
        },
        RigChip::TARGETS[1],
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromLever, 0, BareLine<false>>(),
        Connection::of::<FromLever, 0, BareLine<true>>(),
    ];
}

/// The same for a producer that backs no bytes, whose callback, which sets its line and refuses, runs before the region is
/// asked for: no input changes, where over the whole region both do.
#[test]
fn a_producer_of_no_bytes_delivers_nothing_over_a_shorter_region() {
    let mut bus = Bus::<BareChip>::new(rig().state().clone());
    let inputs = |bus: &Bus<BareChip>| (bus.state().lamp.line.value(), bus.state().tap.value());
    assert_eq!(bus.write(word(LEVER), 1, ps(10)), Err(BusFault::new()));
    assert_eq!(inputs(&bus), (Digital::HIGH, Digital::HIGH));
    assert_eq!(bus.read(word(LEVER), ps(15)), Err(BusFault::new()));
    bus.region = Box::new([0; 3]);
    assert_eq!(bus.write(word(LEVER), 0, ps(20)), Err(BusFault::new()));
    assert_eq!(inputs(&bus), (Digital::HIGH, Digital::HIGH));
}

/// The outputs whose marks a delivery reads: the lever's one word, of line 0; none for the lamp, whose model has no
/// connection, and none for the core, at no place.
#[test]
fn only_a_model_with_connections_has_a_set_of_marks() {
    let lines = |place| set_of::<RigChip>(place).map(|(words, _)| words.len());
    assert_eq!(
        [0, 1, usize::from(NO_PLACE)].map(lines),
        [Some(1), None, None]
    );
}

/// A chip whose state is a net alone, and the net.
struct Alone;
struct Lone;

impl Chip for Alone {
    type State = Net<1>;
    const TARGETS: &'static [Target<Net<1>>] = &[];
}

impl NetOf<Alone> for Lone {
    type Net = Net<1>;
    const NAME: &'static str = "lone";
    const NET: fn(&mut Net<1>) -> &mut Net<1> = |net| net;
}

/// The model of a net has the net's name, and its wake-up, for which no net asks, changes nothing.
#[test]
fn a_net_s_model_does_nothing_at_a_wake_up() {
    let model = <Lone as NetOf<Alone>>::MODEL;
    assert!(matches!(model.ids, Ids::Name("lone")));
    let mut net = Net::pulled(Pull::Up, MicroVolts::from_mv(3_300));
    let before = net.clone();
    let mut view = View::of(&mut []);
    (model.wake)(
        <Lone as NetOf<Alone>>::NET(&mut net),
        &mut view,
        Instant::from_ps(1),
    );
    assert_eq!((&net, view.wake()), (&before, None));
}
