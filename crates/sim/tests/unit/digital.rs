//! `Digital` and the counts of its rises (specs/architecture/signals.md, "Digital signals"), against a list of every
//! tick: the test lists each tick of a form by its definition, with its instant, its exact value rounded up, and the
//! level from it on, and lays the levels out picosecond by picosecond; the levels, the edges, the rises, and the counts
//! of `Edges` are read off that list.

use core::num::{NonZeroU32, NonZeroU64};

use sim::signal::{Change, Digital, Edges, Level, Rises, Word};
use sim::time::{Clock, CycleAt, Freq, Instant};

/// Picoseconds per second.
const TICKS: u128 = 1_000_000_000_000;
/// The last picosecond of the lists.
const END: u64 = 260;

/// The instant of `ps` picoseconds.
const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// A number above 0.
fn n(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).expect("not 0")
}

/// The clock of `hz` whose edge 0 falls at `anchor` ps.
fn clock(hz: u64, anchor: u64) -> Clock {
    Clock::new(Freq::from_hz(hz).expect("a frequency"), ps(anchor))
}

/// The instant of tick `k` of the grid of `hz` from `anchor` ps, `k` of `per` parts of its period: rounded up.
fn tick(hz: u64, anchor: u64, k: u64, per: u64) -> u64 {
    let exact = (u128::from(k) * TICKS).div_ceil(u128::from(hz) * u128::from(per));
    anchor + u64::try_from(exact).expect("a short list")
}

/// A signal by its definition: the level before its first tick, each tick through [`END`] with the level from it on, in
/// order, and the instants of its rises.
struct Listed {
    name: String,
    signal: Digital,
    first: Level,
    ticks: Vec<(u64, Level)>,
    rises: Vec<u64>,
}

impl Listed {
    /// The signal whose tick `k` is at `at(k)` with the level `level(k)`, none from the first `None` on.
    fn of(
        name: String,
        signal: Digital,
        first: Level,
        at: impl Fn(u64) -> u64,
        level: impl Fn(u64) -> Option<Level>,
    ) -> Self {
        let ticks: Vec<_> = (0..)
            .map_while(|k| level(k).map(|level| (at(k), level)))
            .take_while(|&(at, _)| at <= END)
            .collect();
        let mut before = first;
        let mut rises = Vec::new();
        for &(at, level) in &ticks {
            if (before, level) == (Level::Low, Level::High) {
                rises.push(at);
            }
            before = level;
        }
        Self {
            name,
            signal,
            first,
            ticks,
            rises,
        }
    }

    /// The level from each picosecond on, through [`END`].
    fn levels(&self) -> Vec<Level> {
        let mut levels = vec![self.first; usize::try_from(END).expect("short") + 1];
        for &(at, level) in &self.ticks {
            levels[usize::try_from(at).expect("short")..].fill(level);
        }
        levels
    }

    /// The rises after `from` and at or before `to`.
    fn rises_in(&self, from: u64, to: u64) -> Vec<u64> {
        let within = |&&at: &&u64| from < at && at <= to;
        self.rises.iter().filter(within).copied().collect()
    }
}

/// The two levels.
const BOTH: [Level; 2] = [Level::Low, Level::High];

/// The levels, each held.
fn holds() -> Vec<Listed> {
    BOTH.map(|level| {
        let name = format!("hold {level:?}");
        Listed::of(name, Digital::hold(level), level, |_| 0, |_| None)
    })
    .into()
}

/// Endless clocks, their rises at each edge and their falls half a period later: slow ones, and those of periods of 1
/// ps to 2 ps, where a fall may round up to the instant of the next rise.
fn clocks() -> Vec<Listed> {
    let mut all = Vec::new();
    for hz in [
        7_000_000_000,
        160_000_000_000,
        300_000_000_000,
        500_000_000_000,
        600_000_000_000,
        700_000_000_000,
        970_000_000_000,
        1_000_000_000_000,
    ] {
        for anchor in [0, 40] {
            all.push(Listed::of(
                format!("clock of {hz} Hz from {anchor}"),
                Digital::clock(clock(hz, anchor)),
                Level::Low,
                move |k| tick(hz, anchor, k, 2),
                |k| Some(Level::from(k % 2 == 0)),
            ));
        }
    }
    all
}

