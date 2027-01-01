//! Pads and nets (specs/architecture/pads.md): what a net gives its pads, how a pad reads it, and outputs of two
//! kinds in one model, on boards whose nets host code drives at instants. Every expected value is worked out by hand
//! from the instants of the drives, and from the rule that a sample at `t` sees the level just before `t`.

use core::num::NonZeroU32;

use sim::memory::{
    Board, Bus, Chip, Connection, Consumer, LineOf, Model, ModelId, NetOf, PadOf, Producer, Target,
    View,
};
use sim::signal::{
    Analog, Change, Digital, Input, Level, MicroVolts, Net, Outputs, Pad, PadInput, PadOutput,
    PinOutputs, Pull, Waveform, Word,
};
use sim::time::{Clock, Freq, Instant, SimDuration};
use sim_test_support::allocations;

use Level::{High, Low};

/// The instant of `ps` picoseconds.
const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

// ---- the board: a net of three pads that host code sets, and a model that reads it ----

/// A chip of nothing: the board's net and its models are what the tests run.
struct Nothing;

impl Chip for Nothing {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
}

/// The pads that drive the net, each on a supply of its own; nothing reads their threshold.
const V33: Pad = Pad::new(MicroVolts::from_mv(3_300), MicroVolts::ZERO);
const V50: Pad = Pad::new(MicroVolts::from_mv(5_000), MicroVolts::ZERO);
const V18: Pad = Pad::new(MicroVolts::from_mv(1_800), MicroVolts::ZERO);

/// The threshold of the reader.
const THRESHOLD: MicroVolts = MicroVolts::from_mv(2_000);

/// The board's state: the net, what host code's three pads do to it, and the reader with the edges it took.
#[derive(Clone, Debug, PartialEq)]
struct Rig {
    chip: (),
    net: Net<3>,
    hands: Outputs<PadOutput, 3>,
    reader: Pad,
    /// The changes the reader took, each with its instant and its edge.
    took: Vec<(u64, Option<Level>)>,
}

struct Line;
struct Hand;
struct Reader;

impl<const R: bool> NetOf<Desk<R>> for Line {
    type Net = Net<3>;
    const NAME: &'static str = "line";
    const NET: fn(&mut Rig) -> &mut Net<3> = |b| &mut b.net;
}

impl<const R: bool> Producer<Desk<R>> for Hand {
    type Outputs = Outputs<PadOutput, 3>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Rig) -> &mut Self::Outputs = |b| &mut b.hands;
}

impl<const R: bool> Consumer<Desk<R>> for Reader {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name("reader"));
    const INPUT: fn(&mut Rig) -> &mut Input<PadInput> = |b| b.reader.input();
    const REACTION: fn(&mut Rig, &mut View<'_>, Change<PadInput>) =
        |b, _, change| b.took.push((change.at.as_ps(), b.reader.edge()));
}

/// The board, its connections in one order, or the reverse where `REVERSED`.
struct Desk<const REVERSED: bool>;

impl<const R: bool> Board for Desk<R> {
    type Chip = Nothing;
    type State = Rig;
    const MODELS: &'static [Model<Rig>] = &[
        Model::named("reader", |_, _, _| {}),
        <Line as NetOf<Self>>::MODEL,
    ];
    const CONNECTIONS: &'static [Connection<Self>] = if R {
        &[
            Connection::of::<LineOf<Line>, 0, Reader>(),
            Connection::of::<Hand, 2, PadOf<Line, 2>>(),
            Connection::of::<Hand, 1, PadOf<Line, 1>>(),
            Connection::of::<Hand, 0, PadOf<Line, 0>>(),
        ]
    } else {
        &[
            Connection::of::<Hand, 0, PadOf<Line, 0>>(),
            Connection::of::<Hand, 1, PadOf<Line, 1>>(),
            Connection::of::<Hand, 2, PadOf<Line, 2>>(),
            Connection::of::<LineOf<Line>, 0, Reader>(),
        ]
    };

    fn chip(state: &Rig) -> &() {
        &state.chip
    }

    fn chip_mut(state: &mut Rig) -> &mut () {
        &mut state.chip
    }
}

/// The bus of the board with `net`, host code's pads doing `hands` from reset on.
fn rig_on<const R: bool>(net: Net<3>, hands: [PadOutput; 3]) -> Bus<Desk<R>> {
    Bus::new(Rig {
        chip: (),
        net,
        hands: Outputs::new(hands),
        reader: Pad::new(MicroVolts::from_mv(3_300), THRESHOLD),
        took: Vec::new(),
    })
}

/// The same with a net that the board doesn't pull, the listed order.
fn rig(hands: [PadOutput; 3]) -> Bus<Desk<false>> {
    rig_on(Net::new(), hands)
}

/// A pad that does nothing.
const FREE: PadOutput = V33.release(Pull::None);

/// Pad `pad` does `output` from `t` on.
fn set(bus: &mut Bus<Desk<false>>, t: u64, pad: usize, output: PadOutput) {
    bus.advance(ps(t));
    bus.drive(|b| b.hands.set(pad, output));
}

/// What the reader samples at each of `at`.
fn samples<const N: usize>(bus: &Bus<Desk<false>>, at: [u64; N]) -> [Level; N] {
    at.map(|t| bus.state().reader.sample(ps(t)))
}

/// The edges of the reader's changes after reset.
fn edges(bus: &Bus<Desk<false>>) -> Vec<(u64, Option<Level>)> {
    let took = bus.state().took.iter();
    took.copied().filter(|change| change.0 > 0).collect()
}

