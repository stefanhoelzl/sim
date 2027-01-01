//! The keyboard (`sim_model_bench::keyboard`) on a [`board`] of its own: keys by a list, two keys on one column, two
//! rows at once, a bouncing key, the play line, a row that carries a clock, and changes of the rows, play, and the list
//! at one instant. Every expected column and count of wake-ups is worked out by hand from the keyboard's rules, or by a
//! reference that looks at every picosecond; none is taken from a run.
//!
//! Each script runs with the board's connections in both orders, and with the lines that change at one instant set in
//! one wave, one after the other, and one after the other backward: all six give the same.

use sim::memory::Bus;
use sim::signal::{Digital, Level, MicroVolts, Pad, PadOutput, Pull, Waveform};
use sim::time::{Clock, Freq, Instant, SimDuration};
use sim_model_bench::keyboard::KeyChange;
use sim_test_support::allocations;

mod board;

use crate::gpio::desk::{PAD, THRESHOLD, VDD};
use board::{BOARD, Desk, LINES, PLAY};

const HIGH: Digital = Digital::HIGH;
const LOW: Digital = Digital::LOW;

/// A microsecond in ps.
const US: u64 = 1_000_000;

fn ps(t: u64) -> Instant {
    Instant::from_ps(t)
}

/// The key of `row` and `column` goes down or up, `after` ps from the start of the list.
const fn key(after: u64, row: u8, column: u8, down: bool) -> KeyChange {
    KeyChange {
        after: SimDuration::from_ps(after),
        row,
        column,
        down,
    }
}

// ---- a script, and what comes of it ----

