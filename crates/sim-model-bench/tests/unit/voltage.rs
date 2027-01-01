//! A voltage on a net (`sim_model_bench::voltage`): a source, an ADC, and a pin of the bench GPIO on one net of a
//! [`board`] of its own, its connections in both orders. Every expected code, level, and instant is worked out by hand
//! from the source's points: a code is the voltage a picosecond before the read, in microvolts, times 4 096 over the
//! reference's 3 300 000, rounded down.

use sim::memory::{Bus, BusFault, Transfer, Width};
use sim::signal::{Analog, Digital, Level, MicroVolts, Waveform};
use sim::time::{Instant, SimDuration};
use sim_model_bench::gpio::{IDR, MODE, MUX, SETCLR};
use sim_model_bench::voltage::{Adc, DR, Point};
use sim_test_support::allocations;

mod board;

use board::{ADC, Bench, PORT};

/// A millisecond in ps.
const MS: u64 = 1_000_000_000;

const fn ps(t: u64) -> Instant {
    Instant::from_ps(t)
}

/// The point at `at` ps, of `uv` microvolts.
const fn point(at: u64, uv: u32) -> Point {
    Point {
        at: ps(at),
        voltage: MicroVolts::from_uv(uv),
    }
}

/// The word at `address`.
fn word(address: u32) -> Transfer {
    Transfer::new(address, Width::W32).expect("an aligned word")
}

fn read<const R: bool>(bus: &mut Bus<Bench<R>>, address: u32, t: u64) -> u32 {
    bus.wake(ps(t));
    let answer = bus.read(word(address), || ps(t));
    answer.expect("a register").0
}

fn write<const R: bool>(bus: &mut Bus<Bench<R>>, address: u32, value: u32, t: u64) {
    bus.wake(ps(t));
    bus.write(word(address), value, || ps(t))
        .expect("a register");
}

/// The ADC's codes at each of `at`.
fn codes<const R: bool, const N: usize>(bus: &mut Bus<Bench<R>>, at: [u64; N]) -> [u32; N] {
    at.map(|t| read(bus, ADC + DR, t))
}

/// 0 V until 1 ms, then up to 3.3 V in 1 ms.
const RAMP: &[Point] = &[point(MS, 0), point(2 * MS, 3_300_000)];

/// Runs `$check` on the board with its connections in each order.
macro_rules! both_orders {
    ($check:ident) => {
        $check::<false>();
        $check::<true>();
    };
}

/// The ramp moves 1 µV each 303.03 ps. A quarter of the way, 250 µs, is 825 000 µV and code 1 024, which a read sees a
/// picosecond later; the picosecond before it, 824 999 µV, is code 1 023. Half way is 1 650 000 µV and code 2 048. The
/// end, 3.3 V, would be code 4 096, and is the last one, 4 095.
#[test]
fn the_adc_reads_the_source_s_voltage() {
    fn check<const R: bool>() {
        let mut bus = Bus::new(Bench::<R>::new(RAMP));
        let quarter = MS + 250_000_000;
        assert_eq!(codes(&mut bus, [0, MS, MS + 1]), [0; 3]);
        assert_eq!(codes(&mut bus, [quarter, quarter + 1]), [1_023, 1_024]);
        let half = MS + 500_000_000;
        assert_eq!(codes(&mut bus, [half, half + 1]), [2_047, 2_048]);
        assert_eq!(codes(&mut bus, [2 * MS + 1, 9 * MS]), [4_095; 2]);
    }
    both_orders!(check);
}

/// The pin's threshold is 1.65 V: the ramp is 1 µV above it from 500 000 304 ps after its start, 1 650 001 × 303.03 ps.
/// `IDR` sees the high a picosecond later. The signal that the pin carries into the chip tells that edge ahead, by one
/// change, at the ramp's start.
#[test]
fn a_pin_sees_the_ramp_as_one_edge() {
    fn check<const R: bool>() {
        let mut bus = Bus::new(Bench::<R>::new(RAMP));
        // Pin 0 in its alternate function 2: the signal 0 into the chip.
        write(&mut bus, PORT + MUX, 2, 1_000);
        write(&mut bus, PORT + MODE, 2, 1_000);
        let edge = MS + 500_000_304;
        let levels = [MS, edge - 1, edge, edge + 1, 2 * MS, 9 * MS].map(|t| {
            let level = read(&mut bus, PORT + IDR, t);
            assert_eq!(level, read(&mut bus, PORT + IDR, t), "a second read");
            level
        });
        assert_eq!(levels, [0, 0, 0, 1, 1, 1]);
        // The end of the ramp is one more change, from the signal with the edge to a level.
        let taken = &bus.state().mcu.taken;
        let (ramp, end) = (taken[0], taken[1]);
        assert_eq!((taken.len(), ramp.0, end.0), (2, ps(MS), ps(2 * MS)));
        assert_eq!(ramp.1.level_from(ps(0)), Level::Low);
        assert_eq!(ramp.1.next_edge(ps(0)), Some((ps(edge), Level::High)));
        assert_eq!(ramp.1.next_edge(ps(edge)), None);
        assert_eq!(end.1, Digital::HIGH);
    }
    both_orders!(check);
}

