//! `BenchDma` (specs/architecture/bench-dma.md; `dma.c`): eight channels that move beats, by software or at a request,
//! and the 2D unit of [`dma_2d`](super::dma_2d), all one master of the bus.
//!
//! ```text
//!  wake at t ─► channels 0 to 7, those that are on ─► the 2D unit ─► plan ─► None
//!                  │ a descriptor to load: 5 reads      │ a pixel due    │ the slot: the earliest beat or pixel
//!                  │ a beat due: Read ─► Write          │ 1 to 3 steps
//!                  │ a block's end: Write (its status word), load
//! ```
//! [`Doing`] names the transfer that the bus answers next. A transfer of the wake-ups is made at its own instant, so the
//! registers are plain fields; a block or an operation between plain bytes is the framework's, and runs none ([`lazy`]).
//!
//! # Requests
//! A `BenchFifo`'s two request lines are levels, a `BenchCounter`'s a pulse per wrap. A request of the cycle r is judged
//! after r's last access, the core's included, and stays from r + 1 on; its first beat is at r + 4:
//! - A rise at r plans the beat at r + 4 of each idle channel on that line ([`BenchDma::on_level`]). At a start, a load,
//!   and a request's last beat, the channel reads the line as it stands ([`BenchDma::request`]).
//! - A fall at r takes back a first beat planned at r + 4, whoever's access made it fall: the last change of the cycle
//!   decides. A later fall finds the beat nearer than 4 cycles and leaves it.
//! - The slot stays where the rise set it, so a request taken back costs one wake-up that finds nothing due.
//! - A wrap is an event that nothing takes back; a channel that is busy, or waits at a descriptor, holds one and loses a
//!   further one ([`BenchDma::on_wrap`]).
//!
//! # Decisions
//! - A start without `LIST` begins its block in the callback of the write, and only a load waits for the wake-up at the
//!   same instant. Why: a load needs the bus and a block's check doesn't, so the start of a block costs no wake-up.

use sim::memory::{
    Access, BusFault, CallbackRange, MemoryView, Step, Transfer, Transfers, View, Width,
};
use sim::signal::{Change, Digital, Input, Level, Outputs};
use sim::time::Instant;

use super::dma_2d::Unit;
use super::{
    BENCH_PERIPHERALS, BenchCycle, DMA, DmaEvents, FILLED_SLOTS, LastCycle, PORTA, SLOT,
    WHOLE_SLOT, drive, register,
};
use crate::gpio::Port;
use crate::machine::MEMORIES;

mod lazy;

pub(super) use lazy::span;

/// The channels.
const CHANNELS: usize = 8;
/// The outputs, by line: whether a channel that is on has `BenchCounter` 0 as its request; the other two counters' follow
/// it.
pub(crate) const LISTENS: usize = 0;
/// The interrupt line of channel 0; the other channels' and the 2D unit's follow it.
pub(crate) const LINE0: usize = 3;
/// The lines of its outputs.
pub(crate) const LINES: usize = LINE0 + CHANNELS + 1;
/// The bytes of a channel's registers, and the 2D unit's first one.
const CHANNEL: u32 = 0x20;
const UNIT: u32 = 0x100;
/// The bytes of the bench window, its 32 slots.
const WINDOW: u32 = 32 * SLOT;

// A channel's registers.
const CTRL: u32 = 0x00;
const SRC: u32 = 0x04;
const DST: u32 = 0x08;
const COUNT: u32 = 0x0C;
const STATUS: u32 = 0x10;
const NEXT: u32 = 0x14;
const MARK: u32 = 0x18;

// `CTRL`'s bits; the enables are `STATUS`'s flags one bit higher.
const EN: u32 = 1;
const ENABLES: u32 = 0x1E;
const CIRC: u32 = 1 << 5;
const LIST: u32 = 1 << 6;
const SINC: u32 = 1 << 7;
const DINC: u32 = 1 << 8;
/// What `CTRL` keeps of a write, but for `EN`.
const CTRL_BITS: u32 = 0xF_F7FE;