/// What host code sets at an instant in ps, by line; the instants rise.
type Script<'a> = &'a [(u64, &'a [(usize, Digital)])];

/// How host code sets the lines of one instant.
#[derive(Clone, Copy, Debug)]
enum Set {
    Together,
    InTurn,
    Backward,
}

/// The columns that are high, a bit each, from each instant at which they change on, and the keyboard's wake-ups.
#[derive(Debug, PartialEq)]
struct Found {
    columns: Vec<(u64, u8)>,
    wakes: u32,
}

const RELEASED: PadOutput = PAD.release(Pull::None);

fn desk<const R: bool>(keys: &'static [KeyChange], host: &[PadOutput; LINES]) -> Bus<Desk<R>> {
    Bus::new(Desk::new(keys, host))
}

/// Host code drives `lines` at `t`, in one wave.
fn drive<const R: bool>(bus: &mut Bus<Desk<R>>, t: u64, lines: &[(usize, Digital)]) {
    bus.wake(ps(t));
    bus.advance(ps(t));
    bus.drive(|b| {
        for &(line, signal) in lines {
            b.host.set(line, PAD.drive(signal));
        }
    });
}

fn run<const R: bool>(keys: &'static [KeyChange], script: Script<'_>, set: Set, end: u64) -> Found {
    let mut bus = desk::<R>(keys, &[RELEASED; LINES]);
    for &(t, lines) in script {
        match set {
            Set::Together => drive(&mut bus, t, lines),
            Set::InTurn => lines.chunks(1).for_each(|line| drive(&mut bus, t, line)),
            Set::Backward => lines.rchunks(1).for_each(|line| drive(&mut bus, t, line)),
        }
    }
    bus.wake(ps(end));
    Found {
        columns: changes(&bus.state().scope.seen),
        wakes: bus.state().wakes,
    }
}

/// The changes of the columns: of those at one instant the last one, and only where it differs from the one before.
fn changes(seen: &[(u64, u8)]) -> Vec<(u64, u8)> {
    let mut out: Vec<(u64, u8)> = Vec::new();
    for group in seen.chunk_by(|a, b| a.0 == b.0) {
        let last = group[group.len() - 1];
        if out.last().map_or(0, |change| change.1) != last.1 {
            out.push(last);
        }
    }
    out
}

/// What comes of `script` up to `end`, the same in every order.
fn found(keys: &'static [KeyChange], script: Script<'_>, end: u64) -> Found {
    let first = run::<false>(keys, script, Set::Together, end);
    for set in [Set::Together, Set::InTurn, Set::Backward] {
        assert_eq!(run::<false>(keys, script, set, end), first, "{set:?}");
        assert_eq!(run::<true>(keys, script, set, end), first, "{set:?}");
    }
    first
}

/// Checks the columns and the wake-ups of `script`, all of it over by 1 ms.
fn check(keys: &'static [KeyChange], script: Script<'_>, columns: &[(u64, u8)], wakes: u32) {
    let columns = columns.to_vec();
    let end = 1_000 * US;
    assert_eq!(found(keys, script, end), Found { columns, wakes });
}

// ---- keys ----

/// Column 2 on row 0, down 5 us after the start and up at 9 us; play rises at 10 us. On row 1 it shows nothing.
#[test]
fn a_key_passes_its_row_s_high_while_it_is_down() {
    const KEYS: &[KeyChange] = &[key(5 * US, 0, 2, true), key(9 * US, 0, 2, false)];
    let play = (10 * US, &[(PLAY, HIGH)][..]);
    let high = [(15 * US, 0b100), (19 * US, 0)];
    check(KEYS, &[(US, &[(0, HIGH)]), play], &high, 2);
    check(KEYS, &[(US, &[(1, HIGH)]), play], &[], 2);
    // The row goes high while the key is down, at 16 us, and low again at 17 us: no wake-up.
    let rows = [
        play,
        (16 * US, &[(0, HIGH)][..]),
        (17 * US, &[(0, LOW)][..]),
    ];
    check(KEYS, &rows, &[(16 * US, 0b100), (17 * US, 0)], 2);
}

/// A key at every crossing in turn, 24 of them, with every row high: each shows its own column for 1 us.
#[test]
fn each_key_has_its_row_and_its_column() {
    const KEYS: [KeyChange; 48] = {
        let mut keys = [key(0, 0, 0, false); 48];
        let mut n = 0;
        while n < 24 {
            let (k, down) = (2 * n as usize, 2 * n as u64 * US);
            keys[k] = key(down, n / 6, n % 6, true);
            keys[k + 1] = key(down + US, n / 6, n % 6, false);
            n += 1;
        }
        keys
    };
    const LIST: &[KeyChange] = &KEYS;
    for row in 0..4 {
        // From 0.5 us on, key n is down from 0.5 + 2 n us to 0.5 + 2 n + 1 us; the row's are the keys 6 row to 6 row + 5.
        let start = US / 2;
        let keys = (0..6).flat_map(|column| {
            let down = start + 2 * (6 * row as u64 + column) * US;
            [(down, 1 << column), (down + US, 0)]
        });
        let script: Script<'_> = &[(100, &[(row, HIGH)]), (start, &[(PLAY, HIGH)])];
        // The entry at the start takes no wake-up.
        check(LIST, script, &keys.collect::<Vec<_>>(), 47);
    }
}

/// Column 3 on the rows 1 and 2, down at 1 and 2 us and up at 3 and 4 us after play's rise at 10 us: with both rows
/// high it is high while either key is down.
#[test]
fn two_keys_on_one_column_and_two_rows_high_at_once() {
    const KEYS: &[KeyChange] = &[
        key(US, 1, 3, true),
        key(2 * US, 2, 3, true),
        key(2 * US, 2, 0, true),
        key(3 * US, 1, 3, false),
        key(4 * US, 2, 3, false),
    ];
    let play = (10 * US, &[(PLAY, HIGH)][..]);
    let both: Script<'_> = &[(US, &[(1, HIGH), (2, HIGH)]), play];
    check(
        KEYS,
        both,
        &[(11 * US, 0b1000), (12 * US, 0b1001), (14 * US, 1)],
        4,
    );
    let one = [(11 * US, 0b1000), (13 * US, 0)];
    check(KEYS, &[(US, &[(1, HIGH)]), play], &one, 4);
    let two = [(12 * US, 0b1001), (14 * US, 1)];
    check(KEYS, &[(US, &[(2, HIGH)]), play], &two, 4);
    // Row 1 gives way to row 2 at 12.5 us in one step: column 3 stays high, and column 0 joins it.
    let step = (12 * US + US / 2, &[(1, LOW), (2, HIGH)][..]);
    let steps = [
        (11 * US, 0b1000),
        (12 * US + US / 2, 0b1001),
        (14 * US, 0b0001),
    ];
    check(KEYS, &[(US, &[(1, HIGH)]), play, step], &steps, 4);
}

/// A key that bounces 1 ns apart, and the changes of one instant, of which the last one counts: one wake-up per instant.
#[test]
fn a_bouncing_key_shows_each_bounce_with_one_wake_up_per_instant() {
    const KEYS: &[KeyChange] = &[
        key(US, 3, 5, true),
        key(US + 1_000, 3, 5, false),
        key(US + 2_000, 3, 5, true),
        key(US + 3_000, 3, 5, false),
        key(US + 3_000, 3, 5, true),
        key(US + 3_001, 3, 5, true),
        key(2 * US, 3, 5, false),
    ];
    let script: Script<'_> = &[(100, &[(3, HIGH)]), (US, &[(PLAY, HIGH)])];
    let bounces = [
        (2 * US, 0x20),
        (2 * US + 1_000, 0),
        (2 * US + 2_000, 0x20),
        (3 * US, 0),
    ];
    check(KEYS, script, &bounces, 6);
}

/// K5's list and its scans: the entries of scan n, 2 to 8, lie half a millisecond before it, and from n ms on row
/// (n - 1) % 4 alone is high. The scans 2, 5, 6, and 7 read the columns 3, 5, 1 and 4, and 0; the list wakes the
/// keyboard once at each of its 6 instants.
#[test]
fn k5_s_list_shows_its_keys_at_each_scan_with_6_wake_ups() {
    const MS: u64 = 1_000 * US;
    const fn at(scan: u64, row: u8, column: u8, down: bool) -> KeyChange {
        key((2 * scan - 1) * MS / 2, row, column, down)
    }
    const KEYS: &[KeyChange] = &[
        at(2, 1, 3, true),
        at(4, 1, 3, false),
        at(5, 0, 5, true),
        at(6, 1, 1, true),
        at(6, 1, 4, true),
        at(6, 2, 0, true),
        at(7, 3, 4, true),
        at(8, 0, 5, false),
        at(8, 1, 1, false),
        at(8, 1, 4, false),
        at(8, 2, 0, false),
        at(8, 3, 4, false),
    ];
    let script: Script<'_> = &[
        (MS, &[(PLAY, HIGH)]),
        (2 * MS, &[(0, HIGH)]),
        (3 * MS, &[(0, LOW), (1, HIGH)]),
        (4 * MS, &[(1, LOW), (2, HIGH)]),
        (5 * MS, &[(2, LOW), (3, HIGH)]),
        (6 * MS, &[(3, LOW), (0, HIGH)]),
        (7 * MS, &[(0, LOW), (1, HIGH)]),
        (8 * MS, &[(1, LOW), (2, HIGH)]),
        (9 * MS, &[(2, LOW), (3, HIGH)]),
    ];
    let columns = vec![
        (3 * MS, 0x08),
        (4 * MS, 0),
        (6 * MS, 0x20),
        (7 * MS, 0x12),
        (8 * MS, 0x01),
        (8 * MS + MS / 2, 0),
    ];
    assert_eq!(found(KEYS, script, 20 * MS), Found { columns, wakes: 6 });
}

// ---- play ----

/// Two keys of row 0, from 1 us to 5 us and from 3 us on.
const TWO: &[KeyChange] = &[
    key(US, 0, 0, true),
    key(3 * US, 0, 1, true),
    key(5 * US, 0, 0, false),
];

/// Play rises at 10 us, falls at 12 us within the list, and rises at 20 us: the list starts again, with every key up.
/// Play high a second time at 21.5 us starts nothing. It falls after the list's end at 30 us, which lets go of the key
/// that the list leaves down.
#[test]
fn play_s_fall_lets_go_of_every_key_and_its_next_rise_starts_the_list_again() {
    let script: Script<'_> = &[
        (US, &[(0, HIGH)]),
        (10 * US, &[(PLAY, HIGH)]),
        (12 * US, &[(PLAY, LOW)]),
        (20 * US, &[(PLAY, HIGH)]),
        (21 * US + US / 2, &[(PLAY, HIGH)]),
        (30 * US, &[(PLAY, LOW)]),
    ];
    let columns = [
        (11 * US, 1),
        (12 * US, 0),
        (21 * US, 1),
        (23 * US, 3),
        (25 * US, 2),
        (30 * US, 0),
    ];
    check(TWO, script, &columns, 4);
}

