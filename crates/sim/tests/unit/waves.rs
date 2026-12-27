//! The waves of a delivery (specs/architecture/signals.md, "The delivery in waves"): each holds the connections whose
//! output an operation set and no other, on a chip of 43 connections, whose waves are one word, and on one of 90, whose
//! waves are more; in two orders of the list, which change no result. Three targets in a ring, each a producer into the
//! next: a write turns lines over, and each connection's reaction turns over the lines a test gives it. The expected
//! changes and the counts of what the bus asked are worked out by hand.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Shape, Target,
    Transfer, View, Width,
};
use sim::signal::{Change, Input, Level, Output};
use sim::time::Instant;
use sim_test_support::allocations;

/// The most connections of a chip here, and the connections from each of the three targets: of the chip of 43; of one of
/// 90, whose second range crosses the end of its set's first word; and of another of 90, whose second target has 85, more
/// than a set of a target's outputs has bits.
const MOST: usize = 90;
const FIRSTS: [[usize; 4]; 3] = [[0, 20, 35, 43], [0, 50, 80, 90], [0, 3, 88, 90]];

/// The three targets, 0x100 apart, the first at 0x100.
const fn base(target: usize) -> u32 {
    [0x100, 0x200, 0x300][target]
}

/// The producer of line `k`, `S` the chip's row of [`FIRSTS`].
const fn producer<const S: usize>(k: usize) -> usize {
    if k < FIRSTS[S][1] {
        0
    } else if k < FIRSTS[S][2] {
        1
    } else {
        2
    }
}

/// Two lines that an operation turns over, one after the other: the same one twice is set, and back at its level;
/// [`NONE`] is no line.
type Turns = (usize, usize);

/// Past every line.
const NONE: usize = 0xFF;

/// The chip's state: line `k`, its input, how often the bus reached that input, the lines that its reaction turns over
/// at its first run, and the instants and levels of its changes.
#[derive(Clone, Debug, PartialEq)]
struct Ring {
    lines: [Output<Level>; MOST],
    inputs: [Input<Level>; MOST],
    reached: [u32; MOST],
    turns: [Option<Turns>; MOST],
    seen: [[Option<Change<Level>>; 2]; MOST],
}

impl Ring {
    /// Turns the lines of `turns` over.
    fn turn(&mut self, (a, b): Turns) {
        for k in [a, b] {
            if let Some(line) = self.lines.get_mut(k) {
                line.set(!line.value());
            }
        }
    }
}

/// A register whose write turns two lines over, the value's low byte and the next one.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

/// The chip of [`FIRSTS`]' row `S`, each target's connections in the lines' order, or backwards.
struct Wired<const S: usize, const BACKWARDS: bool>;

/// Line `K`, from its producer into the next target.
struct Line<const K: usize>;

impl<const S: usize, const BACKWARDS: bool, const K: usize> Connect<Wired<S, BACKWARDS>>
    for Line<K>
{
    type Value = Level;
    const FROM: Option<u32> = Some(base(producer::<S>(K)));
    const TO: Option<u32> = Some(base((producer::<S>(K) + 1) % 3));
    const OUTPUT: fn(&Ring) -> &Output<Level> = |r| &r.lines[K];
    const INPUT: fn(&mut Ring) -> &mut Input<Level> = |r| {
        r.reached[K] += 1;
        &mut r.inputs[K]
    };
    const REACTION: fn(&mut Ring, &mut View<'_>, Change<Level>) = |r, _, change| {
        let seen = &mut r.seen[K];
        *seen = [Some(change), seen[0]];
        if let Some(turns) = r.turns[K].take() {
            r.turn(turns);
        }
    };
}

/// The connections of the lines `$k`.
macro_rules! lines {
    ($($k:literal)*) => { [$(Connection::of::<Line<$k>>()),*] };
}

impl<const S: usize, const BACKWARDS: bool> Wired<S, BACKWARDS> {
    /// Every line's connection.
    const ALL: [Connection<Self>; MOST] = lines!(
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29
        30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59
        60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89
    );
    /// The same in the list's order, each producer's range turned where `BACKWARDS`.
    const ORDERED: [Connection<Self>; MOST] = {
        let (mut list, mut k) = (Self::ALL, 0);
        while BACKWARDS && k < FIRSTS[S][3] {
            let from = producer::<S>(k);
            list[k] = Self::ALL[FIRSTS[S][from] + FIRSTS[S][from + 1] - 1 - k];
            k += 1;
        }
        list
    };
    /// Target `N`.
    const fn target<const N: usize>() -> Target<Ring> {
        Target {
            base: base(N),
            shape: Shape::of::<Regs>(),
            read: |_, view, access| sim::memory::read(&mut Regs, view, access),
            write: |ring, _, _, value| {
                let [a, b, ..] = value.to_le_bytes();
                ring.turn((a.into(), b.into()));
                Ok(())
            },
        }
    }
}

