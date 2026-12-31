//! A DMA whose channels contend and take their requests by lines (specs/architecture/masters.md, "Requests and
//! contention"): one master, one access per slot of 100 ps over the whole controller, a channel's read and its write a
//! slot each, the channels in turn. Channels 0 and 1 each wait for a source's request line, a connection; channel 2
//! copies memory with no request. The instants are worked out by hand.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Master, MemoryView, Model,
    ModelId, Producer, Shape, Step, Target, Transfer, View, Width,
};
use sim::signal::{Change, Digital, Input, Level, Outputs};
use sim::time::{Instant, SimDuration};
use sim_test_support::allocations;

/// The picoseconds of a slot.
const SLOT: u64 = 100;
const DMA: u32 = 0;
const SOURCE: [u32; 2] = [0x100, 0x200];
const RAM: u32 = 0x1000;

/// A channel, which moves `left` words from `from` to `to`; `held` is the word it read and hasn't written.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Channel {
    from: u32,
    to: u32,
    left: u32,
    held: Option<u32>,
}

/// The controller: its channels, their request inputs, the channel of the last slot, and each access it made: its
/// instant, its channel, and `r` for a read, `w` for a write.
#[derive(Clone, Debug, PartialEq)]
struct Dma {
    channels: [Channel; 3],
    requests: [Input<Digital>; 2],
    last: usize,
    slots: Vec<(u64, usize, char)>,
}

/// A source of `left` more items, one each `period`, the numbers 1, 2, 3, ...: its line is high while it holds one.
#[derive(Clone, Debug, PartialEq)]
struct Source {
    left: u32,
    period: u32,
    held: u32,
    next: u32,
    request: Outputs<Digital, 1>,
}

/// The chip's state, and the chip: the controller and its two sources.
#[derive(Clone, Debug, PartialEq)]
struct Board {
    dma: Dma,
    sources: [Source; 2],
}

/// The first slot after `at`.
fn after(at: Instant) -> Instant {
    Instant::from_ps((at.as_ps() / SLOT + 1) * SLOT)
}

impl Dma {
    /// Whether channel `n` has an access for the slot at `at`: a write of what it holds, or a read, for which its line
    /// was high just before the slot. So a rise at a slot's instant is seen from the next slot.
    fn ready(&self, n: usize, at: Instant) -> bool {
        let channel = &self.channels[n];
        let requested = self
            .requests
            .get(n)
            .is_none_or(|line| line.sample(at) == Level::High);
        channel.left > 0 && (channel.held.is_some() || requested)
    }

    /// The channel of the slot at `at`: the next in turn after the last that is ready.
    fn granted(&self, at: Instant) -> Option<usize> {
        (1..=3)
            .map(|k| (self.last + k) % 3)
            .find(|&n| self.ready(n, at))
    }

    /// Sets the slot: the first after `at` where a channel is ready there by what stands now, else none, until a line
    /// rises or a channel starts.
    fn plan(&self, view: &mut View<'_>, at: Instant) {
        let next = after(at);
        view.wake_at(self.granted(next).map(|_| next));
    }

    /// A line changed at `at`: a rise arms the slot after it, but where the controller is due no later already: its
    /// wake-up there plans again.
    fn on_request(view: &mut View<'_>, change: Change<Digital>) {
        if change.after == Digital::HIGH && view.wake().is_none() {
            view.wake_at(Some(after(change.at)));
        }
    }

    /// The slot at `at`: the access of the channel it goes to. Where no channel is ready, the slot was set for a request
    /// that a fall took back since, and a line that rose at `at` found it set; so it plans again.
    fn wake(&mut self, view: &mut View<'_>, at: Instant) -> Option<Step> {
        let Some(n) = self.granted(at) else {
            self.plan(view, at);
            return None;
        };
        self.last = n;
        let channel = &mut self.channels[n];
        let (step, kind) = match channel.held.take() {
            None => (Step::Read(word(channel.from)), 'r'),
            Some(value) => {
                channel.left -= 1;
                channel.to += 4;
                (Step::Write(word(channel.to - 4), value), 'w')
            }
        };
        self.slots.push((at.as_ps(), n, kind));
        Some(step)
    }