/// Play falls and rises again at one instant, 12 us, in two waves: the list starts anew there.
#[test]
fn a_fall_and_a_rise_of_play_at_one_instant_start_the_list_again() {
    fn check<const R: bool>() {
        let mut bus = desk::<R>(TWO, &[RELEASED; LINES]);
        for (t, line, signal) in [
            (US, 0, HIGH),
            (10 * US, PLAY, HIGH),
            (12 * US, PLAY, LOW),
            (12 * US, PLAY, HIGH),
        ] {
            drive(&mut bus, t, &[(line, signal)]);
        }
        bus.wake(ps(16 * US));
        let columns = [(11 * US, 1), (12 * US, 0), (13 * US, 1), (15 * US, 3)];
        assert_eq!(changes(&bus.state().scope.seen), columns);
    }
    check::<false>();
    check::<true>();
}

/// A play line that is high from reset on made no rise, so it starts nothing, until it falls and rises. One with an edge
/// ahead starts nothing at that edge: play holds a level between its changes.
#[test]
fn only_a_change_of_play_to_high_starts_the_list() {
    let mut host = [RELEASED; LINES];
    host[0] = PAD.drive(HIGH);
    host[PLAY] = PAD.drive(HIGH);
    let mut bus = desk::<false>(TWO, &host);
    assert_eq!(bus.head(), None);
    drive(&mut bus, 10 * US, &[(PLAY, LOW)]);
    drive(&mut bus, 11 * US, &[(PLAY, HIGH)]);
    bus.wake(ps(12 * US));
    assert_eq!(changes(&bus.state().scope.seen), [(12 * US, 1)]);

    let ahead: Script<'_> = &[(US, &[(0, HIGH)]), (2 * US, &[(PLAY, mhz(3 * US))])];
    check(TWO, ahead, &[], 0);
}