/// The level from tick `k` on of `periods` periods of `period` ticks, the first `active` of each away from `idle`.
fn periodic_at(k: u64, (active, period): (u32, u64), periods: Option<u32>, idle: Level) -> Level {
    let left = periods.is_none_or(|periods| k / period < u64::from(periods));
    if left && k % period < u64::from(active) {
        !idle
    } else {
        idle
    }
}

/// The level of bit `bit` of the word `(bits, len)`, and `then` after the last.
fn bit_at(bit: u64, (bits, len): (u64, u8), then: Level) -> Level {
    if bit < u64::from(len) {
        Level::from(bits >> bit & 1 == 1)
    } else {
        then
    }
}

/// Pulses of one cycle, and trains of periods, ended and endless, from each idle level.
fn periodics() -> Vec<Listed> {
    let mut all = Vec::new();
    for (hz, anchor) in [(300_000_000_000, 40), (1_000_000_000_000, 0)] {
        for edge in [0, 5] {
            all.push(Listed::of(
                format!("pulse of {hz} Hz from {anchor} at {edge}"),
                Digital::pulse(clock(hz, anchor), CycleAt::new(edge)),
                Level::Low,
                move |k| tick(hz, anchor, edge + k, 1),
                |k| (k < 2).then_some(Level::from(k == 0)),
            ));
        }
        for (active, rest, periods) in [
            (1, 1, Some(1)),
            (2, 3, Some(4)),
            (3, 1, None),
            (1, 2, Some(3)),
            (1, 1, None),
        ] {
            for idle in BOTH {
                let period = u64::from(active + rest);
                all.push(Listed::of(
                    format!("{periods:?} periods of {active} and {rest} of {hz} Hz, idle {idle:?}"),
                    Digital::periodic(clock(hz, anchor), n(active), n(rest), periods.map(n), idle),
                    idle,
                    move |k| tick(hz, anchor, k, 1),
                    move |k| Some(periodic_at(k, (active, period), periods, idle)),
                ));
            }
        }
    }
    all
}

/// Words of bits, between each pair of levels: a bit pattern longer than its word among them, and words of 64 bits.
fn words() -> Vec<Listed> {
    let mut all = Vec::new();
    for (bits, len, per_bit) in [
        (0b1011_0010, 8, 2),
        (0, 5, 1),
        (0b111, 3, 3),
        (1, 1, 1),
        (0b1_1110, 4, 1),
        (u64::MAX, 64, 1),
        (0x8000_0000_0000_0001, 64, 1),
        (0xA5A5_0FF0_1234_5679, 64, 1),
    ] {
        for before in BOTH {
            for then in BOTH {
                let (hz, anchor) = (300_000_000_000, 40);
                let word = Word::new(bits, len).expect("1 to 64 bits");
                all.push(Listed::of(
                    format!(
                        "{len} bits of {bits:#b}, {per_bit} ticks each, {before:?} to {then:?}"
                    ),
                    Digital::bits(clock(hz, anchor), n(per_bit), word, before, then),
                    before,
                    move |k| tick(hz, anchor, k, 1),
                    move |k| Some(bit_at(k / u64::from(per_bit), (bits, len), then)),
                ));
            }
        }
    }
    all
}

/// The two levels and the next edge at each picosecond, for every form: an edge is where the level from a picosecond on
/// differs from that of the one before it. Past the list's end the next edge isn't looked at.
fn check_levels(all: &[Listed]) {
    for listed in all {
        let (levels, signal, name) = (listed.levels(), listed.signal, &listed.name);
        let mut before = listed.first;
        let mut edges = Vec::new();
        for (at, &level) in (0..).zip(&levels) {
            assert_eq!(signal.level_before(ps(at)), before, "{name}: before {at}");
            assert_eq!(signal.level_from(ps(at)), level, "{name}: from {at}");
            if level != before {
                edges.push((at, level));
            }
            before = level;
        }
        for t in 0..END {
            let next = edges.iter().find(|&&(at, _)| at > t);
            let edge = signal.next_edge(ps(t)).filter(|&(at, _)| at <= ps(END));
            assert_eq!(
                edge,
                next.map(|&(at, level)| (ps(at), level)),
                "{name}: the edge after {t}"
            );
        }
    }
}

#[test]
fn the_levels_and_the_edges_of_levels_and_clocks_are_those_of_the_listed_ticks() {
    check_levels(&holds());
    check_levels(&clocks());
}

#[test]
fn the_levels_and_the_edges_of_periods_are_those_of_the_listed_ticks() {
    check_levels(&periodics());
}