// `STATUS`'s flags.
const DONE: u32 = 1;
const HALF: u32 = 1 << 1;
const ERR: u32 = 1 << 2;
const AT_MARK: u32 = 1 << 3;
const OVR: u32 = 1 << 4;

/// `OWN` of a descriptor's status word.
const OWN: u32 = 1 << 31;
/// The offset of the status word in a descriptor.
const STATUS_WORD: u32 = 16;

/// The cycles of a beat, and from a request to its first one.
const BEAT: u64 = 4;

/// What a channel does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    /// `EN` is 0.
    #[default]
    Off,
    /// It loads the descriptor at `NEXT` in the wake-up of this instant.
    Load,
    /// At the descriptor at `NEXT`, whose `OWN` was 0.
    Waiting,
    /// In a block, waiting for a request.
    Idle,
    /// The next beat is at `at`, with `left` more of its request behind it; whether it is its request's `first`.
    Beat {
        at: BenchCycle,
        left: u32,
        first: bool,
    },
    /// In a block that the framework moves, its first beat at `at`: the registers stand at the block's start, and
    /// [`Transfers::moved`] says how many beats came since. The wake-ups pass it by until their end
    /// ([`BenchDma::finish`]).
    Lazy { at: BenchCycle },
}

/// A block's start: the registers then, which a circle takes again, and the status word of its descriptor where it
/// comes from a list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Block {
    src: u32,
    dst: u32,
    count: u32,
    status: Option<Transfer>,
}

/// A channel's registers and state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Channel {
    /// `CTRL` without `EN`, which `phase` tells.
    ctrl: u32,
    src: u32,
    dst: u32,
    count: u32,
    status: u32,
    next: u32,
    mark: u32,
    phase: Phase,
    /// A wrap held for the next request.
    held: bool,
    block: Block,
    /// The blocks of the list that ended since the start, modulo 2^16.
    number: u16,
    /// The beats of a lazy block whose flags the wake-ups have set.
    shown: u32,
}

impl Channel {
    fn is_on(&self) -> bool {
        self.phase != Phase::Off
    }

    const fn width(&self) -> Width {
        match self.ctrl >> 9 & 3 {
            0 => Width::W8,
            1 => Width::W16,
            _ => Width::W32,
        }
    }

    /// `REQ`: 0 is software, 1 to 4 a line of [`BenchDma::levels`], 5 to 7 one of [`BenchDma::wraps`].
    const fn req(&self) -> usize {
        (self.ctrl >> 12 & 0xF) as usize
    }

    /// Whether the block in the registers can start, by what no beat shows: `COUNT` 0, `SIZE` 3, `REQ` over 7.
    const fn is_sound(&self) -> bool {
        self.count != 0 && self.ctrl >> 9 & 3 != 3 && self.req() <= 7
    }

    /// A request of the cycle `t`: `BURST` + 1 beats, or fewer where the block ends; by software the block is one.
    fn raise(&mut self, t: BenchCycle) {
        // #[gamma::skip(cond.always_false, reason = "by software the channel asks for its next beat at once, 4 cycles on as in a burst")]
        let burst = if self.req() == 0 {
            u32::MAX
        } else {
            self.ctrl >> 16 & 0xF
        };
        self.phase = Phase::Beat {
            at: t.after(BEAT),
            // #[gamma::skip(arith.sub_to_div, literal.int_decrement, reason = "one beat more left than the block has: at its last beat the block's end comes first")]
            left: burst.min(self.count - 1),
            first: true,
        };
    }

    /// The flags of the beat that leaves `left` of the block, but for `DONE`.
    #[inline]
    fn flag(&mut self, left: u32, events: &mut DmaEvents) {
        if left == self.block.count / 2 {
            self.status |= HALF;
            events.halves += 1;
        }
        if self.block.count - left == self.mark {
            self.status |= AT_MARK;
            events.marks += 1;
        }
    }

    /// The register at `register`, the framework having moved the beats that `moved` answers since the registers' values,
    /// both addresses advancing; an offset that names none reads 0.
    fn read(&self, register: u32, moved: impl Fn() -> u32) -> u32 {
        match register {
            CTRL => self.ctrl | u32::from(self.is_on()),
            SRC => self.src.wrapping_add(moved() * self.width().bytes()),
            DST => self.dst.wrapping_add(moved() * self.width().bytes()),
            COUNT => self.count - moved(),
            STATUS => self.status,
            NEXT => self.next,
            MARK => self.mark,
            _ => 0,
        }
    }

