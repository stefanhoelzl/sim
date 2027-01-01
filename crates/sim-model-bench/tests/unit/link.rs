//! The link (`sim_model_bench::link`), four lines between the chip and an external model, on a [`board`]: words by the
//! peripheral and the same words by writes of GPIO's registers, whole, cut at each edge, and with a select in the
//! middle of a running clock. Every expected word, instant, and level is worked out by hand from the link's rules; none
//! is taken from a run. [`firmware`] exchanges the words on the core, and [`reader`] holds the decoder against a list of
//! every edge.

use sim::memory::{Access, Bus, BusFault, MemoryView, Transfer, View, Width};
use sim::signal::{Digital, Level, Pull, Word};
use sim::time::{Clock, Freq, Instant};
use sim_model_bench::gpio::{IDR, MODE, SETCLR};
use sim_model_bench::link::{DATA as BYTE, STATUS, STOP, Sender};
use sim_test_support::allocations;

use Level::{High, Low};

mod board;
mod firmware;
mod reader;

use crate::gpio::desk::{BIT, HALF, PAD, PORT, SHIFTER};
use board::{ANSWER, CLOCK, DATA, LINES, Rack, SELECT};

fn ps(t: u64) -> Instant {
    Instant::from_ps(t)
}

/// The level that a bit of a word makes.
fn level(word: u32, bit: u64) -> Level {
    Level::from(word >> bit & 1 == 1)
}

// ---- the link's words, by hand ----

/// The two words of the tests, the lowest bit first: 1 0 1 0 1 1 0 1 and 0 1 0 0 0 0 1 1. The first one's bits 6 and 7
/// differ, so a fall that takes bit 7's place at its very rise samples another level.
const FIRST: u8 = 0xB5;
const SECOND: u8 = 0xC2;
/// What the external model answers: 1 0 1 0 0 1 0 1, then the complement of the first word, 0 1 0 1 0 0 1 0.
const OPENING: u8 = 0xA5;
const COMPLEMENT: u8 = 0x4A;

/// The start of the first word, half a bit before its first rise.
const START: u64 = 10 * BIT;
/// Where select rises before a whole frame.
const SELECTED: u64 = 5 * BIT;

/// Edge `n` of the clock from `START` on, a rise for an even `n`: rise `i` at 10.5 us + `i`, fall `i` at 11 us + `i`.
const fn edge(n: u64) -> u64 {
    START + HALF * (n + 1)
}

/// How many of the first `of` rises, and of the falls, lie at or before `t`.
fn rises(of: u64, t: u64) -> u64 {
    (0..of).filter(|&i| edge(2 * i) <= t).count() as u64
}

fn falls(of: u64, t: u64) -> u64 {
    (0..of).filter(|&i| edge(2 * i + 1) <= t).count() as u64
}

// ---- what the chip does ----

/// An access of the core.
#[derive(Clone, Copy)]
enum Act {
    Write(u32, u32),
    /// Forgets the bits read so far.
    Begin,
    /// Reads the answer's pin in `IDR`, the next bit.
    Listen,
    /// Keeps the byte of the eight bits read.
    Keep,
    /// Keeps the peripheral's byte.
    Fetch,
}

/// Accesses at their instants. Those of one instant come in the list's order.
type Script = Vec<(u64, Act)>;

/// Sets the pins `set` and clears the pins `clear`, a bit each.
const fn pins(t: u64, set: u32, clear: u32) -> (u64, Act) {
    (t, Act::Write(PORT[0] + SETCLR, set | clear << 16))
}

const fn select(t: u64, high: bool) -> (u64, Act) {
    let bit = 1 << SELECT;
    if high {
        pins(t, bit, 0)
    } else {
        pins(t, 0, bit)
    }
}

/// How the chip exchanges words.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// The peripheral, with the pins of its three lines in their alternate function.
    Peripheral,
    /// Writes of GPIO's registers.
    Writes,
}

impl Way {
    const fn mode(self) -> u32 {
        match self {
            Self::Peripheral => 0b01_10_10_10,
            Self::Writes => 0b01_00_01_01,
        }
    }

    /// Exchanges `word` from `start` on, its last fall 8 us later.
    fn word(self, start: u64, word: u8) -> Script {
        match self {
            Self::Peripheral => vec![
                (start, Act::Write(SHIFTER + BYTE, word.into())),
                (start + 8 * BIT, Act::Fetch),
            ],
            Self::Writes => {
                let mut script = vec![(start, Act::Begin)];
                for bit in 0..8 {
                    let one = u32::from(word) >> bit & 1;
                    let (rise, fall) = (start + bit * BIT + HALF, start + (bit + 1) * BIT);
                    let data = 1 << DATA;
                    script.push(pins(rise, (1 << CLOCK) | (one * data), (1 - one) * data));
                    script.push((fall, Act::Listen));
                    script.push(pins(fall, 0, 1 << CLOCK));
                }
                script.push((start + 8 * BIT, Act::Keep));
                script
            }
        }
    }

