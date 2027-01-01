//! A UART, `UART0` or `UART1` (specs/architecture/bench-peripherals.md, "The UARTs"; `uart.c`): a transmitter, and the
//! decoder of its receive line, [`Receiver`].
//!
//! ```text
//!  a frame   ‾‾\_____/ b0 X b1 X b2 X .. X b7 X  p  /‾‾‾‾‾   8 bits, the lowest first; p with even parity alone
//!               start ^    ^    ^         ^    ^     ^ stop  a sample in the middle of each bit
//! ```
//!
//! What happens at one instant has one order: what is due there on the line as it was before, which is a sample, the
//! byte that the stop bit's ends, and the idle line; then the line's own edge, with the format from before; then the
//! accesses in their order, each with the edge that it makes.

#[cfg(test)]
mod tests;

use core::iter::successors;
use core::num::NonZeroU32;

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};
use sim::signal::{Digital, Input, Level, Outputs, Word};
use sim::time::{CycleAt, Instant};

use super::{BENCH, BenchCycle, SLOT, WHOLE_SLOT, register};

const CR: u32 = 0x00;
const BRR: u32 = 0x04;
const TDR: u32 = 0x08;
const RDR: u32 = 0x0C;
const SR: u32 = 0x10;
const RXCNT: u32 = 0x14;
const TXCNT: u32 = 0x18;

/// `CR`'s bit 0, `EN`, and bit 1, even parity; the bits a write keeps.
const EN: u32 = 1;
const PCE: u32 = 1 << 1;
const CR_BITS: u32 = EN | PCE;

/// `SR`'s flags: the transmit FIFO has room, nothing is left to send, the line went idle, a byte was lost.
const TXE: u32 = 1;
const TC: u32 = 1 << 1;
const IDLE: u32 = 1 << 2;
const OVR: u32 = 1 << 8;

/// `RDR`'s errors, past the byte: the stop bit was 0, the parity was wrong.
const FE: u32 = 1 << 8;
const PE: u32 = 1 << 9;

/// The entries of each FIFO.
const ENTRIES: usize = 16;
/// The bench cycles of the shortest bit.
const SHORTEST: u32 = 16;

/// The form of a frame: the bench cycles of a bit, and whether a bit of even parity follows the byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Format {
    pub(crate) bit: u32,
    pub(crate) parity: bool,
}

impl Format {
    /// The bits of a frame, the start bit and the stop bit among them.
    const fn bits(self) -> u8 {
        if self.parity { 11 } else { 10 }
    }

    /// The bench cycles of a frame.
    fn length(self) -> u64 {
        u64::from(self.bit) * u64::from(self.bits())
    }
}

/// A byte received, and its errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Symbol {
    pub(crate) byte: u8,
    /// The stop bit was 0.
    pub(crate) framing_error: bool,
    /// The byte and its parity bit have an odd count of ones.
    pub(crate) parity_error: bool,
}

/// A frame from its fall on, which may lie ahead on the line; it keeps the format that it starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    start: BenchCycle,
    format: Format,
    /// 0 before its start, then one more than the samples taken.
    step: u8,
    /// The samples, the start bit's the lowest.
    samples: u32,
}

impl Frame {
    const fn new(start: BenchCycle, format: Format) -> Self {
        Self {
            start,
            format,
            step: 0,
            samples: 0,
        }
    }

    /// The instant of step `step`: 0 the fall, `k` the sample of bit `k - 1`, in its middle, rounded down.
    fn at(&self, step: u8) -> BenchCycle {
        let halves = (2 * u64::from(step)).saturating_sub(1);
        self.start.after(u64::from(self.format.bit) * halves / 2)
    }

    /// The byte of the samples, all of them taken.
    fn symbol(&self) -> Symbol {
        let (bits, parity) = (self.format.bits(), self.format.parity);
        let even = (self.samples >> 1 & 0x1FF).count_ones().is_multiple_of(2);
        Symbol {
            byte: (self.samples >> 1).to_le_bytes()[0],
            framing_error: self.samples >> (bits - 1) == 0,
            parity_error: parity && !even,
        }
    }
}

/// The idle line that follows a byte: due once the line stays high for the length of the last frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Quiet {
    /// Since when the line is high, the stop bit's sample or a later rise; `None` while it is low.
    high: Option<BenchCycle>,
    /// The cycle up to which the line's own edges are in `high`.
    seen: BenchCycle,
    /// The bench cycles of the last frame.
    length: u64,
}