    /// `value` written to a register other than `CTRL`: while the channel is on, `STATUS` alone takes one.
    fn write(&mut self, register: u32, value: u32) {
        match register {
            STATUS => self.status &= !value,
            _ if self.is_on() => {}
            SRC => self.src = value,
            DST => self.dst = value,
            COUNT => self.count = value,
            NEXT => self.next = value,
            MARK => self.mark = value,
            _ => {}
        }
    }
}

/// The transfer that the bus answers next: the 2D unit's, or one of a channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Doing {
    #[default]
    Pixel,
    Channel(usize, Part),
}

/// A transfer of a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// A beat's read, and where its write goes.
    Read(Transfer),
    /// A beat's write.
    Write,
    /// The status word of a block that ended.
    Status,
    /// The status word of a descriptor to load, whose `OWN` decides.
    Own,
    /// The word of a descriptor at the offset.
    Word(u32),
}

/// `BenchDma`: its channels, its 2D unit, and its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BenchDma {
    channels: [Channel; CHANNELS],
    unit: Unit,
    doing: Doing,
    /// The channels that are on, a bit each, and those of each `REQ`: what [`BenchDma::turn`] derives of the channels,
    /// so that no operation looks at all eight.
    on: u8,
    waiting: [u8; 16],
    events: DmaEvents,
    cycle: LastCycle,
    /// The request lines of `REQ` 1 to 4: `BenchFifo` 0 and 1 hold an item, and have a free place.
    pub(crate) levels: [Input<Digital>; 4],
    /// Those of `REQ` 5 to 7: the wraps of `BenchCounter` 0 to 2.
    pub(crate) wraps: [Input<Digital>; 3],
    /// Its outputs: three from [`LISTENS`] on, and nine from [`LINE0`] on.
    pub(crate) outs: Outputs<Digital, LINES>,
    /// The transfers as the framework has them: a channel's each, and the 2D unit's.
    transfers: Transfers<{ CHANNELS + 1 }>,
    /// What a wake-up does at its end beside its slot, one word so that an eager beat tests it once: a bit for each
    /// transfer that began or ended since the framework was told, and [`LAZY`](lazy::LAZY) while one runs lazily.
    left: u16,
}

impl Default for BenchDma {
    fn default() -> Self {
        Self {
            channels: Default::default(),
            unit: Unit::default(),
            doing: Doing::default(),
            // #[gamma::skip(literal.int_increment, reason = "a channel whose phase is Off does nothing where it counts as on, and its first start sets the bit anew")]
            on: 0,
            waiting: [0; 16],
            events: DmaEvents::default(),
            cycle: LastCycle::default(),
            levels: [Input::new(Digital::LOW); 4],
            wraps: [Input::new(Digital::LOW); 3],
            outs: Outputs::new([Digital::LOW; LINES]),
            transfers: Transfers::default(),
            // #[gamma::skip(literal.int_increment, reason = "the framework is told once more that channel 0 is in no block")]
            left: 0,
        }
    }
}

/// The transfer of `width` at `addr` where a memory of the machine holds it, by the machine's own description: a master
/// can't ask the bus what it routes.
pub(super) fn memory(addr: u32, width: Width) -> Option<Transfer> {
    let holds = |&(base, size): &(u32, u32)| addr.wrapping_sub(base) < size;
    // A memory's ends are multiples of 4, so it holds all of an aligned transfer whose first byte it holds.
    Transfer::new(addr, width).filter(|_| MEMORIES.iter().any(holds))
}

