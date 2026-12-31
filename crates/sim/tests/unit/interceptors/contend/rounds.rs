//! The controller that describes its channels to `Transfers`. While the same channels are ready each gets every `len`-th
//! slot, a round: a transfer from the round's start on, whose units are its slots, a read and a write in turn. Where a
//! channel starts, stops, ends, or gets a request, the round ends and a new one starts from there. A word read and not yet
//! written lies in the channel's `held`, which the transform keeps.

use core::num::NonZeroU64;
use core::ops::Range;

use sim::memory::{
    Access, BusFault, Bytes, Chip, Connection, Interceptor, Master, Model, Shape, Step, Target,
    TransferPlan, Transfers, View, Width,
};
use sim::signal::{Change, Digital};
use sim::time::{Clock, CycleAt, Instant};

use super::super::toy::{Regs, at, plain, word, words};
use super::{
    CHANNELS, Channel, DMA, RAM, Request, Rig, Sends, Slot, Source, WORDS, arrivals, edge,
    last_slot, source,
};

/// The slots granted in turn to `ring`, the first `len` of it, the channels ready at its start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Round {
    ring: [usize; CHANNELS],
    len: usize,
    /// The slots made eagerly.
    own: u64,
    /// Whether each channel began it with a word held: its first slot is a write.
    writes: [bool; CHANNELS],
    /// Whether the request changed at the instant of its first slot, which goes by the level before: it's one slot long.
    short: bool,
}

impl Round {
    fn channels(&self) -> &[usize] {
        &self.ring[..self.len]
    }

    /// The place of channel `n` in the ring.
    fn place(&self, n: usize) -> Option<u64> {
        let place = self.channels().iter().position(|&m| m == n)?;
        u64::try_from(place).ok()
    }

    /// The writes among the first `moved` slots of channel `n`.
    fn written(&self, n: usize, moved: u32) -> u32 {
        if self.writes[n] {
            moved.div_ceil(2)
        } else {
            moved / 2
        }
    }