// ---- a row that carries a clock ----

/// An endless clock of 1 MHz, high for the first half of each period, its first rise at `start`.
fn mhz(start: u64) -> Digital {
    Digital::clock(Clock::new(
        Freq::from_hz(1_000_000).expect("1 MHz"),
        ps(start),
    ))
}

/// Row 0 carries a clock with rises at 1 us, 2 us, and so on. Play rises at 10 us, and the key is down from 12.25 us to
/// 14.25 us: the column follows the clock meanwhile, with a wake-up at each of its edges, 12.5, 13, 13.5, and 14 us, and
/// two at the list's. Before and after, and for the key of row 1, the clock wakes nothing.
#[test]
fn a_row_s_clock_shows_while_its_key_is_down_and_costs_nothing_else() {
    const QUARTER: u64 = US / 4;
    const KEYS: &[KeyChange] = &[
        key(2 * US + QUARTER, 0, 4, true),
        key(4 * US + QUARTER, 0, 4, false),
        key(6 * US, 1, 4, true),
    ];
    let script: Script<'_> = &[(US / 2, &[(0, mhz(US))]), (10 * US, &[(PLAY, HIGH)])];
    let columns = [
        (49 * QUARTER, 0x10),
        (50 * QUARTER, 0),
        (52 * QUARTER, 0x10),
        (54 * QUARTER, 0),
        (56 * QUARTER, 0x10),
        (57 * QUARTER, 0),
    ];
    check(KEYS, script, &columns, 7);
}

