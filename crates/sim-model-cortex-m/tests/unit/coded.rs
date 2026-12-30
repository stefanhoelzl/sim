//! The agenda on a chip of models alone whose callbacks and wake-ups store into the code the core runs
//! (specs/architecture/agenda.md, "The early end"): a wake-up between runs that stores into translated
//! code makes the core translate it anew; each answer of a store and of a load of one form, which stores into code, ends
//! the run, both, or neither, split or not, or refuses; a cold copy whose access ends the run before a load of the pc
//! from an unaligned address, which the core skips; and a copy whose own instruction its access changed, whose fetch
//! faults. The values are worked out by hand from the programs: each patch turns a `MOVS rd, #1` into `MOVS rd, #2`,
//! which only a core that translates the patched bytes anew sees.

use sim::CoreState;
use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, View, Width,
};
use sim::signal::{Digital, Input};
use sim::time::Instant;
use sim_arch_armv8m::{
    Armv8m, Armv8mConfig, Fpu, PriorityBits, Resolution, Stop as Reason, Unpredictable,
};
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, costs};

use crate::agenda::{budget, first_run, imm, ldr, mov32, str};
use crate::{BKPT, FLASH, Flash, HARD_FAULT, RAM, RAM_SIZE, clock, config, handler};

/// The scratch window, after the RAM: executable, its bytes the code, its registers at `REGS`.
const SCRATCH: u32 = 0x2001_0000;
const REGS: u32 = SCRATCH + 0xF00;

/// The registers' offsets: a write of `ARM` arms the model that many picoseconds after it, none for 0, a read 1 ps after
/// it; a write of `PATCH` stores its value's low halfword at the offset in its high one; of `PATCH_END`, the same, and
/// arms the model 1 ps after it; a read of `READ_PATCH` stores the chip's `patch` so, of `READ_PATCH_END` its
/// `patch_end` and arms the model; a read of `PLAIN` stores 1 into its own bytes, outside the code; an access of
/// `FAULT` arms the model and refuses; every other answers 0.
const ARM: u32 = 0xF00;
const PATCH: u32 = 0xF04;
const PATCH_END: u32 = 0xF08;
const READ_PATCH: u32 = 0xF0C;
const READ_PATCH_END: u32 = 0xF10;
const FAULT: u32 = 0xF14;
const PLAIN: u32 = 0xF18;

/// `MOVS rd, #imm8` (T1, §C2.4.118): Alu 1.
const fn movs(rd: u16, imm8: u16) -> u16 {
    0x2000 | rd << 8 | imm8
}

/// The patch of the halfword at `addr` to `halfword`, as the registers take it.
const fn patch(addr: u32, halfword: u16) -> u32 {
    (addr - SCRATCH) << 16 | halfword as u32
}

/// The chip's state: its memories, its patches, the wake-ups' patch and instants, and the core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct Coded {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    patch: u32,
    patch_end: u32,
    wake_patch: Option<u32>,
    woken: Vec<Instant>,
    clock: Input<Digital>,
}

/// The scratch window: 4 KiB of bytes, the registers a callback range both ways.
struct Scratch;

impl MemoryView for Scratch {
    const SIZE: u32 = 0x1000;
    const BACKED: u32 = 0x1000;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: ARM,
        end: PLAIN + 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// Stores the patch `value` into the view of the scratch window.
fn store(view: &mut View<'_>, value: u32) -> Result<(), BusFault> {
    view.store(value >> 16, Width::W16, value & 0xFFFF)
}

/// Arms the model 1 ps after `access`.
fn arm(view: &mut View<'_>, access: Access) {
    view.wake_at(Some(Instant::from_ps(access.instant().as_ps() + 1)));
}

/// A read of the registers.
fn scratch_read(s: &mut Coded, view: &mut View<'_>, access: Access) -> Result<u32, BusFault> {
    match access.offset() & !3 {
        ARM => arm(view, access),
        READ_PATCH => store(view, s.patch)?,
        READ_PATCH_END => {
            store(view, s.patch_end)?;
            arm(view, access);
        }
        FAULT => {
            arm(view, access);
            return Err(BusFault::new());
        }
        PLAIN => view.store(PLAIN, Width::W32, 1)?,
        _ => {}
    }
    Ok(0)
}

/// A write of the registers.
fn scratch_write(
    _: &mut Coded,
    view: &mut View<'_>,
    access: Access,
    value: u32,
) -> Result<(), BusFault> {
    match access.offset() {
        ARM => {
            let at = Instant::from_ps(access.instant().as_ps() + u64::from(value));
            view.wake_at((value > 0).then_some(at));
        }
        PATCH => store(view, value)?,
        PATCH_END => {
            store(view, value)?;
            arm(view, access);
        }
        FAULT => {
            arm(view, access);
            return Err(BusFault::new());
        }
        _ => {}
    }
    Ok(())
}

/// The chip: the flash, the RAM, and the scratch window, whose model stores its patch where it has one.
struct Patched;

impl Chip for Patched {
    type State = Coded;
    const TARGETS: &'static [Target<Coded>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |s: &mut Coded, view, access| sim::memory::read(&mut s.flash, view, access),
            write: |s: &mut Coded, view, access, value| {
                sim::memory::write(&mut s.flash, view, access, value)
            },
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.ram, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.ram, view, access, value),
        },
        Target {
            base: SCRATCH,
            shape: Shape::of::<Scratch>(),
            read: scratch_read,
            write: scratch_write,
        },
    ];
    const MODELS: &'static [Model<Coded>] = &[Model {
        target: SCRATCH,
        wake: |s, view, at| {
            if let Some(value) = s.wake_patch {
                let _ = store(view, value);
            }
            s.woken.push(at);
        },
    }];
}

