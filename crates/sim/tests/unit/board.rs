//! Models of several targets, models with a name, and boards (specs/architecture/signals.md, "Boards"; agenda.md,
//! "Concepts"), on toy chips driven through the bus at instants. Every expected value is worked out by hand.

use sim::memory::{
    Access, Board, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, MemoryView, Model,
    ModelId, OnChip, Producer, Shape, Target, Transfer, View, Width,
};
use sim::signal::{Change, Digital, Input, Level, Outputs};
use sim::time::{Instant, SimDuration};

/// The instant of `ps` picoseconds.
const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The word transfer at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// Whether `level` is high, as a register reads it.
const fn bit(level: Level) -> u32 {
    match level {
        Level::High => 1,
        Level::Low => 0,
    }
}

// ---- a chip of a model with two targets and one with a name ----

/// The targets of the port's model, its first one the later on the bus, and a plain word that no model has.
const LEFT: u32 = 0x100;
const PLAIN: u32 = 0x180;
const RIGHT: u32 = 0x200;

/// The lamp's delay, from a change of its line to its answer.
const LAG: SimDuration = SimDuration::from_ps(500);

/// The chip: a port of two targets, a pin and a line each, and a lamp, which has a name and answers a change of its
/// line `LAG` later.
#[derive(Clone, Debug, PartialEq)]
struct Kit {
    lines: Outputs<Digital, 2>,
    pins: [Input<Digital>; 2],
    /// The port's wake-ups.
    woken: Vec<Instant>,
    lamp: Input<Digital>,
    light: Outputs<Digital, 1>,
    /// Whether the views of the lamp's wake-up and reaction held a byte.
    bytes: bool,
}

impl Kit {
    fn new() -> Self {
        Self {
            lines: Outputs::new([Digital::LOW; 2]),
            pins: [Input::new(Digital::LOW); 2],
            woken: Vec::new(),
            lamp: Input::new(Digital::LOW),
            light: Outputs::new([Digital::LOW]),
            bytes: false,
        }
    }
}

/// The side `P` of the port: a write of word 0 sets its line, one of word 4 arms the model at the instant written, in
/// ps; word 8, plain bytes, holds what its last reaction or wake-up stored.
struct Side<'a, const P: usize>(&'a mut Kit);

impl<const P: usize> MemoryView for Side<'_, P> {
    const SIZE: u32 = 12;
    const BACKED: u32 = 12;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 8,
        read: false,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if access.offset() == 0 {
            self.0.lines.set(P, Level::from(value != 0).into());
        } else {
            view.wake_at(Some(ps(u64::from(value))));
        }
        Ok(())
    }
}

/// A word of plain bytes.
struct Plain;

impl MemoryView for Plain {
    const SIZE: u32 = 4;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The side `P` at `base`.
const fn side<const P: usize>(base: u32) -> Target<Kit> {
    Target {
        base,
        shape: Shape::of::<Side<'_, P>>(),
        read: |k, view, access| sim::memory::read(&mut Side::<P>(k), view, access),
        write: |k, view, access, value| sim::memory::write(&mut Side::<P>(k), view, access, value),
    }
}

const LAMP: &str = "lamp";

/// The port's lines, named by the target of either side.
struct Lines<const BASE: u32>;

impl<const BASE: u32> Producer<KitChip> for Lines<BASE> {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(BASE));
    const OUTPUTS: fn(&mut Kit) -> &mut Self::Outputs = |k| &mut k.lines;
}

/// The pin of side `P`, at `BASE`: its reaction stores the level, over 0x10, in its own side's bytes.
struct Pin<const P: usize, const BASE: u32>;

impl<const P: usize, const BASE: u32> Consumer<KitChip> for Pin<P, BASE> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(BASE));
    const INPUT: fn(&mut Kit) -> &mut Input<Digital> = |k| &mut k.pins[P];
    const REACTION: fn(&mut Kit, &mut View<'_>, Change<Digital>) = |_, view, change| {
        let _ = view.store(
            8,
            Width::W32,
            0x10 | bit(change.after.level_from(change.at)),
        );
    };
}

