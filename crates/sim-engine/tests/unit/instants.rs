//! The instant of an access (specs/architecture/access-site.md, "The instant"): a recording target beside
//! the flash and the RAM gets the edge of the first cycle of the accessing instruction, in one run, in a run entered at a
//! boundary, and in a run split at every cycle; every access of an `STM` gets the same; and a block whose cycles
//! saturate gives the instant of the saturated count. Each instant is worked out by hand from the test's costs (main.rs,
//! `cost`) at 160 MHz, 6 250 ps a cycle. At the extremes of the clocks and the cycle line, with every class 1 cycle,
//! each instant is the edge of its cycle (specs/planned/memory-access/instant.md at 53b89502d, "Tests that decide
//! done").

use sim::CoreState;
use sim::memory::{Access, Bus, BusFault, CallbackRange, MemoryView, Shape, Target, View, Width};
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Cycles1, Freq};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, CostClass, PriorityBits};
use sim_engine::Translator;
use sim_engine::{Core, TrackedBus};
use sim_model_bench::memory::{Flash, Ram};

use crate::{B_SELF, CODE, RAM, Timed, arch, run};

/// The recording target's base, beside the flash and the RAM.
const DEVICE: u32 = 0x4000_0000;
const CHIP_CODE: u32 = 0x100;
const CHIP_RAM: u32 = 0x100;
const DEVICE_SIZE: u32 = 0x100;
/// The picoseconds of a cycle at 160 MHz.
const PERIOD: u64 = 6_250;

/// A target that records each access: its offset, its width, and its instant. A read answers 0. One callback range
/// both ways over its window, no bytes.
struct Recorder<'a>(&'a mut Vec<Access<'static>>);

impl MemoryView for Recorder<'_> {
    const SIZE: u32 = DEVICE_SIZE;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: DEVICE_SIZE,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        self.0.push(Access::new(
            access.offset(),
            access.width(),
            access.instant().into(),
        ));
        Ok(0)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        self.0.push(Access::new(
            access.offset(),
            access.width(),
            access.instant().into(),
        ));
        Ok(())
    }
}

/// The test chip: the code in a flash at `CODE`, a RAM at `RAM`, and the recorder at `DEVICE`, which records into
/// `seen`.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    flash: Flash<CHIP_CODE>,
    ram: Ram<CHIP_RAM>,
    seen: Vec<Access<'static>>,
}

const CHIP: &[Target<Chip>] = &[
    Target {
        base: CODE,
        shape: Shape::of::<Flash<CHIP_CODE>>(),
        read: |c, view, access| sim::memory::read(&mut c.flash, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<CHIP_RAM>>(),
        read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
    },
    Target {
        base: DEVICE,
        shape: Shape::of::<Recorder<'static>>(),
        read: |c, view, access| sim::memory::read(&mut Recorder(&mut c.seen), view, access),
        write: |c, view, access, value| {
            sim::memory::write(&mut Recorder(&mut c.seen), view, access, value)
        },
    },
];

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the flash's, the RAM's, and
/// the recorder's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = CHIP.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<Flash<CHIP_CODE>>(),
            Shape::of::<Ram<CHIP_RAM>>(),
            Shape::of::<Recorder<'static>>()
        ]
    );
}

/// Sorted and apart, checked at compile time, of the test chip: each base and size a multiple of 4, and its
/// bytes of even lengths.
#[test]
fn the_chip_s_description_is_sorted_and_its_ends_are_even() {
    let ends = CHIP
        .windows(2)
        .all(|w| w[0].base + w[0].shape.size() <= w[1].base);
    assert!(ends);
    let chip = chip(&[]);
    for target in CHIP {
        assert_eq!((target.base % 4, target.shape.size() % 4), (0, 0));
    }
    let lengths = [CODE, RAM].map(|base| {
        chip.view(base)
            .expect("the code and the RAM have a view")
            .len()
    });
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
}

impl sim::memory::Chip for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

fn chip(code: &[u16]) -> Bus<Chip> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CHIP_CODE as usize, 0);
    let mut bus = Bus::new(Chip {
        flash: Flash,
        ram: Ram,
        seen: Vec::new(),
    });
    bus.view_mut(CODE).expect("the code region has a view")[..bytes.len()].copy_from_slice(&bytes);
    bus
}

/// A core at 160 MHz on the chip, at the start of `code`, r2 the recorder's base, with the architecture `arch`.
fn core_with(code: &[u16], mut arch: Armv8m) -> (Core<Armv8m>, TrackedBus<Chip>) {
    let state = arch.state_mut();
    (state.t, state.pc, state.sp) = (1, CODE, RAM + CHIP_RAM);
    state.r[2] = DEVICE;
    (Core::new(arch), TrackedBus::new(chip(code)))
}

fn core(code: &[u16]) -> (Core<Armv8m>, TrackedBus<Chip>) {
    core_with(code, arch(48))
}

