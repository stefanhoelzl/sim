//! `Analog`, and the one edge that a pad makes of it (specs/architecture/pads.md): against a brute force that looks at
//! every picosecond of short ramps, and by hand at the largest voltages and instants.

use sim::signal::{Analog, Digital, Level, MicroVolts, Pad, Waveform};
use sim::time::{Instant, SimDuration};

use Level::{High, Low};

/// The instant of `ps` picoseconds.
const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The voltage of `uv` microvolts.
const fn uv(uv: u32) -> MicroVolts {
    MicroVolts::from_uv(uv)
}

/// The ramp between two voltages in microvolts, from `start` on, `length` long, in ps.
const fn ramp(from: u32, to: u32, start: u64, length: u64) -> Analog {
    Analog::ramp(uv(from), uv(to), ps(start), SimDuration::from_ps(length))
}

/// The signal that a pad of the threshold `threshold` in microvolts reads where it drives `voltage` itself.
fn read(voltage: Analog, threshold: u32) -> Digital {
    let mut pad = Pad::new(MicroVolts::ZERO, uv(threshold));
    pad.reads_own(&pad.drive_voltage(voltage), ps(0));
    pad.signal()
}

// ---- every picosecond of short ramps ----

/// The starts and the lengths of the ramps, and the last instant looked at, past the end of each.
const STARTS: [u64; 2] = [0, 5];
const LENGTHS: core::ops::Range<u64> = 0..12;
const END: u64 = 20;

/// The voltages and the thresholds, 0 to 7 µV.
const VOLTAGES: core::ops::Range<u32> = 0..8;

/// The voltage of a ramp from `t` on, by its definition: it moves by a whole microvolt at the first picosecond at which
/// the exact line has moved by as much, found one microvolt after the other.
fn moved(from: u32, to: u32, (start, length): (u64, u64), t: u64) -> u32 {
    if t < start {
        return from;
    }
    if t - start >= length {
        return to;
    }
    let (mut voltage, mut steps) = (from, 0);
    // The next microvolt is reached where passed / length is steps + 1 parts of the whole move.
    while u64::from(from.abs_diff(to)) * (t - start) >= (steps + 1) * length {
        voltage = if to > from { voltage + 1 } else { voltage - 1 };
        steps += 1;
    }
    voltage
}

/// Every ramp from `from` microvolts: its voltage at each picosecond, and its signal over each threshold.
fn check(from: u32) {
    for to in VOLTAGES {
        for (start, length) in STARTS
            .into_iter()
            .flat_map(|s| LENGTHS.map(move |l| (s, l)))
        {
            let voltage = ramp(from, to, start, length);
            let list: Vec<u32> = (0..=END)
                .map(|t| moved(from, to, (start, length), t))
                .collect();
            let found: Vec<u32> = (0..=END).map(|t| voltage.at(ps(t)).as_uv()).collect();
            assert_eq!(found, list, "{voltage:?}");
            for threshold in VOLTAGES {
                check_signal(voltage, from, threshold, &list);
            }
        }
    }
}

/// The signal of `voltage` over `threshold` is high exactly where the voltage, `from` before instant 0 and `list` from
/// each picosecond on, is above it, and the edge it tells ahead is its next change of level.
fn check_signal(voltage: Analog, from: u32, threshold: u32, list: &[u32]) {
    let signal = read(voltage, threshold);
    let level = |voltage: u32| Level::from(voltage > threshold);
    assert_eq!(signal.level_before(ps(0)), level(from), "{voltage:?}");
    let mut next = None;
    let pairs: Vec<_> = (1..=END).zip(list.windows(2)).collect();
    for &(t, pair) in pairs.iter().rev() {
        let (before, after) = (level(pair[0]), level(pair[1]));
        assert_eq!(signal.level_from(ps(t)), after, "{voltage:?}: {t}");
        assert_eq!(signal.next_edge(ps(t)), next, "{voltage:?}: {t}");
        if before != after {
            next = Some((ps(t), after));
        }
    }
    assert_eq!(signal.level_from(ps(0)), level(list[0]), "{voltage:?}");
    assert_eq!(signal.next_edge(ps(0)), next, "{voltage:?}");
}

sim_test_support::test_each!(check; [
    from_0 = 0, from_1 = 1, from_2 = 2, from_3 = 3, from_4 = 4, from_5 = 5, from_6 = 6, from_7 = 7,
]);