/// The lamp's line, and its light.
struct LampLine;
struct Light;

impl Consumer<KitChip> for LampLine {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Name(LAMP));
    const INPUT: fn(&mut Kit) -> &mut Input<Digital> = |k| &mut k.lamp;
    const REACTION: fn(&mut Kit, &mut View<'_>, Change<Digital>) = |k, view, change| {
        k.bytes |= view.load(0, Width::W8).is_ok();
        view.wake_at(Some(change.at + LAG));
    };
}

impl Producer<KitChip> for Light {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(LAMP));
    const OUTPUTS: fn(&mut Kit) -> &mut Self::Outputs = |k| &mut k.light;
}

/// The left line into the right pin, the right line into the lamp, and the light into the left pin.
struct KitChip;

impl Chip for KitChip {
    type State = Kit;
    const TARGETS: &'static [Target<Kit>] = &[
        side::<0>(LEFT),
        Target {
            base: PLAIN,
            shape: Shape::of::<Plain>(),
            read: |_, view, access| sim::memory::read(&mut Plain, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Plain, view, access, value),
        },
        side::<1>(RIGHT),
    ];
    const MODELS: &'static [Model<Kit>] = &[
        Model::named(LAMP, |k, view, at| {
            k.bytes |= view.load(0, Width::W8).is_ok();
            let level = k.lamp.signal().level_from(at);
            k.light.set(0, level.into());
        }),
        Model::at(&[RIGHT, LEFT], |k, view, at| {
            k.woken.push(at);
            let _ = view.store(8, Width::W32, 0xA);
        }),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Lines<LEFT>, 0, Pin<1, RIGHT>>(),
        Connection::of::<Lines<RIGHT>, 1, LampLine>(),
        Connection::of::<Light, 0, Pin<0, LEFT>>(),
    ];
}

/// The port's slot is one, set from either target: the later write moves it, and the wake-up's view holds the bytes of
/// the model's first target.
#[test]
fn a_model_of_two_targets_has_one_slot() {
    let mut bus = Bus::<KitChip>::new(Kit::new());
    assert!(bus.write(word(LEFT + 4), 1_000, || ps(0)).is_ok());
    assert_eq!(bus.head(), Some(ps(1_000)));
    assert!(bus.write(word(RIGHT + 4), 2_000, || ps(0)).is_ok());
    assert_eq!(bus.head(), Some(ps(2_000)));
    assert!(bus.write(word(LEFT + 4), 3_000, || ps(1_500)).is_ok());
    bus.wake(ps(3_000));
    assert_eq!(
        (&bus.state().woken[..], bus.head()),
        (&[ps(3_000)][..], None)
    );
    let bytes = [LEFT, RIGHT].map(|base| bus.fetch(base + 8, Width::W32));
    assert_eq!(bytes, [Ok(0), Ok(0xA)]);
}

/// A write of either target delivers its line at the write, and each reaction's view holds its own target's bytes.
#[test]
fn a_model_of_two_targets_delivers_from_either() {
    let mut bus = Bus::<KitChip>::new(Kit::new());
    assert!(bus.write(word(LEFT), 1, || ps(100)).is_ok());
    assert_eq!(bus.state().pins[1].last().at, ps(100));
    assert_eq!(bus.state().pins[1].value(), Digital::HIGH);
    assert_eq!(bus.changed(), &(0x208..0x20C));
    assert!(bus.write(word(RIGHT), 1, || ps(200)).is_ok());
    assert_eq!(bus.state().lamp.last().at, ps(200));
    bus.wake(ps(700));
    assert_eq!(bus.state().pins[0].last().at, ps(700));
    let bytes = [LEFT, RIGHT].map(|base| bus.fetch(base + 8, Width::W32));
    assert_eq!(bytes, [Ok(0x11), Ok(0x11)]);
}