#[test]
fn the_levels_and_the_edges_of_words_are_those_of_the_listed_ticks() {
    check_levels(&words());
}

/// `rises`: none for a level, a clock whose edges are the listed rises for a periodic signal, as many as its periods or
/// endless, and none that fits for the bits of a word.
#[test]
fn the_rises_are_the_edges_of_a_clock_for_every_periodic_signal() {
    for listed in holds() {
        assert_eq!(listed.signal.rises(), Rises::None, "{}", listed.name);
    }
    for listed in words() {
        assert_eq!(listed.signal.rises(), Rises::Irregular, "{}", listed.name);
    }
    for listed in clocks().into_iter().chain(periodics()) {
        let Rises::Clock { clock, count } = listed.signal.rises() else {
            panic!("{}: a clock", listed.name);
        };
        let count = count.map_or(u64::MAX, |count| u64::from(count.get()));
        let edges: Vec<u64> = (0..count)
            .map_while(|k| clock.edge(CycleAt::new(k)))
            .map(Instant::as_ps)
            .take_while(|&at| at <= END)
            .collect();
        assert_eq!(edges, listed.rises, "{}", listed.name);
    }
    let mhz48 = clock(48_000_000, 17);
    let whole = Rises::Clock {
        clock: mhz48,
        count: None,
    };
    assert_eq!(Digital::clock(mhz48).rises(), whole);
}

/// `count`, `at`, and `every` of `edges` from `from` on against the rises `counted`, its whole count's instants through
/// [`END`], those before `from` with no instant any more.
fn check_edges(edges: &Edges, counted: &[u64], from: u64, name: &str) {
    for t in (from..END).step_by(7) {
        let count = counted.iter().filter(|&&at| at <= t).count();
        assert_eq!(edges.count(ps(t)), count as u64, "{name}: count at {t}");
        for k in [1, 3] {
            let next = (count / k + 1) * k;
            let every = edges.every(NonZeroU64::new(k as u64).expect("not 0"), ps(t));
            assert_eq!(
                every.filter(|&at| at <= ps(END)),
                counted.get(next - 1).map(|&at| ps(at)),
                "{name}: every {k} after {t}"
            );
        }
    }
    assert_eq!(edges.at(0), None, "{name}: edge 0");
    for (m, &at) in (1..).zip(counted) {
        let instant = (at > from).then_some(ps(at));
        assert_eq!(edges.at(m), instant, "{name}: edge {m}");
    }
    let past = edges.at(counted.len() as u64 + 1);
    assert!(past.is_none_or(|at| at > ps(END)), "{name}: past the list");
}

/// `Edges` of every form counts the listed rises after its start.
fn check_counts(all: &[Listed]) {
    for listed in all {
        for start in [0, 39, 40, 57, 200] {
            let edges = Edges::new(listed.signal, ps(start));
            let counted = listed.rises_in(start, END);
            check_edges(
                &edges,
                &counted,
                start,
                &format!("{} from {start}", listed.name),
            );
        }
    }
}

#[test]
fn edges_count_the_listed_rises_of_levels_and_clocks() {
    check_counts(&holds());
    check_counts(&clocks());
}

#[test]
fn edges_count_the_listed_rises_of_periods() {
    check_counts(&periodics());
}

#[test]
fn edges_count_the_listed_rises_of_words() {
    check_counts(&words());
}

/// The most rises of a word: 64 bits of 0 and 1 in turn, the lowest 1, a bit per ps from 40 ps on, and a high after the
/// last bit, which is 0. Rise `m`, from 1 on, is at 38 + 2 `m` ps, the 33rd and last at 104 ps, the word's end.
#[test]
fn a_word_of_the_most_rises_counts_each_and_the_one_at_its_end() {
    let word = Word::new(0x5555_5555_5555_5555, 64).expect("64 bits");
    let signal = Digital::bits(
        clock(1_000_000_000_000, 40),
        n(1),
        word,
        Level::Low,
        Level::High,
    );
    let edges = Edges::new(signal, ps(0));
    for m in 1..=33 {
        assert_eq!(edges.at(m), Some(ps(38 + 2 * m)), "rise {m}");
        assert_eq!(
            (edges.count(ps(37 + 2 * m)), edges.count(ps(38 + 2 * m))),
            (m - 1, m)
        );
    }
    assert_eq!((edges.at(34), edges.at(35)), (None, None));
    // Long past the word's end.
    assert_eq!(edges.count(ps(1_000_000)), 33);
}

