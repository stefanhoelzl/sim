//! A DMA whose channels contend for one access per slot over the whole controller, a unit's read and its write a slot
//! each, the ready channels in turn, so that a channel's pace changes where another starts, stops, ends, or gets a
//! request. Channel 0 waits for a source's line, and channels 1 to 3 copy memory. Two masters keep these rules:
//!
//! - `slots`, eager, grants slot by slot, the reference;
//! - `rounds` describes to `Transfers` what each channel makes until the ready channels change, so that the framework moves
//!   the units of the copies.
//!
//! Seeded chips, the same on every run, on slots of 100 ps and of 111 1/9 ps, and a schedule by hand: every slot at its
//! instant, every value read, the memory, and the channels at the end are equal.

use sim::memory::{Bus, Chip, Consumer, Model, ModelId, Producer, Shape, Target, View, WakeUntil};
use sim::signal::{Change, Digital, Input, Level, Outputs};
use sim::time::{Clock, CycleAt, Freq, Instant, SimDuration};

use super::toy::{Numbers, Regs, at, fill, memory, ps, word};

mod rounds;
mod slots;

/// The registers of the controller, 16 bytes a channel: its source, its target, its count, whose write starts or stops
/// it, and the channels that ended; the source of channel 0's items; the memory.
const DMA: u32 = 0;
const SOURCE: u32 = 0x100;
const RAM: u32 = 0x1000;
const WORDS: u32 = 64;
const CHANNELS: usize = 4;

/// A channel, which moves `left` words from `from` to `to`; `held` is the word it read and hasn't written.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Channel {
    from: u32,
    to: u32,
    left: u32,
    held: Option<u32>,
}

/// An access that a slot made: its instant, its channel, and whether it was a write.
type Slot = (u64, usize, bool);

/// The instant of the slot `slot` of `grid`.
fn edge(grid: Clock, slot: u64) -> Instant {
    grid.edge(CycleAt::new(slot)).expect("an instant")
}

/// The last slot at or before `now`.
fn last_slot(grid: Clock, now: Instant) -> u64 {
    grid.edges_through(now).get()
}

/// The slots of `seed`: of 100 ps, or of 111 1/9 ps.
fn grid(seed: u64) -> Clock {
    let hz = if seed.is_multiple_of(2) {
        10_000_000_000
    } else {
        9_000_000_000
    };
    Clock::new(Freq::from_hz(hz).expect("a frequency"), ps(0))
}

/// The source of `left` more items, one each `period` picoseconds: its line is high while it holds one.
#[derive(Clone, Debug, PartialEq)]
struct Source {
    held: u32,
    left: u32,
    period: u32,
    line: Outputs<Digital, 1>,
    /// The line at the controller.
    request: Input<Digital>,
}

impl Source {
    const fn new() -> Self {
        Self {
            held: 0,
            left: 0,
            period: 0,
            line: Outputs::new([Digital::LOW]),
            request: Input::new(Digital::LOW),
        }
    }

    /// Whether the line was high just before the slot `slot`.
    fn asks(&self, grid: Clock, slot: u64) -> bool {
        self.request.sample(edge(grid, slot)) == Level::High
    }

    /// Takes an item, whose value names it.
    fn take(&mut self) -> u32 {
        let had = self.held;
        self.held = had.saturating_sub(1);
        if had > 0 {
            self.line.set(0, Level::from(self.held > 0).into());
        }
        1_000 + self.left * 16 + had
    }

    /// `value` written at `now`: the items to come and the period.
    fn write(&mut self, view: &mut View<'_>, now: Instant, value: u32) {
        (self.left, self.period) = (value >> 16, value & 0xFFFF);
        view.wake_at(Some(now + SimDuration::from_ps(self.period.into())));
    }

    /// An item arrives.
    fn wake(&mut self, view: &mut View<'_>, now: Instant) {
        (self.left, self.held) = (self.left - 1, self.held + 1);
        self.line.set(0, Digital::HIGH);
        let next = now + SimDuration::from_ps(self.period.into());
        view.wake_at((self.left > 0).then_some(next));
    }
}

