//! The decoder against a list of every edge, by brute force: signals whose edges the test lists tick by tick, changes
//! of the clock and restarts at random instants, the same on every run.

use core::num::NonZeroU32;

use sim::signal::{Digital, Level, Word};
use sim::time::{Clock, Freq, Instant};
use sim_model_bench::link::Reader;

use Level::{High, Low};

const fn ps(t: u64) -> Instant {
    Instant::from_ps(t)
}

/// The data line: 1 1 0 1 0 0 1 1, the lowest bit first, just before the instants 10, 20,
/// .. ps.
fn data(t: Instant) -> Level {
    Level::from(0b1100_1011_u64 >> (t.as_ps() / 10 - 1) & 1 == 1)
}

/// Eight falls of a clock that its owner toggles give the data line's level just before each, the lowest bit first.
#[test]
fn a_toggled_clock_gives_a_word_at_its_eighth_fall() {
    let mut reader = Reader::new();
    for k in 1..=8 {
        assert_eq!(reader.on_clock(Digital::HIGH, ps(10 * k - 5), data), None);
        assert_eq!(
            (u64::from(reader.taken()), reader.completes()),
            (k - 1, None)
        );
        let word = reader.on_clock(Digital::LOW, ps(10 * k), data);
        assert_eq!(word, (k == 8).then_some(0b1100_1011));
    }
    assert_eq!(reader.taken(), 0);
}

/// After a restart at 20 ps, the falls at and before 20 ps don't count, nor does one that a change at 20 ps makes; one
/// that a change at 21 ps makes does.
#[test]
fn a_restart_leaves_out_the_falls_up_to_its_instant() {
    let ticks = Clock::new(Freq::from_hz(200_000_000_000).expect("200 GHz"), ps(5));
    let (one, two) = (NonZeroU32::MIN, NonZeroU32::new(2));
    let mut reader = Reader::new();
    // Falls at 10 and 20 ps.
    let clock = Digital::periodic(ticks, one, one, two, Low);
    assert_eq!(reader.on_clock(clock, ps(1), |_| High), None);
    assert_eq!(
        (reader.advance(ps(19), |_| High), reader.taken()),
        (None, 1)
    );
    reader.restart(ps(20));
    assert_eq!(
        (reader.advance(ps(20), |_| High), reader.taken()),
        (None, 0)
    );
    for (at, taken) in [(20, 0), (21, 1)] {
        assert_eq!(reader.on_clock(Digital::HIGH, ps(at), |_| High), None);
        assert_eq!(reader.on_clock(Digital::LOW, ps(at), |_| High), None);
        assert_eq!(reader.taken(), taken, "at {at}");
    }
}

/// `count` periods of 10 ps, or endless ones: rise `i` at 100 + 10 `i` ps, fall `i` at 105 + 10 `i`.
fn tens(count: Option<NonZeroU32>) -> Digital {
    let ticks = Clock::new(Freq::from_hz(200_000_000_000).expect("200 GHz"), ps(100));
    Digital::periodic(ticks, NonZeroU32::MIN, NonZeroU32::MIN, count, Low)
}

/// Where a word completes, by hand: from its start, half taken with the clock high and with it low, and at its last
/// fall; the second word of an endless clock and of 16 periods ends at fall 15, and that of 15 periods never does.
#[test]
fn a_word_completes_at_its_eighth_fall_from_anywhere_in_it() {
    for (count, second) in [(0, Some(255)), (16, Some(255)), (15, None), (8, None)] {
        let mut reader = Reader::new();
        assert_eq!(
            reader.on_clock(tens(NonZeroU32::new(count)), ps(50), |_| Low),
            None
        );
        assert_eq!(reader.completes(), Some(ps(175)));
        for (t, taken) in [(100, 0), (133, 3), (137, 4), (170, 7), (174, 7)] {
            assert_eq!(reader.advance(ps(t), |_| Low), None);
            assert_eq!((reader.taken(), reader.completes()), (taken, Some(ps(175))));
        }
        assert_eq!(reader.advance(ps(175), |_| Low), Some(0));
        assert_eq!(reader.completes(), second.map(ps), "{count} periods");
    }
}

/// A clock of 10 ps whose eighth fall would lie past the last instant completes no word; one that starts 80 ps earlier
/// does.
#[test]
fn a_word_past_the_last_instant_never_completes() {
    let freq = Freq::from_hz(100_000_000_000).expect("100 GHz");
    for (before_the_end, fall) in [(70, None), (150, Some(75))] {
        let start = u64::MAX - before_the_end;
        let mut reader = Reader::new();
        let clock = Digital::clock(Clock::new(freq, ps(start)));
        assert_eq!(reader.on_clock(clock, ps(start - 1), |_| Low), None);
        assert_eq!(reader.completes(), fall.map(|fall| ps(start + fall)));
    }
}