    /// Exchanges `word` from `start` on, stopped at `cut`: by `STOP`, or by the clock's fall in place of all later
    /// writes.
    fn stopped(self, start: u64, word: u8, cut: u64) -> Script {
        let mut script = self.word(start, word);
        match self {
            Self::Peripheral => script.push((cut, Act::Write(SHIFTER + STOP, 1))),
            Self::Writes => {
                script.retain(|act| act.0 <= cut);
                script.push(pins(cut, 0, 1 << CLOCK));
            }
        }
        script
    }
}

// ---- the board, and what it did ----

/// The board, whose accesses come in the order of their instants.
struct Rig<const R: bool>(Bus<Rack<R>>);

/// What came of a script.
#[derive(Debug, PartialEq)]
struct Found {
    /// The words the external model heard, each with its last fall.
    words: Vec<(u8, u64)>,
    /// The bytes the chip kept.
    answers: Vec<u8>,
    lines: [Line; LINES],
}

/// What a net carried: each change's instant, and the signal after it.
#[derive(Debug, PartialEq)]
struct Line(Vec<(Instant, Digital)>);

impl Line {
    /// The level just before `t`; low before any change.
    fn before(&self, t: u64) -> Level {
        let last = self.0.iter().rfind(|change| change.0 < ps(t));
        last.map_or(Low, |change| change.1.level_before(ps(t)))
    }

    /// Every edge that the line shows for 1 ps.
    fn edges(&self) -> Vec<(u64, Level)> {
        let mut instants = Vec::new();
        for (k, &(at, signal)) in self.0.iter().enumerate() {
            let until = self.0.get(k + 1).map_or(Instant::MAX, |next| next.0);
            let mut next = Some(at);
            while let Some(at) = next.filter(|&at| at <= until) {
                instants.push(at.as_ps());
                next = signal.next_edge(at).map(|edge| edge.0);
            }
        }
        instants.dedup();
        let shown = instants.into_iter().map(|t| (t, self.before(t + 1)));
        shown
            .filter(|&(t, level)| self.before(t) != level)
            .collect()
    }
}

impl<const R: bool> Rig<R> {
    fn new(mode: u32) -> Self {
        let mut rig = Self(Bus::new(Rack::new(Digital::LOW)));
        rig.write(PORT[0] + MODE, mode, 1_000);
        rig
    }

    fn write(&mut self, addr: u32, value: u32, t: u64) {
        self.0.wake(ps(t));
        let word = Transfer::new(addr, Width::W32).expect("a word");
        assert!(self.0.write(word, value, || ps(t)).is_ok());
    }

    fn load(&mut self, addr: u32, t: u64) -> u32 {
        self.0.wake(ps(t));
        let word = Transfer::new(addr, Width::W32).expect("a word");
        self.0.read(word, || ps(t)).expect("a register").0
    }

    /// Host code drives line `line` with `signal` from `t` on.
    fn drive(&mut self, line: usize, signal: Digital, t: u64) {
        self.0.wake(ps(t));
        self.0.advance(ps(t));
        self.0.drive(|b| b.host.set(line, PAD.drive(signal)));
    }

    /// Makes the accesses of `script`, and gives the bytes that the chip kept.
    fn play(&mut self, mut script: Script) -> Vec<u8> {
        script.sort_by_key(|act| act.0);
        let (mut answers, mut bits) = (Vec::new(), 0_u32);
        for (t, act) in script {
            match act {
                Act::Write(addr, value) => self.write(addr, value, t),
                Act::Begin => bits = 0,
                Act::Listen => {
                    let pin = self.load(PORT[0] + IDR, t) >> ANSWER & 1;
                    bits = bits >> 1 | pin << 7;
                }
                Act::Keep => answers.extend(u8::try_from(bits)),
                Act::Fetch => answers.extend(u8::try_from(self.load(SHIFTER + BYTE, t))),
            }
        }
        answers
    }

    fn words(&self) -> Vec<(u8, u64)> {
        let words = self.0.state().responder.words();
        words.map(|(word, at)| (word, at.as_ps())).collect()
    }

    fn line(&self, line: usize) -> Line {
        Line(self.0.state().scope.heard[line].clone())
    }
}