/// A chip with the source and a controller, as its operations reach them.
trait Rig: Chip<State = Self> + Clone + core::fmt::Debug + PartialEq {
    fn new(grid: Clock) -> Self;
    fn source(&mut self) -> &mut Source;
    fn source_ref(&self) -> &Source;
    /// The words left of channel `n`.
    fn left(&self, n: usize) -> u32;
    /// The line changed at the instant of the change.
    fn on_request(&mut self, view: &mut View<'_>, change: Change<Digital>);
    /// The slots so far, the channels, and the ends, a bit each.
    fn shown(&self) -> (Vec<Slot>, [Channel; CHANNELS], u32);
}

/// The source's target and its model on the chip `B`.
const fn source<B: Rig>() -> Target<B> {
    Target {
        base: SOURCE,
        shape: Shape::of::<Regs<8>>(),
        read: |b, _, _| Ok(b.source().take()),
        write: |b, view, access, value| {
            b.source().write(view, at(&access), value);
            Ok(())
        },
    }
}

const fn arrivals<B: Rig>() -> Model<B> {
    Model::at(&[SOURCE], |b, view, now| b.source().wake(view, now))
}

/// The source's output, its line.
struct Sends;

impl<B: Rig> Producer<B> for Sends {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut B) -> &mut Self::Outputs = |b| &mut b.source().line;
}

/// The source's line into the controller.
struct Request;

impl<B: Rig> Consumer<B> for Request {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA));
    const INPUT: fn(&mut B) -> &mut Input<Digital> = |b| &mut b.source().request;
    const REACTION: fn(&mut B, &mut View<'_>, Change<Digital>) =
        |b, view, change| b.on_request(view, change);
}

/// The chip and what its core read, each value with its instant and its address.
struct Ran<B: Rig> {
    bus: Bus<B>,
    now: u64,
    read: Vec<(u64, u32, u32)>,
}

impl<B: Rig> Ran<B> {
    fn new(grid: Clock) -> Self {
        let mut bus = Bus::<B>::new(B::new(grid));
        fill(&mut bus, RAM, |k| 0x100 + k);
        Self {
            bus,
            now: 0,
            read: vec![],
        }
    }

    /// Goes on to `now` as a core's loop does: no host code looks.
    fn run(&mut self, now: u64) {
        self.now = now;
        self.bus.wake_each(ps(now), WakeUntil::Due, |_| {});
    }

    fn write(&mut self, addr: u32, value: u32) {
        let now = ps(self.now);
        self.bus
            .write(word(addr), value, || now)
            .expect("an access in the chip");
        self.run(self.now);
    }

    fn read(&mut self, addr: u32) {
        let now = ps(self.now);
        let (value, _) = self
            .bus
            .read(word(addr), || now)
            .expect("an access in the chip");
        self.read.push((self.now, addr, value));
    }

    /// The start of channel `n`: `count` words from `from` to `to`.
    fn start(&mut self, n: u32, (from, to, count): (u32, u32, u32)) {
        for (register, value) in [(0, from), (4, to), (8, count)] {
            self.write(16 * n + register, value);
        }
    }

    /// One operation of a seed: a start, after a stop where the channel runs; the source; the memory; or a register.
    fn step(&mut self, n: &mut Numbers) {
        let gap = match n.below(4) {
            0 => 0,
            1 => 100 * u64::from(n.below(6)),
            _ => u64::from(n.below(1_500)),
        };
        self.run(self.now + gap);
        let ram = RAM + 4 * n.below(WORDS);
        match n.below(10) {
            0..=2 => {
                let channel = n.below(4);
                let place = |n: &mut Numbers| RAM + 4 * n.below(WORDS - 12);
                let from = if channel == 0 { SOURCE } else { place(n) };
                let (to, count) = (place(n), 1 + n.below(12));
                if self.bus.state().left(channel as usize) > 0 {
                    self.write(16 * channel + 8, 0);
                }
                self.start(channel, (from, to, count));
            }
            3 if self.bus.state().source_ref().left == 0 => {
                self.write(SOURCE, (1 + n.below(6)) << 16 | (50 * (1 + n.below(12))));
            }
            3..=5 => self.write(ram, n.next()),
            6..=8 => self.read(ram),
            _ => self.read(16 * n.below(4) + 8 + 4 * n.below(2)),
        }
    }

