//! The two `BenchFifo`s (specs/architecture/bench-peripherals.md, "`BenchFifo`"; `fifo.c`), the two ends of one wire:
//! one model behind two targets, since an item crosses the wire with its data, which no signal carries.
//!
//! Arrivals and idle events are taken in at the next operation of either end ([`Fifos::settle`]). An end wakes only
//! where time alone changes one of its lines ([`Fifos::update`]): the next arrival while it holds nothing, the next
//! place that frees while all 8 are taken, and `BenchFifo` 1's idle event. While `DMAEN` is 0 its request lines stay
//! low.

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};
use sim::signal::{Digital, Input, Outputs};
use sim::time::Instant;

use super::{BenchCycle, Kept, LastCycle, SLOT, WHOLE_SLOT, drive, register};

const CTRL: u32 = 0x00;
const PERIOD: u32 = 0x04;
const RX: u32 = 0x08;
const STATUS: u32 = 0x0C;
const TX: u32 = 0x10;

/// An end's outputs, by line: its request lines, "holds an item" and "has a free place".
pub(crate) const ITEM: usize = 0;
pub(crate) const PLACE: usize = 1;
/// A pulse per item on its way that the other end's slot may wait for.
pub(crate) const SENDS: usize = 2;
/// The idle event with its enable: `BenchFifo` 1's is the interrupt line 9; `BenchFifo` 0's stays low.
pub(crate) const IDLE_LINE: usize = 3;

// `CTRL`'s bits.
const SRC: u32 = 1;
const IE: u32 = 1 << 1;
const DMAEN: u32 = 1 << 2;
const WIRE: u32 = 1 << 3;
const READY: u32 = 1 << 4;
const CTRL_BITS: u32 = 0x1F;

/// `STATUS` while `READY`: `NE`, and the level 1 in bits 11:8.
const NOT_EMPTY: u32 = 0x101;
// `STATUS`'s flags, W1C.
const OVR: u32 = 1 << 1;
const IDLE: u32 = 1 << 2;
const TXOVR: u32 = 1 << 3;

/// The places of a [`Queue`].
const PLACES: u8 = 8;

/// At most [`PLACES`] items, the oldest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Queue<T> {
    places: [T; PLACES as usize],
    first: u8,
    len: u8,
}

impl<T: Copy> Queue<T> {
    const fn is_full(&self) -> bool {
        self.len == PLACES
    }

    /// The item `k` after the oldest.
    fn at(&self, k: u8) -> T {
        self.places[usize::from((self.first + k) % PLACES)]
    }

    fn oldest(&self) -> Option<T> {
        (self.len > 0).then(|| self.at(0))
    }

    fn newest(&self) -> Option<T> {
        (self.len > 0).then(|| self.at(self.len - 1))
    }

    /// Puts `item` behind the others; whether a place was free for it.
    fn push(&mut self, item: T) -> bool {
        if self.is_full() {
            return false;
        }
        self.places[usize::from((self.first + self.len) % PLACES)] = item;
        self.len += 1;
        true
    }

    fn pop(&mut self) -> Option<T> {
        let item = self.oldest()?;
        self.first = (self.first + 1) % PLACES;
        self.len -= 1;
        Some(item)
    }
}

/// An item under way: the cycle at which it arrives, and its data.
type Arrival = (BenchCycle, u32);

/// One `BenchFifo`, an end of the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct End {
    ctrl: u32,
    period: u32,
    /// The next item of `READY`'s counting sequence.
    next: u32,
    /// The items to read.
    held: Queue<u32>,
    /// The items sent that haven't arrived at the other end.
    sent: Queue<Arrival>,
    /// The source's next item; [`BenchCycle::NEVER`] while it doesn't run.
    source: Arrival,
    /// `STATUS`'s flags.
    flags: u32,
    /// The idle event; [`BenchCycle::NEVER`] while no idle time runs.
    idle_at: BenchCycle,
    /// The idle events since reset.
    idles: u64,
    /// Its outputs: [`ITEM`], [`PLACE`], [`SENDS`], and [`IDLE_LINE`].
    pub(crate) outs: Outputs<Digital, 4>,
    /// The other end's [`SENDS`].
    pub(crate) sent_to: Input<Digital>,
}