/// The transfer of a beat of `width` at `addr`: in the bench window the word of a register, in a slot that holds a
/// peripheral other than `BenchDma`, for the port one of its six; elsewhere in a memory.
fn reach(addr: u32, width: Width) -> Option<Transfer> {
    let offset = addr.wrapping_sub(BENCH_PERIPHERALS);
    // #[gamma::skip(relational.ge_to_gt, reason = "the address at the window's end: in no slot with a peripheral, and in no memory of the machine either")]
    if offset >= WINDOW {
        return memory(addr, width);
    }
    let slot = offset / SLOT;
    let past_the_port = slot == PORTA / SLOT && offset - PORTA >= Port::<0>::SIZE;
    let filled = slot < FILLED_SLOTS && slot != DMA / SLOT && !past_the_port;
    Transfer::new(addr, Width::W32).filter(|_| filled)
}

/// The channels of a mask, the lowest first.
fn channels(mut mask: u8) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        let n = mask.trailing_zeros() as usize;
        mask &= mask.wrapping_sub(1);
        (n < CHANNELS).then_some(n)
    })
}

/// Sets the slot to `at` where it holds none or a later one.
fn arm(view: &mut View<'_>, at: BenchCycle) {
    if let Some(at) = at.slot()
        // #[gamma::skip(relational.gt_to_ge, reason = "the slot set to the instant that it holds")]
        && view.wake().is_none_or(|slot| slot > at)
    {
        view.wake_at(Some(at));
    }
}

// The wake-ups and the reactions.
impl BenchDma {
    /// The wake-up at `at`: its first transfer.
    pub(crate) fn wake(&mut self, view: &mut View<'_>, at: Instant) -> Option<Step> {
        let t = self.cycle.of(at);
        self.go_on(view, t)
    }

    /// The bus's answer to the last transfer, at the same instant: the next transfer.
    pub(crate) fn answer(
        &mut self,
        view: &mut View<'_>,
        at: Instant,
        answer: Result<u32, BusFault>,
    ) -> Option<Step> {
        let t = self.cycle.of(at);
        let step = if let Ok(value) = answer {
            self.answered(value, t)
        } else {
            self.refused();
            None
        };
        step.or_else(|| self.go_on(view, t))
    }

    /// The next transfer of the cycle `t`; where none is left, the slot is the earliest beat or pixel.
    fn go_on(&mut self, view: &mut View<'_>, t: BenchCycle) -> Option<Step> {
        let mut next = BenchCycle::NEVER;
        for i in channels(self.on) {
            let step = match self.channels[i].phase {
                Phase::Load => self.load(i),
                Phase::Beat { at, .. } if at == t => self.beat(i),
                Phase::Beat { at, .. } => {
                    next = next.min(at);
                    None
                }
                _ => None,
            };
            if step.is_some() {
                return step;
            }
        }
        if self.unit.at() == t {
            self.doing = Doing::Pixel;
            let step = self.unit.pixel();
            self.unit_acted();
            if step.is_some() {
                return step;
            }
        }
        next = next.min(self.unit.at());
        // #[gamma::skip(cond.always_true, reason = "a shortcut: with nothing to tell, the end of a wake-up finds the same slot, by a look at every channel")]
        if self.left != 0 {
            next = self.finish(view, t);
        }
        view.wake_at(next.slot());
        None
    }

    /// The value that the last transfer read, or 0 for its write: what follows of the same beat, block, descriptor, or
    /// pixel.
    fn answered(&mut self, value: u32, t: BenchCycle) -> Option<Step> {
        match self.doing {
            Doing::Pixel => {
                let step = self.unit.answer(value, t);
                if step.is_none() {
                    self.events.pixels += 1;
                    self.events.pixel_bytes += u64::from(self.unit.pixel_bytes());
                }
                self.unit_acted();
                step
            }
            Doing::Channel(i, Part::Read(to)) => Some(self.read_done(i, to, value)),
            Doing::Channel(i, Part::Write) => self.beat_done(i, t),
            Doing::Channel(i, Part::Status) => {
                self.block_done(i, t);
                None
            }
            Doing::Channel(i, Part::Own) if value & OWN == 0 => {
                self.channels[i].phase = Phase::Waiting;
                self.left |= 1 << i;
                None
            }
            Doing::Channel(i, Part::Own) => self.read_word(i, 0),
            Doing::Channel(i, Part::Word(offset)) => self.word_done(i, (offset, value), t),
        }
    }