/// The lowest `len` bits of `bits`, 1 000 ps each from `start`, low before and after them.
fn word(start: u64, bits: u64, len: u8) -> Digital {
    let ticks = Clock::new(Freq::from_hz(1_000_000_000).expect("1 GHz"), ps(start));
    let word = Word::new(bits, len).expect("1 to 64 bits");
    Digital::bits(ticks, NonZeroU32::MIN, word, Low, Low)
}

// ---- the net ----

/// The button of the concept: open, the pin's pull-up makes the net high; pressed, the button's pad drives it low,
/// with its own supply; open again, high.
#[test]
fn a_button_with_a_pull_up_is_high_open_and_low_pressed() {
    let mut bus = rig([V50.release(Pull::None), V33.release(Pull::Up), FREE]);
    let net = |bus: &Bus<Desk<false>>| (bus.state().net.signal(), bus.state().net.supply());
    assert_eq!(
        net(&bus),
        (Waveform::Digital(Digital::HIGH), MicroVolts::from_mv(3_300))
    );
    set(&mut bus, 1_000, 0, V50.drive(Digital::LOW));
    assert_eq!(
        net(&bus),
        (Waveform::Digital(Digital::LOW), MicroVolts::from_mv(5_000))
    );
    assert_eq!(samples(&bus, [999, 1_000, 1_001]), [High, High, Low]);
    set(&mut bus, 2_000, 0, V50.release(Pull::None));
    assert_eq!(
        net(&bus),
        (Waveform::Digital(Digital::HIGH), MicroVolts::from_mv(3_300))
    );
    assert_eq!(samples(&bus, [1_999, 2_000, 2_001]), [Low, Low, High]);
    assert_eq!(edges(&bus), [(1_000, Some(Low)), (2_000, Some(High))]);
}

/// A released net with no pull keeps its level and its supply: of a word whose bit 1, the high one, starts at 11 000,
/// a release at 11 000 keeps high, that edge included, and one 1 ps before keeps low. The release makes no edge of
/// its own.
#[test]
fn a_released_net_keeps_its_level_with_an_edge_at_the_release() {
    for (release, kept) in [(10_999, Low), (11_000, High)] {
        let mut bus = rig([FREE; 3]);
        set(&mut bus, 5_000, 0, V50.drive(word(10_000, 0b10, 2)));
        set(&mut bus, release, 0, V50.release(Pull::None));
        let net = &bus.state().net;
        assert_eq!(net.signal(), Waveform::Digital(Digital::hold(kept)));
        assert_eq!(net.supply(), MicroVolts::from_mv(5_000));
        assert_eq!(
            samples(&bus, [release, release + 1, 50_000]),
            [Low, kept, kept]
        );
        assert_eq!(edges(&bus), [(5_000, None), (release, None)]);
    }
}

/// The first pad that drives wins, then the first that pulls, then the board's pull, each with its supply; a net that
/// nothing drove or pulled is low at 0 V.
#[test]
fn a_net_takes_a_driver_then_a_pull_then_the_board_s() {
    let of = |net: Net<3>, hands| {
        let bus = rig_on::<false>(net, hands);
        (bus.state().net.signal(), bus.state().net.supply())
    };
    let mv = MicroVolts::from_mv;
    let board = || Net::pulled(Pull::Down, mv(1_200));
    assert_eq!(
        of(Net::new(), [FREE; 3]),
        (Waveform::Digital(Digital::LOW), MicroVolts::ZERO)
    );
    assert_eq!(
        of(board(), [FREE; 3]),
        (Waveform::Digital(Digital::LOW), mv(1_200))
    );
    assert_eq!(
        of(Net::pulled(Pull::Up, mv(1_200)), [FREE; 3]),
        (Waveform::Digital(Digital::HIGH), mv(1_200))
    );
    let [up, down] = [V18.release(Pull::Up), V50.release(Pull::Down)];
    assert_eq!(
        of(board(), [FREE, up, down]),
        (Waveform::Digital(Digital::HIGH), mv(1_800))
    );
    assert_eq!(
        of(board(), [FREE, down, up]),
        (Waveform::Digital(Digital::LOW), mv(5_000))
    );
    let [high, low] = [V33.drive(Digital::HIGH), V18.drive(Digital::LOW)];
    assert_eq!(
        of(board(), [up, low, high]),
        (Waveform::Digital(Digital::LOW), mv(1_800))
    );
    assert_eq!(
        of(board(), [down, high, low]),
        (Waveform::Digital(Digital::HIGH), mv(3_300))
    );
}

/// A net made, before any delivery: what the board's pull gives it.
#[test]
fn a_net_starts_at_the_board_s_pull() {
    let mv = MicroVolts::from_mv;
    let made = [
        Net::<2>::default(),
        Net::pulled(Pull::None, mv(5_000)),
        Net::pulled(Pull::Up, mv(5_000)),
        Net::pulled(Pull::Down, mv(5_000)),
    ];
    assert_eq!(
        made.map(|net| (net.signal(), net.supply())),
        [
            (Waveform::Digital(Digital::LOW), MicroVolts::ZERO),
            (Waveform::Digital(Digital::LOW), MicroVolts::ZERO),
            (Waveform::Digital(Digital::HIGH), mv(5_000)),
            (Waveform::Digital(Digital::LOW), mv(5_000))
        ]
    );
}