impl Default for End {
    fn default() -> Self {
        Self {
            ctrl: 0,
            period: 0,
            next: 0,
            held: Queue::default(),
            sent: Queue::default(),
            // #[gamma::skip(literal.int_increment, reason = "the item of a source that doesn't run; its start sets it to 0")]
            source: (BenchCycle::NEVER, 0),
            flags: 0,
            idle_at: BenchCycle::NEVER,
            idles: 0,
            outs: Outputs::new([Digital::LOW; 4]),
            sent_to: Input::new(Digital::LOW),
        }
    }
}

impl End {
    const fn is_ready(&self) -> bool {
        self.ctrl & READY != 0
    }

    /// Whether the source runs.
    const fn is_sourced(&self) -> bool {
        self.ctrl & (SRC | WIRE | READY) == SRC
    }

    /// Whether items come over the wire.
    const fn is_wired(&self) -> bool {
        self.ctrl & (WIRE | READY) == WIRE
    }

    /// Whether it makes requests.
    const fn is_requesting(&self) -> bool {
        self.ctrl & (DMAEN | READY) == DMAEN
    }

    /// The cycles per item, `PERIOD`, whose 0 acts as 1.
    fn step(&self) -> u64 {
        self.period.max(1).into()
    }

    /// The register at `register` read while `READY`, a mode without time: `RX` returns the next item and advances the
    /// sequence, and `STATUS` reads `NE` with the level 1; `TX` and an offset that names none read 0.
    const fn read_ready(&mut self, register: u32) -> u32 {
        match register {
            CTRL => self.ctrl,
            PERIOD => self.period,
            RX => {
                let item = self.next;
                self.next = item.wrapping_add(1);
                item
            }
            STATUS => NOT_EMPTY,
            _ => 0,
        }
    }

    fn status(&self) -> u32 {
        let (held, sent) = (u32::from(self.held.len), u32::from(self.sent.len));
        u32::from(held > 0) | self.flags | held << 8 | sent << 12
    }

    fn idle_event(&mut self) {
        self.flags |= IDLE;
        self.idle_at = BenchCycle::NEVER;
        self.idles += 1;
    }

    /// The item of `arrival`, dropped where 8 are held; the idle time starts anew from it, one that ended before it
    /// having set `IDLE`.
    fn arrive(&mut self, (at, item): Arrival) {
        if self.idle_at < at {
            self.idle_event();
        }
        if !self.held.push(item) {
            self.flags |= OVR;
        }
        self.idle_at = at.after(2 * self.step());
    }

    /// The items of the source up to `t`. While 8 are held each only sets `OVR` and starts the idle time anew, so of
    /// those the last alone is taken in: a source that nobody reads costs no time per item.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the source counts its items modulo 2^32"
    )]
    fn take_source(&mut self, t: BenchCycle) {
        while self.source.0 <= t {
            let (at, item) = self.source;
            self.arrive((at, item));
            let due = (t.get() - at.get()) / self.step();
            let on = if
            // #[gamma::skip(literal.int_increment, reason = "one item more at once or by itself")]
            due > 0 && self.held.is_full() {
                self.idle_at = BenchCycle::NEVER;
                due
            } else {
                1
            };
            self.source = (at.after(on * self.step()), item.wrapping_add(on as u32));
        }
    }

    /// `value` written to `CTRL` at `t`: a source that starts counts from 0, and `READY` puts the timed side at reset.
    fn write_ctrl(&mut self, value: u32, t: BenchCycle) {
        let ran = self.is_sourced();
        self.ctrl = value & CTRL_BITS;
        if !self.is_sourced() {
            self.source.0 = BenchCycle::NEVER;
        } else if !ran {
            self.source = (t.after(self.step()), 0);
        }
        if self.is_ready() {
            (self.held, self.sent) = (Queue::default(), Queue::default());
            (self.flags, self.idle_at) = (0, BenchCycle::NEVER);
        }
    }

    /// `item` sent at `t`: it arrives a `PERIOD` after `t`, or after the item before it; with all 8 places taken it
    /// sets `TXOVR` alone.
    fn send(&mut self, item: u32, t: BenchCycle) {
        let after = self.sent.newest().map_or(t, |(at, _)| at.max(t));
        if !self.sent.push((after.after(self.step()), item)) {
            self.flags |= TXOVR;
        }
    }
}