impl CortexMChip for Patched {
    const CLOCK: fn(&Coded) -> &Input<Digital> = |s| &s.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// The bus with `code` at the scratch window's start, where reset goes, the patches `(patch, patch_end, wake_patch)`.
fn bus(code: &[u16], (patch, patch_end, wake_patch): (u32, u32, Option<u32>)) -> Bus<Patched> {
    let mut bus = Bus::new(Coded {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        patch,
        patch_end,
        wake_patch,
        woken: Vec::new(),
        clock: clock(),
    });
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&Flash::table().word(FLASH + 4, SCRATCH | 1).0);
    let bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bus.view_mut(SCRATCH)
        .expect("the scratch window has a view")[..bytes.len()]
        .copy_from_slice(&bytes);
    bus
}

/// The machine of [`bus`], run to 1 µs.
fn run(code: &[u16], patches: (u32, u32, Option<u32>)) -> CortexM<Patched> {
    let mut machine = CortexM::new(
        config(FLASH, true),
        bus(code, patches),
        Translator::new().expect("the translator builds"),
    );
    machine.run_until(Instant::from_ps(1_000_000));
    machine
}

/// The address of halfword `k` of the code.
fn at_halfword(k: usize) -> u32 {
    SCRATCH + 2 * u32::try_from(k).expect("a short program")
}

/// A wake-up between two runs that patches a loop's `MOVS r1, #1` ends it: the next run translates the loop anew. `r2`
/// the registers, `r0` 20 000; a store of `r0` to `ARM`; then the loop at halfword 9 while `r1` isn't 2.
#[test]
fn a_wake_up_that_stores_into_translated_code_makes_the_core_translate_it_anew() {
    let mut program = mov32(2, REGS).to_vec();
    program.extend(mov32(0, 20_000));
    program.extend([
        str(0, 2, imm(ARM - ARM)),
        movs(1, 1),
        0x2902, // CMP r1, #2 (T1, §C2.4.40)
        0xD1FC, // BNE to the MOVS (T1, §C2.4.19)
        BKPT,
    ]);
    let core = run(&program, (0, 0, Some(patch(at_halfword(9), movs(1, 2)))));
    assert_eq!(core.stop().map(|stop| stop.reason), Some(Reason::Halted));
    assert_eq!(core.state().r[1], 2);
    assert_eq!(core.bus().state().woken.len(), 1);
}

/// Each answer of a store and of a load, `STR` and `LDR` (T1) alike, the patches of `MOVS r4..r7, #1` seen: a store
/// with no change; one that patches the next instruction, and one that also ends the run; one that only ends it; a load
/// that patches, one that also ends the run, and one that stores outside the code; a store split over four `NOP`s
/// (T1, §C2.4.130), which stores their own bytes again; and a split load whose second half patches the
/// `MOVS r7` the block it runs in began at, again, and ends the run. `r2` the registers,
/// `r3`, `r5` the store's patches.
#[test]
fn each_answer_of_a_store_and_a_load_into_code_takes_its_path() {
    let mut program = mov32(2, REGS).to_vec();
    program.extend(mov32(3, patch(at_halfword(14), movs(4, 2))));
    program.extend(mov32(5, patch(at_halfword(16), movs(5, 2))));
    program.extend([
        str(0, 2, imm(PLAIN - ARM)),
        str(3, 2, imm(PATCH - ARM)),
        movs(4, 1),
        str(5, 2, imm(PATCH_END - ARM)),
        movs(5, 1),
        movs(0, 1),
        str(0, 2, imm(ARM - ARM)),
        ldr(1, 2, imm(READ_PATCH - ARM)),
        movs(6, 1),
        ldr(1, 2, imm(READ_PATCH_END - ARM)),
        movs(7, 1),
        ldr(1, 2, imm(PLAIN - ARM)),
    ]);
    // Halfwords 24 to 27 are NOPs of the block the last end began, whose bytes from the second on, 0x00BF00BF, the
    // split store stores again.
    program.extend([0xBF00; 4]);
    program.extend(mov32(0, at_halfword(24) + 1));
    program.extend(mov32(1, 0x00BF_00BF));
    program.push(str(1, 0, 0));
    program.extend(mov32(0, REGS + READ_PATCH_END - ARM - 2));
    program.extend([ldr(1, 0, 0), BKPT]);
    let patches = (
        patch(at_halfword(20), movs(6, 2)),
        patch(at_halfword(22), movs(7, 2)),
        None,
    );
    let core = run(&program, patches);
    assert_eq!(core.stop().map(|stop| stop.reason), Some(Reason::Halted));
    let r = core.state().r;
    assert_eq!([r[4], r[5], r[6], r[7]], [2; 4]);
    // The wake-ups of the store that patched, the store of `ARM`, the load that patched, and the split load; the last
    // runs at the halt, whether or not the split load ended the run.
    assert_eq!(core.bus().state().woken.len(), 4);
}