/// The board's connections in either order give the same state after every change, pads that change at one instant
/// among them.
#[test]
fn the_order_of_the_connections_changes_no_result() {
    fn run<const R: bool>() -> Vec<Rig> {
        let pulled = Net::pulled(Pull::Up, MicroVolts::from_mv(3_300));
        let mut bus = rig_on::<R>(pulled, [FREE; 3]);
        let mut states = vec![bus.state().clone()];
        let [down, up] = [V50.release(Pull::Down), V18.release(Pull::Up)];
        let moving = V50.drive(word(3_000, 0b101, 3));
        for (t, hands) in [
            (1_000, [V33.drive(Digital::LOW), FREE, FREE]),
            (2_000, [FREE, down, up]),
            (3_000, [FREE, moving, V18.drive(Digital::LOW)]),
            (4_000, [FREE, FREE, V18.drive(Digital::HIGH)]),
            (5_000, [FREE; 3]),
        ] {
            bus.advance(ps(t));
            bus.drive(|b| (0..3).for_each(|pad| b.hands.set(pad, hands[pad])));
            states.push(bus.state().clone());
        }
        states
    }
    assert_eq!(run::<false>(), run::<true>());
}

// ---- the pad ----

/// A high reads as high only where its supply is above the reader's threshold, 2 000 mV: not below, not at it.
#[test]
fn a_high_of_a_supply_at_or_below_the_threshold_reads_low() {
    for (mv, level) in [(1_999, Low), (2_000, Low), (2_001, High)] {
        let pad = Pad::new(MicroVolts::from_mv(mv), MicroVolts::ZERO);
        let mut bus = rig([FREE; 3]);
        set(&mut bus, 1_000, 0, pad.drive(Digital::HIGH));
        assert_eq!(samples(&bus, [1_000, 1_001]), [Low, level], "{mv} mV");
        let reader = &bus.state().reader;
        assert_eq!(reader.signal(), Digital::hold(level));
        assert_eq!(reader.edge(), (level == High).then_some(High));
        assert_eq!(bus.state().net.signal(), Waveform::Digital(Digital::HIGH));
    }
}

/// A word that moves, high in its bits 0 and 2 from 10 000: the reader sees it above the threshold, and low all along
/// at or below it, so that the weak one holds at once and the strong one only after its last edge, at 13 000.
#[test]
fn a_word_of_a_weak_supply_reads_low_all_along() {
    let strong = [Low, High, High, Low, High, Low];
    for (mv, levels, holds) in [
        (1_999, [Low; 6], [true; 3]),
        (2_000, [Low; 6], [true; 3]),
        (2_001, strong, [false, false, true]),
    ] {
        let pad = Pad::new(MicroVolts::from_mv(mv), MicroVolts::ZERO);
        let mut bus = rig([FREE; 3]);
        let signal = word(10_000, 0b101, 3);
        set(&mut bus, 1_000, 0, pad.drive(signal));
        assert_eq!(
            samples(&bus, [10_000, 10_001, 11_000, 11_001, 13_000, 13_001]),
            levels
        );
        let reader = &bus.state().reader;
        let held = [9_000, 13_000, 13_001].map(|t| reader.holds(ps(t)));
        assert_eq!(held, holds, "{mv} mV");
        let read = if mv > 2_000 { signal } else { Digital::LOW };
        assert_eq!(reader.signal(), read);
    }
}

/// A change of supply alone is a change with no edge, and doesn't repeat the edge before it; one that crosses the
/// threshold is an edge of the level the reader sees.
#[test]
fn a_change_of_supply_alone_makes_no_edge() {
    let mut bus = rig([FREE; 3]);
    for (t, pad) in [(1_000, V33), (2_000, V50), (3_000, V18), (4_000, V33)] {
        set(&mut bus, t, 0, pad.drive(Digital::HIGH));
    }
    set(&mut bus, 5_000, 0, V33.drive(Digital::LOW));
    set(&mut bus, 6_000, 0, V18.drive(Digital::LOW));
    assert_eq!(
        edges(&bus),
        [
            (1_000, Some(High)),
            (2_000, None),
            (3_000, Some(Low)),
            (4_000, Some(High)),
            (5_000, Some(Low)),
            (6_000, None)
        ]
    );
}

/// Two changes at one instant: each edge is seen once, a change of supply after an edge repeats none, and a sample at
/// the instant sees the level before both.
#[test]
fn two_changes_at_one_instant_are_seen_once_each() {
    let mut bus = rig([FREE; 3]);
    set(&mut bus, 1_000, 0, V33.drive(Digital::HIGH));
    set(&mut bus, 1_000, 0, V33.drive(Digital::LOW));
    assert_eq!(edges(&bus), [(1_000, Some(High)), (1_000, Some(Low))]);
    assert_eq!(samples(&bus, [1_000, 1_001]), [Low, Low]);
    set(&mut bus, 2_000, 0, V33.drive(Digital::HIGH));
    set(&mut bus, 2_000, 0, V50.drive(Digital::HIGH));
    assert_eq!(edges(&bus)[2..], [(2_000, Some(High)), (2_000, None)]);
    assert_eq!(samples(&bus, [2_000, 2_001]), [Low, High]);
    let held = [2_000, 2_001].map(|t| bus.state().reader.holds(ps(t)));
    assert_eq!(held, [false, true]);
}

/// A line that idles high from reset makes no edge there, also by a second change at instant 0; its first fall is one.
#[test]
fn a_line_that_idles_high_makes_no_edge_at_reset() {
    let mut bus = rig([V33.drive(Digital::HIGH), FREE, FREE]);
    bus.drive(|b| b.hands.set(0, V50.drive(Digital::HIGH)));
    let took = &bus.state().took;
    assert!(took.len() > 1 && took.iter().all(|change| *change == (0, None)));
    assert_eq!(samples(&bus, [1]), [High]);
    set(&mut bus, 1_000, 0, V33.drive(Digital::LOW));
    assert_eq!(edges(&bus), [(1_000, Some(Low))]);
}

