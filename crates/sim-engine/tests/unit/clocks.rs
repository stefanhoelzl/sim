//! The instant of an access at a core clock whose period isn't whole picoseconds (`sim::time`'s module doc, "How a
//! clock is exact"): at 48 MHz and 120 MHz, a recording target beside the flash and the RAM gets each access of a
//! program like `instants.rs`'s `BRANCHED` at the edge of its instruction's first cycle, its exact value rounded up to
//! a picosecond, from an exact reference of its own; from the starts of `instants.rs` around each clock's last edge, in
//! runs of 1, 3, and 200 cycles and in one to the line's end, each run's clock the test's renumbered from its first
//! cycle; past the instants' range, the last instant.

use sim::CoreState;
use sim::memory::{Access, Bus, BusFault, CallbackRange, MemoryView, Shape, Target, View};
use sim::time::{Clock, Cycles1, Freq, Instant};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::{Flash, Ram};

use crate::{CODE, RAM, Timed, run};

/// The recording target's base, beside the flash and the RAM.
const DEVICE: u32 = 0x4000_0000;
const CHIP_CODE: u32 = 0x100;
const CHIP_RAM: u32 = 0x100;
const DEVICE_SIZE: u32 = 0x100;

/// Picoseconds per second.
const TICKS: u128 = 1_000_000_000_000;

/// A target that records the instant of each access; a read answers 0. One callback range both ways over its window,
/// no bytes.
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

impl sim::memory::Chip for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`); sorted and apart, each base
/// and size a multiple of 4.
#[test]
fn each_target_s_shape_is_its_model_s_and_the_chip_is_sorted() {
    let shapes: Vec<Shape> = CHIP.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<Flash<CHIP_CODE>>(),
            Shape::of::<Ram<CHIP_RAM>>(),
            Shape::of::<Recorder<'static>>()
        ]
    );
    assert!(
        CHIP.windows(2)
            .all(|w| w[0].base + w[0].shape.size() <= w[1].base)
    );
    for target in CHIP {
        assert_eq!((target.base % 4, target.shape.size() % 4), (0, 0));
    }
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// `MOVS r0, #1` at cycle 0; `LDR r1, [r2]` (T1, §C2.4.78) at 1; `B` past the `BKPT` (T2, §C2.4.19) at 2, with its
/// refill 2 cycles; `BKPT` (§C2.4.25); `STR r0, [r2, #4]` (T1, §C2.4.183) at 4; `MOVS r3, #2` at 5; `STRH r3, [r2, #8]`
/// (T1, §C2.4.193) at 6; `BKPT`, where the run ends. Every class costs 1 cycle.
const PROGRAM: [u16; 8] = [
    0x2001, 0x6811, 0xE000, 0xBE00, 0x6050, 0x2302, 0x8113, 0xBE00,
];

/// The cycles of [`PROGRAM`]'s accesses after its start.
const ACCESSES: [u64; 3] = [1, 4, 6];

/// A core whose classes cost 1 cycle each on the chip, at the start of [`PROGRAM`], r2 the recorder's base.
fn core() -> (Core<Armv8m>, TrackedBus<Chip>) {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, |_| Cycles1::ONE).expect("Armv8m takes the configuration");
    let state = arch.state_mut();
    (state.t, state.pc, state.sp) = (1, CODE, RAM + CHIP_RAM);
    state.r[2] = DEVICE;
    let mut bytes: Vec<u8> = PROGRAM.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CHIP_CODE as usize, 0);
    let mut bus = Bus::new(Chip {
        flash: Flash,
        ram: Ram,
        seen: Vec::new(),
    });
    bus.view_mut(CODE)
        .expect("the code region has a view")
        .copy_from_slice(&bytes);
    (Core::new(arch), TrackedBus::new(bus))
}

/// The instant of cycle `cycle` at `hz` from 0, exactly: `cycle × 10^12 / hz` rounded up; past the instants' range, the
/// last instant.
fn edge_of(hz: u64, cycle: u64) -> u64 {
    let ps = (u128::from(cycle) * TICKS).div_ceil(u128::from(hz));
    u64::try_from(ps).unwrap_or(u64::MAX)
}