/// A store and a split load that arm the model and refuse end in the `HardFault` handler, the model woken once.
#[test]
fn a_store_and_a_split_load_that_arm_and_refuse_take_the_fault() {
    let mut store = mov32(2, REGS).to_vec();
    store.extend([str(0, 2, imm(FAULT - ARM)), BKPT]);
    let mut load = mov32(0, REGS + FAULT - ARM + 2).to_vec();
    load.extend([ldr(1, 0, 0), BKPT]);
    for program in [store, load] {
        let first = first_run(&bus(&program, (0, 0, None)));
        assert_eq!(first, (2, CoreState::Running), "{program:x?}");
        let core = run(&program, (0, 0, None));
        assert_eq!(
            core.stop().map(|stop| stop.pc),
            Some(handler(HARD_FAULT)),
            "{program:x?}"
        );
        assert_eq!(core.bus().state().woken.len(), 1, "{program:x?}");
    }
}

/// Every case of UNPREDICTABLE a NOP.
const fn nop(_: Unpredictable) -> Resolution {
    Resolution::Nop
}

/// A load of the pc from an unaligned address that a core skips, `LDR.W pc, [r0]` (T3, §C2.4.78), whose split read
/// arms the model: its copy goes on past the access and ends the run at the next instruction, `MOVS r1, #7`, which the
/// next run executes.
#[test]
fn a_copy_that_skips_a_load_of_the_pc_ends_the_run_at_the_next_instruction() {
    let mut program = mov32(0, REGS - 2).to_vec();
    program.extend([0xF8D0, 0xF000, movs(1, 7), BKPT]);
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, costs::m4)
        .expect("the Armv8m configuration is valid")
        .with_unpredictable(nop);
    let bus = bus(&program, (0, 0, None));
    arch.reset(&bus, FLASH, true);
    let (mut core, mut bus) = (Core::new(arch), TrackedBus::new(bus));
    let mut translator = Translator::<Armv8m, Patched>::new().expect("the translator builds");
    let first = translator.run(&mut core, &mut bus, budget(1_000));
    assert_eq!(first.core, CoreState::Running);
    let state = core.arch().state();
    assert_eq!((state.pc, state.r[1]), (at_halfword(6), 0));
    translator.run(&mut core, &mut bus, budget(1_000));
    assert_eq!(core.arch().state().r[1], 7);
}

/// A store at the scratch window's last halfword that patches itself into the first halfword of a 32-bit encoding and
/// ends the run: its copy, compiled from the new bytes at its first use, fetches past the window, which faults, as a
/// block's fetch would (specs/architecture/agenda.md, "Limits"). `r2` the registers, `r5` the patch, `r6` the store's
/// address, Thumb; `BX r6` (T1, §C2.4.27).
#[test]
fn a_copy_whose_own_bytes_its_access_changed_fetches_them_anew() {
    let last = SCRATCH + 0xFFE;
    let mut program = mov32(2, REGS).to_vec();
    program.extend(mov32(5, patch(last, 0xF000)));
    program.extend(mov32(6, last | 1));
    program.push(0x4730);
    let mut bus = bus(&program, (0, 0, None));
    bus.view_mut(SCRATCH)
        .expect("the scratch window has a view")[0xFFE..]
        .copy_from_slice(&str(5, 2, imm(PATCH_END - ARM)).to_le_bytes());
    let mut core = CortexM::new(
        config(FLASH, true),
        bus,
        Translator::new().expect("the translator builds"),
    );
    core.run_until(Instant::from_ps(1_000_000));
    assert_eq!(core.stop().map(|stop| stop.pc), Some(handler(HARD_FAULT)));
}