    /// The last transfer was refused, by its target's state: an error, with none of the beat's other flags. What the
    /// beat's read did stays.
    fn refused(&mut self) {
        match self.doing {
            Doing::Pixel => {
                self.unit.fail();
                self.unit_acted();
            }
            Doing::Channel(i, _) => self.fail(i),
        }
    }

    /// The request line `k`, of `REQ` k + 1, changed: a rise is a request of its cycle to each idle channel on it, and a
    /// fall takes back a request of its own cycle.
    pub(crate) fn on_level(&mut self, k: usize, view: &mut View<'_>, change: Change<Digital>) {
        let waiting = self.waiting[k + 1];
        // #[gamma::skip(cond.always_false, reason = "a shortcut: the loop over no channel does nothing")]
        if waiting == 0 {
            return;
        }
        // The request lines carry levels alone, so each change of one is an edge.
        let (t, level) = (self.cycle.of(change.at), change.after.level_from(change.at));
        for i in channels(waiting) {
            let channel = &mut self.channels[i];
            match (channel.phase, level) {
                (Phase::Idle, Level::High) => {
                    channel.raise(t);
                    arm(view, t.after(BEAT));
                }
                (
                    Phase::Beat {
                        at, first: true, ..
                    },
                    Level::Low,
                ) if at == t.after(BEAT) => {
                    channel.phase = Phase::Idle;
                }
                _ => {}
            }
        }
    }

    /// The `BenchCounter` `n` wrapped: a request to an idle channel; one that is busy or waits at a descriptor holds it,
    /// or loses it where it holds one already.
    pub(crate) fn on_wrap(&mut self, n: usize, view: &mut View<'_>, change: Change<Digital>) {
        // Every change of a wrap line is a pulse at its instant.
        let t = self.cycle.of(change.at);
        for i in channels(self.waiting[n + 5]) {
            let channel = &mut self.channels[i];
            if channel.phase == Phase::Idle {
                channel.raise(t);
                arm(view, t.after(BEAT));
            } else if channel.held {
                channel.status |= OVR;
            } else {
                channel.held = true;
            }
        }
    }
}

// The channels.
impl BenchDma {
    /// Notes that channel `i` is on or off, by its phase: the masks, and the line to the counter it listens to.
    fn turn(&mut self, i: usize) {
        let (on, req) = (self.channels[i].is_on(), self.channels[i].req());
        // #[gamma::skip(collection.reverse_array, reason = "two masks, each changed by itself")]
        for mask in [&mut self.on, &mut self.waiting[req]] {
            *mask = *mask & !(1 << i) | u8::from(on) << i;
        }
        if let 5..=7 = req {
            drive(&mut self.outs, LISTENS + req - 5, self.waiting[req] != 0);
        }
    }

    /// Channel `i` ends: at its last block, a stop, or an error. A held wrap goes with it.
    #[inline]
    fn stop(&mut self, i: usize) {
        self.channels[i].phase = Phase::Off;
        self.channels[i].held = false;
        self.left |= 1 << i;
        self.turn(i);
    }

    #[inline]
    fn fail(&mut self, i: usize) {
        self.channels[i].status |= ERR;
        self.stop(i);
        self.show(i);
    }

    /// The line of channel `i`: a flag of `DONE`, `HALF`, `ERR`, and `MARK` with its enable.
    fn show(&mut self, i: usize) {
        let channel = &self.channels[i];
        drive(
            &mut self.outs,
            LINE0 + i,
            channel.status & (channel.ctrl & ENABLES) >> 1 != 0,
        );
    }

    /// The block in the registers of channel `i` begins at `t`, with its first request; `status` is the status word of
    /// its descriptor.
    fn begin(&mut self, i: usize, status: Option<Transfer>, t: BenchCycle) {
        let channel = &mut self.channels[i];
        if !channel.is_sound() {
            self.fail(i);
            return;
        }
        channel.block = Block {
            src: channel.src,
            dst: channel.dst,
            count: channel.count,
            status,
        };
        self.left |= 1 << i;
        self.request(i, t);
    }

