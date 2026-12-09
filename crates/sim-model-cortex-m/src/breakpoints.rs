//! BKPT on the translator (specs/planned/handler-tier/benchmark-instructions.md, "Public API"): the run ends with
//! a stop at its address, which the ISA resolves: a halt with
//! halting debug enabled [DDI0553 rB.z §B13.4.4 p.334], else `DebugEvent` [DDI0553 rB.z §B13.4.1 p.322 RDVCR]. BKPT
//! is unconditional [DDI0553 rB.z §C2.4.25 p.579]. Cycles from the M4 table (costs.rs): MOV, ADD, IT, and BKPT 1
//! each.

use sim::Transfers;
use sim::memory::{Bus, Shape, Target};
use sim::time::{CycleAt, Freq, Instant};
use sim_engine::Translator;
use sim_isa_armv8m::{Exception, ExecutionState, Stop as Reason};
use sim_model_bench::memory::{Flash, Ram};

use crate::{CortexM, CortexMConfig, Stop};

const FLASH: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;
/// The reset handler: right after the two words of the vector table.
const ENTRY: u32 = FLASH + 8;
/// `BKPT #0`.
const BKPT: u16 = 0xBE00;

/// The test chip's state: its flash and its RAM.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    flash: Flash<0x1000>,
    ram: Ram<0x800>,
}

/// The test chip: 4 KiB of flash at [`FLASH`], 2 KiB of RAM at [`RAM`].
const CHIP: &[Target<Chip>] = &[
    Target {
        base: FLASH,
        shape: Shape::of::<Flash<0x1000>>(),
        read: |c: &mut Chip, view, access| sim::memory::read(&mut c.flash, view, access),
        write: |c: &mut Chip, view, access, value| {
            sim::memory::write(&mut c.flash, view, access, value)
        },
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<0x800>>(),
        read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
    },
];

/// The instant of the edge of cycle `n` at 160 MHz: 6 250 ps a cycle.
const fn at(n: u64) -> Instant {
    Instant::from_ps(n * 6_250)
}

/// A core on the translator with `code` at `ENTRY`, halting debug as given.
fn core(code: &[u16], halting_debug: bool) -> CortexM<Chip> {
    let mut flash: Vec<u8> = [RAM + 0x400, ENTRY | 1]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    flash.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    let config = CortexMConfig {
        clock: Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
        vtor: FLASH,
        halting_debug,
    };
    let mut bus = Bus::new(Chip {
        flash: Flash,
        ram: Ram,
    });
    bus.view_mut(FLASH).expect("the flash has a view")[..flash.len()].copy_from_slice(&flash);
    CortexM::new(
        config,
        bus,
        Translator::new().expect("the translator builds"),
    )
    .expect("the core builds")
}

/// `movs r0, #1`, `bkpt`, `movs r0, #2`, `adds r0, #1`, `bkpt`.
const TWO_HALTS: [u16; 5] = [0x2001, BKPT, 0x2002, 0x3001, BKPT];

/// A halt at `pc` at the edge of cycle `cycles`.
const fn halted(cycles: u64, pc: u32) -> Stop {
    Stop {
        reason: Reason::Halted,
        pc,
        at: at(cycles),
    }
}

/// With halting debug the core halts at the BKPT, its cycle charged; a resume past it runs on to the next.
#[test]
fn a_bkpt_halts_the_core_and_a_resume_runs_on() {
    let mut core = core(&TWO_HALTS, true);
    assert_eq!(core.run_until(at(100)), at(100));
    assert_eq!(
        (core.stop(), core.state().pc),
        (Some(halted(2, ENTRY + 2)), ENTRY + 2)
    );
    let state = core.state();
    assert_eq!(
        (state.execution_state, state.exception),
        (ExecutionState::Halted.into(), Exception::None.into())
    );
    assert_eq!(core.resume(ENTRY + 4), Ok(()));
    core.run_until(at(100));
    assert_eq!(
        (core.stop(), core.state().pc),
        (Some(halted(5, ENTRY + 8)), ENTRY + 8)
    );
    assert_eq!(core.state().r[0], 3);
    assert_eq!(core.cycles(), CycleAt::new(5));
}