impl<const S: usize, const BACKWARDS: bool> Chip for Wired<S, BACKWARDS> {
    type State = Ring;
    const TARGETS: &'static [Target<Ring>] = &[
        Self::target::<0>(),
        Self::target::<1>(),
        Self::target::<2>(),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = Self::ORDERED.split_at(FIRSTS[S][3]).0;
}

fn at(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The register of target `n`.
fn register(n: usize) -> Transfer {
    Transfer::new(base(n), Width::W32).expect("an aligned word")
}

/// The bus with every line low, whose reactions turn over the lines that `turns` gives, by the line they react to.
fn ring<const S: usize, const BACKWARDS: bool>(
    turns: &[(usize, Turns)],
) -> Bus<Wired<S, BACKWARDS>> {
    let mut bus = Bus::new(Ring {
        lines: [Output::new(Level::Low); MOST],
        inputs: [Input::new(Level::Low); MOST],
        reached: [0; MOST],
        turns: [None; MOST],
        seen: [[None; 2]; MOST],
    });
    let state: &mut Ring = bus.state_mut();
    state.reached = [0; MOST];
    for &(k, lines) in turns {
        state.turns[k] = Some(lines);
    }
    bus
}

/// The write of the first target's register at 10 ps that turns the lines `a` and `b` over.
fn write<C: Chip<State = Ring>>(bus: &mut Bus<C>, (a, b): Turns) {
    let value = u32::try_from(a | b << 8).expect("two bytes");
    assert_eq!(bus.write(register(0), value, || at(10)), Ok(None));
}

/// The lines that changed, with how often each did.
fn changed(ring: &Ring) -> Vec<(usize, usize)> {
    let count = |seen: &[Option<_>; 2]| seen.iter().flatten().count();
    let counts = ring.seen.iter().map(count).enumerate();
    counts.filter(|&(_, n)| n > 0).collect()
}

/// Four waves on the chip `S`, in one order of the list, from a write that turns the first target's first and last lines:
/// - the first one's reaction turns the second target's first line and its fifteenth, on the larger chip the last of the
///   set's first word but 13 and the first of its second; the last one's sets the second line, and sets it back;
/// - the second target's first line sets the third's last, and sets it back; its fifteenth turns the third's first and
///   last;
/// - the third's last turns the first target's first line back and its third, and its first none;
/// - these two turn none.
fn round<const S: usize, const BACKWARDS: bool>() -> Ring {
    let [first, second, third, past] = FIRSTS[S];
    let mut bus = ring::<S, BACKWARDS>(&[
        (first, (second, second + 14)),
        (second - 1, (second + 1, second + 1)),
        (second, (past - 1, past - 1)),
        (second + 14, (third, past - 1)),
        (past - 1, (first, first + 2)),
    ]);
    write(&mut bus, (first, second - 1));
    bus.state().clone()
}

/// Checks [`round`]'s result on the chip `S`.
fn round_holds<const S: usize>() {
    let [first, second, third, past] = FIRSTS[S];
    let ring = round::<S, false>();
    let lines = [
        (first, 2),
        (first + 2, 1),
        (second - 1, 1),
        (second, 1),
        (second + 14, 1),
        (third, 1),
        (past - 1, 1),
    ];
    assert_eq!(changed(&ring), lines);
    let up = Change {
        at: at(10),
        before: Level::Low,
        after: Level::High,
    };
    let down = Change {
        at: at(10),
        before: Level::High,
        after: Level::Low,
    };
    assert_eq!(ring.seen[first], [Some(down), Some(up)]);
    assert_eq!(ring.seen[past - 1], [Some(up), None]);
    // The bus reaches an input once to ask whether its output was set, after each callback and reaction of its producer;
    // once more to commit it, where it was; and once more for the change, where it changed.
    let asked = |k: usize| match producer::<S>(k) {
        // The write, and the reaction to the third target's last line and to its first.
        0 => 1 + 2,
        // The reactions to the first target's lines: two of the first wave, two of the last.
        1 => 2 + 2,
        // Those to the second target's two.
        _ => 2,
    };
    for k in 0..past {
        let changes = ring.seen[k].iter().flatten().count();
        // Set and set back: a commit that changes nothing.
        let back = usize::from(k == second + 1);
        let reached = asked(k) + 2 * changes + back;
        assert_eq!(ring.reached[k] as usize, reached, "line {k}");
    }
    // Backwards, the same changes, inputs, and counts.
    assert_eq!(round::<S, true>(), ring);
}

#[test]
fn a_wave_of_one_word_holds_the_connections_whose_output_was_set() {
    round_holds::<0>();
}

#[test]
fn a_wave_of_more_words_holds_the_connections_whose_output_was_set() {
    round_holds::<1>();
}

/// Each line of the second target alone, and with the next: the wave holds exactly them, across the end of the set's
/// first word too, and past a target's 64th line.
fn each_line_alone<const S: usize>() {
    let [_, second, third, _] = FIRSTS[S];
    for k in second..third {
        for next in [None, Some(k + 1).filter(|&next| next < third)] {
            let mut bus = ring::<S, false>(&[(0, (k, next.unwrap_or(NONE)))]);
            write(&mut bus, (0, NONE));
            let lines = [Some(0), Some(k), next];
            let expected: Vec<_> = lines.into_iter().flatten().map(|k| (k, 1)).collect();
            assert_eq!(changed(bus.state()), expected, "{k} {next:?}");
        }
    }
}

#[test]
fn each_line_of_a_target_is_delivered_alone_in_one_word() {
    each_line_alone::<0>();
}

#[test]
fn each_line_of_a_target_is_delivered_alone_across_words() {
    each_line_alone::<1>();
}

#[test]
fn each_line_of_a_target_of_more_than_64_is_delivered_alone() {
    each_line_alone::<2>();
}

/// Two lines of one target 64 apart, which share a bit of its set, one of them set: only that one changes. The bus asks each
/// line of the target once, after the reaction; the wave commits both, and the one that it didn't set changes nothing.
#[test]
fn a_line_that_shares_its_bit_with_one_that_was_set_does_not_change() {
    let second = FIRSTS[2][1];
    for (set, other) in [(second + 5, second + 69), (second + 69, second + 5)] {
        let mut bus = ring::<2, false>(&[(0, (set, NONE))]);
        write(&mut bus, (0, NONE));
        assert_eq!(changed(bus.state()), [(0, 1), (set, 1)]);
        // Asked, committed, and read by the reaction; asked and committed; asked.
        let reached = [set, other, second + 6].map(|k| bus.state().reached[k]);
        assert_eq!(reached, [3, 2, 1]);
    }
}

/// An access that sets no output asks once and delivers nothing, and host code's drive delivers along every connection.
#[test]
fn a_read_delivers_nothing_and_a_drive_along_every_connection() {
    let mut bus = ring::<1, false>(&[]);
    assert_eq!(bus.read(register(0), || at(5)), Ok((0, None)));
    let asked: Vec<_> = (0..MOST).map(|k| u32::from(k < 50)).collect();
    assert_eq!(bus.state().reached[..], asked[..]);
    bus.drive(|ring| ring.lines.iter_mut().for_each(|line| line.set(Level::High)));
    assert_eq!(changed(bus.state()).len(), MOST);
}

/// The waves of either size allocate nothing (coding-guidelines.md, "Runtime hygiene").
#[test]
fn waves_of_either_size_allocate_nothing() {
    let (mut small, mut large) = (ring::<0, false>(&[]), ring::<1, false>(&[]));
    let counted = allocations(|| {
        for _ in 0..100 {
            // The first line of each target turns the next one's.
            for (k, next) in [(0, 20), (20, 35), (35, 0)] {
                small.state_mut().turns[k] = Some((next, NONE));
            }
            for (k, next) in [(0, 50), (50, 80), (80, 0)] {
                large.state_mut().turns[k] = Some((next, NONE));
            }
            write(&mut small, (0, 3));
            write(&mut large, (0, 3));
        }
    });
    assert_eq!(counted, 0);
    assert!(small.state().seen[3][1].is_some() && large.state().seen[3][1].is_some());
}