/// The last cycle whose edge at `hz` is an instant: `floor((2^64 - 1) × hz / 10^12)`.
fn last_of(hz: u64) -> u64 {
    u64::try_from(u128::from(u64::MAX) * u128::from(hz) / TICKS).expect("a cycle of the line")
}

/// The cycles [`check`] starts [`PROGRAM`] at, for the last cycle `last` whose edge is an instant, as `instants.rs`'s
/// `extreme_starts`: around 0, 2^63, `last`, `u64::MAX`, and `last` less `i64::MAX`, where a run's budget is clamped.
fn starts(last: u64) -> Vec<u64> {
    let half = 1_u64 << 63;
    let mut starts: Vec<u64> = (0..25).map(|k| last - k).collect();
    starts.extend((1..12).map(|k| last.saturating_add(k)));
    starts.extend([0, 1, half - 5, half - 1, half, half + 1]);
    starts.extend((0..3).chain(10..20).map(|k| u64::MAX - k));
    let clamped = last.saturating_sub(i64::MAX.cast_unsigned());
    starts.extend((-3..4_i64).map(|k| clamped.saturating_add_signed(k)));
    starts
}

/// Every access of [`PROGRAM`] at `hz` is at the edge of its cycle, the last instant past the instants' range: from
/// each of the [`starts`], in runs of `slice` cycles up to the line's end. An instruction runs only if it starts before
/// cycle `u64::MAX`, the latest deadline; an access past it isn't seen.
fn check(hz: u64, slice: u64) {
    let clock = Clock::new(
        Freq::from_hz(hz).expect("hz is a frequency"),
        Instant::from_ps(0),
    );
    for start in starts(last_of(hz)) {
        let want: Vec<u64> = ACCESSES
            .into_iter()
            .map_while(|k| start.checked_add(k).filter(|&c| c < u64::MAX))
            .map(|cycle| edge_of(hz, cycle))
            .collect();
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = Timed::new(core());
        // The run starts at the cycle `start`: the test keeps the clock and the cycles, the core neither.
        (core.clock, core.now) = (clock, start);
        for _ in 0..20 {
            let now = core.now().get();
            if run(&mut translator, &mut core, now.saturating_add(slice)) != CoreState::Running {
                break;
            }
        }
        let got: Vec<u64> = core
            .bus()
            .state()
            .seen
            .iter()
            .map(|access| access.instant().as_ps())
            .collect();
        assert_eq!(got, want, "{hz} Hz from cycle {start} in slices of {slice}");
    }
}

// At 48 MHz and 120 MHz, in slices of 1, 3, and 200 cycles, and in one to the line's end.
sim_test_support::test_each!(check; [
    mhz_48 = 48_000_000,
    mhz_120 = 120_000_000,
]; [
    slices_of_1 = 1,
    slices_of_3 = 3,
    slices_of_200 = 200,
    to_the_end = u64::MAX,
]);

/// The reference's worked values (specs/planned/connections/clocks-extremes.md at caefe55d3): at 48 MHz cycle 1 at
/// 20 834 ps and the last cycle with an instant, 885 443 715 538 058, at 18 446 744 073 709 541 667 ps; at 120 MHz
/// cycle 1 at 8 334 ps and the last, 2 213 609 288 845 146, at 18 446 744 073 709 550 000 ps.
#[test]
fn the_reference_gives_the_worked_values() {
    assert_eq!(edge_of(48_000_000, 1), 20_834);
    assert_eq!(last_of(48_000_000), 885_443_715_538_058);
    assert_eq!(
        edge_of(48_000_000, 885_443_715_538_058),
        18_446_744_073_709_541_667
    );
    assert_eq!(edge_of(48_000_000, 885_443_715_538_059), u64::MAX);
    assert_eq!(edge_of(120_000_000, 1), 8_334);
    assert_eq!(last_of(120_000_000), 2_213_609_288_845_146);
    assert_eq!(
        edge_of(120_000_000, 2_213_609_288_845_146),
        18_446_744_073_709_550_000
    );
    assert_eq!(edge_of(120_000_000, 2_213_609_288_845_147), u64::MAX);
}
