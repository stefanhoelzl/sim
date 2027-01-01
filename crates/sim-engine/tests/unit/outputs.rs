//! Code in the output of a transfer that a master moves late (specs/architecture/interceptors.md, "Code in an output"),
//! at the engine's interface, `TrackedBus::wake` and a run: a fetch from a range whose reads call ends the run before any
//! code runs, also on a clone of a bus whose range was set before; while such code is translated a run is one instruction
//! long, until no range stands or a change discards the code; code beside the range, or translated from its bytes once it
//! is released, is as any other; and a fault of such a fetch is raised only where it stands at the next run.
//!
//! The cycles: the test's costs (main.rs, `cost`) at 160 MHz; the encodings follow DDI0553 rB.z, each at its
//! instruction.

use sim::CoreState;
use sim::memory::{
    Access, AddressRange, Bus, BusFault, Bytes, CallbackRange, Chip, Interceptor, Master,
    MemoryView, Shape, Target, Transfer, View, Width,
};
use sim::time::{CycleAt, Instant, SimDuration};
use sim_arch_armv8m::Armv8m;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};

use crate::{B_SELF, CODE, RAM, Timed, marked, run};

const DMA: u32 = 0x4000_0000;
const LEN: u32 = 0x400;

/// The output: 8 bytes in the middle of the RAM.
const OUTPUT: u32 = RAM + 0x100;
/// Another output, which holds no code.
const OTHER: u32 = RAM + 0x200;

/// `ADDS r0, #1` (T2, §C2.4.5), Alu 1.
const ADDS: u16 = 0x3001;

/// What the master does at a wake-up.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Set(AddressRange),
    Release(AddressRange),
}

/// The master: what it does at its wake-ups, each at its instant in ps, and the halfwords that its catch-up stores, each
/// due at its instant.
#[derive(Clone, Debug, PartialEq)]
struct Dma {
    acts: Vec<(u64, Act)>,
    units: Vec<(u64, u32, u16)>,
}

impl Dma {
    fn wake(&mut self, view: &mut View<'_>) {
        match self.acts.remove(0).1 {
            Act::Set(range) => view.intercept(range),
            Act::Release(range) => view.release(range),
        }
        view.wake_at(self.acts.first().map(|&(ps, _)| Instant::from_ps(ps)));
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        while let Some(&(ps, addr, halfword)) = self.units.first()
            && ps <= through.as_ps()
        {
            let stored = bytes.store(addr, Width::W16, halfword.into());
            stored.expect("plain bytes");
            self.units.remove(0);
        }
    }
}

/// The register of the master, whose write wakes it at its instant.
struct Register;

impl MemoryView for Register {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(access.instant().into()));
        Ok(())
    }
}

/// The target at `base` of the model `M` of no state.
const fn target<M: MemoryView + Default>(base: u32) -> Target<Dma> {
    Target {
        base,
        shape: Shape::of::<M>(),
        read: |_, view, access| sim::memory::read(&mut M::default(), view, access),
        write: |_, view, access, value| sim::memory::write(&mut M::default(), view, access, value),
    }
}

struct Board;

impl Chip for Board {
    type State = Dma;
    const TARGETS: &'static [Target<Dma>] = &[
        target::<Flash<LEN>>(CODE),
        target::<Ram<LEN>>(RAM),
        Target {
            base: DMA,
            shape: Shape::of::<Register>(),
            read: |_, view, access| sim::memory::read(&mut Register, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Register, view, access, value),
        },
    ];
    const MASTERS: &'static [Master<Dma>] = &[Master {
        target: DMA,
        wake: |dma, view, _| {
            dma.wake(view);
            None
        },
        answer: |_, _, _, _| None,
    }];
    const INTERCEPTORS: &'static [Interceptor<Dma>] = &[Interceptor {
        target: DMA,
        catch_up: Dma::catch_up,
    }];
}

/// The output of 8 bytes at `start`.
fn output(start: u32) -> AddressRange {
    AddressRange {
        start: start.into(),
        end: u64::from(start) + 8,
        read: true,
        write: true,
    }
}

