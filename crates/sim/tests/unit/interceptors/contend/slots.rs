//! The controller that grants slot by slot: each unit is made at its instant.

use sim::memory::{Access, BusFault, Chip, Connection, Master, Model, Shape, Step, Target, View};
use sim::signal::{Change, Digital};
use sim::time::{Clock, Instant};

use super::super::toy::{Regs, at, plain, word};
use super::{
    CHANNELS, Channel, DMA, RAM, Request, Rig, Sends, Slot, Source, WORDS, arrivals, edge,
    last_slot, source,
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Board {
    channels: [Channel; CHANNELS],
    grid: Clock,
    /// The channel of the last slot, and its number.
    last: usize,
    slot: u64,
    source: Source,
    ended: u32,
    slots: Vec<Slot>,
}

impl Board {
    /// The channel of the slot `slot`: the next in turn after the last that is ready.
    fn granted(&self, slot: u64) -> Option<usize> {
        let ready = |&n: &usize| {
            let channel = &self.channels[n];
            channel.left > 0
                && (channel.held.is_some() || n > 0 || self.source.asks(self.grid, slot))
        };
        (1..=CHANNELS)
            .map(|k| (self.last + k) % CHANNELS)
            .find(ready)
    }

    /// The next slot that a channel gets.
    fn plan(&self, view: &mut View<'_>) {
        let slot = self.slot + 1;
        view.wake_at(self.granted(slot).map(|_| edge(self.grid, slot)));
    }

    /// The slots up to `now` that no channel got are over.
    fn pass(&mut self, now: Instant) {
        if self.granted(self.slot + 1).is_none() {
            self.slot = last_slot(self.grid, now);
        }
    }

    fn wake(&mut self, view: &mut View<'_>, now: Instant) -> Option<Step> {
        let slot = last_slot(self.grid, now);
        let granted = self.granted(slot);
        let Some(n) = granted.filter(|_| edge(self.grid, slot) == now && self.slot < slot) else {
            self.pass(now);
            self.plan(view);
            return None;
        };
        (self.last, self.slot) = (n, slot);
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
        Some(step)
    }

    fn answer(&mut self, view: &mut View<'_>, got: Result<u32, BusFault>) -> Option<Step> {
        let value = got.expect("a transfer in the chip");
        let channel = &mut self.channels[self.last];
        if self.slots.last().is_some_and(|&(_, _, writes)| writes) {
            self.ended |= u32::from(channel.left == 0) << self.last;
        } else {
            channel.held = Some(value);
        }
        self.plan(view);
        None
    }

    fn write(&mut self, view: &mut View<'_>, access: &Access<'_>, value: u32) {
        let n = access.offset() as usize / 16;
        let channel = &mut self.channels[n];
        match access.offset() % 16 {
            0 if channel.left == 0 => channel.from = value,
            4 if channel.left == 0 => channel.to = value,
            8 => {
                self.pass(at(access));
                let channel = &mut self.channels[n];
                (channel.left, channel.held) = (value, None);
                self.ended &= !(1 << n);
                self.plan(view);
            }
            _ => {}
        }
    }
}

impl Rig for Board {
    fn new(grid: Clock) -> Self {
        Self {
            channels: [Channel::default(); CHANNELS],
            grid,
            last: 0,
            slot: 0,
            source: Source::new(),
            ended: 0,
            slots: vec![],
        }
    }

    fn source(&mut self) -> &mut Source {
        &mut self.source
    }

    fn source_ref(&self) -> &Source {
        &self.source
    }

    fn left(&self, n: usize) -> u32 {
        self.channels[n].left
    }

    fn on_request(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        self.pass(change.at);
        self.plan(view);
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
        answer: |b, view, _, got| b.answer(view, got),
    }];
}