/// Without halting debug the BKPT escalates to `DebugEvent`, the core running, stopped at the BKPT.
#[test]
fn a_bkpt_without_halting_debug_raises_a_debug_event() {
    let mut core = core(&TWO_HALTS, false);
    core.run_until(at(100));
    let stop = Some(Stop {
        reason: Reason::Exception(Exception::DebugEvent),
        pc: ENTRY + 2,
        at: at(2),
    });
    assert_eq!((core.stop(), core.state().pc), (stop, ENTRY + 2));
    let execution = core.state().execution_state;
    assert_eq!(execution, u32::from(ExecutionState::Running));
}

/// BKPT in an IT block whose condition fails halts all the same: `IT EQ` with Z clear after reset, then `bkpt`.
#[test]
fn a_bkpt_whose_condition_fails_halts() {
    let mut core = core(&[0xBF08, BKPT, BKPT], true);
    core.run_until(at(100));
    assert_eq!(
        (core.stop(), core.state().pc),
        (Some(halted(2, ENTRY + 2)), ENTRY + 2)
    );
}

/// A run that ends otherwise stops the core with no breakpoint resolved: `UDF #0` [DDI0553 rB.z §C2.4.259 p.971]
/// stops it at the UDF with UNDEFINSTR, halting debug enabled and the core running.
#[test]
fn a_raise_is_no_breakpoint() {
    let mut core = core(&[0x2001, 0xDE00, BKPT], true);
    core.run_until(at(100));
    let reason = core.stop().map(|stop| stop.reason);
    assert_eq!(reason, Some(Reason::Exception(Exception::UndefInstr)));
    assert_eq!(core.state().pc, ENTRY + 2);
    let execution = core.state().execution_state;
    assert_eq!(execution, u32::from(ExecutionState::Running));
}

/// Each target of the test chip through the chip's path: the flash reads its bytes and ignores a write, the RAM reads
/// what was written.
#[test]
fn the_test_chip_s_flash_and_ram_answer_the_path() {
    use sim::memory::Width;
    let chip = Chip {
        flash: Flash,
        ram: Ram,
    };
    let (mut soc, at) = (Bus::<Chip>::new(chip), Instant::from_ps(0));
    soc.view_mut(FLASH)
        .expect("the flash has a view")
        .fill(0xA5);
    assert_eq!(
        Transfers::split(FLASH, Width::W8).write(0, &mut |t, v| soc.write(t, v, || at)),
        Ok(())
    );
    assert_eq!(
        Transfers::split(FLASH, Width::W8).read(&mut |t| soc.read(t, || at).map(|(v, _)| v)),
        Ok(0xA5)
    );
    assert_eq!(
        Transfers::split(RAM, Width::W8).write(0x5A, &mut |t, v| soc.write(t, v, || at)),
        Ok(())
    );
    assert_eq!(
        Transfers::split(RAM, Width::W8).read(&mut |t| soc.read(t, || at).map(|(v, _)| v)),
        Ok(0x5A)
    );
}

/// Sorted and apart, checked at compile time; the test chip: the flash below the RAM, each window's ends and each
/// target's bytes of the core built on it even.
#[test]
fn the_test_chip_s_description_is_sorted_and_its_ends_are_even() {
    assert!(CHIP[0].base + CHIP[0].shape.size() <= CHIP[1].base);
    let core = core(&[BKPT], true);
    let lengths =
        [FLASH, RAM].map(|base| core.bus().view(base).expect("each memory has a view").len());
    for target in CHIP {
        assert_eq!((target.base % 4, target.shape.size() % 4), (0, 0));
    }
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the flash's and the RAM's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes = [Shape::of::<Flash<0x1000>>(), Shape::of::<Ram<0x800>>()];
    let described: Vec<Shape> = CHIP.iter().map(|target| target.shape).collect();
    assert_eq!(described, shapes);
}

impl sim::memory::Chip for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);