/// What comes of `parts`, one after the other where their instants are the same.
fn run<const R: bool>(way: Way, parts: &[Script]) -> Found {
    let mut rig = Rig::<R>::new(way.mode());
    let answers = rig.play(parts.concat());
    Found {
        words: rig.words(),
        answers,
        lines: [CLOCK, DATA, ANSWER, SELECT].map(|line| rig.line(line)),
    }
}

/// What comes of the parts that `script` gives for each way, the peripheral's first, in either order of the board's
/// lists: the order changes nothing, and each line has the same edges both ways.
fn both(script: impl Fn(Way) -> Vec<Script>) -> [Found; 2] {
    let found = [Way::Peripheral, Way::Writes].map(|way| {
        let found = run::<false>(way, &script(way));
        assert_eq!(run::<true>(way, &script(way)), found, "{way:?}");
        found
    });
    for line in 0..LINES {
        let edges = found[1].lines[line].edges();
        assert_eq!(found[0].lines[line].edges(), edges, "line {line}");
    }
    found
}

/// The answer's level just before each edge of the clock's 16 periods and `at`, 1 ps before it and 1 ps after it, is
/// what `expected` gives.
fn answers_as(found: &Found, at: u64, expected: impl Fn(u64) -> Level) {
    for t in (0..32).map(edge).chain([at]) {
        for t in [t - 1, t, t + 1] {
            let shown = found.lines[ANSWER].before(t);
            assert_eq!(shown, expected(t), "the answer before {t}");
        }
    }
}

// ---- whole frames ----

/// Two words in one frame, by hand: rise `i` of the first word at 10.5 us + `i`, of the second at 18.5 us + `i`, and
/// each fall half a bit later. The external model hears both words at their last falls, 18 us and 26 us, and its answer
/// reaches the chip.
#[test]
fn two_words_by_the_peripheral_and_by_writes_are_equal() {
    let found = both(|way| {
        vec![
            vec![select(SELECTED, true)],
            way.word(START, FIRST),
            way.word(START + 8 * BIT, SECOND),
            vec![select(30 * BIT, false)],
        ]
    });
    let half = |edges: &[(u64, Level)]| -> Vec<(u64, Level)> {
        edges.iter().map(|&(t, level)| (t * HALF, level)).collect()
    };
    for found in found {
        assert_eq!(found.words, [(FIRST, 18 * BIT), (SECOND, 26 * BIT)]);
        assert_eq!(found.answers, [OPENING, COMPLEMENT]);
        let [clock, data, answer, select] = found.lines.each_ref().map(Line::edges);
        let clocked = (0..32).map(|n| (edge(n), Level::from(n % 2 == 0)));
        assert_eq!(clock, clocked.collect::<Vec<_>>());
        // In half bits: bit `i` of the first word starts at 21 + 2 i, of the second at 37 + 2 i.
        let first = [
            (21, High),
            (23, Low),
            (25, High),
            (27, Low),
            (29, High),
            (33, Low),
            (35, High),
        ];
        let second = [(37, Low), (39, High), (41, Low), (49, High)];
        assert_eq!(data, half(&[&first[..], &second].concat()));
        let first = [
            (10, High),
            (23, Low),
            (25, High),
            (27, Low),
            (31, High),
            (33, Low),
            (35, High),
        ];
        let second = [
            (37, Low),
            (39, High),
            (41, Low),
            (43, High),
            (45, Low),
            (49, High),
            (51, Low),
        ];
        assert_eq!(answer, half(&[&first[..], &second].concat()));
        assert_eq!(select, half(&[(10, High), (60, Low)]));
    }
}

/// The external model wakes once per word of the peripheral, and never for a clock that firmware toggles.
#[test]
fn a_word_of_the_peripheral_costs_the_external_model_one_wake_up() {
    for (way, wakes) in [(Way::Peripheral, 2), (Way::Writes, 0)] {
        let mut rig = Rig::<false>::new(way.mode());
        rig.play(vec![select(SELECTED, true)]);
        assert_eq!(rig.0.state().wakes, 0);
        let words = [way.word(START, FIRST), way.word(START + 8 * BIT, SECOND)];
        rig.play(words.concat());
        rig.play(vec![select(30 * BIT, false)]);
        assert_eq!(
            (rig.0.state().wakes, rig.0.head()),
            (wakes, None),
            "{way:?}"
        );
    }
}

/// The external model keeps the last 8 of 10 words, the oldest first.
#[test]
fn the_external_model_keeps_the_last_eight_words() {
    let mut rig = Rig::<false>::new(Way::Peripheral.mode());
    rig.play(vec![select(SELECTED, true)]);
    assert_eq!(rig.words(), []);
    for k in 0..10 {
        let start = START + 8 * BIT * u64::from(k);
        rig.play(Way::Peripheral.word(start, k));
        assert_eq!(rig.words().last(), Some(&(k, start + 8 * BIT)));
    }
    let last = (2..10).map(|k| (k, START + 8 * BIT * u64::from(k + 1)));
    assert_eq!(rig.words(), last.collect::<Vec<_>>());
}