/// A change between two signals at instants on and off their ticks: `Edges` goes on with the rises of the one after it
/// that lie after its instant, and a jump of the level at the change is none; `Change::edge` is that jump, from the
/// level the signal before has from the instant on.
#[test]
fn a_change_between_every_two_forms_counts_the_rises_and_gives_the_jump() {
    let mut all = holds();
    all.extend(clocks().into_iter().skip(5).step_by(4));
    all.extend(periodics().into_iter().skip(1).step_by(5));
    all.extend(words().into_iter().step_by(7));
    let levels: Vec<_> = all.iter().map(Listed::levels).collect();
    for (before, from) in all.iter().zip(&levels) {
        for (after, to) in all.iter().zip(&levels) {
            for at in [40, 51, 60] {
                let name = format!("{} to {} at {at}", before.name, after.name);
                let change = Change {
                    at: ps(at),
                    before: before.signal,
                    after: after.signal,
                };
                let k = usize::try_from(at).expect("short");
                let jump = (from[k] != to[k]).then_some(to[k]);
                assert_eq!(change.edge(), jump, "{name}");
                let mut edges = Edges::new(before.signal, ps(30));
                edges.change(change);
                let mut counted = before.rises_in(30, at);
                counted.extend(after.rises_in(at, END));
                check_edges(&edges, &counted, at, &name);
            }
        }
    }
}

/// A switch of clocks with a jump of the level: 100 GHz from 40 ps falls at 95 ps, and 50 GHz from 95 ps rises there. At
/// 97 ps the line jumps from low to high: an edge for an edge input, and no rise for a count, which has 100 GHz's rises
/// at 50 to 90 ps and goes on with 50 GHz's at 115 ps.
#[test]
fn a_switch_of_clocks_that_jumps_is_an_edge_and_no_rise() {
    let (before, after) = (
        Digital::clock(clock(100_000_000_000, 40)),
        Digital::clock(clock(50_000_000_000, 95)),
    );
    let change = Change {
        at: ps(97),
        before,
        after,
    };
    assert_eq!(change.edge(), Some(Level::High));
    let mut edges = Edges::new(before, ps(40));
    edges.change(change);
    assert_eq!(edges.count(ps(97)), 5);
    assert_eq!((edges.count(ps(114)), edges.at(6)), (5, Some(ps(115))));
}

/// An edge of the signal before the change at its very instant counts, and its level is the one the change starts from; a
/// rise of the signal after it at that instant is an edge of the change and isn't counted.
#[test]
fn an_edge_at_the_change_s_instant_is_the_old_signal_s_for_a_count() {
    let rising = Digital::pulse(clock(100_000_000_000, 50), CycleAt::ZERO);
    let at = |before, after| Change {
        at: ps(50),
        before,
        after,
    };
    for (change, edge, count) in [
        (at(rising, Digital::HIGH), None, 1),
        (at(rising, Digital::LOW), Some(Level::Low), 1),
        (at(Digital::LOW, rising), Some(Level::High), 0),
    ] {
        let mut edges = Edges::new(change.before, ps(0));
        edges.change(change);
        assert_eq!((change.edge(), edges.count(ps(300))), (edge, count));
    }
}

/// A clock of 450 GHz, a period of 2 2/9 ps: a fall lies at least 1 ps after its rise, so each of them shows, also
/// where the rise is rounded up by more than half a period's fraction.
#[test]
fn a_clock_of_a_period_little_above_2_ps_shows_every_edge() {
    let hz = 450_000_000_000;
    check_levels(&[Listed::of(
        "clock of 450 GHz".into(),
        Digital::clock(clock(hz, 0)),
        Level::Low,
        |k| tick(hz, 0, k, 2),
        |k| Some(Level::from(k % 2 == 0)),
    )]);
}