/// A sequence of numbers, the same on every run (Marsaglia's xorshift).
struct Numbers(u64);

impl Numbers {
    /// The next one, below `end`.
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }

    fn level(&mut self) -> Level {
        Level::from(self.below(2) == 1)
    }

    /// 1 to 4.
    fn few(&mut self) -> NonZeroU32 {
        let few = u32::try_from(self.below(4) + 1).ok();
        few.and_then(NonZeroU32::new).expect("1 to 4")
    }
}

fn index(t: u64) -> usize {
    usize::try_from(t).expect("a short list")
}

/// How far the lists of edges go: past the last step, at 40 * 59 ps, and a word of the longest periods, 8 * 80 ps.
const END: u64 = 3_000;

/// A signal, and every edge of it up to `END`, listed tick by tick.
struct Listed {
    signal: Digital,
    first: Level,
    edges: Vec<(u64, Level)>,
}

impl Listed {
    /// The list of the levels that `at` gives at each of the ticks from `start` on, `period` ps apart.
    fn of(signal: Digital, first: Level, grid: (u64, u64), at: impl Fn(u64) -> Level) -> Self {
        let (mut edges, mut now) = (Vec::new(), first);
        let ticks = (0..).map(|k| (k, grid.0 + k * grid.1));
        for (k, t) in ticks.take_while(|tick| tick.1 < END) {
            let level = at(k);
            if level != now {
                edges.push((t, level));
                now = level;
            }
        }
        Self {
            signal,
            first,
            edges,
        }
    }

    /// A signal of a random form, whose ticks start near `t`.
    fn random(numbers: &mut Numbers, t: u64) -> Self {
        let start = (t + numbers.below(12)).saturating_sub(4);
        let period = [1, 2, 4, 8, 10][index(numbers.below(5))];
        let freq = Freq::from_hz(1_000_000_000_000 / period).expect("a frequency");
        let (ticks, grid) = (Clock::new(freq, ps(start)), (start, period));
        let (active, rest) = (numbers.few(), numbers.few());
        let (level, then) = (numbers.level(), numbers.level());
        match numbers.below(6) {
            0 | 1 => Self::of(Digital::hold(level), level, grid, |_| level),
            2 => Self::fractional(numbers, start),
            3 => {
                let word = numbers.below(1 << 20);
                let len = 20_u8;
                let bits = Word::new(word, len).expect("20 bits");
                let per_bit = u64::from(active.get());
                let signal = Digital::bits(ticks, active, bits, level, then);
                Self::of(signal, level, grid, |k| match k / per_bit {
                    bit @ 0..20 => Level::from(word >> bit & 1 == 1),
                    _ => then,
                })
            }
            form => {
                // 3, 6, 9, or 12 periods, or endless ones.
                let some = numbers
                    .few()
                    .saturating_mul(NonZeroU32::MIN.saturating_add(2));
                let count = (form == 4).then_some(some);
                let signal = Digital::periodic(ticks, active, rest, count, level);
                let (active, all) = (active.get(), active.get() + rest.get());
                Self::of(signal, level, grid, |k| {
                    let left = count.is_none_or(|n| k / u64::from(all) < n.get().into());
                    let away = left && k % u64::from(all) < active.into();
                    Level::from((level == High) != away)
                })
            }
        }
    }

    /// An endless clock from `start` on, whose period is a fraction of ps: 1, 1.25, 1.6, 2, 2.5, 4, or 10 ps. Below 2 ps,
    /// a fall and a rise share an instant, and the later one's level holds.
    fn fractional(numbers: &mut Numbers, start: u64) -> Self {
        let periods = [(1, 1), (5, 4), (8, 5), (2, 1), (5, 2), (4, 1), (10, 1)];
        let (num, den) = periods[index(numbers.below(7))];
        let freq = Freq::from_hz(1_000_000_000_000 * den / num).expect("a frequency");
        let signal = Digital::clock(Clock::new(freq, ps(start)));
        // Half period `h` starts at `h * num / (2 * den)` ps, rounded up; the last one so far is even for a high.
        Self::of(signal, Low, (start, 1), |t| {
            Level::from((t * 2 * den / num).is_multiple_of(2))
        })
    }

    /// The level from `t` on.
    fn from(&self, t: u64) -> Level {
        let last = self.edges.iter().rfind(|edge| edge.0 <= t);
        last.map_or(self.first, |edge| edge.1)
    }