/// [`core`] with its cycles.
fn timed(code: &[u16]) -> Timed<Chip> {
    Timed::new(core(code))
}

/// What the recorder saw: each access's offset, width, and instant in ps.
fn seen(bus: &Bus<Chip>) -> Vec<(u32, Width, u64)> {
    let chip = bus.state();
    chip.seen
        .iter()
        .map(|a| (a.offset(), a.width(), a.instant().as_ps()))
        .collect()
}

/// `MOVS r0, #1` (§C2.4.119), Alu 1; `LDR r1, [r2]` (T1, §C2.4.78) at cycle 1, Load 3; `STR r0, [r2, #4]` (T1,
/// §C2.4.183) at cycle 4, Store 4; `MOVS r3, #2` at 8; `STRH r3, [r2, #8]` (T1, §C2.4.193) at cycle 9; `B .`.
const PROGRAM: [u16; 6] = [0x2001, 0x6811, 0x6050, 0x2302, 0x8113, B_SELF];

/// The accesses of [`PROGRAM`] at the edges of cycles 1, 4, and 9.
const EXPECTED: [(u32, Width, u64); 3] = [
    (0, Width::W32, PERIOD),
    (4, Width::W32, 4 * PERIOD),
    (8, Width::W16, 9 * PERIOD),
];

#[test]
fn each_slow_access_reaches_its_target_at_its_instruction_s_first_edge() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&PROGRAM);
    run(&mut translator, &mut core, 200);
    assert_eq!(seen(core.bus()), EXPECTED);
}

/// The second run enters the cached block at the boundary of the `STR`, past the block's start and its check.
#[test]
fn a_run_entered_at_a_boundary_gives_the_same_instants() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut whole = timed(&PROGRAM);
    run(&mut translator, &mut whole, 200);
    let mut split = timed(&PROGRAM);
    run(&mut translator, &mut split, 2);
    assert_eq!((split.now(), split.state().pc), (CycleAt::new(4), CODE + 4));
    run(&mut translator, &mut split, 200);
    assert_eq!(seen(split.bus()), EXPECTED);
}

#[test]
fn a_run_split_at_every_cycle_gives_the_same_instants() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&PROGRAM);
    for deadline in 1..=200 {
        run(&mut translator, &mut core, deadline);
    }
    assert_eq!(seen(core.bus()), EXPECTED);
}

/// `MOVS r0, #1`, Alu 1; `STM r2!, {r0, r1, r3}` (T1, §C2.4.181) at cycle 1: its three writes at one instant.
#[test]
fn every_access_of_one_stm_has_the_same_instant() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0x2001, 0xC20B, B_SELF]);
    run(&mut translator, &mut core, 200);
    assert_eq!(
        seen(core.bus()),
        [
            (0, Width::W32, PERIOD),
            (4, Width::W32, PERIOD),
            (8, Width::W32, PERIOD)
        ]
    );
}

/// An Alu class of 2^24 cycles: the block's cycles before the `LDR` saturate at 2^23 - 1, the most a block's cycles
/// hold, and the access's instant is the edge of that count.
#[test]
fn a_block_whose_cycles_saturate_gives_the_instant_of_the_saturated_count() {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let cost = |class| {
        let cycles = if class == CostClass::Alu { 1 << 24 } else { 1 };
        Cycles1::new(cycles).expect("a cost above 0")
    };
    let arch = Armv8m::new(config, cost).expect("Armv8m takes the configuration");
    let mut translator = Translator::new().expect("the translator builds");
    // MOVS r0, #1; LDR r1, [r2]; B .
    let mut core = Timed::new(core_with(&[0x2001, 0x6811, B_SELF], arch));
    run(&mut translator, &mut core, 1 << 26);
    let saturated = (1 << 23) - 1;
    assert_eq!(seen(core.bus()), [(0, Width::W32, saturated * PERIOD)]);
}

/// `MOVS r0, #1` at cycle 0; `LDR r1, [r2]` at 1; `B` past the `BKPT` (T2, §C2.4.19: 0 from the pc of 4 past it) at 2,
/// with its refill 2 cycles; `BKPT` (§C2.4.25); `STR r0, [r2, #4]` at 4; `MOVS r3, #2` at 5; `STRH r3, [r2, #8]` at
/// 6; `BKPT`, where the run ends. Every class costs 1 cycle. The `B`'s exit returns to Rust at its first use, so the
/// `STR` and the `STRH` lie in a second entry.
const BRANCHED: [u16; 8] = [
    0x2001, 0x6811, 0xE000, 0xBE00, 0x6050, 0x2302, 0x8113, 0xBE00,
];

/// The cycles of [`BRANCHED`]'s accesses after its start.
const BRANCHED_ACCESSES: [u64; 3] = [1, 4, 6];