// ---- cuts ----

/// `level` up to `end`, and the pull-down's low after it.
fn low_after(end: u64, t: u64, level: Level) -> Level {
    if t > end { Low } else { level }
}

/// Each edge of a word, 1 ps before it, at it, and 1 ps after it.
fn cuts() -> impl Iterator<Item = u64> {
    (0..16).flat_map(|n| [edge(n) - 1, edge(n), edge(n) + 1])
}

/// The frame after a cut one: it has to arrive unharmed.
fn whole(way: Way) -> Script {
    let mut script = vec![select(30 * BIT, true)];
    script.extend(way.word(32 * BIT, SECOND));
    script.push(select(42 * BIT, false));
    script
}

const WHOLE: (u8, u64) = (SECOND, 40 * BIT);

/// Select falls at `cut`: the falls at or before it count, and the chip samples the answer up to it and the pull-down
/// after it. `last`: the cut comes after the chip's own accesses at that instant, else before them.
fn cut_by_select(last: bool) {
    for cut in cuts() {
        let found = both(|way| {
            let mut parts = vec![vec![select(cut, false)], way.word(START, FIRST)];
            if last {
                parts.reverse();
            }
            parts.extend([vec![select(SELECTED, true)], whole(way)]);
            parts
        });
        let taken = falls(8, cut);
        let words = if taken == 8 {
            vec![(FIRST, 18 * BIT), WHOLE]
        } else {
            vec![WHOLE]
        };
        for found in found {
            assert_eq!(found.words, words, "cut at {cut}");
            let heard = u32::from(OPENING) & ((1 << taken) - 1);
            let answers = found.answers.iter().copied().map(u32::from);
            assert!(answers.eq([heard, OPENING.into()]), "cut at {cut}");
            answers_as(&found, cut, |t| {
                // Bit 0 from select's rise on, bit `i` from rise `i` on.
                let bit = rises(8, t - 1).saturating_sub(1);
                low_after(cut, t, level(OPENING.into(), bit))
            });
        }
    }
}

mod select_falls {
    use super::cut_by_select;

    sim_test_support::test_each!(cut_by_select; [before_the_chip_s_accesses = false, after_them = true]);
}

/// `STOP` at each cut, or the clock's fall by a write there, with select high: where the clock is high, that is a fall,
/// which counts, and at a rise it takes the data line's level from before the rise. The peripheral keeps the byte from
/// before the word, 0 here; at or after the last fall the word is whole.
#[test]
fn a_word_stopped_at_each_edge_ends_there_both_ways() {
    for cut in cuts() {
        let found = both(|way| {
            let first = [select(SELECTED, true), select(25 * BIT, false)];
            vec![first.to_vec(), way.stopped(START, FIRST, cut), whole(way)]
        });
        let (up, down) = (rises(8, cut), falls(8, cut));
        // The last bit that the data line showed before the cut, which a fall of its last bit's place takes.
        let shown = rises(8, cut - 1).saturating_sub(1);
        let last = u8::from(level(FIRST.into(), shown) == High) << 7;
        let words = match (up, down) {
            (_, 8) => vec![(FIRST, 18 * BIT), WHOLE],
            (8, _) => vec![(FIRST & 0x7F | last, cut), WHOLE],
            _ => vec![WHOLE],
        };
        let kept = if down == 8 { OPENING } else { 0 };
        assert_eq!(found[0].answers, [kept, OPENING], "stopped at {cut}");
        assert_eq!(found[1].answers.last(), Some(&OPENING));
        for found in found {
            assert_eq!(found.words, words, "stopped at {cut}");
            answers_as(&found, cut, |t| {
                let bit = rises(8, cut.min(t - 1)).saturating_sub(1);
                low_after(25 * BIT, t, level(OPENING.into(), bit))
            });
        }
    }
}

