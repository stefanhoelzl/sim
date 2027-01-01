//! The decoder against a reference that looks at the line at every cycle, on random lines, formats, and changes, and
//! its rules by hand.

use core::num::NonZeroU32;

use sim::memory::View;
use sim::signal::{Digital, Input, Level, Word};
use sim::time::{Clock, Instant};

use super::{Format, Receiver, Symbol, Uart};
use crate::cpu_only::CLOCK;

/// The instant of the bench cycle `c`.
fn at(c: u64) -> Instant {
    Instant::from_ps(c * 6_250)
}

/// A frame as the reference takes it.
#[derive(Clone, Copy, Debug)]
struct Frame {
    start: u64,
    format: Format,
    /// The samples so far, the start bit's the lowest.
    samples: u32,
    taken: u64,
}

/// The cycles of a frame of `format`.
fn length(format: Format) -> u64 {
    u64::from(format.bit) * if format.parity { 11 } else { 10 }
}

/// The reference: the line's level at each cycle, its levels before and from it, and no edge ahead.
#[derive(Debug)]
struct Reference {
    line: Digital,
    format: Option<Format>,
    frame: Option<Frame>,
    /// An idle line is awaited, after a frame.
    awaits: bool,
    /// Since when the line is high, after a frame; `None` while it is low.
    high: Option<u64>,
    /// The length of the last frame.
    length: u64,
    idle: bool,
}

impl Reference {
    /// What is due at `c`, then the line's own edge there.
    fn cycle(&mut self, c: u64) -> Option<Symbol> {
        if self.awaits && self.high.is_some_and(|high| high + self.length == c) {
            self.idle = true;
            self.awaits = false;
        }
        let symbol = self.sample(c);
        self.edge(
            c,
            self.line.level_before(at(c)),
            self.line.level_from(at(c)),
        );
        symbol
    }

    /// The sample at `c`, of the level just before it; the byte that it ends.
    fn sample(&mut self, c: u64) -> Option<Symbol> {
        let frame = self.frame.as_mut()?;
        if c != frame.start + u64::from(frame.format.bit) * (2 * frame.taken + 1) / 2 {
            return None;
        }
        let high = self.line.level_before(at(c)) == Level::High;
        frame.samples |= u32::from(high) << frame.taken;
        frame.taken += 1;
        let (samples, bits) = (
            frame.samples,
            length(frame.format) / u64::from(frame.format.bit),
        );
        if frame.taken == 1 {
            if high {
                self.frame = None;
            } else {
                self.awaits = false;
            }
            return None;
        }
        if frame.taken < bits {
            return None;
        }
        let parity = frame.format.parity;
        self.frame = None;
        self.awaits = true;
        self.high = high.then_some(c);
        Some(Symbol {
            byte: (samples >> 1 & 0xFF) as u8,
            framing_error: !high,
            parity_error: parity && (samples >> 1 & 0x1FF).count_ones() % 2 == 1,
        })
    }

    /// An edge at `c`, by the line itself or by a change of it.
    fn edge(&mut self, c: u64, before: Level, after: Level) {
        if before == after {
            return;
        }
        self.high = (after == Level::High).then_some(c);
        if let (Level::Low, None, Some(format)) = (after, self.frame, self.format) {
            self.frame = Some(Frame {
                start: c,
                format,
                samples: 0,
                taken: 0,
            });
            self.length = length(format);
        }
    }

    fn on_line(&mut self, line: Digital, c: u64) {
        let before = self.line.level_from(at(c));
        self.line = line;
        self.edge(c, before, line.level_from(at(c)));
    }

    fn configure(&mut self, format: Option<Format>) {
        self.format = format;
        if format.is_none() {
            self.frame = None;
            self.awaits = false;
        }
    }
}

/// A sequence of numbers, the same on every run (Marsaglia's xorshift).
struct Numbers(u64);

impl Numbers {
    /// The next one, below `end`.
    fn below(&mut self, end: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from(self.0 % u64::from(end)).expect("below `end`")
    }

    /// 1 to `end`.
    fn up_to(&mut self, end: u32) -> NonZeroU32 {
        NonZeroU32::MIN.saturating_add(self.below(end))
    }

    fn level(&mut self) -> Level {
        Level::from(self.below(2) == 1)
    }

    /// A line from about `c` on: a level, a word as a UART or not, or a clock, of bits of 1 to 40 cycles.
    fn line(&mut self, c: u64) -> Digital {
        let ticks = Clock::new(CLOCK, at(c + u64::from(self.below(3) * self.below(30))));
        let width = self.up_to(40);
        match self.below(6) {
            0 => Digital::hold(self.level()),
            1 => {
                let count = NonZeroU32::new(self.below(20));
                Digital::periodic(ticks, width, self.up_to(40), count, self.level())
            }
            2 => {
                let len = u8::try_from(self.below(32) + 1).expect("1 to 32");
                let word = Word::new(self.below(u32::MAX).into(), len).expect("1 to 32 bits");
                Digital::bits(ticks, width, word, self.level(), self.level())
            }
            _ => {
                let byte = u64::from(self.below(256)) << 1;
                let parity = u64::from(byte.count_ones() % 2) << 9;
                let (word, len) = if self.below(2) == 1 {
                    (byte | parity | 1 << 10, 11)
                } else {
                    (byte | 1 << 9, 10)
                };
                let word = Word::new(word, len).expect("a frame");
                let width = NonZeroU32::MIN.saturating_add(15 + self.below(4));
                Digital::bits(ticks, width, word, Level::High, Level::High)
            }
        }
    }

