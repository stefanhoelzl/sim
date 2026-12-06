//! The engine's access (specs/planned/memory-access/helper.md, "How it works"): every load and store of the generated
//! code, the RAM's and the flash's among them, calls it, and it reaches its target at the edge of the accessing
//! instruction's first cycle, as the instant tests (instants.rs) work out; a warm run of accesses allocates nothing.
//! Each count and instant is worked out by hand from the test's costs (main.rs, `cost`) at 160 MHz, 6 250 ps a cycle.

use sim::memory::{Access, Bus, BusFault, CallbackRange, MemoryView, Shape, Target, View, Width};
use sim::time::{Clock, CycleAt, Freq, Instant};
use sim::{CycleBudget, RunEnd};
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::{Flash, Ram};
use sim_test_support::allocations;

use crate::{B_SELF, CODE, RAM, isa, run};

/// The picoseconds of a cycle at 160 MHz.
const PERIOD: u64 = 6_250;
const CHIP_CODE: u32 = 0x100;
const CHIP_RAM: u32 = 0x100;

/// What a recording model saw: a read's access, or a write's access and value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Read(Access),
    Write(Access, u32),
}

/// What a recording model saw, in the chip's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Record {
    seen: Vec<Seen>,
}

/// A model that records each access before its model answers it: one callback range both ways, from `FROM` to the
/// window's end, over the bytes of the model `M`.
struct Recording<'a, M, const FROM: u32> {
    model: M,
    record: &'a mut Record,
}

impl<M: MemoryView, const FROM: u32> MemoryView for Recording<'_, M, FROM> {
    const SIZE: u32 = M::SIZE;
    const BACKED: u32 = M::BACKED;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: FROM,
        end: M::SIZE,
        read: true,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        self.record.seen.push(Seen::Read(access));
        sim::memory::read(&mut self.model, view, access)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        self.record.seen.push(Seen::Write(access, value));
        sim::memory::write(&mut self.model, view, access, value)
    }
}

/// The start of the recording flash's range: below it, the code's bytes, which the translator fetches, and a fetch
/// faults in a range with a read callback.
const FLASH_FROM: u32 = 0x40;

/// The recording flash.
type RecordingFlash<'a> = Recording<'a, Flash<CHIP_CODE>, FLASH_FROM>;

/// The recording RAM.
type RecordingRam<'a> = Recording<'a, Ram<CHIP_RAM>, 0>;

/// The test chip: the code in a recording flash at `CODE`, a recording RAM at `RAM`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Chip {
    flash: Record,
    ram: Record,
}

const CHIP: &[Target<Chip>] = &[
    Target {
        base: CODE,
        shape: Shape::of::<RecordingFlash<'static>>(),
        read: |c, view, access| {
            let mut flash = RecordingFlash {
                model: Flash,
                record: &mut c.flash,
            };
            sim::memory::read(&mut flash, view, access)
        },
        write: |c, view, access, value| {
            let mut flash = RecordingFlash {
                model: Flash,
                record: &mut c.flash,
            };
            sim::memory::write(&mut flash, view, access, value)
        },
    },
    Target {
        base: RAM,
        shape: Shape::of::<RecordingRam<'static>>(),
        read: |c, view, access| {
            let mut ram = RecordingRam {
                model: Ram,
                record: &mut c.ram,
            };
            sim::memory::read(&mut ram, view, access)
        },
        write: |c, view, access, value| {
            let mut ram = RecordingRam {
                model: Ram,
                record: &mut c.ram,
            };
            sim::memory::write(&mut ram, view, access, value)
        },
    },
];

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the recording flash's and the
/// recording RAM's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = CHIP.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<RecordingFlash<'static>>(),
            Shape::of::<RecordingRam<'static>>()
        ]
    );
}

/// Sorted and apart, checked at compile time, of the test chip: each base and size a multiple of 4, and its
/// bytes of even lengths.
#[test]
fn the_chip_s_description_is_sorted_and_its_ends_are_even() {
    assert!(CHIP[0].base + CHIP[0].shape.size() <= CHIP[1].base);
    let chip = chip(&[]);
    let lengths = [CODE, RAM].map(|base| {
        chip.view(base)
            .expect("the code and the RAM have a view")
            .len()
    });
    for target in CHIP {
        assert_eq!((target.base % 4, target.shape.size() % 4), (0, 0));
    }
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
}

impl sim::memory::Chip for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

fn chip(code: &[u16]) -> Bus<Chip> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CHIP_CODE as usize, 0);
    let mut bus = Bus::new(Chip {
        flash: Record::default(),
        ram: Record::default(),
    });
    bus.view_mut(CODE).expect("the code region has a view")[..bytes.len()].copy_from_slice(&bytes);
    bus
}

