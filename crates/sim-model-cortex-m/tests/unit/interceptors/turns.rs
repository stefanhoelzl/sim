//! Two cores on one bus, each with its translator, in turns of a few cycles, a pinned limit
//! (specs/architecture/interceptors.md, "Limits"): a core that is ahead ends its turn past units that the core behind
//! hasn't reached. Eager units wake for the one ahead, and the one behind reads them early; a lazy unit moves for the
//! core that looks, as of its own instant, which is right. So lazy and eager differ in turns of 8 cycles, and nowhere
//! where the lazy units move for the core ahead too.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim::Budget;
use sim::memory::Bus;
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Cycles1, Freq, Instant};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};
use sim_engine::{Core, TrackedBus, Translator};

use super::acts::Place;
use super::{Board, Copier, FIRST, LARGE, PROGRAM, Toy, bytes, cycle, datum, put};

/// The cycles that both cores run.
const END: u64 = 600;

/// A core, its translator, and the cycles it ran.
struct Ran {
    core: Core<Armv8m>,
    translator: Translator<Armv8m, Board>,
    now: u64,
}

/// The core whose program starts at `pc`: r4 the first copier's registers, r5 the output, r7 so that an offset of 0x7C
/// is the input's third word, r6 what it stores, r1 the turns of its loop.
fn core(pc: u32) -> Ran {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, |_| Cycles1::ONE).expect("a valid configuration");
    let state = arch.state_mut();
    (state.t, state.halting_debug, state.pc) = (1, 1, pc);
    (state.r[4], state.r[5], state.r[7]) = (FIRST, LARGE, LARGE + 0x800 + 8 - 0x7C);
    (state.r[6], state.r[1], state.sp) = (99 + pc, 30, LARGE + 0x8000);
    Ran {
        core: Core::new(arch),
        translator: Translator::new().expect("the translator builds"),
        now: 0,
    }
}

/// The bus: the copy at the start of the large RAM, and a program for each core. The first starts the copy; both load
/// words of its output and input, add them up, and store one word of each.
fn bus(lazy: bool, nops: usize) -> Bus<Board> {
    let copy = Place::Large.copy();
    let mut bus = Bus::new(Toy::new([Copier::new(copy, lazy); 2]));
    for base in [copy.from, copy.to] {
        for k in 0..copy.units {
            put(&mut bus, base + 4 * k, &datum(base, k).to_le_bytes());
        }
    }
    // LDR r0, [r5]; ADDS r2, r2, r0; LDR r0, [r5, #0x20]; ADDS; STR r6, [r5, #0x14]; LDR r0, [r7, #0x7C]; ADDS;
    // SUBS r1, #1; BNE back; BKPT.
    let turns = [
        0x6828, 0x1812, 0x6A28, 0x1812, 0x616E, 0x6FF8, 0x1812, 0x3901, 0xD1F6, 0xBE00,
    ];
    // STR r3, [r4, #START], r3 0, or a NOP.
    for (at, first) in [(PROGRAM, 0x60E3), (PROGRAM + 0x200, 0xBF00)] {
        let program = [&[first], &vec![0xBF00; nops][..], &turns].concat();
        put(&mut bus, at, &bytes(&program));
    }
    bus
}

/// Whether two cores in turns of `turn` cycles show another run with the copy lazy than eager: their registers after
/// each turn, and the large RAM at the end. With `ahead` the lazy units due before a core's turn ends move there, for
/// the core that is ahead.
fn differs(nops: usize, turn: u64, ahead: bool) -> bool {
    let run = |lazy: bool| {
        let mut bus = TrackedBus::new(bus(lazy, nops));
        let mut cores = [core(PROGRAM), core(PROGRAM + 0x200)];
        let mut seen = vec![];
        for to in (1..=END / turn).map(|n| n * turn) {
            for ran in &mut cores {
                goes_to(ran, &mut bus, to, ahead);
                seen.push((ran.core.arch().state().r, ran.now));
            }
        }
        bus.settle(cycle(END));
        let called = bus.bus().state().called();
        assert_eq!(called > 0, lazy, "the interceptor called");
        (seen, bus.bus().view(LARGE).expect("bytes").to_vec())
    };
    run(true) != run(false)
}

/// Runs the core to the cycle `to`, as `CortexM::run_until` does: the wake-ups due, then a run to the next one. With
/// `ahead` the lazy units due before the cycle it reached then move.
fn goes_to(ran: &mut Ran, bus: &mut TrackedBus<Board>, to: u64, ahead: bool) {
    let freq = Freq::from_hz(160_000_000).expect("160 MHz is a frequency");
    let clock = CoreClock::new(Clock::new(freq, Instant::from_ps(0)));
    while ran.now < to {
        let end = bus.wake(cycle(ran.now), cycle(to));
        let budget = Budget {
            clock,
            first: CycleAt::new(ran.now),
            cycles: CycleCount::new(end.as_ps().div_ceil(crate::PS_PER_CYCLE) - ran.now),
        };
        let progress = ran.translator.run(&mut ran.core, bus, budget);
        // A core that stopped lets the time pass.
        ran.now = match progress.cycles.get() {
            0 => to,
            cycles => ran.now + cycles,
        };
    }
    if ahead {
        bus.settle(Instant::from_ps(cycle(ran.now).as_ps() - 1));
    }
}

/// The NOPs before the first core's loop.
const NOPS: usize = 40;

/// How many of the programs differ in turns of `turn`.
fn differing(turn: u64, ahead: bool) -> usize {
    let programs = (0..NOPS).step_by(4);
    programs.filter(|&nops| differs(nops, turn, ahead)).count()
}

fn check(turn: u64, ahead: bool) {
    assert_eq!(differing(turn, ahead), 0, "turns of {turn}");
}

mod lazy_as_eager {
    use super::check;

    sim_test_support::test_each!(check; [
        in_turns_of_1 = 1, in_turns_of_3 = 3, in_turns_of_50 = 50,
    ]; [as_they_are = false, for_the_core_ahead = true]);
}

#[test]
fn in_turns_of_8_the_core_behind_reads_eager_units_early() {
    assert!(differing(8, false) > 0);
}

#[test]
fn in_turns_of_8_with_the_lazy_units_moved_for_the_core_ahead_none_differs() {
    assert_eq!(differing(8, true), 0);
}