/// What one write of the right line and the lamp's answer leave in the chip `state` gives, and in the port's bytes.
fn lit<C: Chip>(mut bus: Bus<C>, chip: fn(&C::State) -> &Kit) -> (Kit, [Result<u32, BusFault>; 2]) {
    assert!(bus.write(word(RIGHT), 1, || ps(1_000)).is_ok());
    assert_eq!(chip(bus.state()).lamp.last().at, ps(1_000));
    assert_eq!(bus.head(), Some(ps(1_500)));
    bus.wake(ps(1_500));
    let bytes = [LEFT, RIGHT].map(|base| bus.fetch(base + 8, Width::W32));
    (chip(bus.state()).clone(), bytes)
}

/// The lamp, a model with a name, wakes on its chip without a board, 500 ps after its line's change, with views of no
/// bytes; the same chip on a board, with connections of the board's or none, ends the same.
#[test]
fn a_named_model_runs_on_a_chip_and_on_a_board() {
    let (alone, bytes) = lit(Bus::<KitChip>::new(Kit::new()), |k| k);
    assert_eq!(alone.pins[0].last().at, ps(1_500));
    assert_eq!((alone.pins[0].value(), alone.bytes), (Digital::HIGH, false));
    assert_eq!(bytes, [Ok(0x11), Ok(0)]);
    assert_eq!(
        lit(Bus::<Bare>::new(Kit::new()), |k| k),
        (alone.clone(), bytes)
    );
    assert_eq!(
        lit(Bus::<Bench>::new(Setup::new()), |s| &s.kit),
        (alone, bytes)
    );
}

// ---- the chip on boards ----

/// The chip on a board that adds nothing.
struct Bare;

impl Board for Bare {
    type Chip = KitChip;
    type State = Kit;
    const MODELS: &'static [Model<Kit>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] = &[];

    fn chip(state: &Kit) -> &Kit {
        state
    }

    fn chip_mut(state: &mut Kit) -> &mut Kit {
        state
    }
}

/// The board's state: the chip's, and a probe on the light and on the port's left line, with a switch of host code's.
#[derive(Clone, Debug, PartialEq)]
struct Setup {
    kit: Kit,
    switch: Outputs<Digital, 1>,
    /// The probe's inputs: the light, the left line, and the switch.
    seen: [Input<Digital>; 3],
    /// The order of its reactions, by the input's index.
    log: Vec<usize>,
}

impl Setup {
    fn new() -> Self {
        Self {
            kit: Kit::new(),
            switch: Outputs::new([Digital::LOW]),
            seen: [Input::new(Digital::LOW); 3],
            log: Vec::new(),
        }
    }
}

const PROBE: &str = "probe";

struct Switch;
struct Probe<const K: usize>;

impl<C: Chip<State = Setup>> Producer<C> for Switch {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Setup) -> &mut Self::Outputs = |s| &mut s.switch;
}

impl<C: Chip<State = Setup>, const K: usize> Consumer<C> for Probe<K> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Name(PROBE));
    const INPUT: fn(&mut Setup) -> &mut Input<Digital> = |s| &mut s.seen[K];
    const REACTION: fn(&mut Setup, &mut View<'_>, Change<Digital>) = |s, _, _| s.log.push(K);
}

/// The chip and the probe, the board's connections in no order of their producers: the lamp's, host code's, and the
/// port's.
struct Bench;

impl Board for Bench {
    type Chip = KitChip;
    type State = Setup;
    const MODELS: &'static [Model<Setup>] = &[Model::named(PROBE, |_, _, _| {})];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<OnChip<Light>, 0, Probe<0>>(),
        Connection::of::<Switch, 0, Probe<2>>(),
        Connection::of::<OnChip<Lines<LEFT>>, 0, Probe<1>>(),
    ];

    fn chip(state: &Setup) -> &Kit {
        &state.kit
    }

    fn chip_mut(state: &mut Setup) -> &mut Kit {
        &mut state.kit
    }
}

