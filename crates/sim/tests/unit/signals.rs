//! Signals and the wiring (specs/architecture/signals.md, "Guarantees"): toy models as targets of
//! toy chips. A write to a producer's register sets its output; the bus delivers the change at the access's instant to
//! each consumer's input and to its reaction, in waves, and a reaction's stores are bytes that a plain read, a fetch,
//! and a view see, and that the access's answer records. The list's order changes no result, loops included; host code
//! sets values at the bus's now.

use core::num::NonZeroU32;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, MemoryView, ModelId,
    Producer, Shape, Target, TargetId, Transfer, View, Width,
};
use sim::signal::{Change, Digital, Input, Level, Outputs, Word};
use sim::time::{Clock, CycleAt, Freq, Instant};
use sim_model_bench::memory::Ram;

/// The instant of `ps` picoseconds.
pub(crate) const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The word transfer at `addr`.
pub(crate) fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// The clock of `mhz` MHz whose edge 0 falls at instant 0.
pub(crate) fn mhz(mhz: u64) -> Digital {
    Digital::clock(Clock::new(
        Freq::from_hz(mhz * 1_000_000).expect("a frequency"),
        ps(0),
    ))
}

/// The other level of the line `line`, set.
pub(crate) fn flip<const N: usize>(outputs: &mut Outputs<Digital, N>, line: usize) {
    let high = outputs.values()[line] == Digital::HIGH;
    outputs.set(line, Level::from(!high).into());
}

/// A pulse of 1 ps from `at` on.
pub(crate) fn pulse(at: Instant) -> Digital {
    Digital::pulse(Clock::new(Freq::MAX, at), CycleAt::ZERO)
}

/// The change at `at` from `before` to `after`.
const fn change<T>(at: u64, before: T, after: T) -> Change<T> {
    Change {
        at: ps(at),
        before,
        after,
    }
}

/// The level of a register's value: high for a value other than 0.
fn level(value: u32) -> Digital {
    Digital::hold(Level::from(value != 0))
}

/// The other level than the one `signal` has from `at` on.
fn other(signal: Digital, at: Instant) -> Digital {
    Digital::hold(!signal.level_from(at))
}

/// Stores `value` into the word at 0 of `view`.
fn store(view: &mut View<'_>, value: u32) {
    view.store(0, Width::W32, value)
        .expect("the word lies in the view");
}

// The producer.

/// The source's register whose write sets its line and whose read turns the line over.
pub(crate) const LINE: u32 = 0x00;
/// The source's register whose write sets its trigger to a pulse from the write on, as many times as its value.
pub(crate) const PULSE: u32 = 0x04;
/// The source's register whose write sets its clock to its value in MHz.
pub(crate) const CLOCK: u32 = 0x08;
/// The source's register whose write sets its line and stores its value into the source's own bytes at [`OWN_WORD`].
pub(crate) const OWN: u32 = 0x0C;
/// The source's register whose write sets its line and whose read turns it over, each then refusing.
pub(crate) const REFUSE: u32 = 0x10;
/// The source's own plain word, which a write of [`OWN`] stores into.
const OWN_WORD: u32 = 0x18;

/// The source's outputs: its line, its trigger, and its clock.
pub(crate) const LINE_OUT: usize = 0;
pub(crate) const TRIGGER_OUT: usize = 1;
pub(crate) const CLOCK_OUT: usize = 2;

/// A producer of a level, pulses, and a clock, set by its registers; past them, a plain word.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Source {
    pub(crate) outs: Outputs<Digital, 3>,
}

impl Source {
    /// The source at reset: its line `line`, no pulse, at 160 MHz.
    pub(crate) fn new(line: Level) -> Self {
        Self {
            outs: Outputs::new([Digital::hold(line), Digital::LOW, mhz(160)]),
        }
    }

    /// Turns its line over at `at`.
    fn turn(&mut self, at: Instant) {
        self.outs
            .set(LINE_OUT, other(self.outs.values()[LINE_OUT], at));
    }
}

impl MemoryView for Source {
    const SIZE: u32 = 0x20;
    const BACKED: u32 = 0x20;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: OWN_WORD,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        match access.offset() {
            LINE => {
                self.turn(access.instant().into());
                Ok(0)
            }
            REFUSE => {
                self.turn(access.instant().into());
                Err(BusFault::new())
            }
            _ => Ok(0),
        }
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        match access.offset() {
            LINE => self.outs.set(LINE_OUT, level(value)),
            PULSE => {
                (0..value).for_each(|_| self.outs.set(TRIGGER_OUT, pulse(access.instant().into())));
            }
            CLOCK => self.outs.set(CLOCK_OUT, mhz(u64::from(value))),
            OWN => {
                self.outs.set(LINE_OUT, level(value));
                view.store(OWN_WORD, Width::W32, value)?;
            }
            REFUSE => {
                self.outs.set(LINE_OUT, level(value));
                return Err(BusFault::new());
            }
            _ => {}
        }
        Ok(())
    }
}

// The consumers.

/// A consumer of a level: its word, plain bytes, holds the count of its reactions above the level in bit 0.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sink {
    pub(crate) line: Input<Digital>,
    pub(crate) reactions: u32,
}

impl Sink {
    /// The sink at reset, its line `line`.
    pub(crate) const fn new(line: Level) -> Self {
        Self {
            line: Input::new(Digital::hold(line)),
            reactions: 0,
        }
    }

    /// The reaction to a change of its line: its word updated.
    fn on_line(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        self.reactions += 1;
        store(
            view,
            self.reactions << 1 | u32::from(change.after == Digital::HIGH),
        );
    }
}

/// A model of one plain word and no callback: the bus reads and writes its bytes.
macro_rules! plain_word {
    ($($model:ty),*) => {$(
        impl MemoryView for $model {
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
    )*};
}

plain_word!(
    Sink, Counter, Timer, Relay, Reader, Joint, Echo, Clocked, ClockBlock
);

/// A consumer of pulses: its word holds the pulses it took, one per rise at a change.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Counter {
    pub(crate) trigger: Input<Digital>,
    pub(crate) pulses: u32,
    pub(crate) reactions: u32,
}

impl Counter {
    /// The reaction to a change of its trigger: the pulses counted, its word updated.
    fn on_trigger(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        self.pulses += u32::from(change.edge() == Some(Level::High));
        self.reactions += 1;
        store(view, self.pulses);
    }
}

/// A consumer of a clock: its word holds the count of its reactions.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Timer {
    pub(crate) clock: Input<Digital>,
    pub(crate) reactions: u32,
}