/// The key goes down 1 ps before, at, and 1 ps after the clock's rise at 13 us, and up so at its fall at 14.5 us.
#[test]
fn a_key_and_its_row_s_clock_change_around_one_instant() {
    const DOWN: u64 = 3 * US;
    const UP: u64 = 4 * US + US / 2;
    const KEYS: [&[KeyChange]; 3] = [
        &[key(DOWN - 1, 0, 0, true), key(UP - 1, 0, 0, false)],
        &[key(DOWN, 0, 0, true), key(UP, 0, 0, false)],
        &[key(DOWN + 1, 0, 0, true), key(UP + 1, 0, 0, false)],
    ];
    let script: Script<'_> = &[(US / 2, &[(0, mhz(US))]), (10 * US, &[(PLAY, HIGH)])];
    let middle = [(13 * US + US / 2, 0), (14 * US, 1)];
    let fall = 14 * US + US / 2;
    // The wake-ups: the list's two, and the clock's edges that no change of the list meets while the key is down.
    for (keys, rise, fall, wakes) in [
        (KEYS[0], 13 * US, fall - 1, 5),
        (KEYS[1], 13 * US, fall, 4),
        (KEYS[2], 13 * US + 1, fall, 5),
    ] {
        check(
            keys,
            script,
            &[&[(rise, 1)], &middle[..], &[(fall, 0)]].concat(),
            wakes,
        );
    }
}

// ---- changes at one instant ----

/// A key of row 1 and column 4, down 10 us after the start and up at 20 us.
const MEET: &[KeyChange] = &[key(10 * US, 1, 4, true), key(20 * US, 1, 4, false)];
/// Play's rise, and the two changes that follow it.
const START: u64 = 5 * US;
const DOWN: u64 = START + 10 * US;
const UP: u64 = START + 20 * US;

/// The row and play change 1 ps before, at, and 1 ps after a change of the list. The column is high from the later of
/// the row's rise and the key's going down to the earliest of the row's fall, the key's going up, and play's fall.
#[test]
fn rows_play_and_the_list_change_around_one_instant() {
    let play = (START, &[(PLAY, HIGH)][..]);
    let row = (US, &[(1, HIGH)][..]);
    let high = |from: u64, to: u64| {
        if from < to {
            vec![(from, 0x10), (to, 0)]
        } else {
            vec![]
        }
    };
    for shift in [-1, 0, 1] {
        let near = |t: u64| t.saturating_add_signed(shift);
        // The row rises and falls with the key.
        let script: Script<'_> = &[play, (near(DOWN), &[(1, HIGH)]), (near(UP), &[(1, LOW)])];
        check(
            MEET,
            script,
            &high(DOWN.max(near(DOWN)), UP.min(near(UP))),
            2,
        );
        // Play falls around the key's going down, and around its going up. A fall before a change saves its wake-up.
        let fall: Script<'_> = &[row, play, (near(DOWN), &[(PLAY, LOW)])];
        let saved = u32::from(shift < 0);
        check(MEET, fall, &high(DOWN, near(DOWN)), 1 - saved);
        let fall: Script<'_> = &[row, play, (near(UP), &[(PLAY, LOW)])];
        check(MEET, fall, &high(DOWN, UP.min(near(UP))), 2 - saved);
        // The row and play change together there: the row's rise shows for as long as play is high, not at all.
        let both: Script<'_> = &[play, (near(DOWN), &[(1, HIGH), (PLAY, LOW)])];
        check(MEET, both, &[], 1 - saved);
        // Play rises again with the row's rise, where the first run's key would go down.
        let again = near(DOWN);
        let script: Script<'_> = &[
            play,
            (DOWN - US, &[(PLAY, LOW)]),
            (again, &[(1, HIGH), (PLAY, HIGH)]),
        ];
        check(MEET, script, &high(again + 10 * US, again + 20 * US), 2);
    }
}