/// A pad without a net reads its own output: the pull it has at reset, with no edge, then what it drives.
#[test]
fn a_pad_without_a_net_reads_its_own_output() {
    let mut pad = Pad::new(MicroVolts::from_mv(3_300), THRESHOLD);
    assert_eq!((pad.sample(ps(5)), pad.edge()), (Low, None));
    assert!(pad.reads_own(&pad.release(Pull::Up), ps(0)));
    assert!(!pad.reads_own(&pad.release(Pull::Up), ps(0)));
    assert_eq!((pad.sample(ps(1)), pad.edge()), (High, None));
    assert!(pad.reads_own(&pad.drive(Digital::LOW), ps(1_000)));
    assert_eq!(pad.edge(), Some(Low));
    assert_eq!([1_000, 1_001].map(|t| pad.sample(ps(t))), [High, Low]);
}

/// A pad without a net that releases with no pull keeps the level it drove, an edge at the release included; and a high
/// it drives is as strong as its own supply is for its threshold.
#[test]
fn a_pad_without_a_net_keeps_its_level_and_reads_its_own_supply() {
    let mut pad = Pad::new(MicroVolts::from_mv(3_300), THRESHOLD);
    assert!(pad.reads_own(&pad.drive(word(3_000, 0b1, 1)), ps(2_000)));
    assert!(pad.reads_own(&pad.release(Pull::None), ps(3_000)));
    assert_eq!((pad.signal(), pad.edge()), (Digital::HIGH, None));
    let mut weak = Pad::new(MicroVolts::from_mv(1_800), THRESHOLD);
    assert!(weak.reads_own(&weak.drive(Digital::HIGH), ps(0)));
    assert_eq!(weak.sample(ps(1)), Low);
}

/// A pad that read its own pull-up at reset and gets a net of the same level and supply knows that it has a net: its
/// own output changes nothing any more, and the net's fall is its first edge.
#[test]
fn a_pad_with_a_net_of_an_equal_value_reads_the_net() {
    let mut reader = Pad::new(MicroVolts::from_mv(3_300), THRESHOLD);
    assert!(reader.reads_own(&reader.release(Pull::Up), ps(0)));
    let mut bus = Bus::<Desk<false>>::new(Rig {
        chip: (),
        net: Net::pulled(Pull::Up, MicroVolts::from_mv(3_300)),
        hands: Outputs::new([FREE; 3]),
        reader,
        took: Vec::new(),
    });
    assert_eq!(bus.state().took, [(0, None)]);
    let mut pad = bus.state().reader;
    assert!(!pad.reads_own(&V33.drive(Digital::LOW), ps(500)));
    assert_eq!(pad, bus.state().reader);
    set(&mut bus, 1_000, 0, V33.drive(Digital::LOW));
    assert_eq!(edges(&bus), [(1_000, Some(Low))]);
    assert_eq!(samples(&bus, [1_000, 1_001]), [High, Low]);
}

/// `holds` at `t` is that every sample from `t` on sees one level: against each sample up to an instant past every
/// edge, for each pair of signals and supplies before and after a change, some with an edge at the change.
#[test]
fn a_pad_holds_where_every_later_sample_is_the_same() {
    let grid = Clock::new(Freq::from_hz(250_000_000_000).expect("4 ps"), ps(8));
    let (one, two) = (NonZeroU32::MIN, NonZeroU32::MIN.saturating_add(1));
    let bits = |bits, len, before, then| {
        let word = Word::new(bits, len).expect("1 to 64 bits");
        Digital::bits(grid, one, word, before, then)
    };
    // The change is at tick 3, 20 ps; the last edge of a signal that ends is at tick 6, 32 ps; the endless one has a
    // period of 12 ps, so the 16 samples before 80 ps see both of its levels.
    let (change, end) = (20, 80);
    let signals = [
        Digital::LOW,
        Digital::HIGH,
        bits(0b0110, 4, Low, Low),
        bits(0b1, 1, High, High),
        bits(0b10_1100, 6, High, High),
        Digital::periodic(grid, one, two, Some(two), Low),
        Digital::periodic(grid, two, one, None, High),
    ];
    let pairs = signals
        .iter()
        .flat_map(|first| signals.iter().map(move |second| (*first, *second)));
    for (first, second) in pairs {
        for (before, after) in [(V33, V33), (V33, V18), (V18, V33), (V18, V18)] {
            let mut bus = rig([before.drive(first), FREE, FREE]);
            set(&mut bus, change, 0, after.drive(second));
            let reader = &bus.state().reader;
            let samples = (0..=end).map(|t| reader.sample(ps(t)));
            let samples: Vec<Level> = samples.collect();
            let same = |t: usize| samples[t..].iter().all(|level| *level == samples[t]);
            let asked = (0..=end - 16).map(|t| reader.holds(ps(t)));
            assert!(asked.eq((0..=64).map(same)), "{first:?}, {second:?}");
        }
    }
}

// ---- a model of two pads, which reads one in the reaction of the other ----

/// A flop: at a rise of its clock pad it samples its data pad; each pad has a net that host code drives.
#[derive(Clone, Debug, PartialEq)]
struct Flop {
    chip: (),
    hands: Outputs<PadOutput, 2>,
    nets: [Net<1>; 2],
    /// The clock and the data.
    pads: [Pad; 2],
    /// The data's level at each rise of the clock.
    taken: Vec<Level>,
    /// The order of its reactions, by pad.
    order: Vec<usize>,
}

struct Wire<const K: usize>;
struct Host;
struct FlopPad<const K: usize>;

/// The flop's board, the clock's net first in its lists, or the data's where `REVERSED`.
struct FlopDesk<const REVERSED: bool>;