/// The decoder: the bytes of a line, by a sample in the middle of each bit, and the idle line after them.
///
/// Its owner tells it of every change of the line and of the format. It looks along the line as far as the line is
/// known, so it takes a byte in one call, at the instant that [`Receiver::completes`] tells ahead; its owner stops
/// there, so a call completes one byte at most.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Receiver {
    line: Digital,
    /// The format of the next frame; `None` while off.
    format: Option<Format>,
    /// The frame under way, or the next one ahead on the line.
    frame: Option<Frame>,
    quiet: Option<Quiet>,
    /// The line went idle since the last look.
    idle: bool,
}

impl Receiver {
    /// The decoder of a line that is low, off.
    pub(crate) const fn new() -> Self {
        Self {
            line: Digital::LOW,
            format: None,
            frame: None,
            quiet: None,
            idle: false,
        }
    }

    /// Takes `format` for the frames after `t`, up to which its owner has advanced it: a frame under way keeps its own.
    /// `None` turns it off, which drops the frame under way and an idle line not yet reached.
    pub(crate) fn configure(&mut self, format: Option<Format>, t: Instant) {
        let now = BenchCycle::of(t);
        self.settle(now);
        self.format = format;
        if format.is_none() {
            self.frame = None;
            self.quiet = None;
        }
        if self.hunts() {
            self.frame = self.ahead(now);
        }
    }

    /// Takes the samples up to `t`, and the line's own falls; the byte that one of them completes.
    pub(crate) fn advance(&mut self, t: Instant) -> Option<Symbol> {
        let now = BenchCycle::of(t);
        let mut symbol = None;
        while let Some(frame) = self.frame.filter(|frame| frame.at(frame.step) <= now) {
            symbol = symbol.or(self.step(frame));
        }
        symbol
    }

    /// The same up to a change of the line to `line` at `t`, then the edge that the change itself makes.
    pub(crate) fn on_line(&mut self, line: Digital, t: Instant) -> Option<Symbol> {
        let symbol = self.advance(t);
        let now = BenchCycle::of(t);
        self.settle(now);
        let (before, after) = (self.line.level_from(t), line.level_from(t));
        self.line = line;
        if before != after
            && let Some(quiet) = &mut self.quiet
        {
            quiet.high = (after == Level::High).then_some(now);
        }
        if self.hunts() {
            self.frame = self.ahead(now);
            if before == Level::High
                && after == Level::Low
                && let Some(format) = self.format
            {
                self.step(Frame::new(now, format));
            }
        }
        symbol
    }

    /// The instant to advance to next: the stop bit's sample of the next frame, as far as the line is known, or the
    /// start bit's sample where that finds the line high again.
    pub(crate) fn completes(&self) -> Option<Instant> {
        let frame = self.frame?;
        let first = frame.at(1).instant();
        if frame.step <= 1 && self.line.level_before(first) == Level::High {
            return Some(first);
        }
        Some(frame.at(frame.format.bits()).instant())
    }

    /// Whether the line went idle up to `t`, to which its owner has advanced it, since the last look.
    pub(crate) fn take_idle(&mut self, t: Instant) -> bool {
        self.settle(BenchCycle::of(t));
        core::mem::take(&mut self.idle)
    }

    /// No frame is under way; one may lie ahead.
    fn hunts(&self) -> bool {
        self.frame.is_none_or(|frame| frame.step == 0)
    }

    /// The frame of the line's own next fall after `from`, where the decoder is on.
    fn ahead(&self, from: BenchCycle) -> Option<Frame> {
        let format = self.format?;
        let mut edges = successors(self.line.next_edge(from.instant()), |edge| {
            self.line.next_edge(edge.0)
        });
        let fall = edges.find(|edge| edge.1 == Level::Low)?;
        Some(Frame::new(BenchCycle::of(fall.0), format))
    }

    /// Takes the next step of `frame`, which is the fall or a sample; the byte that it completes.
    fn step(&mut self, mut frame: Frame) -> Option<Symbol> {
        let at = frame.at(frame.step);
        if frame.step == 0 {
            self.settle(at);
            if let Some(quiet) = &mut self.quiet {
                quiet.length = frame.format.length();
            }
            frame.step = 1;
            self.frame = Some(frame);
            return None;
        }
        let high = self.line.level_before(at.instant()) == Level::High;
        frame.samples |= u32::from(high) << (frame.step - 1);
        if frame.step == 1 && high {
            self.free(at);
            return None;
        }
        if frame.step < frame.format.bits() {
            frame.step += 1;
            self.frame = Some(frame);
            return None;
        }
        self.quiet = Some(Quiet {
            high: (self.line.level_from(at.instant()) == Level::High).then_some(at),
            seen: at,
            length: frame.format.length(),
        });
        self.free(at);
        Some(frame.symbol())
    }