/// A change of the list at its very start counts from play's rise on, with the row's rise at the same instant.
#[test]
fn a_change_at_the_list_s_start_counts_at_play_s_rise() {
    const KEYS: &[KeyChange] = &[key(0, 2, 1, true), key(US, 2, 1, false)];
    let script: Script<'_> = &[(START, &[(2, HIGH), (PLAY, HIGH)])];
    check(KEYS, script, &[(START, 2), (START + US, 0)], 1);
}

// ---- the pads ----

/// A column that no key makes high is released, so the board's pull and its supply decide; a high has the keyboard's
/// supply. A row that is high on 1.2 V, under the keyboard's threshold of 1.65 V, reads as low.
#[test]
fn a_column_is_driven_high_or_released_and_a_weak_row_is_low() {
    let weak = Pad::new(MicroVolts::from_mv(1_200), THRESHOLD);
    let mut bus = desk::<false>(TWO, &[RELEASED; LINES]);
    let column = |bus: &Bus<Desk<false>>| {
        let net = &bus.state().columns[0];
        (net.signal(), net.supply())
    };
    bus.advance(ps(US));
    bus.drive(|b| b.host.set(0, weak.drive(HIGH)));
    drive(&mut bus, 10 * US, &[(PLAY, HIGH)]);
    bus.wake(ps(12 * US));
    assert_eq!(column(&bus), (Waveform::Digital(LOW), BOARD));
    drive(&mut bus, 12 * US, &[(0, HIGH)]);
    assert_eq!(column(&bus), (Waveform::Digital(HIGH), VDD));
    bus.wake(ps(15 * US));
    assert_eq!(column(&bus), (Waveform::Digital(LOW), BOARD));
}

// ---- against a reference that looks at every picosecond ----