impl Timer {
    /// The reaction to a change of its clock: its word updated.
    fn on_clock(&mut self, view: &mut View<'_>, _: Change<Digital>) {
        self.reactions += 1;
        store(view, self.reactions);
    }
}

// The board: one producer, three consumers of its level, one of its pulses, one of its clock; a RAM of no connection;
// and a producer with no model, host code's, into a sink.

/// The board's RAM, its source, its first sink (one each 0x100 after it), its counter, its timer, and host code's sink.
pub(crate) const RAM: u32 = 0x0;
pub(crate) const SOURCE: u32 = 0x100;
pub(crate) const SINK: u32 = 0x200;
pub(crate) const COUNTER: u32 = 0x500;
pub(crate) const TIMER: u32 = 0x600;
pub(crate) const HOSTED: u32 = 0x700;

/// The board's state.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Board {
    pub(crate) ram: Ram<0x10>,
    pub(crate) host: Outputs<Digital, 1>,
    pub(crate) source: Source,
    pub(crate) sinks: [Sink; 3],
    pub(crate) counter: Counter,
    pub(crate) timer: Timer,
    pub(crate) hosted: Sink,
}

impl Board {
    /// The board at reset: every level low, no pulse, 160 MHz.
    pub(crate) fn reset() -> Self {
        Self::with(Level::Low, [Level::Low; 3])
    }

    /// The board whose source's line is `line` and whose sinks' lines are `sinks`, at reset.
    fn with(line: Level, sinks: [Level; 3]) -> Self {
        Self {
            ram: Ram,
            host: Outputs::new([Digital::LOW]),
            source: Source::new(line),
            sinks: sinks.map(Sink::new),
            counter: Counter {
                trigger: Input::new(Digital::LOW),
                pulses: 0,
                reactions: 0,
            },
            timer: Timer {
                clock: Input::new(mhz(160)),
                reactions: 0,
            },
            hosted: Sink::new(Level::Low),
        }
    }
}

/// Host code's outputs, a producer with no model.
struct Host;

impl Producer<Board> for Host {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Board) -> &mut Self::Outputs = |b| &mut b.host;
}

/// The source's outputs.
struct FromSource;

impl Producer<Board> for FromSource {
    type Outputs = Outputs<Digital, 3>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut Board) -> &mut Self::Outputs = |b| &mut b.source.outs;
}

/// Host code's sink.
struct Hosted;

impl Consumer<Board> for Hosted {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(HOSTED));
    const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.hosted.line;
    const REACTION: fn(&mut Board, &mut View<'_>, Change<Digital>) =
        |b, view, change| b.hosted.on_line(view, change);
}

/// The sink `K`.
struct ToSink<const K: usize>;

impl<const K: usize> Consumer<Board> for ToSink<K> {
    type Value = Digital;
    #[expect(clippy::cast_possible_truncation, reason = "K is below 3")]
    const MODEL: Option<ModelId> = Some(ModelId::Target(SINK + 0x100 * K as u32));
    const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.sinks[K].line;
    const REACTION: fn(&mut Board, &mut View<'_>, Change<Digital>) =
        |b, view, change| b.sinks[K].on_line(view, change);
}

/// The counter.
struct ToCounter;

impl Consumer<Board> for ToCounter {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(COUNTER));
    const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.counter.trigger;
    const REACTION: fn(&mut Board, &mut View<'_>, Change<Digital>) =
        |b, view, change| b.counter.on_trigger(view, change);
}

/// The timer.
struct ToTimer;

impl Consumer<Board> for ToTimer {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIMER));
    const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.timer.clock;
    const REACTION: fn(&mut Board, &mut View<'_>, Change<Digital>) =
        |b, view, change| b.timer.on_clock(view, change);
}

/// A target of the board's state at `base`, whose model `field` reaches.
macro_rules! target {
    ($state:ty, $base:expr, $model:ty, |$s:ident| $field:expr) => {
        Target {
            base: $base,
            shape: Shape::of::<$model>(),
            read: |$s: &mut $state, view, access| sim::memory::read(&mut $field, view, access),
            write: |$s: &mut $state, view, access, value| {
                sim::memory::write(&mut $field, view, access, value)
            },
        }
    };
}

impl Chip for Board {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        target!(Board, RAM, Ram<0x10>, |b| b.ram),
        target!(Board, SOURCE, Source, |b| b.source),
        target!(Board, SINK, Sink, |b| b.sinks[0]),
        target!(Board, SINK + 0x100, Sink, |b| b.sinks[1]),
        target!(Board, SINK + 0x200, Sink, |b| b.sinks[2]),
        target!(Board, COUNTER, Counter, |b| b.counter),
        target!(Board, TIMER, Timer, |b| b.timer),
        target!(Board, HOSTED, Sink, |b| b.hosted),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Host, 0, Hosted>(),
        Connection::of::<FromSource, LINE_OUT, ToSink<0>>(),
        Connection::of::<FromSource, LINE_OUT, ToSink<1>>(),
        Connection::of::<FromSource, LINE_OUT, ToSink<2>>(),
        Connection::of::<FromSource, TRIGGER_OUT, ToCounter>(),
        Connection::of::<FromSource, CLOCK_OUT, ToTimer>(),
    ];
}

/// The board's bus at reset.
pub(crate) fn board() -> Bus<Board> {
    Bus::new(Board::reset())
}

/// The word at `addr` of `bus`'s bytes, as a fetch reads it.
fn bytes<C: Chip>(bus: &Bus<C>, addr: u32) -> u32 {
    bus.fetch(addr, Width::W32)
        .expect("plain bytes hold the word")
}

/// The sinks' lines and reactions.
fn sinks(bus: &Bus<Board>) -> [(Input<Digital>, u32); 3] {
    bus.state().sinks.clone().map(|s| (s.line, s.reactions))
}

// A change at its instant.

/// A write at 1 000 ps reaches the sink's reaction once, with the change at that instant; its input's last change is
/// that change, and a sample sees the value before it at 1 000 ps and the value after it from 1 001 ps.
#[test]
fn a_write_reaches_its_consumer_at_its_instant() {
    let mut bus = board();
    bus.write(word(SOURCE + LINE), 1, || ps(1_000))
        .expect("the source takes the write");
    let sink = &bus.state().sinks[0];
    let high = change(1_000, Digital::LOW, Digital::HIGH);
    assert_eq!(
        (sink.reactions, sink.line.last(), sink.line.value()),
        (1, high, Digital::HIGH)
    );
    assert_eq!(
        (sink.line.sample(ps(1_000)), sink.line.sample(ps(1_001))),
        (Level::Low, Level::High)
    );
    assert_eq!(sink.line.sample(ps(999)), Level::Low);
}