/// A chip's output reaches the chip's own consumer and the board's, of a producer with a target and of one with a
/// name, and host code's reaches the board's: each at its instant.
#[test]
fn a_board_s_connections_join_the_chip_s() {
    let mut bus = Bus::<Bench>::new(Setup::new());
    assert!(bus.write(word(LEFT), 1, || ps(100)).is_ok());
    assert!(bus.write(word(RIGHT), 1, || ps(200)).is_ok());
    bus.wake(ps(700));
    bus.drive(|s| s.switch.set(0, Digital::HIGH));
    let state = bus.state();
    assert_eq!(state.log, [1, 0, 2]);
    assert_eq!(
        state.seen.map(|input| input.last().at),
        [700, 100, 700].map(ps)
    );
    assert_eq!(state.kit.pins.map(|pin| pin.last().at), [700, 100].map(ps));
}

/// Two switches of host code's, each an output set of its own, and an input on each.
#[derive(Clone, Debug, PartialEq)]
struct Hosts {
    kit: Kit,
    switches: [Outputs<Digital, 1>; 2],
    seen: [Input<Digital>; 2],
}

struct HostSwitch<const K: usize>;
struct Sees<const K: usize>;

impl<const K: usize> Producer<TwoHosts> for HostSwitch<K> {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Hosts) -> &mut Self::Outputs = |h| &mut h.switches[K];
}

impl<const K: usize> Consumer<TwoHosts> for Sees<K> {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Hosts) -> &mut Input<Digital> = |h| &mut h.seen[K];
}

struct TwoHosts;

impl Board for TwoHosts {
    type Chip = KitChip;
    type State = Hosts;
    const MODELS: &'static [Model<Hosts>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<HostSwitch<0>, 0, Sees<0>>(),
        Connection::of::<HostSwitch<1>, 0, Sees<1>>(),
    ];

    fn chip(state: &Hosts) -> &Kit {
        &state.kit
    }

    fn chip_mut(state: &mut Hosts) -> &mut Kit {
        &mut state.kit
    }
}

/// Host code is no model, so it may have several sets of outputs: each reaches its own consumer.
#[test]
fn host_code_has_several_sets_of_outputs() {
    let mut bus = Bus::<TwoHosts>::new(Hosts {
        kit: Kit::new(),
        switches: [Outputs::new([Digital::LOW]), Outputs::new([Digital::LOW])],
        seen: [Input::new(Digital::LOW); 2],
    });
    bus.advance(ps(100));
    bus.drive(|h| h.switches[1].set(0, Digital::HIGH));
    let values = bus.state().seen.map(|input| input.value());
    assert_eq!(values, [Digital::LOW, Digital::HIGH]);
}

// ---- the debug checks of `Bus::new` ----

/// The light's outputs, named by the port's right target: a second set of the port's model.
struct Other;

impl Producer<Split> for Other {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(RIGHT));
    const OUTPUTS: fn(&mut Setup) -> &mut Self::Outputs = |s| &mut s.kit.light;
}

/// The chip on a board, a producer at each of the port's targets.
struct Split;

impl Board for Split {
    type Chip = KitChip;
    type State = Setup;
    const MODELS: &'static [Model<Setup>] = &[Model::named(PROBE, |_, _, _| {})];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Other, 0, Probe<0>>()];

    fn chip(state: &Setup) -> &Kit {
        &state.kit
    }

    fn chip_mut(state: &mut Setup) -> &mut Kit {
        &mut state.kit
    }
}

/// A model has one set of outputs, whichever of its targets names it (`one-producer-per-model`).
#[test]
#[should_panic(expected = "a model has one set of outputs")]
fn two_producers_at_two_targets_of_one_model_panic() {
    let _ = Bus::<Split>::new(Setup::new());
}

/// The chip on a board whose switch drives the lamp's line, which the chip's own connection drives.
struct Joined;

impl Board for Joined {
    type Chip = KitChip;
    type State = Setup;
    const MODELS: &'static [Model<Setup>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<Switch, 0, OnChip<LampLine>>()];

    fn chip(state: &Setup) -> &Kit {
        &state.kit
    }

    fn chip_mut(state: &mut Setup) -> &mut Kit {
        &mut state.kit
    }
}

/// An input has one connection, the chip's or the board's (`one-connection-per-input`).
#[test]
#[should_panic(expected = "an input has one connection")]
fn a_board_s_connection_into_a_connected_input_panics() {
    let _ = Bus::<Joined>::new(Setup::new());
}