/// The pin drives the net itself, as the net's first pad: the ADC reads its supply, 3.3 V, or 0 V, and the pin what it
/// drives. The source goes on meanwhile: released at 1.75 ms, the net is back on its ramp, at 2 475 000 µV and code
/// 3 072, and its last point ends it.
#[test]
fn a_pin_that_drives_the_net_hides_the_source() {
    fn check<const R: bool>() {
        let mut bus = Bus::new(Bench::<R>::new(RAMP));
        write(&mut bus, PORT + MODE, 1, 1_000);
        write(&mut bus, PORT + SETCLR, 1, 2_000);
        assert_eq!(codes(&mut bus, [2_000, 2_001]), [0, 4_095]);
        assert_eq!(read(&mut bus, PORT + IDR, 2_001), 1);
        write(&mut bus, PORT + SETCLR, 1 << 16, MS + 600_000_000);
        let low = MS + 600_000_000;
        assert_eq!(codes(&mut bus, [low, low + 1]), [4_095, 0]);
        assert_eq!(read(&mut bus, PORT + IDR, low + 1), 0);
        let free = MS + 750_000_000;
        write(&mut bus, PORT + MODE, 0, free);
        assert_eq!(codes(&mut bus, [free, free + 1]), [0, 3_072]);
        assert_eq!(read(&mut bus, PORT + IDR, free + 1), 1);
        assert_eq!(codes(&mut bus, [2 * MS + 1]), [4_095]);
        assert_eq!(bus.state().wakes, [ps(MS), ps(2 * MS)]);
    }
    both_orders!(check);
}

/// Points at instant 0, two at one instant, and a step at the end: the last point at 0 holds from there on, and each
/// distinct instant after 0 is one wake-up. 1.1 V is code 1 365, 2.2 V code 2 730, and 0.55 V code 682.
#[test]
fn the_source_wakes_once_per_instant_of_its_points() {
    const POINTS: &[Point] = &[
        point(0, 3_300_000),
        point(0, 1_100_000),
        point(1_000, 1_100_000),
        point(1_000, 2_200_000),
        point(3_000, 0),
        point(5_000, 1_100_000),
        point(5_000, 550_000),
    ];
    fn check<const R: bool>() {
        let mut bus = Bus::new(Bench::<R>::new(POINTS));
        assert_eq!(bus.head(), Some(ps(1_000)));
        // Before instant 0 nothing drove the net.
        assert_eq!(codes(&mut bus, [0, 1, 1_000]), [0, 1_365, 1_365]);
        assert_eq!(codes(&mut bus, [1_001, 2_001, 3_001]), [2_730, 1_365, 0]);
        // Half way between 0 V and 1.1 V, and the step to the last point, which stays.
        assert_eq!(codes(&mut bus, [4_001, 5_001, MS]), [682, 682, 682]);
        assert_eq!(bus.state().wakes, [1_000, 3_000, 5_000].map(ps));
        assert_eq!(bus.head(), None);
    }
    both_orders!(check);
    // A picosecond before the step the ramp is at 1 099 450 µV: code 1 364.
    let mut bus = Bus::new(Bench::<false>::new(POINTS));
    assert_eq!(codes(&mut bus, [5_000]), [1_364]);
}

/// A source of one point holds its voltage and never wakes after instant 0, and one of none holds 0 V.
#[test]
fn a_source_of_one_point_or_none_holds() {
    const ONE: &[Point] = &[point(0, 1_650_000)];
    for (points, code) in [(ONE, 2_048), (&[], 0)] {
        let mut bus = Bus::new(Bench::<false>::new(points));
        assert_eq!((bus.head(), codes(&mut bus, [1, MS])), (None, [code; 2]));
        assert_eq!(bus.state().wakes, []);
    }
}