/// `Level`'s `!` gives the other level, and `From<bool>` gives high for `true`; a signal is made from a level.
#[test]
fn a_level_turns_over_and_comes_from_a_bool_and_a_signal_from_a_level() {
    assert_eq!((!Level::Low, !Level::High), (Level::High, Level::Low));
    assert_eq!(
        (Level::from(true), Level::from(false)),
        (Level::High, Level::Low)
    );
    assert_eq!(
        [Level::Low, Level::High].map(Digital::from),
        [Digital::LOW, Digital::HIGH]
    );
}

/// An input that no connection reaches keeps the value it was made with, its last change at instant 0; its sample at 5
/// ps is the level of 48 MHz there, high from its edge at 0 for half of 20 833 1/3 ps.
#[test]
fn an_input_no_connection_reaches_keeps_its_value() {
    let input = Input::new(mhz(48));
    assert_eq!(input.last(), change(0, mhz(48), mhz(48)));
    assert_eq!((input.value(), input.sample(ps(5))), (mhz(48), Level::High));
    assert_eq!(input.signal(), &mhz(48));
}

// Pulses.

/// One write that sets the same pulse twice is one change of one pulse; two writes, each of one pulse, are two changes,
/// none lost.
#[test]
fn a_pulse_set_twice_by_one_write_is_one_and_none_of_two_writes_is_lost() {
    let mut bus = board();
    bus.write(word(SOURCE + PULSE), 2, || ps(100))
        .expect("the source takes the write");
    let counter = &bus.state().counter;
    assert_eq!((counter.reactions, counter.pulses), (1, 1));
    assert_eq!(
        counter.trigger.last(),
        change(100, Digital::LOW, pulse(ps(100)))
    );
    for at in [200, 300] {
        bus.write(word(SOURCE + PULSE), 1, || ps(at))
            .expect("the source takes the write");
    }
    let counter = &bus.state().counter;
    assert_eq!((counter.reactions, counter.pulses), (3, 3));
    assert_eq!(bytes(&bus, COUNTER), 3);
    assert_eq!(
        counter.trigger.last(),
        change(300, pulse(ps(200)), pulse(ps(300)))
    );
}

/// A level set and set back within one operation is no change; a value set twice is the last one's.
#[test]
fn a_value_set_and_set_back_in_one_operation_is_its_last() {
    let mut line = Outputs::<Digital, 1>::new([Digital::LOW]);
    line.set(0, Digital::HIGH);
    line.set(0, Digital::LOW);
    assert_eq!(line.values(), [Digital::LOW]);
    let mut bus = board();
    bus.write(word(SOURCE + LINE), 0, || ps(10))
        .expect("the source takes the write");
    assert_eq!(sinks(&bus).map(|(_, reactions)| reactions), [0; 3]);
}

/// A frame cut short: the source sends the bits 1, 0, 1, 1 of 10 ps each from 100 ps, high before and after, and stops
/// it at 125 ps with a low line. The input's samples from the frame's change on are the frame's levels just before each
/// instant, through 125 ps, the change's own, and the low line's after it: what a decoder of the cut frame asks for.
#[test]
fn an_input_keeps_the_signal_before_its_last_change_to_that_change() {
    let mut bus = board();
    let ticks = Clock::new(Freq::from_hz(100_000_000_000).expect("100 GHz"), ps(100));
    let word = Word::new(0b1101, 4).expect("4 bits");
    let frame = Digital::bits(ticks, NonZeroU32::MIN, word, Level::High, Level::High);
    bus.advance(ps(100));
    bus.drive(|b| b.source.outs.set(LINE_OUT, frame));
    bus.advance(ps(125));
    bus.drive(|b| b.source.outs.set(LINE_OUT, Digital::LOW));
    let input = bus.state().sinks[0].line;
    // The level from each picosecond on: before the frame's bit 0, bits 0 to 2, then the low line.
    let from = |t: u64| match t {
        ..110 | 120..125 => Level::High,
        _ => Level::Low,
    };
    for t in 101..150 {
        assert_eq!(input.sample(ps(t)), from(t - 1), "{t}");
    }
    assert_eq!(input.last(), change(125, frame, Digital::LOW));
}

// The view.

/// The id of the board's target at `base`.
fn id(base: u32) -> TargetId {
    TargetId::holding::<Board>(base).expect("a target holds the base")
}

/// A reaction's stores are what a plain read, a fetch, and a view see; the access's answer is a recorded change of the
/// source, whose record holds them, though the callback stored nothing.
#[test]
fn a_reaction_s_stores_are_the_bytes_and_the_answer_records_them() {
    let mut bus = board();
    let answer = bus
        .write(word(SOURCE + LINE), 1, || ps(10))
        .expect("the source takes the write")
        .expect("the reactions stored");
    assert_eq!(
        (answer.target(), answer.recorded(), bus.changed()),
        (
            id(SOURCE),
            true,
            &(u64::from(SINK)..u64::from(SINK) + 0x204)
        )
    );
    for k in 0..3 {
        let addr = SINK + 0x100 * k;
        assert_eq!(bus.read(word(addr), || ps(20)), Ok((0b11, None)));
        assert_eq!(bus.fetch(addr, Width::W32), Ok(0b11));
        assert_eq!(bus.view(addr), Some(&[0b11, 0, 0, 0][..]));
    }
}

/// A callback that stores bytes of its own target and sets the line: the record is the hull of its own stores and the
/// reactions'.
#[test]
fn the_record_holds_the_callback_s_own_stores_and_the_reactions() {
    let mut bus = board();
    let answer = bus
        .write(word(SOURCE + OWN), 1, || ps(10))
        .expect("the source takes the write")
        .expect("the callback and the reactions stored");
    let own = u64::from(SOURCE + OWN_WORD);
    assert_eq!(
        (answer.target(), answer.recorded(), bus.changed()),
        (id(SOURCE), true, &(own..u64::from(SINK) + 0x204))
    );
    assert_eq!(bytes(&bus, SOURCE + OWN_WORD), 1);
}

/// A read callback that changes the value delivers, and its answer records the reactions' stores.
#[test]
fn a_read_callback_that_changes_the_value_delivers() {
    let mut bus = board();
    let (value, answer) = bus
        .read(word(SOURCE + LINE), || ps(10))
        .expect("the source takes the read");
    assert_eq!(value, 0);
    assert_eq!(
        answer.map(|a| (a.target(), a.recorded())),
        Some((id(SOURCE), true))
    );
    assert_eq!(
        sinks(&bus).map(|(line, _)| line.last()),
        [change(10, Digital::LOW, Digital::HIGH); 3]
    );
    const { assert!(Bus::<Board>::READS_CHANGE) };
}