/// A core at `pc` with `program` there, in the RAM, beside the master `dma`, whose first act comes at instant 0.
fn machine(dma: Dma, pc: u32, program: &[u16]) -> Timed<Board> {
    let mut bus = Bus::<Board>::new(dma);
    let bytes = bus.view_mut(RAM).expect("the RAM has bytes");
    for (k, halfword) in program.iter().enumerate() {
        let at = (pc - RAM) as usize + 2 * k;
        bytes[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    let start = Transfer::new(DMA, Width::W32).expect("an aligned word");
    bus.write(start, 0, || Instant::from_ps(0))
        .expect("a register");
    let mut core = crate::timed_on(bus, &[]);
    core.jump(pc);
    core
}

/// A master that sets the output at [`OUTPUT`] at instant 0, and moves nothing.
fn setting() -> Dma {
    Dma {
        acts: vec![(0, Act::Set(output(OUTPUT)))],
        units: vec![],
    }
}

fn translator() -> Translator<Armv8m, Board> {
    Translator::new().expect("the translator builds")
}

/// The end of the next run that the wake-ups up to `core`'s instant give it, where it could go on to the last instant.
fn wake(core: &mut Timed<Board>) -> Instant {
    let now = core.instant();
    core.bus.wake(now, Instant::MAX)
}

/// The first instant after `core`'s, before its next edge: the end of a run one instruction long.
fn next(core: &Timed<Board>) -> Instant {
    core.instant() + SimDuration::from_ps(1)
}

/// A core at two `ADDS` in the output that stands, after the run that met it and the wake-ups after that.
fn inside(translator: &mut Translator<Armv8m, Board>, dma: Dma) -> Timed<Board> {
    let mut core = machine(dma, OUTPUT, &[ADDS, ADDS, B_SELF]);
    let end = wake(&mut core);
    let head = core.bus().head().unwrap_or(Instant::MAX);
    assert_eq!(end, head, "no code is translated yet");
    assert_eq!(run(translator, &mut core, 100), CoreState::Running);
    assert_eq!((core.now(), core.state().r[0]), (CycleAt::ZERO, 0));
    assert!(marked(&core, OUTPUT), "translated");
    assert_eq!(wake(&mut core), next(&core));
    core
}

/// The rules 2 and 3: the first run meets the output and ends with no cycle spent; then each run is one instruction long,
/// and the block's stepping version, translated from the output too, runs in it.
#[test]
fn a_fetch_from_an_output_ends_the_run_and_the_next_are_one_instruction_long() {
    let mut translator = translator();
    let mut core = inside(&mut translator, setting());
    for n in 1..=2_u32 {
        let cycle = u64::from(n);
        assert_eq!(run(&mut translator, &mut core, cycle), CoreState::Running);
        assert_eq!((core.now(), core.state().r[0]), (CycleAt::new(cycle), n));
        assert_eq!(wake(&mut core), next(&core));
    }
}

/// Rule 3's end by a change that discards the code, here the host's.
#[test]
fn a_change_that_discards_the_code_ends_the_short_runs() {
    let mut core = inside(&mut translator(), setting());
    let _: &mut Bus<Board> = core.bus.bus_mut();
    assert_eq!(wake(&mut core), Instant::MAX);
}

/// Rule 3's end by the release of the last range.
#[test]
fn a_release_of_the_last_range_ends_the_short_runs() {
    let mut dma = setting();
    dma.acts.push((6_250, Act::Release(output(OUTPUT))));
    let mut translator = translator();
    let mut core = inside(&mut translator, dma);
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    assert_eq!(wake(&mut core), Instant::MAX);
}

/// A set beside translated code shortens no run.
#[test]
fn a_set_apart_from_the_code_shortens_no_run() {
    let mut core = machine(setting(), OTHER, &[B_SELF]);
    assert_eq!(wake(&mut core), Instant::MAX);
    assert_eq!(wake(&mut core), Instant::MAX, "the range stands");
    // B 20 and its refill 100.
    assert_eq!(run(&mut translator(), &mut core, 1), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(120));
}

/// A clone of a bus whose range was set, and taken, before: its first fetch from the output meets it too. A halfword due
/// at instant 0, `ADDS r0, #16`, is then moved before the code runs.
#[test]
fn a_clone_s_first_fetch_from_an_output_ends_its_run() {
    let mut dma = setting();
    dma.units.push((0, OUTPUT, ADDS + 15));
    let mut core = machine(dma, OUTPUT, &[ADDS, B_SELF]);
    assert_eq!(wake(&mut core), Instant::MAX);
    let mut clone = core.clone();
    let mut translator = translator();
    assert_eq!(wake(&mut clone), Instant::MAX);
    assert_eq!(run(&mut translator, &mut clone, 1), CoreState::Running);
    assert_eq!((clone.now(), clone.state().r[0]), (CycleAt::ZERO, 0));
    // The catch-up discards the code, whose next fetch meets the output again; then the instruction runs.
    for _ in 0..2 {
        wake(&mut clone);
        assert_eq!(run(&mut translator, &mut clone, 1), CoreState::Running);
    }
    assert_eq!((clone.now(), clone.state().r[0]), (CycleAt::new(1), 16));
}

/// `B .` in the halfword just below the output, and in the one just past it: neither fetch touches it.
#[test]
fn code_just_beside_an_output_runs_on() {
    for pc in [OUTPUT - 2, OUTPUT + 8] {
        let mut core = machine(setting(), pc, &[B_SELF]);
        assert_eq!(wake(&mut core), Instant::MAX);
        assert_eq!(run(&mut translator(), &mut core, 1), CoreState::Running);
        assert_eq!(core.now(), CycleAt::new(120), "{pc:#x}");
    }
}

/// What a catch-up stored before code was translated from the same bytes, the range released since, doesn't discard that
/// code when another range is set: no code was fetched from an output.
#[test]
fn an_old_catch_up_s_bytes_don_t_discard_the_code_translated_after_it() {
    let dma = Dma {
        acts: vec![
            (0, Act::Set(output(OUTPUT))),
            (10, Act::Release(output(OUTPUT))),
            (1_000_000, Act::Set(output(OTHER))),
        ],
        units: vec![(5, OUTPUT, B_SELF)],
    };
    let mut core = machine(dma, OUTPUT, &[]);
    assert_eq!(wake(&mut core), Instant::from_ps(10), "the release's slot");
    core.bus.settle(Instant::from_ps(5));
    let end = core.bus.wake(Instant::from_ps(10), Instant::MAX);
    assert_eq!(end, Instant::from_ps(1_000_000));
    assert_eq!(run(&mut translator(), &mut core, 1), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(120), "the unit's B . runs");
    let end = core.bus.wake(Instant::from_ps(1_000_000), Instant::MAX);
    assert_eq!(end, Instant::MAX);
    assert!(core.bus().has_ranges() && marked(&core, OUTPUT));
}

/// A 32-bit instruction's first halfword (§C2.2.1: bits 15 to 11 are 0b11110) as the RAM's last, in an output: the fetch
/// of its second faults. The run that met the output raises nothing, and the next raises the fault, which stands:
/// IBUSERR [DDI0553 rB.z §D1.2.7 p.1468].
#[test]
fn a_fault_of_a_fetch_from_an_output_is_raised_by_the_next_run() {
    let pc = RAM + LEN - 2;
    let dma = Dma {
        acts: vec![(0, Act::Set(output(RAM + LEN - 8)))],
        units: vec![],
    };
    let mut core = machine(dma, pc, &[0xF000]);
    let mut translator = translator();
    wake(&mut core);
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    let state = core.state();
    assert_eq!((state.pc, state.cfsr, state.ipsr), (pc, 0, 0));
    assert_eq!(core.now(), CycleAt::ZERO);
    wake(&mut core);
    run(&mut translator, &mut core, 1);
    let state = core.state();
    assert_eq!((state.cfsr, state.ipsr), (1 << 8, crate::HARD_FAULT));
}

/// The chip's other accesses: the master's register answers no read, and the RAM and the flash are their models'.
#[test]
fn the_chip_s_targets_answer_through_the_bus() {
    let mut core = machine(setting(), OTHER, &[B_SELF]);
    let bus = core.bus_mut();
    let word = |addr| Transfer::new(addr, Width::W32).expect("an aligned word");
    let at = || Instant::from_ps(0);
    for (base, stored) in [(CODE + 0x10, 0), (RAM, 7)] {
        bus.write(word(base), 7, at).expect("a memory");
        assert_eq!(bus.read(word(base), at).map(|(value, _)| value), Ok(stored));
    }
    assert_eq!(bus.read(word(DMA), at), Err(BusFault::new()));
}