impl<const R: bool, const K: usize> NetOf<FlopDesk<R>> for Wire<K> {
    type Net = Net<1>;
    const NAME: &'static str = ["clock", "data"][K];
    const NET: fn(&mut Flop) -> &mut Net<1> = |b| &mut b.nets[K];
}

impl<const R: bool> Producer<FlopDesk<R>> for Host {
    type Outputs = Outputs<PadOutput, 2>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Flop) -> &mut Self::Outputs = |b| &mut b.hands;
}

impl<const R: bool, const K: usize> Consumer<FlopDesk<R>> for FlopPad<K> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name("flop"));
    const INPUT: fn(&mut Flop) -> &mut Input<PadInput> = |b| b.pads[K].input();
    const REACTION: fn(&mut Flop, &mut View<'_>, Change<PadInput>) = |b, _, change| {
        b.order.push(K);
        if K == 0 && b.pads[0].edge() == Some(High) {
            b.taken.push(b.pads[1].sample(change.at));
        }
    };
}

impl<const R: bool> Board for FlopDesk<R> {
    type Chip = Nothing;
    type State = Flop;
    // The connections from the nets are in the order of these models.
    const MODELS: &'static [Model<Flop>] = if R {
        &[
            <Wire<1> as NetOf<Self>>::MODEL,
            <Wire<0> as NetOf<Self>>::MODEL,
            Model::named("flop", |_, _, _| {}),
        ]
    } else {
        &[
            <Wire<0> as NetOf<Self>>::MODEL,
            <Wire<1> as NetOf<Self>>::MODEL,
            Model::named("flop", |_, _, _| {}),
        ]
    };
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Host, 0, PadOf<Wire<0>, 0>>(),
        Connection::of::<Host, 1, PadOf<Wire<1>, 0>>(),
        Connection::of::<LineOf<Wire<0>>, 0, FlopPad<0>>(),
        Connection::of::<LineOf<Wire<1>>, 0, FlopPad<1>>(),
    ];

    fn chip(state: &Flop) -> &() {
        &state.chip
    }

    fn chip_mut(state: &mut Flop) -> &mut () {
        &mut state.chip
    }
}

/// A sample in another pad's reaction sees the level before the instant, whichever of the two reacts first: the data
/// is high at 3.3 V, then high at 1.8 V, which reads low, then high at 3.3 V at the very instant of a clock's rise,
/// which takes the low; and the reverse, a data that gets weak at a rise, which takes the high.
#[test]
fn a_supply_that_changes_with_a_clock_s_edge_is_sampled_before_it_in_either_order() {
    fn run<const R: bool>() -> (Vec<Level>, Vec<usize>) {
        let mut bus = Bus::<FlopDesk<R>>::new(Flop {
            chip: (),
            hands: Outputs::new([V33.drive(Digital::LOW); 2]),
            nets: [Net::new(), Net::new()],
            pads: [Pad::new(MicroVolts::from_mv(3_300), THRESHOLD); 2],
            taken: Vec::new(),
            order: Vec::new(),
        });
        bus.state_mut().order.clear();
        for (t, clock, data) in [
            (1_000, Digital::LOW, V33),
            (2_000, Digital::LOW, V18),
            (3_000, Digital::HIGH, V33),
            (4_000, Digital::LOW, V33),
            (5_000, Digital::HIGH, V18),
        ] {
            bus.advance(ps(t));
            bus.drive(|b| {
                b.hands.set(0, V33.drive(clock));
                b.hands.set(1, data.drive(Digital::HIGH));
            });
        }
        let state = bus.state();
        (state.taken.clone(), state.order.clone())
    }
    assert_eq!(run::<false>(), (vec![Low, High], vec![1, 1, 0, 1, 0, 0, 1]));
    assert_eq!(run::<true>(), (vec![Low, High], vec![1, 1, 1, 0, 0, 1, 0]));
}

// ---- outputs of two kinds ----

/// A model with both kinds of outputs, on a board of its own: 2 signals and 64 pads in two words of marks, the signals
/// into digital inputs, the last pad, whose mark is in the second word, into a net.
#[derive(Clone, Debug, PartialEq)]
struct Mixed {
    chip: (),
    outs: PinOutputs<2, 64, 2>,
    taps: [Input<Digital>; 2],
    net: Net<1>,
}

struct Both;
struct Tap<const K: usize>;
struct Lone;
struct MixedDesk;

impl Producer<MixedDesk> for Both {
    type Outputs = PinOutputs<2, 64, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Name("both"));
    const OUTPUTS: fn(&mut Mixed) -> &mut Self::Outputs = |b| &mut b.outs;
}

impl<const K: usize> Consumer<MixedDesk> for Tap<K> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Name("both"));
    const INPUT: fn(&mut Mixed) -> &mut Input<Digital> = |b| &mut b.taps[K];
    // Signal 0's change sets the last pad and signal 1, to which only their marks lead.
    const REACTION: fn(&mut Mixed, &mut View<'_>, Change<Digital>) = |b, _, change| {
        if K == 0 {
            b.outs.set_pad(63, V50.drive(change.after));
            b.outs.set_signal(1, change.after);
        }
    };
}

impl NetOf<MixedDesk> for Lone {
    type Net = Net<1>;
    const NAME: &'static str = "lone";
    const NET: fn(&mut Mixed) -> &mut Net<1> = |b| &mut b.net;
}

impl Board for MixedDesk {
    type Chip = Nothing;
    type State = Mixed;
    const MODELS: &'static [Model<Mixed>] = &[
        Model::named("both", |_, _, _| {}),
        <Lone as NetOf<Self>>::MODEL,
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Both, 0, Tap<0>>(),
        Connection::of::<Both, 1, Tap<1>>(),
        Connection::of::<Both, 63, PadOf<Lone, 0>>(),
    ];

    fn chip(state: &Mixed) -> &() {
        &state.chip
    }

    fn chip_mut(state: &mut Mixed) -> &mut () {
        &mut state.chip
    }
}