/// A clock of 1 THz less 1 Hz, a period of 1 + 1/D ps with D = 10^12 - 1: its edge n is at n + n/D ps, and its fall half
/// a period, a little over 1/2 ps, later. Edge 0 falls at 1 ps. From edge 1 on, an edge rounds up by nearly 1 ps, its
/// fall to the same instant: low, until edge (D + 1)/2 = 5 * 10^11, which rounds up by less than half a period. From
/// there each fall rounds up to the next rise: high, until edge D, exactly at 10^12 ps, whose fall is at 10^12 + 1 and
/// whose next edge rounds up to 10^12 + 2 with a fall at that instant.
#[test]
fn a_clock_whose_falls_round_up_keeps_its_level() {
    let signal = Digital::clock(clock(999_999_999_999, 0));
    let (half, whole) = (500_000_000_000, 1_000_000_000_000);
    let edges = [
        (0, 1, Level::Low),
        (1, half + 1, Level::High),
        (half, half + 1, Level::High),
        (half + 1, whole + 1, Level::Low),
        (whole, whole + 1, Level::Low),
        (whole + 1, whole + half + 1, Level::High),
    ];
    for (t, at, level) in edges {
        assert_eq!(signal.next_edge(ps(t)), Some((ps(at), level)), "{t}");
        assert_eq!(signal.level_from(ps(at)), level, "{t}");
        assert_eq!(signal.level_before(ps(at)), !level, "{t}");
    }
}

/// Near the last instant: levels and counts there, an edge past it none, a tick past the ticks' numbers none.
#[test]
fn a_signal_ends_at_the_last_instant() {
    let late = u64::MAX - 5;
    let signal = Digital::clock(clock(250_000_000_000, late));
    // Rises at the 5th picosecond before the last and at the last but one, a fall between them.
    assert_eq!(signal.next_edge(ps(late)), Some((ps(late + 2), Level::Low)));
    assert_eq!(signal.level_from(Instant::MAX), Level::High);
    assert_eq!(signal.next_edge(Instant::MAX), None);
    assert_eq!(signal.next_edge(ps(u64::MAX - 1)), None);
    let edges = Edges::new(signal, ps(0));
    assert_eq!((edges.count(Instant::MAX), edges.at(3)), (2, None));
    // 2^64 - 1 is 7 past a multiple of 8: the last whole period starts at 2^64 - 8 and is active for 3 ticks.
    let endless = Digital::periodic(clock(1_000_000_000_000, 0), n(3), n(5), None, Level::Low);
    let start = u64::MAX - 7;
    assert_eq!(
        endless.next_edge(ps(start)),
        Some((ps(start + 3), Level::Low))
    );
    assert_eq!(endless.next_edge(ps(start + 3)), None);
}

/// A clock of no edge with an instant, 1 Hz numbered from its last edge, has the level before it for ever, in every
/// form made of it, and no rise.
#[test]
fn a_signal_on_a_clock_of_no_edge_keeps_its_first_level() {
    let none = clock(1, 0).renumbered(CycleAt::new(u64::MAX));
    let word = Word::new(1, 1).expect("one bit");
    for signal in [
        Digital::clock(none),
        Digital::pulse(none, CycleAt::ZERO),
        Digital::periodic(none, n(1), n(1), None, Level::Low),
        Digital::bits(none, n(1), word, Level::Low, Level::High),
    ] {
        for t in [ps(0), ps(1), Instant::MAX] {
            let levels = (signal.level_before(t), signal.level_from(t));
            assert_eq!(levels, (Level::Low, Level::Low), "{signal:?}");
            assert_eq!(signal.next_edge(t), None, "{signal:?}");
        }
        let edges = Edges::new(signal, ps(0));
        assert_eq!((edges.count(Instant::MAX), edges.at(1)), (0, None));
    }
}

/// A word keeps its lowest bits: bits past its length make no other word; a length of 0 or past 64 is none.
#[test]
fn a_word_is_its_lowest_bits() {
    assert_eq!(Word::new(0b1111_0101, 4), Word::new(0b0101, 4));
    assert_ne!(Word::new(0b0101, 4), Word::new(0b0101, 5));
    assert!(Word::new(u64::MAX, 64).is_some());
    assert_eq!([0, 65, 255].map(|len| Word::new(1, len)), [None; 3]);
}

/// A clock whose period is past the range: high from its edge 0, with no fall.
#[test]
fn a_clock_of_a_period_past_the_range_stays_high() {
    let slow = clock(1, 5).divided(NonZeroU64::MAX, CycleAt::ZERO);
    let signal = Digital::clock(slow);
    assert_eq!(signal.next_edge(ps(0)), Some((ps(5), Level::High)));
    assert_eq!(signal.next_edge(ps(5)), None);
    assert_eq!(signal.level_from(ps(u64::MAX)), Level::High);
}

/// A signal is as small as a cache line: a delivery copies one.
#[test]
fn a_signal_is_64_bytes() {
    assert_eq!(size_of::<Digital>(), 64);
}