    fn format(&mut self) -> Option<Format> {
        let format = Format {
            bit: 16 + self.below(4) * self.below(8),
            parity: self.below(2) == 1,
        };
        (self.below(6) > 0).then_some(format)
    }
}

/// The decoder and its owner, who stops at the instant that `completes` tells, beside the reference.
struct Pair {
    receiver: Receiver,
    reference: Reference,
    /// The reference's next cycle.
    next: u64,
    symbols: u32,
    idles: u32,
}

impl Pair {
    /// Both, up to what is due at `c` and the line's own edge there.
    fn advance(&mut self, c: u64) {
        let mut heard = Vec::new();
        while let Some(t) = self.receiver.completes().filter(|&t| t <= at(c)) {
            heard.extend(self.receiver.advance(t).map(|symbol| (t, symbol)));
            let next = self.receiver.completes();
            assert!(next.is_none_or(|next| next > t), "{next:?} after {t:?}");
        }
        assert_eq!(self.receiver.advance(at(c)), None, "at {c}, past completes");
        let mut listed = Vec::new();
        for c in self.next..=c {
            listed.extend(self.reference.cycle(c).map(|symbol| (at(c), symbol)));
        }
        self.next = c + 1;
        assert_eq!(heard, listed, "up to {c}");
        self.symbols += u32::try_from(heard.len()).expect("a few");
    }

    /// A change, or a look at the idle flag, at `c`.
    fn act(&mut self, numbers: &mut Numbers, c: u64) {
        match numbers.below(8) {
            0..4 => {
                let line = numbers.line(c);
                assert_eq!(self.receiver.on_line(line, at(c)), None);
                self.reference.on_line(line, c);
            }
            4 | 5 => {
                let format = numbers.format();
                self.receiver.configure(format, at(c));
                self.reference.configure(format);
            }
            _ => {
                let idle = core::mem::take(&mut self.reference.idle);
                assert_eq!(self.receiver.take_idle(at(c)), idle, "idle at {c}");
                self.idles += u32::from(idle);
            }
        }
    }
}

/// The decoder and the reference agree on every byte, its errors, and its instant, and on the idle line, over 12
/// sequences of 60 changes from `seed`, several at one instant among them.
fn agrees(seed: u64) {
    let mut numbers = Numbers(seed);
    let (mut symbols, mut idles) = (0, 0);
    for _ in 0..12 {
        let mut pair = Pair {
            receiver: Receiver::new(),
            reference: Reference {
                line: Digital::LOW,
                format: None,
                frame: None,
                awaits: false,
                high: None,
                length: 0,
                idle: false,
            },
            next: 0,
            symbols: 0,
            idles: 0,
        };
        let mut c = 0;
        for _ in 0..60 {
            let span = [1, 30, 200, 600][numbers.below(4) as usize];
            c += u64::from(numbers.below(span));
            pair.advance(c);
            pair.act(&mut numbers, c);
        }
        symbols += pair.symbols;
        idles += pair.idles;
    }
    assert!(
        symbols > 30 && idles > 3,
        "{symbols} bytes, {idles} idle lines"
    );
}

mod the_decoder_takes_what_a_look_at_every_cycle_gives {
    use super::agrees;

    sim_test_support::test_each!(agrees; [first = 1, second = 2, third = 3, fourth = 4, fifth = 5, sixth = 6]);
}

/// The decoder, on at a bit of 16 from cycle 0, of a line with the frame of 0x55 from cycle 100.
fn receiver_of_a_frame() -> Receiver {
    let format = Format {
        bit: 16,
        parity: false,
    };
    let word = Word::new(0x55 << 1 | 1 << 9, 10).expect("a frame");
    let (bit, ticks) = (NonZeroU32::new(16).expect("16"), Clock::new(CLOCK, at(100)));
    let mut receiver = Receiver::new();
    assert_eq!(receiver.completes(), None);
    assert_eq!(receiver.on_line(Digital::HIGH, at(0)), None);
    receiver.configure(Some(format), at(0));
    assert_eq!(receiver.completes(), None);
    let line = Digital::bits(ticks, bit, word, Level::High, Level::High);
    assert_eq!(receiver.on_line(line, at(1)), None);
    receiver
}

/// The stop sample, 100 + 16 × 19 / 2, is told ahead from the line alone; a call past it gives the byte too.
#[test]
fn completes_tells_the_stop_sample_ahead() {
    let mut receiver = receiver_of_a_frame();
    assert_eq!(receiver.completes(), Some(at(252)));
    let byte = Symbol {
        byte: 0x55,
        framing_error: false,
        parity_error: false,
    };
    assert_eq!(receiver.advance(at(300)), Some(byte));
    assert_eq!(receiver.completes(), None);
}

/// The line is idle a frame, 160, after the stop sample, once.
#[test]
fn the_idle_line_is_taken_once() {
    let mut receiver = receiver_of_a_frame();
    receiver.advance(at(300));
    let taken = [411, 412, 412].map(|c| receiver.take_idle(at(c)));
    assert_eq!(taken, [false, true, false]);
}

/// A change of the receive line at the stop sample, 252, before the UART's own wake-up there, as host code may make one:
/// the sample sees the 1 before it, and the reaction keeps the byte that it completes.
#[test]
fn a_change_at_the_stop_sample_keeps_the_byte() {
    let mut uart = Uart {
        receiver: receiver_of_a_frame(),
        rx: Input::new(Digital::LOW),
        ..Uart::default()
    };
    let mut slot = None;
    uart.on_rx(&mut View::with_wake(&mut [], &mut slot), at(252));
    assert_eq!((uart.bytes(), uart.received.pop()), (1, Some(0x55)));
}