/// The source's ramp goes from its last point to the next, whenever a delivery makes it work that out again.
#[test]
fn the_net_carries_the_ramp_between_two_points() {
    let mut bus = Bus::new(Bench::<false>::new(RAMP));
    let carried = |bus: &Bus<Bench<false>>| bus.state().net.signal();
    let held = |mv| Waveform::Analog(Analog::hold(MicroVolts::from_mv(mv)));
    assert_eq!(carried(&bus), held(0));
    let (zero, high) = (MicroVolts::ZERO, MicroVolts::from_mv(3_300));
    let ramp = Analog::ramp(zero, high, ps(MS), SimDuration::from_ps(MS));
    bus.wake(ps(MS));
    assert_eq!(carried(&bus), Waveform::Analog(ramp));
    for (mode, t) in [(1, MS + 1_000), (0, MS + 2_000)] {
        write(&mut bus, PORT + MODE, mode, t);
    }
    assert_eq!(carried(&bus), Waveform::Analog(ramp));
    bus.wake(ps(2 * MS));
    assert_eq!(carried(&bus), held(3_300));
}

/// The code is by the reference: 1.8 V is code 2 234 of 3.3 V, 2 234.18 rounded down, and the last code at and above
/// the reference, 1.8 V; every voltage is at or above a reference of 0 V.
#[test]
fn a_code_is_the_voltage_over_the_reference() {
    let supply = MicroVolts::from_mv(1_800);
    for (reference, high, low) in [
        (3_300, 2_234, 0),
        (1_800, 4_095, 0),
        (900, 4_095, 0),
        (0, 4_095, 4_095),
    ] {
        let adc = Adc::new(MicroVolts::from_mv(reference));
        assert_eq!(adc.code(supply), high, "{reference} mV");
        assert_eq!(adc.code(MicroVolts::ZERO), low, "{reference} mV");
    }
    let most = Adc::new(MicroVolts::from_uv(u32::MAX));
    assert_eq!(most.code(MicroVolts::from_uv(u32::MAX - 1)), 4_095);
    assert_eq!(most.code(MicroVolts::from_uv(1 << 31)), 2_048);
}

/// `DR` takes a word: a narrower read is a bus fault, and a write does nothing.
#[test]
fn the_data_register_reads_as_a_word_and_ignores_writes() {
    const HALF: &[Point] = &[point(0, 1_650_000)];
    let mut bus = Bus::new(Bench::<false>::new(HALF));
    for width in [Width::W8, Width::W16] {
        let narrow = Transfer::new(ADC + DR, width).expect("an aligned access");
        assert_eq!(bus.read(narrow, || ps(1_000)), Err(BusFault::new()));
    }
    write(&mut bus, ADC + DR, 7, 1_000);
    assert_eq!(codes(&mut bus, [2_000]), [2_048]);
}

/// A warmed run of the source, the pin, and the ADC allocates nothing (coding-guidelines.md, "Runtime hygiene").
#[test]
fn a_warmed_run_of_the_source_allocates_nothing() {
    const SAW: &[Point] = &{
        let mut all = [point(0, 0); 201];
        let mut k = 0;
        while k < all.len() {
            all[k] = point(k as u64 * 1_000_000, if k % 2 == 0 { 0 } else { 3_300_000 });
            k += 1;
        }
        all
    };
    let mut bus: Bus<Bench<false>> = Bus::new(Bench::new(SAW));
    bus.state_mut().wakes.reserve(SAW.len());
    write(&mut bus, PORT + MODE, 0, 1_000);
    let mut highs = 0;
    let counted = allocations(|| {
        for k in 0..200 {
            // Three quarters of each ramp: 2.475 V, code 3 072, up, and 0.825 V, code 1 024, down.
            let t = k * 1_000_000 + 750_001;
            let code = if k % 2 == 0 { 3_072 } else { 1_024 };
            assert_eq!(read(&mut bus, ADC + DR, t), code);
            highs += read(&mut bus, PORT + IDR, t);
        }
    });
    assert_eq!((counted, highs), (0, 100));
    assert_eq!(bus.state().wakes.len(), 199);
}