/// A callback that changes the value and then refuses delivers, answers the fault, and its record holds the
/// reactions' stores; by a write and by a read.
#[test]
fn a_callback_that_changes_the_value_and_faults_delivers() {
    let mut bus = board();
    assert_eq!(
        bus.write(word(SOURCE + REFUSE), 1, || ps(10)),
        Err(BusFault::new())
    );
    assert_eq!(bus.changed(), &(u64::from(SINK)..u64::from(SINK) + 0x204));
    assert_eq!(
        sinks(&bus).map(|(line, reactions)| (line.last(), reactions)),
        [(change(10, Digital::LOW, Digital::HIGH), 1); 3]
    );
    assert_eq!(
        bus.read(word(SOURCE + REFUSE), || ps(20)),
        Err(BusFault::new())
    );
    assert_eq!(
        sinks(&bus).map(|(line, reactions)| (line.last(), reactions)),
        [(change(20, Digital::HIGH, Digital::LOW), 2); 3]
    );
    assert_eq!(bytes(&bus, SINK), 0b100);
}

// One producer, many consumers.

/// A write reaches the three sinks at the access's instant, each with the same change; the same value again calls no
/// reaction.
#[test]
fn a_write_reaches_every_consumer_with_the_same_change() {
    let mut bus = board();
    bus.write(word(SOURCE + LINE), 1, || ps(10))
        .expect("the source takes the write");
    let high = change(10, Digital::LOW, Digital::HIGH);
    assert_eq!(
        sinks(&bus).map(|(line, r)| (line.last(), r)),
        [(high, 1); 3]
    );
    let answer = bus
        .write(word(SOURCE + LINE), 7, || ps(20))
        .expect("the source takes the write");
    assert_eq!(answer, None);
    assert_eq!(
        sinks(&bus).map(|(line, r)| (line.last(), r)),
        [(high, 1); 3]
    );
    assert_eq!(
        (bus.state().counter.reactions, bus.state().timer.reactions),
        (0, 0)
    );
}

/// A clock set to another reaches the timer; the same clock again is no change.
#[test]
fn a_clock_set_to_another_reaches_its_consumer() {
    let mut bus = board();
    bus.write(word(SOURCE + CLOCK), 48, || ps(10))
        .expect("the source takes the write");
    bus.write(word(SOURCE + CLOCK), 48, || ps(20))
        .expect("the source takes the write");
    let timer = &bus.state().timer;
    assert_eq!(
        (timer.reactions, timer.clock.last()),
        (1, change(10, mhz(160), mhz(48)))
    );
    assert_eq!(bytes(&bus, TIMER), 1);
}

/// A target with no connection answers as today: a store of its bytes is a change by the transfer's bytes, a load
/// answers no change, and a fault is a fault.
#[test]
fn a_target_with_no_connection_answers_as_today() {
    let mut bus = board();
    let answer = bus
        .write(word(RAM + 4), 7, || ps(10))
        .expect("the RAM takes the write")
        .expect("a store of bytes changes its target");
    assert_eq!((answer.target(), answer.recorded()), (id(RAM), false));
    assert_eq!(bus.read(word(RAM + 4), || ps(20)), Ok((7, None)));
    assert_eq!(bus.read(word(0x80), || ps(30)), Err(BusFault::new()));
    assert_eq!(sinks(&bus).map(|(_, r)| r), [0; 3]);
}

// Host code.

/// `Bus::new` delivers at instant 0, with a reaction only where an input's value differs from its producer's: the first
/// and the last sink, not the second, whose line is high already.
#[test]
fn a_new_bus_delivers_at_instant_0_where_a_value_differs() {
    let bus = Bus::<Board>::new(Board::with(
        Level::High,
        [Level::Low, Level::High, Level::Low],
    ));
    let high = change(0, Digital::LOW, Digital::HIGH);
    let still = change(0, Digital::HIGH, Digital::HIGH);
    assert_eq!(
        sinks(&bus).map(|(line, r)| (line.last(), r)),
        [(high, 1), (still, 0), (high, 1)]
    );
    assert_eq!(
        [SINK, SINK + 0x100, SINK + 0x200].map(|addr| bytes(&bus, addr)),
        [0b11, 0, 0b11]
    );
    assert_eq!(bus.now(), ps(0));
}

/// `Bus::drive` delivers from a producer with no model at the bus's now: at the instant of the last delivery, at a
/// later instant it was advanced to, and not at an earlier one; a value set through `Bus::state_mut` reaches no
/// consumer until a drive.
#[test]
fn a_drive_delivers_at_the_bus_s_now() {
    let mut bus = board();
    bus.write(word(SOURCE + LINE), 1, || ps(1_000))
        .expect("the source takes the write");
    assert_eq!(bus.now(), ps(1_000));
    bus.drive(|b| b.host.set(0, Digital::HIGH));
    assert_eq!(
        bus.state().hosted.line.last(),
        change(1_000, Digital::LOW, Digital::HIGH)
    );
    bus.advance(ps(5_000));
    bus.advance(ps(4_000));
    assert_eq!(bus.now(), ps(5_000));
    bus.drive(|b| b.host.set(0, Digital::LOW));
    assert_eq!(
        bus.state().hosted.line.last(),
        change(5_000, Digital::HIGH, Digital::LOW)
    );
    bus.state_mut().host.set(0, Digital::HIGH);
    assert_eq!(
        (
            bus.state().hosted.reactions,
            bus.state().hosted.line.value()
        ),
        (2, Digital::LOW)
    );
    bus.advance(ps(6_000));
    bus.drive(|_| {});
    assert_eq!(
        (bus.state().hosted.reactions, bus.state().hosted.line.last()),
        (3, change(6_000, Digital::LOW, Digital::HIGH))
    );
    assert_eq!(bytes(&bus, HOSTED), 0b111);
    assert_eq!(sinks(&bus).map(|(_, r)| r), [1; 3]);
}

/// A drive that sets the source's output delivers it along the source's connections too: every connection, at the
/// bus's now.
#[test]
fn a_drive_delivers_along_every_connection() {
    let mut bus = board();
    bus.advance(ps(7));
    bus.drive(|b| b.source.outs.set(TRIGGER_OUT, pulse(ps(7))));
    assert_eq!(
        bus.state().counter.trigger.last(),
        change(7, Digital::LOW, pulse(ps(7)))
    );
}