/// `STOP` ends the peripheral's word at once and holds the data line, and `DATA` keeps the byte of the word before it,
/// not the bits so far. The next word may start at the same instant.
#[test]
fn a_stopped_word_leaves_the_byte_before_it_and_the_peripheral_idle() {
    let mut rig = Rig::<false>::new(Way::Peripheral.mode());
    rig.play(vec![select(SELECTED, true)]);
    rig.play(Way::Peripheral.word(START, FIRST));
    // The second word's bit 1, high, starts at 21.5 us.
    rig.write(SHIFTER + BYTE, SECOND.into(), 20 * BIT);
    let cut = 21 * BIT + HALF + 1;
    assert_eq!(rig.load(SHIFTER + STATUS, cut), 1);
    rig.write(SHIFTER + STOP, 0, cut);
    assert_eq!(rig.load(SHIFTER + STATUS, cut), 0);
    assert_eq!(rig.0.head(), None);
    assert_eq!(rig.load(SHIFTER + BYTE, 40 * BIT), OPENING.into());
    let edges = rig.line(DATA).edges();
    assert_eq!(edges.last(), Some(&(21 * BIT + HALF, High)));
    let edges = rig.line(CLOCK).edges();
    assert_eq!(edges.last(), Some(&(cut, Low)));
    // Two falls of the word before were taken: six more end the external model's word.
    rig.write(SHIFTER + BYTE, 0, 40 * BIT);
    rig.0.wake(ps(50 * BIT));
    assert_eq!(rig.words().last(), Some(&(0b10, 46 * BIT)));
}

// ---- a select in the middle of a running clock ----

/// Select rises at each cut of the first of two words, whose clock runs on: the falls after it count, and the answer
/// shows bit 0 from it on, then a bit at each rise. `last` as for [`cut_by_select`].
fn late_select(last: bool) {
    let sent = u32::from(FIRST) | u32::from(SECOND) << 8;
    for rise in cuts() {
        let found = both(|way| {
            let words = [way.word(START, FIRST), way.word(START + 8 * BIT, SECOND)];
            let mut parts = vec![vec![select(rise, true)], words.concat()];
            if last {
                parts.reverse();
            }
            parts.push(vec![select(30 * BIT, false)]);
            parts
        });
        // The falls before select's rise shift the words; a second one fits only where there were none.
        let missed = falls(16, rise);
        let word = |k: u64| {
            let from = missed + 8 * k;
            let bits = sent >> from & 0xFF;
            (from + 7 < 16).then(|| (bits.to_le_bytes()[0], edge(2 * (from + 7) + 1)))
        };
        let words: Vec<_> = (0..2).filter_map(word).collect();
        let answer = u32::from(OPENING) | u32::from(!words[0].0) << 8;
        let shown = |t: u64| {
            let up = rises(16, t - 1);
            if t <= rise || t > 30 * BIT {
                Low
            } else if up == rises(16, rise) {
                level(answer, 0)
            } else {
                // Rise `up - 1`, before which `up - 1 - missed` falls counted.
                level(answer, up - 1 - missed)
            }
        };
        let heard = |k: u64| {
            let bit = |i| u8::from(shown(edge(2 * (8 * k + i) + 1)) == High) << i;
            (0..8).map(bit).sum::<u8>()
        };
        for found in found {
            assert_eq!(found.words, words, "select at {rise}");
            assert_eq!(found.answers, [heard(0), heard(1)], "select at {rise}");
            answers_as(&found, rise, shown);
        }
    }
}

mod select_rises {
    use super::late_select;

    sim_test_support::test_each!(late_select; [before_the_chip_s_accesses = false, after_them = true]);
}

/// One write moves select and the clock together: a fall with select's rise doesn't count, one with its fall does.
#[test]
fn a_fall_counts_where_select_is_high_just_before_it() {
    fn check<const R: bool>() {
        let mut rig = Rig::<R>::new(Way::Writes.mode());
        let (high, both) = (1 << CLOCK | 1 << DATA, 1 << SELECT);
        let mut script = vec![pins(START, high, 0), pins(START + 1, both, 1 << CLOCK)];
        // Eight periods; select falls with the last fall.
        for k in 1..=8 {
            let clear = 1 << CLOCK | if k == 8 { both } else { 0 };
            script.push(pins(START + 10 * k, 1 << CLOCK, 0));
            script.push(pins(START + 10 * k + 5, 0, clear));
        }
        rig.play(script);
        assert_eq!(rig.words(), [(0xFF, START + 85)]);
        // Bits 0 and 1 of the opening are 1 and 0: no rise but the second period's moves the answer first.
        let edges = rig.line(ANSWER).edges();
        assert_eq!(edges[..2], [(START + 1, High), (START + 20, Low)]);
    }
    check::<false>();
    check::<true>();
}

// ---- clocks that host code drives ----

fn mhz(start: u64) -> Clock {
    Clock::new(Freq::from_hz(1_000_000).expect("1 MHz"), ps(start))
}

