//! The instant of each access of a core at a clock whose period isn't whole picoseconds
//! (specs/architecture/signals.md, "The core's clock"): `CortexM` runs each slice on its clock renumbered from the
//! slice's first cycle, so a recording callback target sees each access at the edge of its instruction's first cycle
//! counted from the machine's start, its exact value rounded up to a picosecond, from a `u128` reference of the test's
//! own; at 48 MHz and 120 MHz, and at 160 MHz, whose period is whole.

use sim::memory::{Access, Bus, BusFault, CallbackRange, MemoryView, Shape, Target, View};
use sim::signal::{Digital, Input};
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::{Fpu, Stop as Reason};
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};

use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE};

/// The recording target's base, past the flash and the RAM.
const DEVICE: u32 = 0x4000_0000;
const DEVICE_SIZE: u32 = 0x100;

/// Picoseconds per second.
const TICKS: u128 = 1_000_000_000_000;

/// A target that records the instant of each access; a read answers 0. One callback range both ways over its window,
/// no bytes.
struct Recorder<'a>(&'a mut Vec<Instant>);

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
        self.0.push(access.instant().into());
        Ok(0)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        self.0.push(access.instant().into());
        Ok(())
    }
}

/// The test chip: the flash at `FLASH`, the RAM at `RAM`, and the recorder at [`DEVICE`], which records into `seen`;
/// the core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    seen: Vec<Instant>,
    clock: Input<Digital>,
}

const CHIP: &[Target<Chip>] = &[
    Target {
        base: FLASH,
        shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
        read: |c: &mut Chip, view, access| sim::memory::read(&mut c.flash, view, access),
        write: |c: &mut Chip, view, access, value| {
            sim::memory::write(&mut c.flash, view, access, value)
        },
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<RAM_SIZE>>(),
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

impl CortexMChip for Chip {
    const CLOCK: fn(&Self) -> &Input<Digital> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`); sorted and apart, each base
/// and size a multiple of 4.
#[test]
fn each_target_s_shape_is_its_model_s_and_the_chip_is_sorted() {
    let shapes: Vec<Shape> = CHIP.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            Shape::of::<Ram<RAM_SIZE>>(),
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

/// Four times `LDR r1, [r2]` (T1, §C2.4.78), Load 2; `STR r0, [r2, #4]` (T1, §C2.4.183), Store 2; `MOVS r0, #1`
/// (T1, §C2.4.119), Alu 1; `STRH r3, [r2, #8]` (T1, §C2.4.193), Store 2; `ADDS r0, #1` (T2, §C2.4.5), Alu 1: 8 cycles
/// each, the costs of `costs::m4` [100166 r0p1-04 Table 3-1].
const BODY: [u16; 5] = [0x6811, 0x6050, 0x2001, 0x8113, 0x3001];

/// The program at `ENTRY`: `MOVS r2, #1` at cycle 0 and `LSLS r2, r2, #30` (T2, §C2.4.101) at 1, Alu 1 each, r2 the
/// recorder's base; [`BODY`] four times from cycle 2; `BKPT` (§C2.4.25) at cycle 34, Exception 1.
fn program() -> Vec<u16> {
    let mut program = vec![0x2201, 0x0792];
    for _ in 0..4 {
        program.extend(BODY);
    }
    program.push(BKPT);
    program
}

/// The cycles of the program's accesses from the machine's start: in each body from cycle `c`, the `LDR` at `c`, the
/// `STR` at `c + 2`, and the `STRH` at `c + 5`.
fn accesses() -> Vec<u64> {
    (0..4)
        .flat_map(|k| [0, 2, 5].map(|at| 2 + 8 * k + at))
        .collect()
}

/// The edge of cycle `cycle` at `hz` from instant 0, exactly: `cycle × 10^12 / hz` rounded up to a picosecond.
fn edge_of(hz: u64, cycle: u64) -> Instant {
    let ps = (u128::from(cycle) * TICKS).div_ceil(u128::from(hz));
    Instant::from_ps(u64::try_from(ps).expect("an instant of the line"))
}

/// The instants `run_until` is given: the first edges at or after them end slices inside instructions, between them,
/// and between two picoseconds at 48 MHz and 120 MHz; the last lies past the `BKPT`.
const UNTIL: [u64; 8] = [
    1, 62_500, 104_167, 145_834, 250_000, 300_000, 437_500, 1_000_000,
];

/// The core at `hz` runs the program in slices up to each of [`UNTIL`]: each slice reaches the edge of its cycles, and
/// each access is at the edge of its cycle from the machine's start; the `BKPT` halts at the edge of cycle 35.
fn check(hz: u64) {
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    let freq = Freq::from_hz(hz).expect("hz is a frequency");
    let mut bus = Bus::<Chip>::new(Chip {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        seen: Vec::new(),
        clock: Input::new(Digital::clock(Clock::new(freq, Instant::from_ps(0)))),
    });
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&Flash::table().code(ENTRY, &program()).0);
    let translator = Translator::new().expect("the translator builds");
    let mut core = CortexM::new(config, bus, translator);
    for t in UNTIL.map(Instant::from_ps) {
        let reached = core.run_until(t);
        if core.stop().is_none() {
            assert_eq!(
                reached,
                edge_of(hz, core.cycles().get()),
                "{hz} Hz until {t:?}"
            );
        }
    }
    let want: Vec<Instant> = accesses()
        .into_iter()
        .map(|cycle| edge_of(hz, cycle))
        .collect();
    assert_eq!(core.bus().state().seen, want, "{hz} Hz");
    let stop = core.stop().expect("the core halted at the BKPT");
    assert_eq!(
        (stop.reason, stop.at),
        (Reason::Halted, edge_of(hz, 35)),
        "{hz} Hz"
    );
}

sim_test_support::test_each!(check; [
    each_access_at_48_mhz_is_at_the_edge_of_its_cycle = 48_000_000,
    each_access_at_120_mhz_is_at_the_edge_of_its_cycle = 120_000_000,
    each_access_at_160_mhz_is_at_the_edge_of_its_cycle = 160_000_000,
]);