    /// Everything to compare, after the last units.
    fn shown(mut self) -> Shown {
        self.bus.wake(ps(self.now + 40_000));
        let (mut slots, channels, ended) = self.bus.state().shown();
        slots.sort_unstable();
        (slots, self.read, memory(&self.bus, RAM), channels, ended)
    }
}

/// What a run showed: the slots, the values read, the memory, the channels, and which ended.
type Shown = (
    Vec<Slot>,
    Vec<(u64, u32, u32)>,
    Vec<u32>,
    [Channel; CHANNELS],
    u32,
);

/// The operations of `seed`.
fn seeded<B: Rig>(seed: u64) -> Ran<B> {
    let mut n = Numbers::of(seed);
    let mut run = Ran::<B>::new(grid(seed));
    run.now = 1_000;
    for _ in 0..60 {
        run.step(&mut n);
    }
    run
}

/// How many seeds a test plays.
const SEEDS: u64 = 20;

fn lazy_as_eager(block: u64) {
    let (mut lazies, mut pairs) = (0, 0);
    for seed in block * SEEDS + 1..=(block + 1) * SEEDS {
        let lazy = seeded::<rounds::Board>(seed);
        lazies += lazy.bus.state().lazies;
        pairs += lazy.bus.state().pairs;
        let (lazy, eager) = (lazy.shown(), seeded::<slots::Board>(seed).shown());
        let first = lazy.0.iter().zip(&eager.0).position(|(a, b)| a != b);
        let slots = first.map(|k| (k, lazy.0[k], eager.0[k]));
        assert_eq!(
            slots, None,
            "seed {seed}: the first other slot, lazy, eager"
        );
        assert!(lazy == eager, "seed {seed}: {lazy:?}, eager {eager:?}");
    }
    let few = u32::try_from(SEEDS).expect("a few");
    assert!(lazies > 5 * few && pairs > few, "{lazies} {pairs}");
}

mod seeds {
    use super::lazy_as_eager;
    sim_test_support::test_each!(lazy_as_eager; [
        block_0 = 0, block_1 = 1, block_2 = 2, block_3 = 3, block_4 = 4, block_5 = 5, block_6 = 6, block_7 = 7,
        block_8 = 8, block_9 = 9, block_10 = 10, block_11 = 11,
    ]);
}

/// Channel 1 copies four words from 50 ps on; channel 2 starts a copy at 350 and is stopped at 850, between its second
/// read and its write. Alone, channel 1 has every slot; beside channel 2 every second one; after the stop every one again.
fn a_second_copy_starts_and_stops<B: Rig>() -> Shown {
    let mut run = Ran::<B>::new(grid(0));
    run.run(50);
    run.start(1, (RAM, RAM + 0x40, 4));
    run.run(350);
    run.start(2, (RAM + 0x80, RAM + 0xC0, 3));
    for now in [499, 500, 600, 700] {
        run.run(now);
        for addr in [RAM + 0x44, RAM + 0xC0, 24, 40] {
            run.read(addr);
        }
    }
    run.run(850);
    run.write(40, 0);
    run.shown()
}

#[test]
fn a_channel_s_pace_changes_where_another_starts_and_stops() {
    let lazy = a_second_copy_starts_and_stops::<rounds::Board>();
    let slots = [
        (100, 1, false),
        (200, 1, true),
        (300, 1, false),
        (400, 2, false),
        (500, 1, true),
        (600, 2, true),
        (700, 1, false),
        (800, 2, false),
        (900, 1, true),
        (1_000, 1, false),
        (1_100, 1, true),
    ];
    assert_eq!(lazy.0, slots);
    let values: Vec<u32> = lazy.1.iter().map(|&(_, _, value)| value).collect();
    // The second word of channel 1, the first of channel 2, and the words left of both.
    let (old, new) = ([0x111, 0x130], [0x101, 0x120]);
    assert_eq!(values[..4], [old[0], old[1], 3, 3]);
    assert_eq!(values[4..8], [new[0], old[1], 2, 3]);
    assert_eq!(values[8..12], [new[0], new[1], 2, 2]);
    assert_eq!(values[12..], values[8..12]);
    assert_eq!(lazy.2[0x10..0x14], [0x100, 0x101, 0x102, 0x103]);
    assert_eq!(lazy.2[0x30..0x33], [0x120, 0x131, 0x132]);
    assert_eq!(lazy, a_second_copy_starts_and_stops::<slots::Board>());
}