/// `count` periods of 1 MHz, high for the first half of each, the first rise at `start`.
fn periods(start: u64, count: u32) -> Digital {
    let half_bits = Freq::from_hz(2_000_000).expect("2 MHz");
    let one = core::num::NonZeroU32::MIN;
    let count = core::num::NonZeroU32::new(count);
    Digital::periodic(Clock::new(half_bits, ps(start)), one, one, count, Low)
}

/// An endless clock of 1 MHz from 10 us, high for the first half of each period. While select is low, the external
/// model has no wake-up; from select's rise at 1 000.2 us on, with the clock high, one per word: falls at 1 000.5 us +
/// `i`.
#[test]
fn an_endless_clock_costs_nothing_while_select_is_low_and_a_wake_up_per_word_else() {
    let one = core::num::NonZeroU32::MIN;
    let mut rig = Rig::<false>::new(0);
    let sent = u64::from(FIRST) | u64::from(SECOND) << 8;
    let data = Digital::bits(
        mhz(1_000 * BIT),
        one,
        Word::new(sent, 16).expect("16"),
        Low,
        Low,
    );
    rig.drive(CLOCK, Digital::clock(mhz(START)), 8 * BIT);
    rig.drive(DATA, data, 9 * BIT);
    assert_eq!(rig.0.head(), None);
    let rise = 1_000 * BIT + 200_000;
    rig.drive(SELECT, Digital::HIGH, rise);
    assert_eq!(rig.0.state().wakes, 0);
    // The answer goes to the word's end alone: its last rise, bit 7, high.
    let answer = rig.line(ANSWER).0.last().map(|change| change.1);
    let after = answer.map(|signal| signal.next_edge(ps(1_006 * BIT)));
    assert_eq!(after, Some(Some((ps(1_007 * BIT), High))));
    let after = answer.map(|signal| signal.next_edge(ps(1_007 * BIT)));
    assert_eq!(after, Some(None));
    rig.drive(SELECT, Digital::LOW, 1_024 * BIT);
    assert_eq!((rig.0.state().wakes, rig.0.head()), (3, None));
    let fall = |i| 1_000 * BIT + HALF + i * BIT;
    let words = [(FIRST, fall(7)), (SECOND, fall(15)), (0, fall(23))];
    assert_eq!(rig.words(), words);
    // The fall at 1 000.5 us took bit 0, so the rise at 1 001 us gives bit 1, 0; then 1, and 0.
    let edges = rig.line(ANSWER).edges();
    let first = [
        (rise, High),
        (1_001 * BIT, Low),
        (1_002 * BIT, High),
        (1_003 * BIT, Low),
    ];
    assert_eq!(edges[..4], first);
}

/// An endless clock, and select up before its first rise: the whole opening goes ahead on the clock, its last bit, high
/// after a low one, at the eighth rise, 17 us.
#[test]
fn an_endless_clock_carries_a_whole_word_from_its_first_rise() {
    let mut rig = Rig::<false>::new(0);
    rig.drive(CLOCK, Digital::clock(mhz(START)), BIT);
    rig.drive(SELECT, Digital::HIGH, SELECTED);
    let edges = [
        (SELECTED, High),
        (11 * BIT, Low),
        (12 * BIT, High),
        (13 * BIT, Low),
        (15 * BIT, High),
        (16 * BIT, Low),
        (17 * BIT, High),
    ];
    rig.0.wake(ps(17 * BIT));
    assert_eq!(rig.line(ANSWER).edges()[..7], edges);
}

/// A line that changes bit by bit on a clock known ahead: each fall takes the level just before it, though the line
/// changed again since. The peripheral takes the answer so, and the external model the data line.
#[test]
fn a_line_given_bit_by_bit_is_read_on_a_clock_known_ahead() {
    let give = |rig: &mut Rig<false>, line| {
        for bit in 0..8 {
            let level = level(FIRST.into(), bit);
            rig.drive(line, level.into(), edge(2 * bit));
        }
    };
    let mut rig = Rig::<false>::new(Way::Peripheral.mode());
    rig.write(SHIFTER + BYTE, 0, START);
    give(&mut rig, ANSWER);
    assert_eq!(rig.load(SHIFTER + BYTE, 18 * BIT), FIRST.into());
    let mut rig = Rig::<false>::new(0);
    rig.drive(SELECT, Digital::HIGH, SELECTED);
    rig.drive(CLOCK, periods(edge(0), 8), START);
    give(&mut rig, DATA);
    rig.0.wake(ps(18 * BIT));
    assert_eq!(rig.words(), [(FIRST, 18 * BIT)]);
    assert_eq!(rig.0.state().wakes, 1);
}