    /// The frame is over at its sample `at`: a fall of the line there starts the next one.
    fn free(&mut self, at: BenchCycle) {
        let t = at.instant();
        let falls =
            self.line.level_before(t) == Level::High && self.line.level_from(t) == Level::Low;
        self.frame = match self.format {
            Some(format) if falls => Some(Frame::new(at, format)),
            _ => self.ahead(at),
        };
    }

    /// Follows the line up to `now` while an idle line is awaited: due at an edge's instant, it comes before the edge.
    fn settle(&mut self, now: BenchCycle) {
        while let Some(quiet) = &mut self.quiet {
            let edge = self.line.next_edge(quiet.seen.instant());
            let edge = edge
                .map(|(at, level)| (BenchCycle::of(at), level))
                .filter(|edge| edge.0 <= now);
            let until = edge.map_or(now, |edge| edge.0);
            if quiet
                .high
                .is_some_and(|high| high.after(quiet.length) <= until)
            {
                self.idle = true;
                self.quiet = None;
                return;
            }
            quiet.seen = until;
            let Some((at, level)) = edge else {
                return;
            };
            quiet.high = (level == Level::High).then_some(at);
        }
    }
}

/// A FIFO of 16 words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Fifo {
    words: [u32; ENTRIES],
    head: usize,
    count: usize,
}

impl Fifo {
    const fn is_full(&self) -> bool {
        self.count == ENTRIES
    }

    /// Takes `word`, or drops it where full; whether it took it.
    const fn push(&mut self, word: u32) -> bool {
        if self.is_full() {
            return false;
        }
        self.words[(self.head + self.count) % ENTRIES] = word;
        self.count += 1;
        true
    }

    const fn pop(&mut self) -> Option<u32> {
        if self.count == 0 {
            return None;
        }
        let word = self.words[self.head];
        self.head = (self.head + 1) % ENTRIES;
        self.count -= 1;
        Some(word)
    }

    /// Its words.
    #[expect(clippy::cast_possible_truncation, reason = "at most 16")]
    const fn count(&self) -> u32 {
        self.count as u32
    }
}

/// A UART's registers, its transmitter, and its receiver.
///
/// A byte costs its receiver one wake-up, at the stop bit's sample, and its sender one, at the frame's end; the idle
/// line costs none, since only a read of `SR` sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Uart {
    cr: u32,
    brr: u32,
    /// A byte was lost since `SR`'s last read, of either FIFO.
    lost: bool,
    to_send: Fifo,
    received: Fifo,
    /// The end of the frame on the transmit line.
    end: Option<BenchCycle>,
    receiver: Receiver,
    /// The bytes received into the FIFO since reset.
    bytes: u64,
    /// The transmit line, high between frames.
    pub(crate) outs: Outputs<Digital, 1>,
    /// The receive line.
    pub(crate) rx: Input<Digital>,
}

impl Default for Uart {
    fn default() -> Self {
        Self {
            cr: 0,
            brr: 0,
            lost: false,
            to_send: Fifo::default(),
            received: Fifo::default(),
            end: None,
            receiver: Receiver::new(),
            bytes: 0,
            outs: Outputs::new([Digital::HIGH]),
            rx: Input::new(Digital::LOW),
        }
    }
}

impl Uart {
    /// The bytes received since reset, those into a full FIFO left out.
    pub(crate) const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The format of the next frame, by the registers; `None` while off.
    fn format(&self) -> Option<Format> {
        let format = Format {
            bit: self.brr.max(SHORTEST),
            parity: self.cr & PCE != 0,
        };
        (self.cr & EN != 0).then_some(format)
    }

    /// The slot: the end of the frame on the transmit line, or the receiver's next instant.
    fn schedule(&self, view: &mut View<'_>) {
        let end = self.end.map(BenchCycle::instant);
        // #[gamma::skip(collection.reverse_array, reason = "the earliest of two in either order")]
        let next = [end, self.receiver.completes()];
        view.wake_at(next.into_iter().flatten().min());
    }