    /// The access of the slot is made, and its effect on the lines delivered: the word read is kept, and the next slot
    /// set.
    fn answer(
        &mut self,
        view: &mut View<'_>,
        at: Instant,
        answer: Result<u32, BusFault>,
    ) -> Option<Step> {
        if self.slots.last().is_some_and(|slot| slot.2 == 'r') {
            let channel = &mut self.channels[self.last];
            channel.held = answer.ok();
            channel.from += if self.last == 2 { 4 } else { 0 };
        }
        self.plan(view, at);
        None
    }
}

/// Channel `n` at 16 x `n`: its source, its target, and its count, whose write starts it, or stops it with 0.
impl MemoryView for Dma {
    const SIZE: u32 = 0x30;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x30,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(self.channels[access.offset() as usize / 16].left)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let channel = &mut self.channels[access.offset() as usize / 16];
        match access.offset() % 16 {
            0 => channel.from = value,
            4 => channel.to = value,
            _ => {
                (channel.left, channel.held) = (value, None);
                self.plan(view, access.instant().into());
            }
        }
        Ok(())
    }
}

/// A read takes the oldest item, 0 for none; a write of the first word sets the items to come, and one of the second
/// the period, which starts them.
impl MemoryView for Source {
    const SIZE: u32 = 8;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 8,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        if self.held == 0 {
            return Ok(0);
        }
        self.held -= 1;
        self.request.set(0, Level::from(self.held > 0).into());
        Ok(self.next - self.held)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if access.offset() == 0 {
            self.left = value;
        } else {
            self.period = value;
            view.wake_at(Some(
                access.instant() + SimDuration::from_ps(u64::from(value)),
            ));
        }
        Ok(())
    }
}

impl Source {
    /// An item arrives.
    fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        (self.left, self.held, self.next) = (self.left - 1, self.held + 1, self.next + 1);
        self.request.set(0, Digital::HIGH);
        let next = at + SimDuration::from_ps(u64::from(self.period));
        view.wake_at((self.left > 0).then_some(next));
    }
}

/// A window of 0x100 plain bytes.
struct Ram;

impl MemoryView for Ram {
    const SIZE: u32 = 0x100;
    const BACKED: u32 = 0x100;
    const RANGES: &'static [CallbackRange] = &[];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The output of source `N`, its request.
struct Asks<const N: usize>;

impl<const N: usize> Producer<Board> for Asks<N> {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE[N]));
    const OUTPUTS: fn(&mut Board) -> &mut Self::Outputs = |b| &mut b.sources[N].request;
}

/// The request line of source `N` into channel `N`.
struct Request<const N: usize>;

impl<const N: usize> Consumer<Board> for Request<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA));
    const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.dma.requests[N];
    const REACTION: fn(&mut Board, &mut View<'_>, Change<Digital>) =
        |_, view, change| Dma::on_request(view, change);
}

/// The source `N`'s target and its model.
struct Placed<const N: usize>;

impl<const N: usize> Placed<N> {
    const TARGET: Target<Board> = Target {
        base: SOURCE[N],
        shape: Shape::of::<Source>(),
        read: |b, view, access| sim::memory::read(&mut b.sources[N], view, access),
        write: |b, view, access, value| sim::memory::write(&mut b.sources[N], view, access, value),
    };
    /// The bases of the model: a constant of its own, since `&[SOURCE[N]]` in the call is no `'static` one.
    const BASES: &'static [u32] = &[SOURCE[N]];
    const MODEL: Model<Board> = Model::at(Self::BASES, |b, view, at| b.sources[N].wake(view, at));
}

impl Chip for Board {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: DMA,
            shape: Shape::of::<Dma>(),
            read: |b, view, access| sim::memory::read(&mut b.dma, view, access),
            write: |b, view, access, value| sim::memory::write(&mut b.dma, view, access, value),
        },
        Placed::<0>::TARGET,
        Placed::<1>::TARGET,
        Target {
            base: RAM,
            shape: Shape::of::<Ram>(),
            read: |_, view, access| sim::memory::read(&mut Ram, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Ram, view, access, value),
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Asks<0>, 0, Request<0>>(),
        Connection::of::<Asks<1>, 0, Request<1>>(),
    ];
    const MODELS: &'static [Model<Self>] = &[Placed::<0>::MODEL, Placed::<1>::MODEL];
    const MASTERS: &'static [Master<Self>] = &[Master {
        target: DMA,
        wake: |b, view, at| b.dma.wake(view, at),
        answer: |b, view, at, answer| b.dma.answer(view, at, answer),
    }];
}

fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// An access of the core: its instant, its address, and the value it writes, `None` for a read.
type Issued = (u64, u32, Option<u32>);

/// The board at instant 0: channel 0 from source 0, channel 1 from source 1, channel 2 from the words 100, 101, ... in
/// the RAM, none started.
fn board() -> Bus<Board> {
    let source = Source {
        left: 0,
        period: 0,
        held: 0,
        next: 0,
        request: Outputs::new([Digital::LOW]),
    };
    let mut bus = Bus::<Board>::new(Board {
        dma: Dma {
            channels: [Channel::default(); 3],
            requests: [Input::new(Digital::LOW); 2],
            last: 0,
            slots: Vec::new(),
        },
        sources: [source.clone(), source],
    });
    for k in 0..4 {
        bus.write(word(RAM + 4 * k), 100 + k, || ps(0))
            .expect("the RAM");
    }
    aim(&mut bus, 0);
    bus
}

/// Writes each channel's source and target at `at` ps: the two sources and the RAM's first words, and a part of the RAM
/// each.
fn aim(bus: &mut Bus<Board>, at: u64) {
    for (n, from) in [(0, SOURCE[0]), (1, SOURCE[1]), (2, RAM)] {
        bus.write(word(16 * n), from, || ps(at))
            .expect("the source");
        bus.write(word(16 * n + 4), RAM + 0x40 * (n + 1), || ps(at))
            .expect("the target");
    }
}

/// The board after the core's `accesses`, each at its instant after the wake-ups due there, and up to 3 000 ps, its
/// wake-ups `step` ps at a time.
fn run(accesses: &[Issued], step: u64) -> Bus<Board> {
    let mut bus = board();
    let mut now = 0;
    for &(at, addr, value) in accesses.iter().chain(&[(3_000, RAM, Some(100))]) {
        while now < at {
            now = at.min(now + step);
            bus.wake(ps(now));
        }
        if let Some(value) = value {
            bus.write(word(addr), value, || ps(at)).expect("a write");
        } else {
            bus.read(word(addr), || ps(at)).expect("a read");
        }
    }
    bus
}

/// Items at 300, 550, and 800 for channel 0, at 550 and 1 050 for channel 1; channel 2 copies 3 words from 650 on.
const CONTENDED: &[Issued] = &[
    (0, 8, Some(3)),
    (0, 24, Some(2)),
    (50, SOURCE[0], Some(3)),
    (50, SOURCE[0] + 4, Some(250)),
    (50, SOURCE[1], Some(2)),
    (50, SOURCE[1] + 4, Some(500)),
    (650, 40, Some(3)),
];

/// Alone, a channel writes in the slot after its read: channel 0 at 400 and 500, channel 2 at 1 800 and 1 900. While all
/// three contend, 200 ps lie between: channel 0 reads at 800 and writes at 1 100.
#[test]
fn a_channel_s_pace_changes_where_another_starts_and_stops() {
    let bus = run(CONTENDED, 3_000);
    let slots = [
        (400, 0, 'r'),
        (500, 0, 'w'),
        (600, 1, 'r'),
        (700, 2, 'r'),
        (800, 0, 'r'),
        (900, 1, 'w'),
        (1_000, 2, 'w'),
        (1_100, 0, 'w'),
        (1_200, 1, 'r'),
        (1_300, 2, 'r'),
        (1_400, 0, 'r'),
        (1_500, 1, 'w'),
        (1_600, 2, 'w'),
        (1_700, 0, 'w'),
        (1_800, 2, 'r'),
        (1_900, 2, 'w'),
    ];
    assert_eq!(bus.state().dma.slots, slots);
    let words = |at: u32, n: u32| {
        (0..n)
            .map(|k| bus.fetch(at + 4 * k, Width::W32).expect("RAM"))
            .collect::<Vec<_>>()
    };
    assert_eq!(words(RAM + 0x40, 3), [1, 2, 3]);
    assert_eq!(words(RAM + 0x80, 2), [1, 2]);
    assert_eq!(words(RAM + 0xC0, 3), [100, 101, 102]);
    assert_eq!(bus.head(), None);
}