/// Select and the data line rise together, 1 us before the first rise of a clock known ahead, which host code holds
/// low at 11.7 us: the answer keeps the level it has there, bit 1's low, in either order of the reactions.
#[test]
fn the_answer_keeps_its_level_where_select_and_data_rose_together() {
    fn check<const R: bool>() {
        let mut rig = Rig::<R>::new(0);
        rig.drive(CLOCK, periods(START, 8), 8 * BIT);
        rig.0.advance(ps(9 * BIT));
        rig.0.drive(|b| {
            for line in [SELECT, DATA] {
                b.host.set(line, PAD.drive(Digital::HIGH));
            }
        });
        rig.drive(CLOCK, Digital::LOW, 11 * BIT + 700_000);
        assert_eq!((rig.words(), rig.0.head()), (vec![], None));
        let edges = [(9 * BIT, High), (11 * BIT, Low)];
        assert_eq!(rig.line(ANSWER).edges(), edges);
    }
    check::<false>();
    check::<true>();
}

/// A clock of 5 periods ends within the word: the answer stops at its last rise, bit 4, low, though bit 5 is high. The
/// next clock's 3 periods from 20 us end the word.
#[test]
fn the_answer_stops_at_the_last_rise_of_a_clock_that_ends_within_a_word() {
    let mut rig = Rig::<false>::new(0);
    rig.drive(DATA, Digital::HIGH, BIT);
    rig.drive(SELECT, Digital::HIGH, SELECTED);
    rig.drive(CLOCK, periods(START, 5), 8 * BIT);
    assert_eq!(rig.0.head(), None);
    rig.drive(CLOCK, periods(20 * BIT, 3), 18 * BIT);
    rig.0.wake(ps(100 * BIT));
    assert_eq!(rig.words(), [(0xFF, 22 * BIT + HALF)]);
    assert_eq!(rig.0.state().wakes, 1);
    let edges = [
        (SELECTED, High),
        (11 * BIT, Low),
        (12 * BIT, High),
        (13 * BIT, Low),
        (20 * BIT, High),
        (21 * BIT, Low),
        (22 * BIT, High),
    ];
    assert_eq!(rig.line(ANSWER).edges(), edges);
}

/// While select is low the external model releases the answer line, so that a pull-up of host code's, from 1 us, makes
/// it high. Select is high from 2 to 5 us, and the clock has two periods of 3 us, with rises at 1 and 4 us and falls at
/// 2.5 and 5.5 us. From 2 us on the model drives bit 0, high; the fall at 2.5 us takes it, and the rise at 4 us gives
/// bit 1, low; at 5 us the line is the pull-up's again.
#[test]
fn the_external_model_releases_the_answer_line_while_select_is_low() {
    let one = core::num::NonZeroU32::MIN;
    let rate = Freq::from_hz(2_000_000).expect("2 MHz");
    let (half, two) = (one.saturating_add(2), one.saturating_add(1));
    let clock = Digital::periodic(Clock::new(rate, ps(BIT)), half, half, Some(two), Low);
    let mut rig = Rig::<false>::new(0);
    rig.drive(CLOCK, clock, HALF);
    rig.0.advance(ps(BIT));
    rig.0.drive(|b| b.host.set(ANSWER, PAD.release(Pull::Up)));
    rig.drive(SELECT, Digital::HIGH, 2 * BIT);
    rig.drive(SELECT, Digital::LOW, 5 * BIT);
    let edges = [(BIT, High), (4 * BIT, Low), (5 * BIT, High)];
    assert_eq!(rig.line(ANSWER).edges(), edges);
    assert_eq!(rig.words(), []);
}

/// A clock given as the bits of a word, a bit per us from 10 us, with rises at bits 0, 2, 6, 8, 10, 14, 16, and 18 and
/// falls at 1, 4, 7, 9, 13, 15, 17, and 19. The data line holds each bit up to its fall and the other level from there
/// on. The external model wakes at each rise and at the last fall.
#[test]
fn a_clock_given_as_the_bits_of_a_word_gets_a_bit_at_each_rise() {
    let one = core::num::NonZeroU32::MIN;
    let bits = |ones: &[u32]| {
        let word = ones.iter().map(|bit| 1 << bit).sum();
        Digital::bits(mhz(START), one, Word::new(word, 20).expect("20"), Low, Low)
    };
    let mut rig = Rig::<false>::new(0);
    rig.drive(SELECT, Digital::HIGH, SELECTED);
    // Just before the falls: 1 0 1 0 1 1 0 1, the first word.
    rig.drive(DATA, bits(&[0, 4, 6, 9, 12, 14, 17, 18]), 7 * BIT);
    rig.drive(
        CLOCK,
        bits(&[0, 2, 3, 6, 8, 10, 11, 12, 14, 16, 18]),
        8 * BIT,
    );
    rig.0.wake(ps(100 * BIT));
    assert_eq!(rig.words(), [(FIRST, 29 * BIT)]);
    assert_eq!((rig.0.state().wakes, rig.0.head()), (9, None));
    let edges = [
        (SELECTED, High),
        (12 * BIT, Low),
        (16 * BIT, High),
        (18 * BIT, Low),
        (24 * BIT, High),
        (26 * BIT, Low),
        (28 * BIT, High),
    ];
    assert_eq!(rig.line(ANSWER).edges(), edges);
}