/// The architecture whose classes cost 1 cycle each.
fn arch_of_ones() -> Armv8m {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    Armv8m::new(config, |_| Cycles1::new(1).expect("1 cycle is a cost"))
        .expect("Armv8m takes the configuration")
}

/// The cycles [`check_extremes`] starts [`BRANCHED`] at, for the last cycle `last` whose edge is an instant: around 0,
/// 2^63, `last`, `u64::MAX`, and `last` less `i64::MAX`, where a run's budget is clamped.
fn extreme_starts(last: u64) -> Vec<u64> {
    let half = 1_u64 << 63;
    let mut starts: Vec<u64> = (0..25).map(|k| last - k).collect();
    starts.extend((1..12).map(|k| last.saturating_add(k)));
    starts.extend([0, 1, half - 5, half - 1, half, half + 1]);
    starts.extend((0..3).chain(10..20).map(|k| u64::MAX - k));
    let clamped = last.saturating_sub(i64::MAX.cast_unsigned());
    starts.extend((-3..4_i64).map(|k| clamped.saturating_add_signed(k)));
    starts
}

/// Every instant of [`BRANCHED`] at `hz` is the edge of its cycle, and the last instant past the instants' range: from
/// each of the [`extreme_starts`], in runs of `slice` cycles up to the line's end. An instruction runs only if it
/// starts before cycle `u64::MAX`, the latest deadline; an access past it isn't seen.
fn check_extremes(hz: u64, slice: u64) {
    let clock = Clock::new(
        Freq::from_hz(hz).expect("hz is a frequency"),
        sim::time::Instant::from_ps(0),
    );
    let period = 1_000_000_000_000 / hz;
    for start in extreme_starts(u64::MAX / period) {
        let edge = |k: u64| {
            let cycle = start.checked_add(k).filter(|&c| c < u64::MAX)?;
            let ps = u128::from(cycle) * u128::from(period);
            Some(u64::try_from(ps).unwrap_or(u64::MAX))
        };
        let want: Vec<u64> = BRANCHED_ACCESSES.into_iter().map_while(edge).collect();
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = Timed::new(core_with(&BRANCHED, arch_of_ones()));
        // The run starts at the instant of the cycle `start`, saturating: the core holds no cycle count.
        (core.clock, core.now) = (clock, start);
        for _ in 0..20 {
            let now = core.now().get();
            if run(&mut translator, &mut core, now.saturating_add(slice)) != CoreState::Running {
                break;
            }
        }
        let got: Vec<u64> = seen(core.bus()).iter().map(|access| access.2).collect();
        assert_eq!(got, want, "{hz} Hz from cycle {start} in slices of {slice}");
    }
}

// At 1 Hz, 3 200 Hz, 160 MHz, and 10^12 Hz, in slices of 1, 3, and 200 cycles, and in one to the line's end.
sim_test_support::test_each!(check_extremes; [
    hz_1 = 1,
    hz_3200 = 3_200,
    mhz_160 = 160_000_000,
    thz_1 = 1_000_000_000_000,
]; [
    slices_of_1 = 1,
    slices_of_3 = 3,
    slices_of_200 = 200,
    to_the_end = u64::MAX,
]);

/// A run that starts at an instant other than 0 gives each access its instant from that start: [`PROGRAM`]'s accesses
/// at cycles 1, 4, and 9 after a start of 1 000 000 ps; and in a run cut after the `LDR`, at cycle 4, the next run
/// starts at the instant of those cycles and gives the same instants.
#[test]
fn a_run_started_at_a_later_instant_gives_each_access_its_instant_from_that_start() {
    use sim::time::Instant;
    use sim::{Budget, CoreState};

    let start = Instant::from_ps(1_000_000);
    let clock = Clock::new(
        Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
        start,
    );
    let budget = |clock, cycles| Budget {
        clock: CoreClock::new(clock),
        first: CycleAt::ZERO,
        cycles: CycleCount::new(cycles),
    };
    let want = EXPECTED.map(|(offset, width, ps)| (offset, width, ps + 1_000_000));
    let mut translator = Translator::new().expect("the translator builds");
    let (mut whole, mut bus) = core(&PROGRAM);
    let ran = translator.run(&mut whole, &mut bus, budget(clock, 200));
    assert_eq!(ran.core, CoreState::Running);
    assert_eq!(seen(bus.bus()), want);
    let (mut split, mut bus) = core(&PROGRAM);
    let first = translator.run(&mut split, &mut bus, budget(clock, 2));
    assert_eq!(first.cycles, CycleCount::new(4));
    let later = clock
        .edge(CycleAt::ZERO + first.cycles)
        .expect("an instant of the line");
    assert_eq!(later, Instant::from_ps(1_000_000 + 4 * PERIOD));
    translator.run(
        &mut split,
        &mut bus,
        budget(clock.renumbered(CycleAt::ZERO + first.cycles), 200),
    );
    assert_eq!(seen(bus.bus()), want);
}