/// A core at 160 MHz at the start of `code` on the chip, r2 at `base`.
fn core(code: &[u16], base: u32) -> Core<Armv8m, Bus<Chip>> {
    let mut state = Armv8mState {
        t: 1,
        pc: CODE,
        sp: RAM + CHIP_RAM,
        ..Armv8mState::default()
    };
    state.r[2] = base;
    Core::new(
        isa(48),
        state,
        Clock::new(Freq::from_hz(160_000_000).expect("160 MHz is a frequency"))
            .expect("a clock at 160 MHz"),
        CycleBudget::new(CycleAt::ZERO),
        chip(code),
    )
}

fn state(core: &Core<Armv8m, Bus<Chip>>) -> &Chip {
    core.bus().state()
}

/// `MOVS r0, #1` (§C2.4.119), Alu 1; `LDR r1, [r2]` (T1, §C2.4.78) at cycle 1, Load 3; `STR r0, [r2, #4]` (T1,
/// §C2.4.183) at cycle 4, Store 4; `MOVS r3, #2` at 8; `STRH r3, [r2, #8]` (T1, §C2.4.193) at cycle 9; `B .`: the
/// instant tests' program (instants.rs).
const PROGRAM: [u16; 6] = [0x2001, 0x6811, 0x6050, 0x2302, 0x8113, B_SELF];

/// What [`PROGRAM`] gives the target at r2, at its offset `offset`: a read at cycle 1, writes at 4 and 9.
fn expected(offset: u32) -> [Seen; 3] {
    let at = |n: u64| Instant::from_ps(n * PERIOD);
    [
        Seen::Read(Access::new(offset, Width::W32, at(1))),
        Seen::Write(Access::new(offset + 4, Width::W32, at(4)), 1),
        Seen::Write(Access::new(offset + 8, Width::W16, at(9)), 2),
    ]
}

/// The RAM and the flash take the path: each access reaches the model at its instruction's first edge, a write with
/// its value.
#[test]
fn a_read_and_a_write_reach_the_ram_and_the_flash_at_their_instants() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut ram = core(&PROGRAM, RAM + 0x10);
    assert_eq!(run(&mut translator, &mut ram, 200), RunEnd::BudgetSpent);
    assert_eq!(state(&ram).ram.seen, expected(0x10));
    assert_eq!(state(&ram).flash.seen, []);
    let mut translator = Translator::new().expect("the translator builds");
    let mut flash = core(&PROGRAM, CODE + 0x40);
    assert_eq!(run(&mut translator, &mut flash, 200), RunEnd::BudgetSpent);
    assert_eq!(state(&flash).flash.seen, expected(0x40));
    assert_eq!(state(&flash).ram.seen, []);
}

/// `LDR r1, [r2]`; `LDR r3, [r2, #4]` (T1, §C2.4.78); `STR r1, [r2, #8]` (T1, §C2.4.183); `SUBS r0, #1` (T2,
/// §C2.4.230); `BNE` back to the first `LDR` (T1, §C2.4.19: -12 from the pc of 4 past it); `B .`: two loads and a
/// store each loop.
const LOOP: [u16; 6] = [0x6811, 0x6853, 0x6091, 0x3801, 0xD1FA, B_SELF];

/// The loops of a run of [`LOOP`].
const LOOPS: u32 = 100;

fn looping() -> Core<Armv8m, Bus<Chip>> {
    let mut core = core(&LOOP, RAM);
    core.state.r[0] = LOOPS;
    core
}

fn reads_and_writes(core: &Core<Armv8m, Bus<Chip>>) -> (usize, usize) {
    let seen = &state(core).ram.seen;
    let reads = seen.iter().filter(|s| matches!(s, Seen::Read(_))).count();
    (reads, seen.len() - reads)
}

/// A guest loop of N loads and M stores on a recording RAM gives N reads and M writes: no access passes the RAM by.
#[test]
fn every_load_and_store_of_the_generated_code_reaches_the_ram() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = looping();
    assert_eq!(
        run(&mut translator, &mut core, 100_000),
        RunEnd::BudgetSpent
    );
    assert_eq!(core.state.pc, CODE + 10);
    let loops = LOOPS as usize;
    assert_eq!(reads_and_writes(&core), (2 * loops, loops));
}

/// A run over a warm cache whose every access takes the engine's access allocates nothing: the record's room reserved
/// before it.
#[test]
fn a_warm_run_of_accesses_allocates_nothing() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut warm = looping();
    run(&mut translator, &mut warm, 100_000);
    let mut core = looping();
    let chip = core.bus_mut().state_mut();
    chip.ram.seen.reserve(3 * LOOPS as usize);
    core.budget.set_deadline(CycleAt::new(100_000));
    let mut end = None;
    let counted = allocations(|| end = Some(translator.run(&mut core)));
    assert_eq!(end, Some(RunEnd::BudgetSpent));
    assert_eq!(
        reads_and_writes(&core),
        (2 * LOOPS as usize, LOOPS as usize)
    );
    assert_eq!(counted, 0);
}