    /// Channel `i` looks for its next request at `t`: at a start, a load, and a request's last beat. A line that is high
    /// is a request of `t`, which a fall in the same cycle still takes back.
    fn request(&mut self, i: usize, t: BenchCycle) {
        let channel = &mut self.channels[i];
        let asks = match channel.req() {
            0 => true,
            req @ 1..=4 => *self.levels[req - 1].signal() == Digital::HIGH,
            _ => core::mem::take(&mut channel.held),
        };
        if asks {
            channel.raise(t);
        } else {
            channel.phase = Phase::Idle;
        }
    }

    /// The beat of channel `i` that is due: its read; or an error where an address of it is none's, and then it doesn't
    /// read either.
    fn beat(&mut self, i: usize) -> Option<Step> {
        let channel = &self.channels[i];
        let [from, to] = [channel.src, channel.dst].map(|addr| reach(addr, channel.width()));
        let Some((from, to)) = from.zip(to) else {
            self.fail(i);
            return None;
        };
        self.doing = Doing::Channel(i, Part::Read(to));
        Some(Step::Read(from))
    }

    /// The beat of channel `i` read `value`, whose low bytes of its size it writes at `to`.
    fn read_done(&mut self, i: usize, to: Transfer, value: u32) -> Step {
        let channel = &mut self.channels[i];
        let bytes = channel.width().bytes();
        channel.count -= 1;
        if channel.ctrl & SINC != 0 {
            channel.src = channel.src.wrapping_add(bytes);
        }
        self.doing = Doing::Channel(i, Part::Write);
        Step::Write(to, value & u32::MAX >> (32 - 8 * bytes))
    }

    /// The beat of channel `i` moved at `t`: its flags, then its request's next beat, the next request, or the block's
    /// end, which a list's block writes into its descriptor first.
    fn beat_done(&mut self, i: usize, t: BenchCycle) -> Option<Step> {
        let channel = &mut self.channels[i];
        let bytes = channel.width().bytes();
        if channel.ctrl & DINC != 0 {
            channel.dst = channel.dst.wrapping_add(bytes);
        }
        self.events.beats[i] += 1;
        self.events.beat_bytes += u64::from(bytes);
        channel.flag(channel.count, &mut self.events);
        if channel.count > 0 {
            if let Phase::Beat {
                left: left @ 1.., ..
            } = channel.phase
            {
                channel.phase = Phase::Beat {
                    at: t.after(BEAT),
                    left: left - 1,
                    first: false,
                };
            } else {
                self.request(i, t);
            }
            self.show(i);
            return None;
        }
        if let Some(status) = channel.block.status {
            self.doing = Doing::Channel(i, Part::Status);
            let number = u32::from(channel.number) << 8;
            return Some(Step::Write(status, number | DONE));
        }
        self.block_done(i, t);
        None
    }

    /// The block of channel `i` ended, its status word written: a list loads the next descriptor, a circle begins again.
    fn block_done(&mut self, i: usize, t: BenchCycle) {
        self.events.blocks += 1;
        let channel = &mut self.channels[i];
        channel.status |= DONE;
        let Block {
            src,
            dst,
            count,
            status,
        } = channel.block;
        if status.is_some() {
            channel.number = channel.number.wrapping_add(1);
            if channel.next == 0 {
                self.stop(i);
            } else {
                channel.phase = Phase::Load;
            }
        } else if channel.ctrl & CIRC != 0 {
            (channel.src, channel.dst, channel.count) = (src, dst, count);
            // #[gamma::skip(cond.always_true, reason = "only costs: a lap at requests is told again with the ranges that stand, and is eager again")]
            if channel.req() == 0 {
                // Each lap by software is a transfer of its own; the ranges of one at requests stay.
                self.left |= 1 << i;
            }
            self.request(i, t);
        } else {
            self.stop(i);
        }
        self.show(i);
    }

    /// The load of the descriptor at `NEXT` of channel `i`: first its status word; or an error where its first or its
    /// last word lies in no memory, as at 0.
    fn load(&mut self, i: usize) -> Option<Step> {
        let next = self.channels[i].next;
        let status = memory(next, Width::W32).and_then(|_| status_word(next));
        if status.is_none() {
            self.fail(i);
        }
        self.doing = Doing::Channel(i, Part::Own);
        status.map(Step::Read)
    }