    /// The falls after `after`.
    fn falls(&self, after: u64) -> impl Iterator<Item = u64> {
        let falls = self.edges.iter().filter(|edge| edge.1 == Low);
        falls.map(|edge| edge.0).filter(move |&t| t > after)
    }
}

/// The decoder by the list: the clock, the instant up to which its falls are taken, the restart, and the bits.
struct Oracle {
    clock: Listed,
    now: u64,
    start: u64,
    bits: Vec<Level>,
}

impl Oracle {
    /// The bits so far with the falls `falls`, each with the level of `line` just before it; the word of eight.
    fn take(&mut self, falls: &[u64], line: &[Level]) -> Option<u8> {
        self.bits.extend(falls.iter().map(|&t| line[index(t)]));
        assert!(self.bits.len() <= 8, "the test stops at each word's end");
        (self.bits.len() == 8).then(|| {
            let bits = self.bits.drain(..).enumerate();
            bits.map(|(k, bit)| u8::from(bit == High) << k).sum()
        })
    }

    fn advance(&mut self, t: u64, line: &[Level]) -> Option<u8> {
        let falls: Vec<u64> = self
            .clock
            .falls(self.now)
            .take_while(|&at| at <= t)
            .collect();
        self.now = t;
        self.take(&falls, line)
    }

    fn on_clock(&mut self, clock: Listed, t: u64, line: &[Level]) -> Option<u8> {
        let word = self.advance(t, line);
        let falls = self.clock.from(t) == High && clock.from(t) == Low && t > self.start;
        self.clock = clock;
        if falls {
            word.or(self.take(&[t], line))
        } else {
            word
        }
    }

    fn completes(&self) -> Option<u64> {
        self.clock.falls(self.now).nth(7 - self.bits.len())
    }
}

/// The decoder beside its oracle, on a data line of a random level at each instant.
struct Pair {
    reader: Reader,
    oracle: Oracle,
    line: Vec<Level>,
    words: usize,
}

impl Pair {
    fn new(numbers: &mut Numbers) -> Self {
        let oracle = Oracle {
            clock: Listed::of(Digital::LOW, Low, (0, 1), |_| Low),
            now: 0,
            start: 0,
            bits: Vec::new(),
        };
        Self {
            reader: Reader::default(),
            oracle,
            line: (0..END).map(|_| numbers.level()).collect(),
            words: 0,
        }
    }

    fn advance(&mut self, t: u64) {
        let word = self.oracle.advance(t, &self.line);
        let line = &self.line;
        let found = self.reader.advance(ps(t), |t| line[index(t.as_ps())]);
        self.agree(found, word);
    }

    fn on_clock(&mut self, clock: Listed, t: u64) {
        let line = &self.line;
        let data = |t: Instant| line[index(t.as_ps())];
        let found = self.reader.on_clock(clock.signal, ps(t), data);
        let word = self.oracle.on_clock(clock, t, line);
        self.agree(found, word);
    }

    fn restart(&mut self, t: u64) {
        self.reader.restart(ps(t));
        (self.oracle.now, self.oracle.start) = (t, t);
        self.oracle.bits.clear();
        self.agree(None, None);
    }

    /// The decoder's word is the oracle's, and so are its bits so far and where its word completes.
    fn agree(&mut self, found: Option<u8>, word: Option<u8>) {
        assert_eq!(found, word);
        assert_eq!(usize::from(self.reader.taken()), self.oracle.bits.len());
        assert_eq!(self.reader.completes(), self.oracle.completes().map(ps));
        self.words += usize::from(word.is_some());
    }

    /// One random step, at the last one's instant or up to 59 ps after it; before it a stop at each word's end, as a
    /// model makes.
    fn step(&mut self, numbers: &mut Numbers) {
        let t = self.oracle.now + numbers.below(60) * numbers.below(2);
        while let Some(end) = self.oracle.completes().filter(|&end| end <= t) {
            self.advance(end);
        }
        match numbers.below(8) {
            0..4 => self.on_clock(Listed::random(numbers, t), t),
            4 => self.restart(t),
            _ => self.advance(t),
        }
    }
}

/// The decoder and the list agree on every word, on the bits so far, and on where the word completes, over 40 sequences
/// of 40 steps from `seed`.
fn agrees(seed: u64) {
    let mut numbers = Numbers(seed);
    let words = (0..40).map(|_| {
        let mut pair = Pair::new(&mut numbers);
        (0..40).for_each(|_| pair.step(&mut numbers));
        pair.words
    });
    let words: usize = words.sum();
    assert!(words > 40, "the sequences have {words} words");
}

mod the_decoder_takes_what_a_list_of_every_edge_gives {
    use super::agrees;

    sim_test_support::test_each!(agrees; [first = 1, second = 2, third = 3, fourth = 4, fifth = 5]);
}