/// A line's number is its own kind's: signal 1 and pad 63 reach the input and the net they are connected to, by marks
/// that a reaction sets.
#[test]
fn a_model_s_signals_and_pads_reach_their_own_consumers() {
    let mut bus = Bus::<MixedDesk>::new(Mixed {
        chip: (),
        outs: PinOutputs::new([Digital::LOW; 2], [FREE; 64]),
        taps: [Input::new(Digital::LOW); 2],
        net: Net::new(),
    });
    bus.advance(ps(1_000));
    bus.drive(|b| b.outs.set_signal(0, Digital::HIGH));
    let state = bus.state();
    assert_eq!(state.taps.map(|tap| tap.value()), [Digital::HIGH; 2]);
    assert_eq!(state.taps.map(|tap| tap.last().at), [ps(1_000); 2]);
    assert_eq!(
        (state.net.signal(), state.net.supply()),
        (Waveform::Digital(Digital::HIGH), MicroVolts::from_mv(5_000))
    );
}

/// The outputs give their values by kind, and are equal, and hash alike, where those are, whatever was set.
#[test]
fn outputs_of_two_kinds_are_equal_by_their_values() {
    use core::hash::{BuildHasher, BuildHasherDefault};
    let hasher = BuildHasherDefault::<std::hash::DefaultHasher>::default();
    let fresh = PinOutputs::<2, 3>::new([Digital::LOW; 2], [FREE; 3]);
    let mut set = fresh.clone();
    set.set_signal(1, Digital::LOW);
    set.set_pad(2, FREE);
    assert_eq!(set, fresh);
    assert_eq!(hasher.hash_one(&set), hasher.hash_one(&fresh));
    let mut signal = fresh.clone();
    signal.set_signal(1, Digital::HIGH);
    let mut pad = fresh.clone();
    pad.set_pad(2, V33.drive(Digital::HIGH));
    assert_eq!(signal.signals(), [Digital::LOW, Digital::HIGH]);
    assert_eq!(pad.pads(), [FREE, FREE, V33.drive(Digital::HIGH)]);
    for other in [&signal, &pad] {
        assert_ne!(other, &fresh);
        assert_ne!(hasher.hash_one(other), hasher.hash_one(&fresh));
    }
}

/// A delivery through a net allocates nothing (coding-guidelines.md, "Runtime hygiene").
#[test]
fn deliveries_through_a_net_allocate_nothing() {
    let mut bus = rig([FREE; 3]);
    bus.state_mut().took.reserve(4_000);
    let counted = allocations(|| {
        for k in 1..=1_000 {
            let level = Level::from(k % 2 == 1);
            set(&mut bus, 1_000 * k, 0, V33.drive(Digital::hold(level)));
        }
    });
    assert_eq!(counted, 0);
    let edges = edges(&bus);
    assert_eq!(edges.iter().filter(|e| e.1.is_some()).count(), 1_000);
}

// ---- a voltage on the net; the reader's threshold is 2 V ----

/// The voltage of `uv` microvolts.
const fn uv(uv: u32) -> MicroVolts {
    MicroVolts::from_uv(uv)
}

/// The ramp between two voltages in microvolts, from `start` on, `length` long, in ps.
const fn ramp(from: u32, to: u32, start: u64, length: u64) -> Analog {
    Analog::ramp(uv(from), uv(to), ps(start), SimDuration::from_ps(length))
}

/// 0 V to 4 V, 1 µV per ps from 1 000 on.
const UP: Analog = ramp(0, 4_000_000, 1_000, 4_000_000);

/// The voltages in microvolts that the reader gives at each of `at`.
fn voltages<const N: usize>(bus: &Bus<Desk<false>>, at: [u64; N]) -> [u32; N] {
    at.map(|t| bus.state().reader.voltage(ps(t)).as_uv())
}

/// A ramp up is at 2 V at 2 001 000, which is not above the threshold, and 1 µV higher a picosecond later, where the
/// one edge is. A sample sees the picosecond before it, as a voltage does.
#[test]
fn a_ramp_up_is_one_edge_where_it_passes_the_threshold() {
    let mut bus = rig([FREE; 3]);
    set(&mut bus, 1_000, 0, V33.drive_voltage(UP));
    assert_eq!(edges(&bus), [(1_000, None)]);
    let around = [2_001_000, 2_001_001, 2_001_002];
    assert_eq!(samples(&bus, around), [Low, Low, High]);
    assert_eq!(voltages(&bus, around), [1_999_999, 2_000_000, 2_000_001]);
    let reader = &bus.state().reader;
    let held = [1_001, 2_001_001, 2_001_002].map(|t| reader.holds(ps(t)));
    assert_eq!(held, [false, false, true]);
    let next = [1_000, 2_001_001].map(|t| reader.signal().next_edge(ps(t)));
    assert_eq!(next, [Some((ps(2_001_001), High)), None]);
    assert_eq!(bus.state().net.signal(), Waveform::Analog(UP));
    assert_eq!(voltages(&bus, [4_001_001, 9_000_000]), [4_000_000; 2]);
}