/// Both ends of the wire.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fifos {
    /// `BenchFifo` 0 and 1.
    pub(crate) ends: [End; 2],
    /// No arrival and no idle event comes before it.
    soon: Kept<BenchCycle>,
    cycle: LastCycle,
}

impl Fifos {
    /// The idle events of both ends up to `at`, those among them that no operation has taken in yet.
    pub(crate) fn idles(&self, at: Instant) -> u64 {
        let mut settled = self.clone();
        settled.settle(BenchCycle::of(at));
        settled.ends.iter().map(|end| end.idles).sum()
    }

    /// Takes in the arrivals and the idle events up to `t`. An arrival comes before an idle event of its cycle, and
    /// moves it.
    fn settle(&mut self, t: BenchCycle) {
        // #[gamma::skip(cond.always_false, reason = "a shortcut: with nothing due there is nothing to take in")]
        if t < self.soon.0 {
            return;
        }
        for i in 0..2 {
            self.take_wire(i, t);
            let end = &mut self.ends[i];
            end.take_source(t);
            if end.idle_at <= t {
                end.idle_event();
            }
        }
        // #[gamma::skip(stmt.delete_call, reason = "only costs: the kept cycle is then too early, and the next operation looks for what is due")]
        self.look();
    }

    /// The items on the wire that reach the end `i` up to `t`: each leaves its place at the other end, and is lost where
    /// this one takes none.
    fn take_wire(&mut self, i: usize, t: BenchCycle) {
        while self.wire(i) <= t {
            let item = self.ends[1 - i].sent.pop();
            if let Some(arrival) = item.filter(|_| self.ends[i].is_wired()) {
                self.ends[i].arrive(arrival);
            }
        }
    }

    /// Keeps the cycle of the next arrival or idle event.
    // #[gamma::skip(fn_value.unit, reason = "only costs: the kept cycle is then too early, and each operation looks for what is due")]
    fn look(&mut self) {
        let next = |i: usize| {
            self.wire(i)
                .min(self.ends[i].source.0)
                .min(self.ends[i].idle_at)
        };
        // #[gamma::skip(stmt.delete_assign, reason = "only costs: the kept cycle is then too early, and each operation looks for what is due")]
        self.soon.0 = next(0).min(next(1));
    }

    /// The cycle at which the next item on the wire reaches the end `i`, whether or not it takes it.
    fn wire(&self, i: usize) -> BenchCycle {
        let item = self.ends[1 - i].sent.oldest();
        item.map_or(BenchCycle::NEVER, |(at, _)| at)
    }

    /// The register at `register` of the end `i` read at `at` while its `READY` is 0; `TX` and an offset that names none
    /// read 0. Out of the line of a read while `READY`, `membench`'s.
    #[cold]
    #[inline(never)]
    fn read_timed(&mut self, i: usize, register: u32, view: &mut View<'_>, at: Instant) -> u32 {
        let t = self.cycle.of(at);
        self.settle(t);
        let end = &mut self.ends[i];
        match register {
            CTRL => end.ctrl,
            PERIOD => end.period,
            RX => {
                let item = end.held.pop().unwrap_or(0);
                // #[gamma::skip(cond.always_true, reason = "a shortcut: a read of RX changes only the request lines, which are low without requests")]
                if end.is_requesting() {
                    self.update(i, view);
                }
                item
            }
            STATUS => end.status(),
            _ => 0,
        }
    }