/// A line that rises at a slot's instant is seen from the next slot: at 300 channel 2 writes, though channel 0 is next in
/// turn, and channel 0 reads at 400.
#[test]
fn a_request_at_a_slot_s_instant_waits_for_the_next_slot() {
    let writes = [
        (0, 8, Some(1)),
        (50, SOURCE[0], Some(1)),
        (50, SOURCE[0] + 4, Some(250)),
        (150, 40, Some(2)),
    ];
    let slots = [
        (200, 2, 'r'),
        (300, 2, 'w'),
        (400, 0, 'r'),
        (500, 2, 'r'),
        (600, 0, 'w'),
        (700, 2, 'w'),
    ];
    assert_eq!(run(&writes, 3_000).state().dma.slots, slots);
}

/// The core takes the item at the very instant of its arrival, 300: the armed slot at 400 finds the line low, and the
/// channel waits for the item at 550.
#[test]
fn an_item_that_the_core_takes_at_its_instant_leaves_no_request() {
    let writes = [
        (0, 8, Some(1)),
        (50, SOURCE[0], Some(2)),
        (50, SOURCE[0] + 4, Some(250)),
        (300, SOURCE[0], None),
    ];
    let bus = run(&writes, 3_000);
    assert_eq!(bus.state().dma.slots, [(600, 0, 'r'), (700, 0, 'w')]);
    assert_eq!(bus.fetch(RAM + 0x40, Width::W32), Ok(2));
}

/// The next item arrives at the very slot that the taken one had armed, 400: the reaction finds that slot set, the wake-up
/// there sees the line as it was before, low, and its plan arms the next.
#[test]
fn a_rise_at_a_slot_that_finds_no_request_is_planned_there() {
    let writes = [
        (0, 8, Some(1)),
        (100, SOURCE[0], Some(2)),
        (200, SOURCE[0] + 4, Some(100)),
        (300, SOURCE[0], None),
    ];
    let bus = run(&writes, 3_000);
    assert_eq!(bus.state().dma.slots, [(500, 0, 'r'), (600, 0, 'w')]);
    assert_eq!(bus.fetch(RAM + 0x40, Width::W32), Ok(2));
}

/// A count of 0 at 850 stops channel 1 between its read and its write: its slots go to the other two, its word is
/// dropped, and its line, still high from 1 050 on, asks nobody.
#[test]
fn a_stopped_channel_leaves_its_slots_to_the_others() {
    let mut writes = CONTENDED.to_vec();
    writes.push((850, 24, Some(0)));
    let bus = run(&writes, 3_000);
    let slots = [
        (400, 0, 'r'),
        (500, 0, 'w'),
        (600, 1, 'r'),
        (700, 2, 'r'),
        (800, 0, 'r'),
        (900, 2, 'w'),
        (1_000, 0, 'w'),
        (1_100, 2, 'r'),
        (1_200, 0, 'r'),
        (1_300, 2, 'w'),
        (1_400, 0, 'w'),
        (1_500, 2, 'r'),
        (1_600, 2, 'w'),
    ];
    assert_eq!(bus.state().dma.slots, slots);
    assert_eq!(bus.fetch(RAM + 0x80, Width::W32), Ok(0));
    assert_eq!(bus.head(), None);
}

/// Where the wake-ups are cut changes nothing.
#[test]
fn a_contended_schedule_is_the_same_in_every_slicing() {
    let whole = run(CONTENDED, 3_000);
    for step in [1, 37, 100, 101, 250] {
        assert!(run(CONTENDED, step) == whole, "in steps of {step} ps");
    }
}

/// Two sources and a copy that contend for every slot, their requests by lines, allocate nothing
/// (coding-guidelines.md, "Runtime hygiene").
#[test]
fn channels_that_contend_allocate_nothing() {
    let mut bus = board();
    bus.state_mut().dma.slots.reserve(10_000);
    for source in SOURCE {
        bus.write(word(source), 1_000, || ps(0)).expect("the items");
        bus.write(word(source + 4), 600, || ps(0))
            .expect("the period");
    }
    let counted = allocations(|| {
        for t in (1..=1_000).map(|k| 600 * k) {
            aim(&mut bus, t);
            for n in 0..3 {
                bus.write(word(16 * n + 8), 1, || ps(t)).expect("the count");
            }
            bus.wake(ps(t + 600));
        }
    });
    assert_eq!(counted, 0);
    assert_eq!(bus.state().dma.slots.len(), 6_000);
}