/// A ramp down from 4 V is at 2 V at 2 001 000, no longer above the threshold: the edge. Its start is an edge of the
/// change itself, from 0 V.
#[test]
fn a_ramp_down_is_one_edge_where_it_reaches_the_threshold() {
    let mut bus = rig([FREE; 3]);
    let voltage = ramp(4_000_000, 0, 1_000, 4_000_000);
    set(&mut bus, 1_000, 0, V33.drive_voltage(voltage));
    assert_eq!(edges(&bus), [(1_000, Some(High))]);
    let around = [2_000_999, 2_001_000, 2_001_001];
    assert_eq!(samples(&bus, around), [High, High, Low]);
    assert_eq!(voltages(&bus, around), [2_000_002, 2_000_001, 2_000_000]);
    let reader = &bus.state().reader;
    let next = reader.signal().next_edge(ps(1_000));
    assert_eq!(next, Some((ps(2_001_000), Low)));
    let held = [1_000, 1_001, 2_001_000, 2_001_001].map(|t| reader.holds(ps(t)));
    assert_eq!(held, [false, false, false, true]);
}

/// A step is an edge where it lies, told ahead by a ramp of no length, or made by a change. A voltage equal to the
/// threshold reads low, and the voltage's own supply, here below and above the threshold, decides nothing.
#[test]
fn a_step_is_an_edge_and_a_voltage_at_the_threshold_is_low() {
    for pad in [V18, V33] {
        let mut bus = rig([FREE; 3]);
        let step = pad.drive_voltage(ramp(0, 3_000_000, 5_000, 0));
        set(&mut bus, 1_000, 0, step);
        assert_eq!(samples(&bus, [5_000, 5_001]), [Low, High]);
        assert_eq!(voltages(&bus, [5_000, 5_001]), [0, 3_000_000]);
        let hold = |v| pad.drive_voltage(Analog::hold(uv(v)));
        set(&mut bus, 6_000, 0, hold(2_000_000));
        assert_eq!(bus.state().reader.signal(), Digital::LOW);
        set(&mut bus, 7_000, 0, hold(2_000_001));
        assert_eq!(bus.state().reader.signal(), Digital::HIGH);
        assert_eq!(
            edges(&bus),
            [(1_000, None), (6_000, Some(Low)), (7_000, Some(High))]
        );
    }
}

/// A ramp cut short at 1 V, half way to its crossing, has no edge there any more, whether another ramp, a level, or a
/// release takes its place. The release keeps that instant's voltage for good.
#[test]
fn a_ramp_cut_short_keeps_what_lies_before_the_cut() {
    let (cut, crossing) = (1_001_000, 2_001_001);
    let kept = Waveform::Analog(Analog::hold(uv(1_000_000)));
    let down = ramp(1_000_000, 0, cut, 1_000_000);
    let low = Waveform::Digital(Digital::LOW);
    for (output, carried, later) in [
        (
            V33.drive_voltage(down),
            Waveform::Analog(down),
            [999_999, 0],
        ),
        (V33.drive(Digital::LOW), low, [0, 0]),
        (V33.release(Pull::None), kept, [1_000_000, 1_000_000]),
    ] {
        let mut bus = rig([FREE; 3]);
        set(&mut bus, 1_000, 0, V33.drive_voltage(UP));
        set(&mut bus, cut, 0, output);
        let net = &bus.state().net;
        assert_eq!(net.signal(), carried);
        assert_eq!(net.supply(), MicroVolts::from_mv(3_300));
        // The instant of the cut still sees the ramp.
        assert_eq!(voltages(&bus, [cut - 1, cut]), [999_998, 999_999]);
        assert_eq!(voltages(&bus, [cut + 2, crossing + 1]), later);
        assert_eq!(samples(&bus, [cut, cut + 1, crossing + 1]), [Low; 3]);
        assert_eq!(edges(&bus), [(1_000, None), (cut, None)]);
        assert!(bus.state().reader.holds(ps(1_001)));
    }
}

/// A release at the instant of the crossing keeps the voltage of that instant, above the threshold; the release itself
/// makes no edge, as for a level.
#[test]
fn a_release_at_the_crossing_keeps_the_high() {
    let mut bus = rig([FREE; 3]);
    set(&mut bus, 1_000, 0, V33.drive_voltage(UP));
    set(&mut bus, 2_001_001, 0, FREE);
    let kept = Waveform::Analog(Analog::hold(uv(2_000_001)));
    assert_eq!(bus.state().net.signal(), kept);
    assert_eq!(edges(&bus), [(1_000, None), (2_001_001, None)]);
    assert_eq!(samples(&bus, [2_001_001, 2_001_002]), [Low, High]);
}

/// A digital line is at its driver's supply where it is high, whatever the reader's threshold, and at 0 V where it is
/// low, a pull-down's too; and at 0 V before anything drove the net. At the instant of a change it is at the voltage
/// before it.
#[test]
fn a_digital_line_is_at_its_driver_s_supply_or_at_0_v() {
    let mut bus = rig([FREE; 3]);
    assert_eq!(voltages(&bus, [0, 1, 999]), [0; 3]);
    for (t, pad, high) in [(1_000, V18, 1_800_000), (9_000, V33, 3_300_000)] {
        // Bit 1, the high one, from t + 2 000 to t + 3 000.
        set(&mut bus, t, 0, pad.drive(word(t + 1_000, 0b10, 2)));
        let at = [t, t + 2_000, t + 2_001, t + 3_000, t + 3_001];
        assert_eq!(voltages(&bus, at), [0, 0, high, high, 0]);
    }
    set(&mut bus, 20_000, 0, V50.drive(Digital::HIGH));
    assert_eq!(voltages(&bus, [20_000, 20_001]), [0, 5_000_000]);
    set(&mut bus, 21_000, 0, V50.release(Pull::Down));
    assert_eq!(voltages(&bus, [21_000, 21_001]), [5_000_000, 0]);
}