// Waves, loops, and order: an echo.

/// The echo chip's pinger, its echo, and its watcher.
const PINGER: u32 = 0x100;
const ECHO: u32 = 0x200;
const WATCHER: u32 = 0x300;
/// The pinger's register whose write sets its line, and the one whose write sets whether it bounces.
const PING: u32 = 0x0;
const BOUNCE: u32 = 0x4;

/// A producer whose line its echo sends back: where it bounces, it turns its line low when the echo comes back high.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pinger {
    line: Outputs<Digital, 1>,
    back: Input<Digital>,
    bounce: bool,
}

impl MemoryView for Pinger {
    const SIZE: u32 = 8;
    const BACKED: u32 = 0;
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
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        match access.offset() {
            PING => self.line.set(0, level(value)),
            _ => self.bounce = value != 0,
        }
        Ok(())
    }
}

/// A consumer that sets its own output to each level it takes, and keeps the last four changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Echo {
    line: Input<Digital>,
    reply: Outputs<Digital, 1>,
    seen: [Option<Change<Digital>>; 4],
    reactions: u32,
}

impl Echo {
    /// The reaction to a change of its line: the change kept, the level echoed, its word updated.
    fn on_line(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        self.seen[self.reactions as usize % 4] = Some(change);
        self.reactions += 1;
        self.reply.set(0, change.after);
        store(view, self.reactions);
    }
}

/// The echo chip's state.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Echoes {
    pinger: Pinger,
    echo: Echo,
    watcher: Sink,
}

impl Echoes {
    /// Every level low, no bounce.
    pub(crate) fn reset() -> Self {
        Self {
            pinger: Pinger {
                line: Outputs::new([Digital::LOW]),
                back: Input::new(Digital::LOW),
                bounce: false,
            },
            echo: Echo {
                line: Input::new(Digital::LOW),
                reply: Outputs::new([Digital::LOW]),
                seen: [None; 4],
                reactions: 0,
            },
            watcher: Sink::new(Level::Low),
        }
    }
}

/// The pinger's output, its line.
struct FromPinger;

impl Producer<EchoChip> for FromPinger {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PINGER));
    const OUTPUTS: fn(&mut Echoes) -> &mut Self::Outputs = |e| &mut e.pinger.line;
}

/// The echo's output, its reply.
struct FromEcho;

impl Producer<EchoChip> for FromEcho {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ECHO));
    const OUTPUTS: fn(&mut Echoes) -> &mut Self::Outputs = |e| &mut e.echo.reply;
}

/// The echo's line, which it sends back.
struct PingToEcho;

impl Consumer<EchoChip> for PingToEcho {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ECHO));
    const INPUT: fn(&mut Echoes) -> &mut Input<Digital> = |e| &mut e.echo.line;
    const REACTION: fn(&mut Echoes, &mut View<'_>, Change<Digital>) =
        |e, view, change| e.echo.on_line(view, change);
}

/// The watcher's line.
struct PingToWatcher;

impl Consumer<EchoChip> for PingToWatcher {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(WATCHER));
    const INPUT: fn(&mut Echoes) -> &mut Input<Digital> = |e| &mut e.watcher.line;
    const REACTION: fn(&mut Echoes, &mut View<'_>, Change<Digital>) =
        |e, view, change| e.watcher.on_line(view, change);
}

/// The pinger's end of the echo, which turns its line low on a high echo where it bounces.
struct EchoToPinger;

impl Consumer<EchoChip> for EchoToPinger {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PINGER));
    const INPUT: fn(&mut Echoes) -> &mut Input<Digital> = |e| &mut e.pinger.back;
    const REACTION: fn(&mut Echoes, &mut View<'_>, Change<Digital>) = |e, _, change| {
        if e.pinger.bounce && change.after == Digital::HIGH {
            e.pinger.line.set(0, Digital::LOW);
        }
    };
}

/// The echo chip: a pinger and its echo, whose outputs feed each other, and a watcher of the pinger's line.
pub(crate) struct EchoChip;

impl Chip for EchoChip {
    type State = Echoes;
    const TARGETS: &'static [Target<Echoes>] = &[
        target!(Echoes, PINGER, Pinger, |e| e.pinger),
        target!(Echoes, ECHO, Echo, |e| e.echo),
        target!(Echoes, WATCHER, Sink, |e| e.watcher),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromPinger, 0, PingToEcho>(),
        Connection::of::<FromPinger, 0, PingToWatcher>(),
        Connection::of::<FromEcho, 0, EchoToPinger>(),
    ];
}

/// Two models whose outputs feed each other end where nothing changes: the echo takes the pinger's level, the pinger
/// its echo, and the next wave changes no input.
#[test]
fn two_models_that_feed_each_other_end_where_nothing_changes() {
    let mut bus = Bus::<EchoChip>::new(Echoes::reset());
    bus.write(word(PINGER + PING), 1, || ps(10))
        .expect("the pinger takes the write");
    let high = change(10, Digital::LOW, Digital::HIGH);
    let state = bus.state();
    assert_eq!((state.echo.reactions, state.echo.seen[0]), (1, Some(high)));
    assert_eq!(
        (state.pinger.back.last(), state.watcher.line.last()),
        (high, high)
    );
}

/// A loop back into the producer that changes its output: the echo takes two changes at one instant, up and back
/// down in a later wave, and a sample at that instant sees the value before both; every consumer is left with the
/// output's last value.
#[test]
fn a_loop_back_into_the_producer_leaves_every_consumer_with_its_last_value() {
    let mut bus = Bus::<EchoChip>::new(Echoes::reset());
    bus.write(word(PINGER + BOUNCE), 1, || ps(5))
        .expect("the pinger takes the write");
    bus.write(word(PINGER + PING), 1, || ps(10))
        .expect("the pinger takes the write");
    let state = bus.state();
    let (up, down) = (
        change(10, Digital::LOW, Digital::HIGH),
        change(10, Digital::HIGH, Digital::LOW),
    );
    assert_eq!(
        (state.echo.reactions, state.echo.seen[..2].to_vec()),
        (2, vec![Some(up), Some(down)])
    );
    assert_eq!(
        (
            state.echo.line.sample(ps(10)),
            state.echo.line.sample(ps(11))
        ),
        (Level::Low, Level::Low)
    );
    assert_eq!(state.pinger.line.values(), [Digital::LOW]);
    assert_eq!(
        (
            state.watcher.line.value(),
            state.echo.line.value(),
            state.pinger.back.value()
        ),
        (Digital::LOW, Digital::LOW, Digital::LOW)
    );
    assert_eq!(bytes(&bus, ECHO), 2);
}

