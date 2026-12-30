//! BKPT on the translator: the run ends with
//! a stop at its address, which the architecture resolves: a halt with
//! halting debug enabled [DDI0553 rB.z §B13.4.4 p.334], else `DebugMonitor`, which escalates to `HardFault` with
//! HFSR.DEBUGEVT [DDI0553 rB.z §B13.4.1 p.322 RDVCR]. BKPT is unconditional [DDI0553 rB.z §C2.4.25 p.579]. Cycles
//! from the M4 table (costs.rs): MOV, ADD, IT, and BKPT 1 each, an exception's entry 12.

use sim::Transfers;
use sim::memory::{Bus, Shape, Target};
use sim::signal::{Digital, Input};
use sim::time::{Clock, CycleAt, Freq, Instant};
use sim_arch_armv8m::{Exception, ExecutionState, Fpu, Stop as Reason};
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};

use crate::{CortexM, CortexMChip, CortexMConfig, Stop};

const FLASH: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;
/// The reset handler: right after the vector table of 16 words and the 16 handlers' words.
const ENTRY: u32 = FLASH + 0x80;
/// `BKPT #0`.
const BKPT: u16 = 0xBE00;

/// The test chip's state: its flash, its RAM, and the core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    flash: Flash<0x1000>,
    ram: Ram<0x800>,
    clock: Input<Digital>,
}

/// The core's clock input at 160 MHz.
fn clock() -> Input<Digital> {
    let freq = Freq::from_hz(160_000_000).expect("160 MHz is a frequency");
    Input::new(Digital::clock(Clock::new(freq, Instant::from_ps(0))))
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

/// A core on the translator with `code` at `ENTRY`, halting debug as given, every handler a BKPT.
fn core(code: &[u16], halting_debug: bool) -> CortexM<Chip> {
    core_with(code, halting_debug, BKPT)
}

/// The address of the handler of exception `n`: a word each after the table of 16 vectors.
const fn handler(n: u32) -> u32 {
    FLASH + 0x40 + 4 * n
}

/// The exception number of `HardFault` [DDI0553 rB.z §B3.9 p.80].
const HARD_FAULT: u32 = 3;
/// HFSR.DEBUGEVT and HFSR.FORCED [DDI0553 rB.z §D1.2.123 p.1671]; CFSR.UNDEFINSTR, UFSR bit 0 [DDI0553 rB.z §D1.2.11
/// p.1477, §D1.2.270 p.1899].
const DEBUGEVT: u32 = 1 << 31;
const FORCED: u32 = 1 << 30;
const UNDEFINSTR: u32 = 1 << 16;
/// `B .`: a handler that loops on itself.
const LOOP: u16 = 0xE7FE;

/// The word at `addr` of the RAM.
fn ram_word(core: &CortexM<Chip>, addr: u32) -> u32 {
    let view = core.bus().view(RAM).expect("the RAM has a view");
    let at = (addr - RAM) as usize;
    u32::from_le_bytes([view[at], view[at + 1], view[at + 2], view[at + 3]])
}

/// A core on the translator with `code` at `ENTRY`, halting debug as given: the vector table at `FLASH`, the stack,
/// `ENTRY`, then `handler(n)` with bit 0 set for each exception `n` from 2 to 15; each handler a BKPT, but the
/// `HardFault` handler `hard_fault`.
fn core_with(code: &[u16], halting_debug: bool, hard_fault: u16) -> CortexM<Chip> {
    let mut words = vec![RAM + 0x400, ENTRY | 1];
    words.extend((2..16).map(|n| handler(n) | 1));
    words.extend((0..16).map(|n| u32::from(if n == HARD_FAULT { hard_fault } else { BKPT })));
    let mut flash: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    flash.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug,
    };
    let mut bus = Bus::new(Chip {
        flash: Flash,
        ram: Ram,
        clock: clock(),
    });
    bus.view_mut(FLASH).expect("the flash has a view")[..flash.len()].copy_from_slice(&flash);
    CortexM::new(
        config,
        bus,
        Translator::new().expect("the translator builds"),
    )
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

/// Without halting debug the BKPT raises `DebugMonitor`, which can't pend without `DEMCR.MON_EN` and escalates to
/// `HardFault` with HFSR.DEBUGEVT, not FORCED [DDI0553 rB.z §E2.1.117 p.1970, §E2.1.195 p.2011 lines 11-12]: taken,
/// the frame's return address the BKPT's own [DDI0553 rB.z §B3.18 p.105], at SP - 0x20 [§E2.1.335 p.2061]; the core
/// runs on in its handler, a loop.
#[test]
fn a_bkpt_without_halting_debug_raises_a_debug_event() {
    let mut core = core_with(&TWO_HALTS, false, LOOP);
    core.run_until(at(100));
    let state = core.state();
    assert_eq!((core.stop(), state.ipsr), (None, HARD_FAULT));
    assert_eq!((state.hfsr, state.cfsr), (DEBUGEVT, 0));
    assert_eq!(ram_word(&core, RAM + 0x400 - 0x20 + 0x18), ENTRY + 2);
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

/// A raise is no breakpoint: `UDF #0` [DDI0553 rB.z §C2.4.259 p.971] raises UNDEFINSTR, which escalates to
/// `HardFault`, FORCED, with USGFAULTENA 0 from reset [DDI0553 rB.z §E2.1.117 p.1969-1970, §E2.1.195 p.2011]; its
/// handler's BKPT halts. The cycles: MOVS 1, UDF 1, the entry 12, BKPT 1.
#[test]
fn a_raise_is_no_breakpoint() {
    let mut core = core(&[0x2001, 0xDE00, BKPT], true);
    core.run_until(at(100));
    assert_eq!(core.stop(), Some(halted(15, handler(HARD_FAULT))));
    let state = core.state();
    assert_eq!(
        (state.ipsr, state.cfsr, state.hfsr, state.exception),
        (HARD_FAULT, UNDEFINSTR, FORCED, Exception::None.into())
    );
    assert_eq!(ram_word(&core, RAM + 0x400 - 0x20 + 0x18), ENTRY + 2);
}

/// Each target of the test chip through the chip's path: the flash reads its bytes and ignores a write, the RAM reads
/// what was written.
#[test]
fn the_test_chip_s_flash_and_ram_answer_the_path() {
    use sim::memory::Width;
    let chip = Chip {
        flash: Flash,
        ram: Ram,
        clock: clock(),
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

impl CortexMChip for Chip {
    const CLOCK: fn(&Self) -> &Input<Digital> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);