    /// The read of the word at `offset` of the descriptor at `NEXT` of channel `i`.
    fn read_word(&mut self, i: usize, offset: u32) -> Option<Step> {
        self.doing = Doing::Channel(i, Part::Word(offset));
        let word = Transfer::new(self.channels[i].next + offset, Width::W32);
        word.map(Step::Read)
    }

    /// The word at `offset` of the descriptor of channel `i` is `value`; after `NEXT`, the last, the block begins at `t`.
    fn word_done(&mut self, i: usize, (offset, value): (u32, u32), t: BenchCycle) -> Option<Step> {
        let channel = &mut self.channels[i];
        match offset {
            0 => channel.src = value,
            4 => channel.dst = value,
            8 => channel.count = value,
            _ => {
                let status = status_word(channel.next);
                channel.next = value;
                self.begin(i, status, t);
                return None;
            }
        }
        self.read_word(i, offset + 4)
    }

    /// `value` written to `CTRL` of channel `i` at `t`: a start while it is off; while it is on the enables, a stop, or
    /// another look at the descriptor that the channel waits at.
    fn write_ctrl(&mut self, i: usize, value: u32, (view, t): (&mut View<'_>, BenchCycle)) {
        let channel = &mut self.channels[i];
        let (phase, en) = (channel.phase, value & EN != 0);
        let kept = if phase == Phase::Off {
            CTRL_BITS
        } else {
            ENABLES
        };
        channel.ctrl = channel.ctrl & !kept | value & kept;
        match phase {
            Phase::Off if en => {
                channel.number = 0;
                channel.phase = Phase::Load;
                let list = channel.ctrl & LIST != 0;
                self.turn(i);
                if !list {
                    self.begin(i, None, t);
                }
            }
            Phase::Off => {}
            Phase::Waiting if en => channel.phase = Phase::Load,
            _ if en => {}
            _ => {
                self.take_over(view, i);
                self.stop(i);
            }
        }
        if self.channels[i].phase == Phase::Load {
            view.wake_at(t.slot());
        } else if
        // #[gamma::skip(cond.always_true, bitwise.and_to_or, reason = "only costs: with nothing to tell, the slot stays the earliest of what the channels wait for")]
        self.left & 1 << i != 0 {
            let next = self.tell(view, t);
            view.wake_at(next.slot());
        }
    }

    /// After a step of the 2D unit's operation in a wake-up: its line, and where the operation ended, the framework is to
    /// be told.
    fn unit_acted(&mut self) {
        self.left |= u16::from(!self.unit.is_on()) << CHANNELS;
        self.show_unit();
    }

    /// The line of the 2D unit.
    fn show_unit(&mut self) {
        drive(&mut self.outs, LINE0 + CHANNELS, self.unit.line());
    }
}

/// The status word of the descriptor at `next`, in a memory.
fn status_word(next: u32) -> Option<Transfer> {
    memory(next.wrapping_add(STATUS_WORD), Width::W32)
}

/// `BenchDma` as the bus sees it: one callback range over its slot, both ways, and no bytes.
impl MemoryView for BenchDma {
    const SIZE: u32 = SLOT;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WHOLE_SLOT;

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let reg = register(&access)?;
        let i = (reg / CHANNEL) as usize;
        Ok(self.channels.get(i).map_or_else(
            || self.unit.read(reg - UNIT),
            |channel| channel.read(reg % CHANNEL, || self.transfers.moved(i)),
        ))
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let reg = register(&access)?;
        let t = self.cycle.of(access.instant().into());
        let i = (reg / CHANNEL) as usize;
        if i >= CHANNELS {
            let ran = self.unit.is_on();
            self.unit.write(reg - UNIT, value, t);
            if self.unit.is_on() != ran {
                self.left |= 1 << CHANNELS;
                let next = self.tell(view, t);
                view.wake_at(next.slot());
            }
            self.show_unit();
            return Ok(());
        }
        if reg % CHANNEL == CTRL {
            self.write_ctrl(i, value, (view, t));
        } else {
            self.channels[i].write(reg % CHANNEL, value);
        }
        self.show(i);
        Ok(())
    }
}