// ---- the ends of the ranges ----

/// From 0 to the highest voltage over every instant: 2^64 - 1 ps are (2^32 - 1) × (2^32 + 1), so the voltage rises by
/// 1 µV each 2^32 + 1 ps exactly, and falls so the other way.
#[test]
fn the_longest_ramp_moves_a_microvolt_at_exact_instants() {
    const STEP: u64 = (1 << 32) + 1;
    let (up, down) = (
        ramp(0, u32::MAX, 0, u64::MAX),
        ramp(u32::MAX, 0, 0, u64::MAX),
    );
    for k in [1, 2, 1_650_001, 1 << 31, u32::MAX - 1, u32::MAX] {
        let t = u64::from(k) * STEP;
        let around = |voltage: &Analog| [t - 1, t].map(|t| voltage.at(ps(t)).as_uv());
        assert_eq!(around(&up), [k - 1, k]);
        assert_eq!(around(&down), [u32::MAX - k + 1, u32::MAX - k]);
        // Above k - 1 from k µV on; not above u32::MAX - k from there on.
        for (voltage, threshold, before) in [(up, k - 1, Low), (down, u32::MAX - k, High)] {
            let signal = read(voltage, threshold);
            assert_eq!(signal.level_from(ps(t - 1)), before);
            assert_eq!(signal.next_edge(ps(0)), Some((ps(t), !before)));
            assert_eq!(signal.next_edge(ps(t)), None);
        }
    }
    // Nothing is above the highest threshold.
    assert_eq!(read(up, u32::MAX), Digital::LOW);
}

/// A ramp of 1 µV per ps that starts 1 000 ps before the last instant and would end 3 000 ps past it: it keeps its
/// slope, so it has moved by 1 000 µV at the last instant. A threshold crossed there is an edge; one crossed later is
/// none, and the level stays.
#[test]
fn a_ramp_that_ends_past_the_last_instant_keeps_its_slope() {
    let start = u64::MAX - 1_000;
    for (from, to, last, crossed, later) in [
        (0, 4_000, 1_000, 999, 1_000),
        (4_000, 0, 3_000, 3_000, 2_999),
    ] {
        let voltage = ramp(from, to, start, 4_000);
        let before = Level::from(from > to);
        assert_eq!(voltage.at(ps(start)), uv(from));
        assert_eq!(voltage.at(Instant::MAX), uv(last));
        let signal = read(voltage, crossed);
        assert_eq!(signal.level_from(ps(u64::MAX - 1)), before);
        assert_eq!(signal.next_edge(ps(0)), Some((Instant::MAX, !before)));
        assert_eq!(read(voltage, later), Digital::hold(before));
    }
}

// ---- the values ----

/// A held voltage is one voltage at every instant, and a level on each side of a threshold, low where it is equal.
#[test]
fn a_held_voltage_is_a_level() {
    let voltage = Analog::hold(uv(1_650_000));
    for t in [0, 1, u64::MAX] {
        assert_eq!(voltage.at(ps(t)), MicroVolts::from_mv(1_650));
    }
    assert_eq!(read(voltage, 1_649_999), Digital::HIGH);
    assert_eq!(read(voltage, 1_650_000), Digital::LOW);
    assert_eq!(read(voltage, 1_650_001), Digital::LOW);
}

/// A voltage gives back its microvolts, and one over time is 24 bytes.
#[test]
fn a_voltage_keeps_its_microvolts() {
    assert_eq!(uv(u32::MAX).as_uv(), u32::MAX);
    assert_eq!(MicroVolts::from_mv(u16::MAX).as_uv(), 65_535_000);
    assert_eq!(size_of::<Analog>(), 24);
}

/// Waveforms are equal where their signals or their voltages are; a level is no voltage.
#[test]
fn a_waveform_is_a_signal_or_a_voltage() {
    let held = |v| Waveform::Analog(Analog::hold(uv(v)));
    assert_eq!(held(1), held(1));
    assert_ne!(held(1), held(2));
    assert_ne!(held(0), Waveform::Digital(Digital::LOW));
    assert_ne!(
        Waveform::Digital(Digital::HIGH),
        Waveform::Digital(Digital::LOW)
    );
}