    /// `value` written to `register` of the end `i` at `at`; `STATUS` clears the written flags, and an offset that names
    /// no register ignores it.
    fn write(&mut self, i: usize, (register, value): (u32, u32), view: &mut View<'_>, at: Instant) {
        let t = self.cycle.of(at);
        self.settle(t);
        let end = &mut self.ends[i];
        match register {
            CTRL => end.write_ctrl(value, t),
            PERIOD => end.period = value,
            STATUS => end.flags &= !value,
            TX => {
                end.send(value, t);
                // #[gamma::skip(logical.and_to_or, logical.and_remove_right, logical.and_remove_left, cond.always_true, reason = "only costs: an end that waits for no arrival finds its lines and its slot as they are")]
                if end.sent.len == 1 && self.awaits_arrivals(1 - i) {
                    self.ends[i].outs.set(SENDS, t.trigger());
                }
            }
            _ => {}
        }
        self.look();
        self.update(i, view);
    }

    /// Whether an item on the wire changes a line of the end `i`, at its arrival or by the idle time after it.
    const fn awaits_arrivals(&self, i: usize) -> bool {
        let end = &self.ends[i];
        let requests = end.is_requesting() && end.held.len == 0;
        end.is_wired() && (requests || i == 1 && end.ctrl & IE != 0)
    }

    /// The wake-up of the end `i` at `at`, and its reaction to an item that the other end sent.
    pub(crate) fn wake(&mut self, i: usize, view: &mut View<'_>, at: Instant) {
        let t = self.cycle.of(at);
        self.settle(t);
        self.update(i, view);
    }

    /// The end of each operation of the end `i`, once settled: its lines as they stand, and its slot, the next cycle at
    /// which one of them changes by time alone.
    fn update(&mut self, i: usize, view: &mut View<'_>) {
        let wire = self.wire(i);
        let end = &mut self.ends[i];
        let arrival = if end.is_wired() { wire } else { end.source.0 };
        let requests = end.is_requesting();
        drive(&mut end.outs, ITEM, requests && end.held.len > 0);
        drive(&mut end.outs, PLACE, requests && !end.sent.is_full());
        let mut next = BenchCycle::NEVER;
        if requests && end.held.len == 0 {
            next = arrival;
        }
        if requests && end.sent.is_full() {
            next = next.min(end.sent.at(0).0);
        }
        let enabled = i == 1 && end.ctrl & IE != 0;
        drive(&mut end.outs, IDLE_LINE, enabled && end.flags & IDLE != 0);
        if enabled {
            // Early at worst: a later item moves the event later, and the wake-up then finds the next one.
            let idle = arrival.after(2 * end.step()).min(end.idle_at);
            next = next.min(idle);
        }
        let next = next.slot();
        if view.wake() != next {
            view.wake_at(next);
        }
    }
}

/// `BenchFifo` `I` as the bus sees it: one callback range over its slot, both ways, and no bytes.
pub(crate) struct FifoEnd<'a, const I: usize>(pub(crate) &'a mut Fifos);

impl<const I: usize> MemoryView for FifoEnd<'_, I> {
    const SIZE: u32 = SLOT;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WHOLE_SLOT;

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let reg = register(&access)?;
        let end = &mut self.0.ends[I];
        if end.is_ready() {
            return Ok(end.read_ready(reg));
        }
        Ok(self.0.read_timed(I, reg, view, access.instant().into()))
    }

    /// While `READY`, only `CTRL` and `PERIOD` take a write, `PERIOD` with no effect on a line.
    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let reg = register(&access)?;
        let end = &mut self.0.ends[I];
        if end.is_ready() && reg != CTRL {
            if reg == PERIOD {
                end.period = value;
            }
            return Ok(());
        }
        self.0.write(I, (reg, value), view, access.instant().into());
        Ok(())
    }
}