    /// The slots of channel `n` up to its last write, with `left` words left at the round's start.
    fn slots(&self, n: usize, left: u32) -> u32 {
        2 * left - u32::from(self.writes[n])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Board {
    /// As the round began, but for `held`, and for a channel that is eager.
    channels: [Channel; CHANNELS],
    /// Each as its start wrote it.
    whole: [Channel; CHANNELS],
    grid: Clock,
    /// The channel of the last slot before the round, and its number.
    last: usize,
    slot: u64,
    round: Round,
    /// The channel whose access the bus answers next.
    doing: usize,
    transfers: Transfers<CHANNELS>,
    source: Source,
    ended: u32,
    slots: Vec<Slot>,
    /// The lazy transfers, and the copies of more than one word at once, in number.
    pub(super) lazies: u32,
    pub(super) pairs: u32,
}

impl Board {
    /// The slots of the round that are over.
    fn passed(&self) -> u64 {
        let moved = (0..CHANNELS).map(|n| u64::from(self.transfers.moved(n)));
        self.round.own + moved.sum::<u64>()
    }

    fn is_ready(&self, n: usize) -> bool {
        let channel = &self.channels[n];
        let asks = || self.source.asks(self.grid, self.slot + self.passed() + 1);
        channel.left > 0 && (channel.held.is_some() || n > 0 || asks())
    }

    /// The round ends: the channels are where its slots brought them.
    fn fold(&mut self, view: &mut View<'_>) {
        let (passed, round) = (self.passed(), self.round);
        if let Some(last) = passed.checked_sub(1) {
            let place = usize::try_from(last).expect("few slots") % round.len;
            (self.last, self.slot) = (round.ring[place], self.slot + passed);
        }
        for (n, channel) in self.channels.iter_mut().enumerate() {
            let moved = self.transfers.end(view, n);
            let written = round.written(n, moved);
            channel.from += 4 * (moved - written);
            channel.to += 4 * written;
            channel.left -= written;
        }
        self.round = Round::default();
    }

    /// The slots up to `now` that no channel got are over.
    fn pass(&mut self, now: Instant) {
        if !(0..CHANNELS).any(|n| self.is_ready(n)) {
            self.slot = last_slot(self.grid, now).max(self.slot);
        }
    }

    /// A round of the channels that are ready begins after the last slot.
    fn begin(&mut self, view: &mut View<'_>) {
        let mut round = Round::default();
        for n in (1..=CHANNELS).map(|k| (self.last + k) % CHANNELS) {
            if self.is_ready(n) {
                round.ring[round.len] = n;
                round.len += 1;
            }
        }
        let first = self.source.asks(self.grid, self.slot + 1);
        round.short = first != (self.source.request.value() == Digital::HIGH);
        round.writes = self.channels.map(|channel| channel.held.is_some());
        self.round = round;
        for n in 0..CHANNELS {
            if self.channels[n].left > 0 {
                self.describe(view, n);
            }
        }
    }

    /// Describes the slots of channel `n` in the round, over the whole of its transfer: eager for channel 0, for one that
    /// isn't ready, and for one whose output shares a byte with its input.
    fn describe(&mut self, view: &mut View<'_>, n: usize) {
        let whole = self.whole[n];
        let from = words(whole.from, if n == 0 { 1 } else { whole.left });
        let to = words(whole.to, whole.left);
        let apart = from.end <= to.start || to.end <= from.start;
        let turn = self.round.place(n).filter(|_| n > 0 && apart);
        let every = NonZeroU64::new(self.round.len as u64);
        let pace = turn.zip(every).map(|(turn, every)| {
            let first = CycleAt::new(self.slot + 1 + turn);
            self.grid.divided(every, first)
        });
        let plan = TransferPlan {
            inputs: &[from],
            outputs: &[to],
            units: self.round.slots(n, self.channels[n].left),
            pace,
            copies: false,
        };
        self.lazies += u32::from(self.transfers.start(view, n, &plan));
    }

    /// The slot: the round's next that an eager channel gets, or at which a lazy one ends.
    fn plan(&self, view: &mut View<'_>) {
        let (round, passed) = (&self.round, self.passed());
        let len = round.len as u64;
        let next = (1..).zip(round.channels()).map(|(place, &n)| {
            if self.transfers.is_lazy(n) {
                let slots = round.slots(n, self.channels[n].left);
                place + len * u64::from(slots - 1)
            } else {
                // The first after those over that is `place` past a multiple of `len`.
                passed + 1 + (place + len - 1 - passed % len) % len
            }
        });
        let next = next.chain(round.short.then_some(1)).min();
        view.wake_at(next.map(|slot| edge(self.grid, self.slot + slot)));
    }

    /// A channel started, stopped, or ended, or its request changed: a new round from here.
    fn renew(&mut self, view: &mut View<'_>, now: Instant) {
        self.fold(view);
        self.pass(now);
        self.begin(view);
        self.plan(view);
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        let (round, first) = (self.round, self.slot + 1);
        let (grid, channels) = (self.grid, &mut self.channels);
        let (slots, pairs) = (&mut self.slots, &mut self.pairs);
        self.transfers.catch_up(bytes, through, |n, units, bytes| {
            let place = first + round.place(n).expect("a channel of the round");
            let writes = round.writes[n];
            slots.extend(units.clone().map(|k| {
                let slot = place + round.len as u64 * u64::from(k);
                (edge(grid, slot).as_ps(), n, k.is_multiple_of(2) == writes)
            }));
            *pairs += u32::from(units.len() > 3);
            transform(&mut channels[n], writes.into(), units, bytes)
        });
    }

    fn wake(&mut self, view: &mut View<'_>, now: Instant) -> Option<Step> {
        let over = |&n: &usize| {
            let slots = self.round.slots(n, self.channels[n].left.max(1));
            self.transfers.is_lazy(n) && self.transfers.moved(n) == slots
        };
        if let Some(n) = (0..CHANNELS).find(over) {
            self.ended |= 1 << n;
            self.renew(view, now);
            return None;
        }
        let (passed, len) = (self.passed(), self.round.len);
        let next = self.slot + passed + 1;
        if len > 0 && edge(self.grid, next) == now {
            let place = usize::try_from(passed).expect("few slots") % len;
            return Some(self.make(self.round.ring[place], now));
        }
        if self.round.short {
            self.renew(view, now);
        } else {
            self.plan(view);
        }
        None
    }

    /// The access of channel `n` at `now`, which it makes itself.
    fn make(&mut self, n: usize, now: Instant) -> Step {
        assert!(!self.transfers.is_lazy(n), "the framework has moved it");
        (self.doing, self.round.own) = (n, self.round.own + 1);
        let channel = &mut self.channels[n];
        let step = if let Some(value) = channel.held.take() {
            (channel.left, channel.to) = (channel.left - 1, channel.to + 4);
            Step::Write(word(channel.to - 4), value)
        } else {
            let from = channel.from;
            channel.from += if n == 0 { 0 } else { 4 };
            Step::Read(word(from))
        };
        let writes = matches!(step, Step::Write(..));
        self.slots.push((now.as_ps(), n, writes));
        step
    }

    fn answer(
        &mut self,
        view: &mut View<'_>,
        now: Instant,
        got: Result<u32, BusFault>,
    ) -> Option<Step> {
        let value = got.expect("a transfer in the chip");
        let (n, writes) = (self.doing, self.slots.last().is_some_and(|slot| slot.2));
        let channel = &mut self.channels[n];
        if writes {
            self.ended |= u32::from(channel.left == 0) << n;
        } else {
            channel.held = Some(value);
        }
        let stays = |n| self.is_ready(n) == self.round.place(n).is_some();
        if !self.round.short && (0..CHANNELS).all(stays) {
            self.plan(view);
        } else {
            self.renew(view, now);
        }
        None
    }

    fn write(&mut self, view: &mut View<'_>, access: &Access<'_>, value: u32) {
        let n = access.offset() as usize / 16;
        let runs = self.left(n) > 0;
        match access.offset() % 16 {
            0 if !runs => self.channels[n].from = value,
            4 if !runs => self.channels[n].to = value,
            8 => {
                self.fold(view);
                self.pass(at(access));
                let channel = &mut self.channels[n];
                (channel.left, channel.held) = (value, None);
                self.whole[n] = *channel;
                self.ended &= !(1 << n);
                self.begin(view);
                self.plan(view);
            }
            _ => {}
        }
    }
}

/// The slots `units` of a channel that is as its round began, but for `held`; the slot 0 is a write where `first` is 1. The
/// word held is written, the pairs of a read and a write go as one copy, and a last word is read.
fn transform(
    channel: &mut Channel,
    first: u32,
    units: Range<u32>,
    bytes: &mut Bytes<'_>,
) -> Result<(), BusFault> {
    // Numbered so that the even ones read and the odd ones write.
    let (mut k, end) = (units.start + first, units.end + first);
    let from = |k: u32| channel.from + 4 * (k / 2 - first);
    let to = |k: u32| channel.to + 4 * (k / 2);
    if k % 2 == 1 {
        let value = channel.held.take().expect("a word held before a write");
        bytes.store(to(k), Width::W32, value)?;
        k += 1;
    }
    let pairs = (end - k) / 2;
    if pairs > 0 {
        bytes.copy(from(k), to(k), 4 * pairs)?;
        k += 2 * pairs;
    }
    if k < end {
        channel.held = Some(bytes.load(from(k), Width::W32)?);
    }
    Ok(())
}

impl Rig for Board {
    fn new(grid: Clock) -> Self {
        Self {
            channels: [Channel::default(); CHANNELS],
            whole: [Channel::default(); CHANNELS],
            grid,
            last: 0,
            slot: 0,
            round: Round::default(),
            doing: 0,
            transfers: Transfers::default(),
            source: Source::new(),
            ended: 0,
            slots: vec![],
            lazies: 0,
            pairs: 0,
        }
    }

    fn source(&mut self) -> &mut Source {
        &mut self.source
    }

    fn source_ref(&self) -> &Source {
        &self.source
    }

    fn left(&self, n: usize) -> u32 {
        self.channels[n].left - self.round.written(n, self.transfers.moved(n))
    }

    fn on_request(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        self.renew(view, change.at);
    }

    fn shown(&self) -> (Vec<Slot>, [Channel; CHANNELS], u32) {
        (self.slots.clone(), self.channels, self.ended)
    }
}

impl Chip for Board {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: DMA,
            shape: Shape::of::<Regs<0x40>>(),
            read: |b, _, access| {
                Ok(match access.offset() % 16 {
                    8 => b.left(access.offset() as usize / 16),
                    12 => b.ended,
                    _ => 0,
                })
            },
            write: |b, view, access, value| {
                b.write(view, &access, value);
                Ok(())
            },
        },
        source(),
        plain::<Self, { 4 * WORDS }>(RAM),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Sends, 0, Request>()];
    const MODELS: &'static [Model<Self>] = &[arrivals()];
    const MASTERS: &'static [Master<Self>] = &[Master {
        target: DMA,
        wake: Self::wake,
        answer: Self::answer,
    }];
    const INTERCEPTORS: &'static [Interceptor<Self>] = &[Interceptor {
        target: DMA,
        catch_up: Self::catch_up,
    }];
}