// Waves and the list's order: a fan-out, in two orders.

/// The fan's source, its relay, its reader, its sink, and its joint.
const RELAY: u32 = 0x200;
const READER: u32 = 0x300;
const THIRD: u32 = 0x400;
const JOINT: u32 = 0x500;

/// A consumer that sets its own output to each level it takes, and logs the changes.
#[derive(Clone, Debug, PartialEq)]
struct Relay {
    line: Input<Digital>,
    out: Outputs<Digital, 1>,
    log: Vec<Change<Digital>>,
}

/// A consumer that, in its reaction, reads another consumer's input: its value and its sample at the change's instant.
#[derive(Clone, Debug, PartialEq)]
struct Reader {
    line: Input<Digital>,
    log: Vec<(Change<Digital>, Digital, Level)>,
}

/// A consumer that the source reaches directly and through the relay: it logs which input changed, and how.
#[derive(Clone, Debug, PartialEq)]
struct Joint {
    direct: Input<Digital>,
    relayed: Input<Digital>,
    log: Vec<(&'static str, Change<Digital>)>,
}

/// The fan's state.
#[derive(Clone, Debug, PartialEq)]
struct Fan {
    source: Source,
    relay: Relay,
    reader: Reader,
    third: Sink,
    joint: Joint,
}

impl Fan {
    fn reset() -> Self {
        Self {
            source: Source::new(Level::Low),
            relay: Relay {
                line: Input::new(Digital::LOW),
                out: Outputs::new([Digital::LOW]),
                log: Vec::new(),
            },
            reader: Reader {
                line: Input::new(Digital::LOW),
                log: Vec::new(),
            },
            third: Sink::new(Level::Low),
            joint: Joint {
                direct: Input::new(Digital::LOW),
                relayed: Input::new(Digital::LOW),
                log: Vec::new(),
            },
        }
    }
}

/// The outputs of the fan's source, and the relay's.
struct FromFanSource;

impl<C: Chip<State = Fan>> Producer<C> for FromFanSource {
    type Outputs = Outputs<Digital, 3>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut Fan) -> &mut Self::Outputs = |f| &mut f.source.outs;
}

struct FromRelay;

impl<C: Chip<State = Fan>> Producer<C> for FromRelay {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(RELAY));
    const OUTPUTS: fn(&mut Fan) -> &mut Self::Outputs = |f| &mut f.relay.out;
}

/// A consumer of the fan at the target `$to`, in either order of the list.
macro_rules! fan_consumer {
    ($name:ident, $to:expr, |$f:ident| $input:expr, |$g:ident, $view:ident, $change:ident| $reaction:expr) => {
        struct $name;

        impl<C: Chip<State = Fan>> Consumer<C> for $name {
            type Value = Digital;
            const MODEL: Option<ModelId> = Some(ModelId::Target($to));
            const INPUT: fn(&mut Fan) -> &mut Input<Digital> = |$f| &mut $input;
            const REACTION: fn(&mut Fan, &mut View<'_>, Change<Digital>) =
                |$g, $view, $change| $reaction;
        }
    };
}

fan_consumer!(ToRelay, RELAY, |f| f.relay.line, |f, view, change| {
    f.relay.out.set(0, change.after);
    f.relay.log.push(change);
    store(view, f.relay.log.len().try_into().expect("a short log"));
});
fan_consumer!(ToReader, READER, |f| f.reader.line, |f, view, change| {
    let seen = (f.third.line.value(), f.third.line.sample(change.at));
    f.reader.log.push((change, seen.0, seen.1));
    store(view, u32::from(seen.0 == Digital::HIGH));
});
fan_consumer!(ToThird, THIRD, |f| f.third.line, |f, view, change| f
    .third
    .on_line(view, change));
fan_consumer!(ToJoint, JOINT, |f| f.joint.direct, |f, view, change| {
    f.joint.log.push(("direct", change));
    store(view, f.joint.log.len().try_into().expect("a short log"));
});
fan_consumer!(
    RelayToJoint,
    JOINT,
    |f| f.joint.relayed,
    |f, view, change| {
        f.joint.log.push(("relayed", change));
        store(view, f.joint.log.len().try_into().expect("a short log"));
    }
);

/// The fan's targets, for either order.
macro_rules! fan_targets {
    () => {
        &[
            target!(Fan, SOURCE, Source, |f| f.source),
            target!(Fan, RELAY, Relay, |f| f.relay),
            target!(Fan, READER, Reader, |f| f.reader),
            target!(Fan, THIRD, Sink, |f| f.third),
            target!(Fan, JOINT, Joint, |f| f.joint),
        ]
    };
}

/// The fan with the source's connections in one order.
struct FanForward;

impl Chip for FanForward {
    type State = Fan;
    const TARGETS: &'static [Target<Fan>] = fan_targets!();
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromFanSource, LINE_OUT, ToRelay>(),
        Connection::of::<FromFanSource, LINE_OUT, ToReader>(),
        Connection::of::<FromFanSource, LINE_OUT, ToThird>(),
        Connection::of::<FromFanSource, LINE_OUT, ToJoint>(),
        Connection::of::<FromRelay, 0, RelayToJoint>(),
    ];
}

/// The fan with the source's connections in the other order.
struct FanBackward;

impl Chip for FanBackward {
    type State = Fan;
    const TARGETS: &'static [Target<Fan>] = fan_targets!();
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromFanSource, LINE_OUT, ToJoint>(),
        Connection::of::<FromFanSource, LINE_OUT, ToThird>(),
        Connection::of::<FromFanSource, LINE_OUT, ToReader>(),
        Connection::of::<FromFanSource, LINE_OUT, ToRelay>(),
        Connection::of::<FromRelay, 0, RelayToJoint>(),
    ];
}

/// The state and the bytes of the fan `C` after a write of a high level to its source at 10 ps.
fn fan<C: Chip<State = Fan>>() -> (Fan, Vec<u32>) {
    let mut bus = Bus::<C>::new(Fan::reset());
    bus.write(word(SOURCE + LINE), 1, || ps(10))
        .expect("the source takes the write");
    let words = [RELAY, READER, THIRD, JOINT].map(|addr| bytes(&bus, addr));
    (bus.state().clone(), words.to_vec())
}