// ---- the peripheral's registers ----

/// `STATUS` and `DATA` around a word's last fall, 18 us; a write of `DATA` takes the lowest byte alone, and does nothing
/// while busy; writes of `STATUS` do nothing; one that isn't a word is a bus fault.
#[test]
fn the_registers_tell_the_word_and_its_end() {
    let mut rig = Rig::<false>::new(Way::Peripheral.mode());
    rig.play(vec![select(SELECTED, true)]);
    rig.write(SHIFTER + STATUS, 1, 6 * BIT);
    assert_eq!(rig.load(SHIFTER + STATUS, 6 * BIT), 0);
    rig.write(SHIFTER + BYTE, 0xFFFF_FF00 | u32::from(FIRST), START);
    rig.write(SHIFTER + BYTE, SECOND.into(), START + 1);
    let end = 18 * BIT;
    let read = |rig: &mut Rig<false>, t| [BYTE, STATUS, STOP].map(|at| rig.load(SHIFTER + at, t));
    assert_eq!(read(&mut rig, START + 1), [0, 1, 0]);
    assert_eq!(read(&mut rig, end - 1), [0, 1, 0]);
    assert_eq!(read(&mut rig, end), [OPENING.into(), 0, 0]);
    let half = Transfer::new(SHIFTER + BYTE, Width::W16).expect("a halfword");
    let fault = rig.0.write(half, 0, || ps(end)).err();
    assert_eq!(fault, Some(BusFault::new()));
    assert_eq!((rig.words(), rig.0.head()), (vec![(FIRST, end)], None));
}

/// The peripheral over bytes of the test's: a wake-up before the byte's end changes nothing, and the one at its end
/// stores the byte, 0 from an answer line that stays low. A read of the model gives its bytes, as a load does.
#[test]
fn a_wake_up_before_the_byte_s_end_changes_nothing() {
    let (mut sender, mut bytes, mut slot) = (Sender::default(), [0xFF; 12], None);
    let mut view = View::with_wake(&mut bytes, &mut slot);
    let word = |offset, t| Access::new(offset, Width::W32, ps(t));
    assert_eq!(sender.write(&mut view, 0, word(STOP, 0), 0), Ok(()));
    assert_eq!(sender.write(&mut view, 0, word(BYTE, START), 1), Ok(()));
    assert_eq!(view.wake(), Some(ps(18 * BIT)));
    for (t, byte, busy) in [(18 * BIT - 1, u32::MAX, 1), (18 * BIT, 0, 0)] {
        sender.wake(&mut view, ps(t));
        assert_eq!(sender.read(&mut view, 0, word(BYTE, t)), Ok(byte));
        assert_eq!(sender.read(&mut view, 0, word(STATUS, t)), Ok(busy));
    }
}

// ---- allocations ----

/// An exchange both ways allocates nothing once warm (coding-guidelines.md, "Runtime hygiene").
#[test]
fn an_exchange_allocates_nothing() {
    for way in [Way::Peripheral, Way::Writes] {
        let mut rig = Rig::<false>::new(way.mode());
        rig.0.state_mut().scope.on = false;
        let frame = |k: u64| {
            let at = 100 * BIT * k;
            let mut script = vec![select(at, true)];
            script.extend(way.word(at + BIT, FIRST));
            script.push(select(at + 20 * BIT, false));
            // The chip's own bytes are the test's.
            script.retain(|act| !matches!(act.1, Act::Keep | Act::Fetch));
            script
        };
        rig.play(frame(1));
        let frames: Vec<Script> = (2..12).map(frame).collect();
        let exchange = |rig: &mut Rig<false>, script: &Script| {
            for &(t, act) in script {
                match act {
                    Act::Write(addr, value) => rig.write(addr, value, t),
                    _ => drop(rig.load(PORT[0] + IDR, t)),
                }
            }
        };
        assert_eq!(
            allocations(|| frames.iter().for_each(|script| exchange(&mut rig, script))),
            0
        );
        assert_eq!(rig.words().last(), Some(&(FIRST, 1_109 * BIT)));
    }
}