    /// Keeps a byte received; into a full FIFO it is lost.
    fn keep(&mut self, symbol: Option<Symbol>) {
        let Some(symbol) = symbol else {
            return;
        };
        let framing = u32::from(symbol.framing_error) * FE;
        let parity = u32::from(symbol.parity_error) * PE;
        let word = u32::from(symbol.byte) | framing | parity;
        if self.received.push(word) {
            self.bytes += 1;
        } else {
            self.lost = true;
        }
    }

    /// What the receiver has due up to `at`.
    fn hear(&mut self, at: Instant) {
        let symbol = self.receiver.advance(at);
        self.keep(symbol);
    }

    /// The transmit line is free at `t`: the next byte goes onto it in one signal of its whole frame, or, while the
    /// UART is off, the bytes left are dropped.
    fn send(&mut self, t: BenchCycle) {
        self.end = None;
        let Some(format) = self.format() else {
            self.to_send = Fifo::default();
            return;
        };
        let Some(byte) = self.to_send.pop() else {
            return;
        };
        // #[gamma::skip(logical.and_remove_left, reason = "without parity, bit 9 is the stop bit, which is 1 anyway")]
        let parity = u32::from(format.parity && byte.count_ones() % 2 == 1);
        let bits = byte << 1 | parity << 9 | 1 << (format.bits() - 1);
        let width = NonZeroU32::MIN.saturating_add(format.bit - 1);
        let line = Word::new(bits.into(), format.bits()).map_or(Digital::HIGH, |word| {
            let ticks = BENCH.renumbered(CycleAt::new(t.get()));
            Digital::bits(ticks, width, word, Level::High, Level::High)
        });
        self.outs.set(0, line);
        self.end = Some(t.after(format.length()));
    }

    /// The wake-up at `at`: what the receiver has due, then the frame's end on the transmit line.
    pub(crate) fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        self.hear(at);
        let t = BenchCycle::of(at);
        if self.end.is_some_and(|end| end <= t) {
            self.send(t);
        }
        self.schedule(view);
    }

    /// The reaction to a change of the receive line at `at`.
    pub(crate) fn on_rx(&mut self, view: &mut View<'_>, at: Instant) {
        let symbol = self.receiver.on_line(*self.rx.signal(), at);
        self.keep(symbol);
        self.schedule(view);
    }

    /// The flags at `at`; the read clears the idle line's and the lost byte's.
    fn flags(&mut self, at: Instant) -> u32 {
        self.hear(at);
        // #[gamma::skip(collection.reverse_array, reason = "a sum of flags, none of which reads what another one clears")]
        let flags = [
            (!self.to_send.is_full(), TXE),
            // #[gamma::skip(logical.and_remove_left, reason = "a byte waits only while a frame is on the line, whose end is set")]
            (self.to_send.count == 0 && self.end.is_none(), TC),
            (self.receiver.take_idle(at), IDLE),
            (core::mem::take(&mut self.lost), OVR),
        ];
        flags
            .into_iter()
            .map(|(set, flag)| u32::from(set) * flag)
            .sum()
    }

    /// The register `reg` at `at`.
    fn read(&mut self, reg: u32, at: Instant) -> u32 {
        match reg {
            CR => self.cr,
            BRR => self.brr,
            RDR => self.received.pop().unwrap_or(0),
            SR => self.flags(at),
            RXCNT => self.received.count(),
            TXCNT => self.to_send.count(),
            _ => 0,
        }
    }

    /// `value` written to the register `reg` at `at`. Turned off, the UART lets the frame on the transmit line go to
    /// its end.
    fn write(&mut self, view: &mut View<'_>, reg: u32, value: u32, at: Instant) {
        match reg {
            CR => self.cr = value & CR_BITS,
            BRR => self.brr = value,
            TDR if self.cr & EN != 0 => {
                self.lost |= !self.to_send.push(value & 0xFF);
                if self.end.is_none() {
                    self.send(BenchCycle::of(at));
                }
                self.schedule(view);
                return;
            }
            _ => return,
        }
        self.hear(at);
        self.receiver.configure(self.format(), at);
        self.schedule(view);
    }
}

/// The UART as the bus sees it: one callback range over its 4 KB, both ways, and no bytes.
impl MemoryView for Uart {
    const SIZE: u32 = SLOT;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WHOLE_SLOT;

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(Self::read(
            self,
            register(&access)?,
            access.instant().into(),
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
        Self::write(self, view, reg, value, access.instant().into());
        Ok(())
    }
}