/// A consumer that sets its own output in its reaction delivers it in the next wave at the same instant; a consumer
/// that the source reaches directly and through the relay takes the direct change in the first wave and the other in
/// the second; a reaction that reads another consumer's input sees that input's change of the wave, and its sample the
/// value before it.
#[test]
fn a_change_goes_in_waves_at_its_instant() {
    let (state, words) = fan::<FanForward>();
    let high = change(10, Digital::LOW, Digital::HIGH);
    assert_eq!(state.relay.log, [high]);
    assert_eq!(state.joint.log, [("direct", high), ("relayed", high)]);
    assert_eq!(state.reader.log, [(high, Digital::HIGH, Level::Low)]);
    assert_eq!((state.third.line.last(), state.third.reactions), (high, 1));
    assert_eq!(words, [1, 1, 0b11, 2]);
}

/// With the source's connections in the list swapped, the fan gives the same changes at each input, the same inputs,
/// and the same bytes.
#[test]
fn the_list_s_order_changes_no_result_of_a_fan_out() {
    assert_eq!(fan::<FanForward>(), fan::<FanBackward>());
}

// K6's shape: a timer's pulses into a clock block whose clock feeds back into that timer and into a second one.

/// The first timer, the clock block, and the second timer.
const TIM0: u32 = 0x100;
const BLOCK: u32 = 0x200;
const TIM1: u32 = 0x300;

/// A timer on a clock: its register's write adds an update pulse; it logs its clock's changes, and its word holds
/// their count.
#[derive(Clone, Debug, PartialEq)]
struct Clocked {
    update: Outputs<Digital, 1>,
    clock: Input<Digital>,
    log: Vec<Change<Digital>>,
}

impl Clocked {
    fn new() -> Self {
        Self {
            update: Outputs::new([Digital::LOW]),
            clock: Input::new(mhz(160)),
            log: Vec::new(),
        }
    }

    /// The reaction to a change of its clock.
    fn on_clock(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        self.log.push(change);
        store(view, self.log.len().try_into().expect("a short log"));
    }
}

/// A clock block: each update pulse switches its clock between 160 MHz and 48 MHz, and it counts them.
#[derive(Clone, Debug, PartialEq)]
struct ClockBlock {
    update: Input<Digital>,
    updates: u32,
    clock: Outputs<Digital, 1>,
}

/// K6's state.
#[derive(Clone, Debug, PartialEq)]
struct K6 {
    tim0: Clocked,
    block: ClockBlock,
    tim1: Clocked,
}

/// The first timer's register: a write pulses its update.
struct Tim0Regs<'a>(&'a mut Clocked);

impl MemoryView for Tim0Regs<'_> {
    const SIZE: u32 = 4;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: false,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        self.0.update.set(0, pulse(access.instant().into()));
        Ok(())
    }
}

/// The first timer's output, its update, and the clock block's, its clock.
struct FromTim0;

impl<C: Chip<State = K6>> Producer<C> for FromTim0 {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM0));
    const OUTPUTS: fn(&mut K6) -> &mut Self::Outputs = |k| &mut k.tim0.update;
}

struct FromBlock;

impl<C: Chip<State = K6>> Producer<C> for FromBlock {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(BLOCK));
    const OUTPUTS: fn(&mut K6) -> &mut Self::Outputs = |k| &mut k.block.clock;
}

/// The clock block's end of the first timer's update, which switches its clock.
struct UpdateToBlock;

impl<C: Chip<State = K6>> Consumer<C> for UpdateToBlock {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(BLOCK));
    const INPUT: fn(&mut K6) -> &mut Input<Digital> = |k| &mut k.block.update;
    const REACTION: fn(&mut K6, &mut View<'_>, Change<Digital>) = |k, view, change| {
        if change.edge() == Some(Level::High) {
            let next = if k.block.clock.values()[0] == mhz(160) {
                48
            } else {
                160
            };
            k.block.clock.set(0, mhz(next));
            k.block.updates += 1;
        }
        store(view, k.block.updates);
    };
}

/// The first timer's clock.
struct BlockToTim0;

impl<C: Chip<State = K6>> Consumer<C> for BlockToTim0 {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM0));
    const INPUT: fn(&mut K6) -> &mut Input<Digital> = |k| &mut k.tim0.clock;
    const REACTION: fn(&mut K6, &mut View<'_>, Change<Digital>) =
        |k, view, change| k.tim0.on_clock(view, change);
}

/// The second timer's clock.
struct BlockToTim1;

impl<C: Chip<State = K6>> Consumer<C> for BlockToTim1 {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM1));
    const INPUT: fn(&mut K6) -> &mut Input<Digital> = |k| &mut k.tim1.clock;
    const REACTION: fn(&mut K6, &mut View<'_>, Change<Digital>) =
        |k, view, change| k.tim1.on_clock(view, change);
}

/// K6's targets, for either order.
macro_rules! k6_targets {
    () => {
        &[
            target!(K6, TIM0, Tim0Regs<'static>, |k| Tim0Regs(&mut k.tim0)),
            target!(K6, BLOCK, ClockBlock, |k| k.block),
            target!(K6, TIM1, Clocked, |k| k.tim1),
        ]
    };
}

/// K6 with the clock block's connections in one order.
struct K6Forward;

impl Chip for K6Forward {
    type State = K6;
    const TARGETS: &'static [Target<K6>] = k6_targets!();
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromTim0, 0, UpdateToBlock>(),
        Connection::of::<FromBlock, 0, BlockToTim0>(),
        Connection::of::<FromBlock, 0, BlockToTim1>(),
    ];
}

/// K6 with the clock block's connections in the other order.
struct K6Backward;

impl Chip for K6Backward {
    type State = K6;
    const TARGETS: &'static [Target<K6>] = k6_targets!();
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromTim0, 0, UpdateToBlock>(),
        Connection::of::<FromBlock, 0, BlockToTim1>(),
        Connection::of::<FromBlock, 0, BlockToTim0>(),
    ];
}

/// The state and the bytes of K6 `C` after two writes of the first timer's register, at 10 ps and 20 ps.
fn k6<C: Chip<State = K6>>() -> (K6, Vec<u32>) {
    let mut bus = Bus::<C>::new(K6 {
        tim0: Clocked::new(),
        block: ClockBlock {
            update: Input::new(Digital::LOW),
            updates: 0,
            clock: Outputs::new([mhz(160)]),
        },
        tim1: Clocked::new(),
    });
    for at in [10, 20] {
        bus.write(word(TIM0), 1, || ps(at))
            .expect("the timer takes the write");
    }
    let words = [TIM0, BLOCK, TIM1].map(|addr| bytes(&bus, addr));
    (bus.state().clone(), words.to_vec())
}