/// The next number of a xorshift generator.
const fn random(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// Lists of 24 random changes, 0 to 5 ps apart, so that they meet each other, and the lines' changes, often.
static LISTS: [[KeyChange; 24]; 8] = {
    let mut lists = [[key(0, 0, 0, false); 24]; 8];
    let (mut state, mut n) = (0x9E37_79B9_7F4A_7C15, 0);
    while n < 8 * 24 {
        let before = if n % 24 == 0 {
            0
        } else {
            lists[n / 24][n % 24 - 1].after.as_ps()
        };
        let r = random(&mut state).to_le_bytes();
        lists[n / 24][n % 24] = key(before + r[0] as u64 % 6, r[1] % 4, r[2] % 6, r[4] & 1 == 1);
        n += 1;
    }
    lists
};

/// The end of each random script in ps.
const END: u64 = 400;

/// A script of random changes: at a third of the instants one to three lines change, a row to a level or to a clock with
/// a period of 4 to 10 ps, play to a level.
fn script(state: &mut u64) -> Vec<(u64, Vec<(usize, Digital)>)> {
    let periods = [4, 5, 8, 10];
    let mut out = Vec::new();
    for t in 1..END - 50 {
        let r = random(state);
        if !r.is_multiple_of(3) {
            continue;
        }
        let mut lines = Vec::new();
        for k in 0..=(r >> 8) % 3 {
            let r = random(state);
            // Play alone in one of ten, so that lists often come to their end.
            let line = if r.is_multiple_of(10) {
                PLAY
            } else {
                (r >> 8) as usize % PLAY
            };
            let signal = match r >> 16 & 7 {
                0 | 1 if line != PLAY => {
                    let period = periods[(r >> 24) as usize % 4];
                    let rate = Freq::from_hz(1_000_000_000_000 / period).expect("a rate");
                    Digital::clock(Clock::new(rate, ps(t + (r >> 32) % 8)))
                }
                level => Level::from(level % 2 == 1).into(),
            };
            if k == 0 || lines.iter().all(|&(other, _)| other != line) {
                lines.push((line, signal));
            }
        }
        out.push((t, lines));
    }
    out
}

/// What the rules give, by a look at every picosecond: the columns from `t` on by the rows, play, and the list as they
/// are from `t` on, and a wake-up at `t` where the list changes a key there, or a row whose key was down has an edge that
/// its signal told ahead.
fn reference(keys: &[KeyChange], script: &[(u64, Vec<(usize, Digital)>)]) -> Found {
    let (mut lines, mut start, mut shown) = ([LOW; LINES], None, 0);
    let (mut columns, mut wakes) = (Vec::new(), 0);
    let down = |start: Option<u64>, t: u64, row: usize| {
        let listed = keys.iter().filter(|key| {
            usize::from(key.row) == row && start.is_some_and(|start| start + key.after.as_ps() <= t)
        });
        listed.fold(0_u8, |all, key| {
            all & !(1 << key.column) | u8::from(key.down) << key.column
        })
    };
    let rows = |lines: &[Digital; LINES], start, t| {
        let high = (0..4).filter(|&row| lines[row].level_from(ps(t)) == Level::High);
        high.fold(0, |all, row| all | down(start, t, row))
    };
    for t in 1..=END {
        let listed = keys
            .iter()
            .any(|key| start.is_some_and(|s| s < t && s + key.after.as_ps() == t));
        let edge = (0..4).any(|row| {
            let next = lines[row].next_edge(ps(t - 1)).map(|edge| edge.0);
            down(start, t - 1, row) != 0 && next == Some(ps(t))
        });
        wakes += u32::from(listed || edge);
        let changes = script.iter().filter(|change| change.0 == t);
        for &(line, signal) in changes.flat_map(|change| &change.1) {
            if line == PLAY && lines[PLAY] != signal {
                start = (signal == HIGH).then_some(t);
            }
            lines[line] = signal;
        }
        let now = rows(&lines, start, t);
        if now != shown {
            columns.push((t, now));
            shown = now;
        }
    }
    Found { columns, wakes }
}

/// Checks the list `n` against the reference on four random scripts.
fn against_the_reference(n: usize) {
    let mut state = 0x2545_F491_4F6C_DD1D + n as u64;
    let mut shown = 0;
    for _ in 0..4 {
        let script = script(&mut state);
        let expected = reference(&LISTS[n], &script);
        let borrowed: Vec<(u64, &[(usize, Digital)])> =
            script.iter().map(|(t, lines)| (*t, &lines[..])).collect();
        assert_eq!(found(&LISTS[n], &borrowed, END), expected);
        shown += expected.columns.len();
    }
    assert!(shown > 40, "the scripts show keys: {shown} changes");
}

#[test]
fn random_lists_and_lines_agree_with_the_reference() {
    for n in 0..4 {
        against_the_reference(n);
    }
}

#[test]
fn more_random_lists_and_lines_agree_with_the_reference() {
    for n in 4..8 {
        against_the_reference(n);
    }
}

// ---- no allocation ----

/// Runs of the list, with a row that changes and one that carries a clock: once to warm, then none allocates.
#[test]
fn a_warmed_run_of_the_list_allocates_nothing() {
    let mut bus = desk::<false>(TWO, &[RELEASED; LINES]);
    let mut play = |start: u64| {
        for (t, line, signal) in [
            (0, 0, mhz(start)),
            (US, PLAY, HIGH),
            (5 * US, 0, HIGH),
            (7 * US, 0, LOW),
            (8 * US, PLAY, LOW),
        ] {
            drive(&mut bus, start + t, &[(line, signal)]);
        }
        bus.state().wakes
    };
    let warm = play(US);
    let mut wakes = 0;
    let counted = allocations(|| wakes = play(20 * US));
    assert_eq!((counted, wakes), (0, 2 * warm));
}