/// At instant 0 the voltage is the one before every change at it: 0 V, the pad's start, though a step to 3 V lies
/// there; 1 ps later it is 3 V. After a later change the step answers for instant 0, by the voltage before it.
#[test]
fn a_voltage_at_instant_0_is_the_one_before_every_change() {
    let step = V33.drive_voltage(ramp(1_000_000, 3_000_000, 0, 0));
    let mut bus = rig([step, FREE, FREE]);
    assert_eq!(voltages(&bus, [0, 1]), [0, 3_000_000]);
    assert_eq!(samples(&bus, [0, 1]), [Low, High]);
    set(&mut bus, 1_000, 0, V33.drive(Digital::LOW));
    assert_eq!(voltages(&bus, [0, 1]), [1_000_000, 3_000_000]);
    assert_eq!(samples(&bus, [0, 1]), [Low, High]);
}

/// A pad without a net reads the voltage that it drives itself, and keeps it at a release.
#[test]
fn a_pad_without_a_net_reads_its_own_voltage() {
    let mut pad = Pad::new(MicroVolts::from_mv(3_300), THRESHOLD);
    let output = pad.drive_voltage(ramp(0, 3_000_000, 0, 3_000_000));
    assert!(pad.reads_own(&output, ps(0)));
    assert_eq!(pad.voltage(ps(2_500_001)), uv(2_500_000));
    assert!(pad.reads_own(&pad.release(Pull::None), ps(2_500_000)));
    assert_eq!(pad.voltage(ps(9_000_000)), uv(2_500_000));
    assert_eq!((pad.signal(), pad.edge()), (Digital::HIGH, None));
}

/// What a pad does to the net in the test below.
#[derive(Clone, Copy, Debug)]
enum Does {
    /// From one voltage to another in microvolts, from an instant on, so long.
    Ramp(u32, u32, u64, u64),
    /// High from an instant on, low before it, on a supply of so many millivolts.
    Rise(u16, u64),
    /// Nothing: the voltage stays.
    Free,
}

impl Does {
    fn output(self) -> PadOutput {
        match self {
            Self::Ramp(from, to, start, length) => V50.drive_voltage(ramp(from, to, start, length)),
            Self::Rise(supply, at) => {
                let pad = Pad::new(MicroVolts::from_mv(supply), MicroVolts::ZERO);
                let one = Word::new(1, 1).expect("1 bit");
                let ticks = Clock::new(Freq::MAX, ps(at));
                pad.drive(Digital::bits(ticks, NonZeroU32::MIN, one, Low, High))
            }
            Self::Free => FREE,
        }
    }

    /// The voltage from `t` on, in microvolts; `kept`, the one that the net has, where the pad does nothing.
    fn from(self, t: u64, kept: u32) -> u32 {
        match self {
            Self::Ramp(from, _, start, _) if t < start => from,
            Self::Ramp(_, to, start, length) if t - start >= length => to,
            Self::Ramp(from, to, start, length) => {
                let moved = u64::from(from.abs_diff(to)) * (t - start) / length;
                let moved = u32::try_from(moved).expect("part of the ramp");
                if to > from {
                    from + moved
                } else {
                    from - moved
                }
            }
            Self::Rise(supply, at) if t >= at => u32::from(supply) * 1_000,
            Self::Rise(..) => 0,
            Self::Free => kept,
        }
    }
}

/// Two outputs, the second from 20 ps on, each pair of ramps through the threshold, steps, levels of two supplies, and
/// a release. At every instant the voltage is the one from a picosecond before, a sample is high exactly where it is
/// above the threshold, and the pad holds where every later sample is the same. The change's edge is between the levels
/// that the two outputs have at it.
#[test]
fn a_voltage_agrees_with_every_sample() {
    const CHANGE: u64 = 20;
    let all = [
        Does::Ramp(1_999_990, 2_000_010, 5, 40),
        Does::Ramp(2_000_010, 1_999_990, 5, 29),
        Does::Ramp(2_000_003, 1_999_998, 20, 7),
        Does::Ramp(0, 5_000_000, 20, 0),
        Does::Ramp(5_000_000, 0, 31, 0),
        Does::Ramp(2_000_000, 2_000_000, 0, 9),
        Does::Rise(3_300, 20),
        Does::Rise(1_800, 9),
        Does::Free,
    ];
    let above = |voltage: u32| Level::from(voltage > 2_000_000);
    let pairs = all
        .iter()
        .flat_map(|first| all.iter().map(move |second| (*first, *second)));
    for (first, second) in pairs {
        let mut bus = rig([first.output(), FREE, FREE]);
        set(&mut bus, CHANGE, 0, second.output());
        let (reader, what) = (&bus.state().reader, format!("{first:?}, {second:?}"));
        let kept = first.from(CHANGE, 0);
        // The voltage from each picosecond on.
        let before = (0..CHANGE).map(|t| first.from(t, 0));
        let after = (CHANGE..60).map(|t| second.from(t, kept));
        let list: Vec<u32> = before.chain(after).collect();
        let mut same = true;
        let samples: Vec<(u64, u32)> = (1..=60).zip(list).collect();
        for &(t, voltage) in samples.iter().rev() {
            let level = above(voltage);
            same &= t == 60 || level == reader.sample(ps(t + 1));
            assert_eq!(reader.voltage(ps(t)), uv(voltage), "{what}: {t}");
            assert_eq!(reader.sample(ps(t)), level, "{what}: {t}");
            assert_eq!(reader.holds(ps(t)), same, "{what}: {t}");
        }
        let [before, after] = [kept, second.from(CHANGE, kept)].map(above);
        let edge = (before != after).then_some(after);
        assert_eq!(reader.edge(), edge, "{what}");
    }
}