/// Each update of the first timer switches the clock block's clock, which reaches both timers at the update's instant;
/// with the clock block's connections in the list swapped, K6 gives the same changes at each input, the same inputs,
/// and the same bytes.
#[test]
fn the_list_s_order_changes_no_result_of_k6_s_loop() {
    let (state, words) = k6::<K6Forward>();
    let log = [change(10, mhz(160), mhz(48)), change(20, mhz(48), mhz(160))];
    assert_eq!(
        (state.tim0.log.as_slice(), state.tim1.log.as_slice()),
        (&log[..], &log[..])
    );
    assert_eq!(words, [2, 2, 2]);
    assert_eq!((state, words), k6::<K6Backward>());
}

/// The board's connections erased: their debug output names their ends.
#[test]
fn a_connection_s_debug_names_its_ends() {
    let text = format!("{:?}", Board::CONNECTIONS[1]);
    assert!(text.contains("256") && text.contains("512"), "{text}");
    let copy = Board::CONNECTIONS[0];
    assert!(format!("{copy:?}").contains("None"));
}

// A producer of more lines than one word of marks.

/// A source of 130 lines, three words of marks: a write at `4 n` sets line `n` by its value; and the sinks.
#[derive(Clone, Debug, PartialEq)]
struct Wide {
    outs: Outputs<Digital, 130, 3>,
    sinks: [Input<Digital>; 5],
    /// The sinks that took a change, in their order.
    took: Vec<usize>,
}

/// The wide source's window: 130 words of callbacks, no bytes.
struct WideShape;

impl MemoryView for WideShape {
    const SIZE: u32 = 4 * 130;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4 * 130,
        read: false,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The wide source's outputs.
struct FromWide;

impl<C: Chip<State = Wide>> Producer<C> for FromWide {
    type Outputs = Outputs<Digital, 130, 3>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut Wide) -> &mut Self::Outputs = |w| &mut w.outs;
}

/// The sink `K` of the wide source's lines.
struct WideSink<const K: usize>;

impl<C: Chip<State = Wide>, const K: usize> Consumer<C> for WideSink<K> {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Wide) -> &mut Input<Digital> = |w| &mut w.sinks[K];
    const REACTION: fn(&mut Wide, &mut View<'_>, Change<Digital>) = |w, _, _| w.took.push(K);
}

/// The wide source's target.
const WIDE: Target<Wide> = Target {
    base: SOURCE,
    shape: Shape::of::<WideShape>(),
    read: |_, view, access| sim::memory::read(&mut WideShape, view, access),
    write: |w, _, access, value| {
        // A value past 1 sets the next line of the list too.
        for line in (access.offset() / 4..130).take(if value > 1 { 130 } else { 1 }) {
            w.outs.set(line as usize, level(value));
        }
        Ok(())
    },
};

/// The chip of the wide source: the lines 129, 70, 3, and 70 again, and 64, in no order of the lines.
struct WideChip;

impl Chip for WideChip {
    type State = Wide;
    const TARGETS: &'static [Target<Wide>] = &[WIDE];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromWide, 129, WideSink<0>>(),
        Connection::of::<FromWide, 70, WideSink<1>>(),
        Connection::of::<FromWide, 3, WideSink<2>>(),
        Connection::of::<FromWide, 70, WideSink<3>>(),
        Connection::of::<FromWide, 64, WideSink<4>>(),
    ];
}

/// The wide source at reset, its lines low.
fn wide() -> Wide {
    Wide {
        outs: Outputs::new([Digital::LOW; 130]),
        sinks: [Input::new(Digital::LOW); 5],
        took: Vec::new(),
    }
}

/// A line of any word of marks reaches its connections alone, two where it has two; a line with no connection reaches
/// none; and all the lines set by one write reach all of them, their reactions in the list's order.
#[test]
fn a_set_line_reaches_its_connections_alone() {
    for (line, sinks) in [
        (3, &[2][..]),
        (4, &[]),
        (64, &[4]),
        (70, &[1, 3]),
        (71, &[]),
        (129, &[0]),
    ] {
        let mut bus = Bus::<WideChip>::new(wide());
        bus.write(word(SOURCE + 4 * line), 1, || ps(100))
            .expect("the source takes the write");
        assert_eq!(bus.state().took, sinks, "line {line}");
    }
    let mut bus = Bus::<WideChip>::new(wide());
    bus.write(word(SOURCE), 2, || ps(100))
        .expect("the source takes the write");
    assert_eq!(bus.state().took, [0, 1, 2, 3, 4]);
}

/// A set of a line past the outputs is the model's bug: it panics.
#[test]
#[should_panic(expected = "index out of bounds")]
fn a_set_of_a_line_past_the_outputs_panics() {
    wide().outs.set(130, Digital::HIGH);
}

/// A second producer of the wide source's base, whose outputs are other ones: the first's lines are the bus's.
struct Second;

/// The second producer's outputs beside the first's.
#[derive(Clone, Debug, PartialEq)]
struct Doubled {
    first: Outputs<Digital, 1>,
    second: Outputs<Digital, 1>,
    sink: Input<Digital>,
}

struct First;

impl Producer<DoubledChip> for First {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut Doubled) -> &mut Self::Outputs = |d| &mut d.first;
}

impl Producer<DoubledChip> for Second {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut Doubled) -> &mut Self::Outputs = |d| &mut d.second;
}

/// The sink of both producers' lines.
struct Drain;

impl Consumer<DoubledChip> for Drain {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Doubled) -> &mut Input<Digital> = |d| &mut d.sink;
}

/// The chip of two producers at one base.
struct DoubledChip;

impl Chip for DoubledChip {
    type State = Doubled;
    const TARGETS: &'static [Target<Doubled>] = &[Target {
        base: SOURCE,
        shape: Shape::of::<WideShape>(),
        read: |_, view, access| sim::memory::read(&mut WideShape, view, access),
        write: |_, view, access, value| sim::memory::write(&mut WideShape, view, access, value),
    }];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<First, 0, Drain>(),
        Connection::of::<Second, 0, Drain>(),
    ];
}

/// A model has one set of outputs: a debug build's bus panics for a second producer at its target
/// (`one-producer-per-model`).
#[test]
#[should_panic(expected = "a model has one set of outputs")]
fn two_producers_of_one_base_panic() {
    let _ = Bus::<DoubledChip>::new(Doubled {
        first: Outputs::new([Digital::LOW]),
        second: Outputs::new([Digital::LOW]),
        sink: Input::new(Digital::LOW),
    });
}
