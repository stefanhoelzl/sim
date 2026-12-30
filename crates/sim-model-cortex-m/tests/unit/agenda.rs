//! The agenda and the core's runs (specs/architecture/agenda.md, "Guarantees"): a model wakes at its
//! exact instant, before the core's accesses at it; an access whose callback moves a wake-up before the run's end ends
//! the run at the boundary after its instruction, the loaded pc for one that loads the pc, also where it faults; runs
//! split anywhere give the same observations. Each expected value is worked out by hand from the cycles of
//! `costs::m4` [100166 r0p1-04 Table 3-1] at 160 MHz, a cycle 6 250 ps, and the 48 MHz edges, each the exact
//! `n × 20 833 1/3` ps rounded up: the core's reads at or after a wake-up's instant see it, and those before it don't.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Model, Producer,
    Shape, Target, View,
};
use sim::signal::{Change, Digital, Edges, Input, Outputs};
use sim::time::{Clock, CycleAt, CycleCount, Freq, Instant};
use sim::{Budget, CoreState};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Fpu, PriorityBits, Stop as Reason};
use sim_engine::__private::stats;
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::{CortexM, CortexMChip, costs};
use sim_test_support::allocations;

use crate::{
    BKPT, ENTRY, FLASH, Flash, HARD_FAULT, RAM, RAM_SIZE, at, clock, config, grid, handler,
};

/// The probe in Device memory, and the one at the end of the SRAM region, Normal memory, whose window ends where Device
/// memory starts [DDI0553 rB.z §B7.1.2 p.211, the default memory map].
const DEVICE: u32 = 0x4000_0000;
const NORMAL: u32 = 0x3FFF_FF00;
/// The mirror, whose model wakes at the instant of a change of the probe's line.
const MIRROR: u32 = 0x4000_1000;

/// The probe's registers: a write of `ARM_EDGES` arms its model at that many 48 MHz edges after the write; of
/// `ARM_PS`, that many picoseconds after it; a read of `FIRED` answers the firings so far; of `ARMED_WORD`, arms the
/// model 1 ps later and answers the word host code set; of `ARMED_FAULT`, arms it and refuses; of `FAULT`, refuses; a
/// write of `LINE` flips the line into the mirror; of `MIRRORED`, records the mirror's firings; a read of `PLAIN`
/// answers 0; of `WORD`, the word host code set; and every read from `ARMED_END` on arms the model and answers 0.
const ARM_EDGES: u32 = 0x00;
const FIRED: u32 = 0x04;
const ARMED_WORD: u32 = 0x08;
const ARMED_FAULT: u32 = 0x0C;
const FAULT: u32 = 0x10;
const ARM_PS: u32 = 0x14;
const LINE: u32 = 0x18;
const MIRRORED: u32 = 0x1C;
const PLAIN: u32 = 0x20;
const ARMED_FAULT_2: u32 = 0x24;
const WORD: u32 = 0x28;
const ARMED_END: u32 = 0xF0;

/// What a probe saw: an access at its instant, its offset, and the value it read or wrote, or what it recorded; a
/// wake-up of the probe's or the mirror's model at its instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Access(Instant, u32, u32),
    Wake(Instant),
    Mirror(Instant),
}

/// The window of a probe: 256 bytes, one callback range both ways, no bytes.
struct ProbeShape;

impl MemoryView for ProbeShape {
    const SIZE: u32 = 0x100;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x100,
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

/// The mirror's window: a word of plain bytes.
struct MirrorShape;

impl MemoryView for MirrorShape {
    const SIZE: u32 = 4;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.load(access.offset(), access.width())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), value)
    }
}

/// The toy chip's state: its memories, what the probes saw, the probes' firings, the word they answer, the line into
/// the mirror and the mirror's input and firings, and the core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    seen: Vec<Seen>,
    fired: u32,
    word: u32,
    line: Outputs<Digital, 1>,
    mirror: Input<Digital>,
    mirrored: u32,
    clock: Input<Digital>,
}

/// The 48 MHz clock, edge 0 at instant 0.
fn mhz48() -> Clock {
    Clock::new(
        Freq::from_hz(48_000_000).expect("48 MHz is a frequency"),
        Instant::from_ps(0),
    )
}

/// The instant `ps` picoseconds after `access`'s.
fn after(access: Access, ps: u32) -> Instant {
    Instant::from_ps(access.instant().as_ps() + u64::from(ps))
}

/// A probe's read at `access`, with the view of its window, which holds its model's slot.
fn probe_read(toy: &mut Toy, view: &mut View<'_>, access: Access) -> Result<u32, BusFault> {
    let offset = access.offset();
    let armed = matches!(offset, ARMED_WORD | ARMED_FAULT | ARMED_FAULT_2) || offset >= ARMED_END;
    if armed {
        view.wake_at(Some(after(access, 1)));
    }
    let value = match offset & !3 {
        FIRED => Ok(toy.fired),
        WORD => Ok(toy.word),
        ARMED_WORD => Ok(toy.word >> (8 * (offset & 3))),
        ARMED_FAULT | FAULT | ARMED_FAULT_2 => Err(BusFault::new()),
        _ => Ok(0),
    };
    toy.seen.push(Seen::Access(
        access.instant().into(),
        offset,
        value.unwrap_or(u32::MAX),
    ));
    value
}

/// A probe's write of `value` at `access`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a target's write, whose signature answers a bus fault"
)]
fn probe_write(
    toy: &mut Toy,
    view: &mut View<'_>,
    access: Access,
    value: u32,
) -> Result<(), BusFault> {
    let recorded = match access.offset() {
        ARM_EDGES => {
            let edges = Edges::new(Digital::clock(mhz48()), access.instant().into());
            view.wake_at(edges.at(u64::from(value)));
            value
        }
        ARM_PS => {
            view.wake_at((value > 0).then(|| after(access, value)));
            value
        }
        LINE => {
            let level = toy.line.values()[0].level_from(access.instant());
            toy.line.set(0, (!level).into());
            value
        }
        MIRRORED => toy.mirrored,
        _ => value,
    };
    toy.seen.push(Seen::Access(
        access.instant().into(),
        access.offset(),
        recorded,
    ));
    Ok(())
}

/// The toy chip's targets: the flash, the RAM, the Normal probe, the Device probe, and the mirror.
const TARGETS: [Target<Toy>; 5] = [
    Target {
        base: FLASH,
        shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
        read: |t: &mut Toy, view, access| sim::memory::read(&mut t.flash, view, access),
        write: |t: &mut Toy, view, access, value| {
            sim::memory::write(&mut t.flash, view, access, value)
        },
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<RAM_SIZE>>(),
        read: |t, view, access| sim::memory::read(&mut t.ram, view, access),
        write: |t, view, access, value| sim::memory::write(&mut t.ram, view, access, value),
    },
    Target {
        base: NORMAL,
        shape: Shape::of::<ProbeShape>(),
        read: probe_read,
        write: probe_write,
    },
    Target {
        base: DEVICE,
        shape: Shape::of::<ProbeShape>(),
        read: probe_read,
        write: probe_write,
    },
    Target {
        base: MIRROR,
        shape: Shape::of::<MirrorShape>(),
        read: |_, view, access| sim::memory::read(&mut MirrorShape, view, access),
        write: |_, view, access, value| sim::memory::write(&mut MirrorShape, view, access, value),
    },
];

/// A probe's wake-up: one more firing.
fn fire(toy: &mut Toy, _: &mut View<'_>, at: Instant) {
    toy.fired += 1;
    toy.seen.push(Seen::Wake(at));
}

/// The probe's output, its line.
struct FromProbe;

impl Producer<Probed> for FromProbe {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(DEVICE);
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.line;
}

/// The probe's line into the mirror, whose reaction wakes the mirror's model at the change's own instant.
struct Line;

impl Connect<Probed> for Line {
    type Value = Digital;
    type From = FromProbe;
    const LINE: usize = 0;
    const TO: Option<u32> = Some(MIRROR);
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |t| &mut t.mirror;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) = |_, view, change| {
        view.wake_at(Some(change.at));
    };
}

/// The toy chip.
struct Probed;

impl Chip for Probed {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line>()];
    const MODELS: &'static [Model<Toy>] = &[
        Model {
            target: NORMAL,
            wake: fire,
        },
        Model {
            target: DEVICE,
            wake: fire,
        },
        Model {
            target: MIRROR,
            wake: |t, _, at| {
                t.mirrored += 1;
                t.seen.push(Seen::Mirror(at));
            },
        },
    ];
}

impl CortexMChip for Probed {
    const CLOCK: fn(&Toy) -> &Input<Digital> = |t| &t.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// `MOVW rd, #imm16` (T3, §C2.4.117) and `MOVT rd, #imm16` (T1, §C2.4.122) of `value`: 2 cycles, Alu 1 each.
pub(crate) fn mov32(rd: u16, value: u32) -> [u16; 4] {
    let half = |top: u16, imm: u32| {
        let imm = u16::try_from(imm & 0xFFFF).expect("16 bits");
        [
            top | (imm >> 11 & 1) << 10 | imm >> 12,
            (imm >> 8 & 7) << 12 | rd << 8 | (imm & 0xFF),
        ]
    };
    let [a, b] = half(0xF240, value);
    let [c, d] = half(0xF2C0, value >> 16);
    [a, b, c, d]
}

/// `offset` as the immediate of a load or a store.
pub(crate) fn imm(offset: u32) -> u16 {
    u16::try_from(offset).expect("a register's offset")
}

/// `LDR rt, [rn, #imm]` (T1, §C2.4.78): Load 2.
pub(crate) const fn ldr(rt: u16, rn: u16, imm: u16) -> u16 {
    0x6800 | (imm / 4) << 6 | rn << 3 | rt
}

/// `STR rt, [rn, #imm]` (T1, §C2.4.183): Store 2.
pub(crate) const fn str(rt: u16, rn: u16, imm: u16) -> u16 {
    0x6000 | (imm / 4) << 6 | rn << 3 | rt
}

/// The machine of the toy chip with `code` at `ENTRY`, the probes' word `word`, its core's clock 160 MHz.
fn machine(code: &[u16], word: u32) -> CortexM<Probed> {
    let toy = Toy {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        seen: Vec::new(),
        fired: 0,
        word,
        line: Outputs::new([Digital::LOW]),
        mirror: Input::new(Digital::LOW),
        mirrored: 0,
        clock: clock(),
    };
    let mut bus = Bus::<Probed>::new(toy);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&Flash::table().code(ENTRY, code).0);
    CortexM::new(
        config(FLASH, true),
        bus,
        Translator::new().expect("the translator builds"),
    )
}

/// What the probes and the mirror saw.
fn seen(core: &CortexM<Probed>) -> &[Seen] {
    &core.bus().state().seen
}

/// The program that arms the Device probe by `arm`, a store of `value` at cycle 4, after `r2` is the probe at cycles 0
/// and 1 and `r0` the value at 2 and 3, then reads `FIRED` at cycles 6, 8, 10, and 12, and halts at 14.
fn armed(arm: u16, value: u32) -> Vec<u16> {
    let mut program = mov32(2, DEVICE).to_vec();
    program.extend(mov32(0, value));
    program.push(str(0, 2, arm));
    program.extend([ldr(1, 2, imm(FIRED)); 4]);
    program.push(BKPT);
    program
}

/// The reads of [`armed`]: their instants, each seeing the wake-up at `wake` from that instant on.
fn reads_after(wake: Instant) -> Vec<Seen> {
    let mut want = Vec::new();
    for cycle in [6, 8, 10, 12] {
        if at(cycle) >= wake && !want.contains(&Seen::Wake(wake)) {
            want.push(Seen::Wake(wake));
        }
        want.push(Seen::Access(at(cycle), FIRED, u32::from(at(cycle) >= wake)));
    }
    want
}

/// A model armed by a store wakes once, at the store's instant plus its delay, off the core's grid: the store at
/// cycle 4, 25 000 ps, arms it at the first 48 MHz edge after it, edge 2 at 41 667 ps; the reads at cycles 6 and 8,
/// 37 500 and 50 000 ps, see 0 and 1. The bus's now is the wake-up's instant, the last operation at an instant.
#[test]
fn a_wake_up_comes_at_its_exact_instant_off_the_core_s_grid() {
    let mut core = machine(&armed(imm(ARM_EDGES), 1), 0);
    core.run_until(Instant::from_ps(1_000_000));
    let wake = Instant::from_ps(41_667);
    let mut want = vec![Seen::Access(at(4), ARM_EDGES, 1)];
    want.extend(reads_after(wake));
    assert_eq!(seen(&core), want);
    assert_eq!((core.bus().now(), core.bus().head()), (wake, None));
    assert_eq!(core.stop().map(|stop| stop.reason), Some(Reason::Halted));
}

/// A sleeping core runs to the head, the model wakes, and the core sleeps on: `WFI` (§C2.4.304) after the store, Wait
/// 1, at cycle 6; the run reaches 100 000 ps, cycle 16, asleep.
#[test]
fn a_sleeping_core_runs_to_the_head_and_sleeps_on() {
    let mut program = armed(imm(ARM_EDGES), 1);
    program.truncate(9);
    program.extend([0xBF30, ldr(1, 2, 4), BKPT]);
    let mut core = machine(&program, 0);
    assert_eq!(
        core.run_until(Instant::from_ps(100_000)),
        Instant::from_ps(100_000)
    );
    let want = [
        Seen::Access(at(4), ARM_EDGES, 1),
        Seen::Wake(Instant::from_ps(41_667)),
    ];
    assert_eq!(seen(&core), want);
    assert_eq!(core.stop(), None);
    assert_eq!(core.state().execution_state, 1);
}

/// A store that moves the slot to `s` ends the run at the boundary after it: no instruction that starts at or after
/// `s` runs before the wake-up, every one that starts before it does. The store at cycle 4, 25 000 ps, arms the model
/// 1 ps later; at the next boundary's instant, cycle 6; and past one and three boundaries.
#[test]
fn a_store_that_moves_the_head_earlier_ends_the_run_at_the_boundary_after_it() {
    for delay in [1, 12_500, 25_001, 37_501] {
        let mut core = machine(&armed(imm(ARM_PS), delay), 0);
        core.run_until(Instant::from_ps(1_000_000));
        let wake = Instant::from_ps(25_000 + u64::from(delay));
        let mut want = vec![Seen::Access(at(4), ARM_PS, delay)];
        want.extend(reads_after(wake));
        assert_eq!(seen(&core), want, "{delay}");
    }
}

/// The same in the block's stepping version: a run that ends at cycle 4, before the store, makes the next one enter the
/// block there, in its version, whose store ends that run.
#[test]
fn a_store_in_a_stepping_version_ends_the_run_at_the_boundary_after_it() {
    for delay in [1, 12_500, 37_501] {
        let mut core = machine(&armed(imm(ARM_PS), delay), 0);
        assert_eq!(core.run_until(at(4)), at(4));
        // The block and its version, which the run to cycle 4 compiled to stop there.
        assert_eq!(stats(translator(&core)).blocks, 2, "{delay}");
        core.run_until(Instant::from_ps(1_000_000));
        let mut want = vec![Seen::Access(at(4), ARM_PS, delay)];
        want.extend(reads_after(Instant::from_ps(25_000 + u64::from(delay))));
        assert_eq!(seen(&core), want, "{delay}");
    }
}

/// A store that moves the slot later than the run's end, or empties it, ends no run: as many entries as a store of
/// nothing; one that moves it earlier ends the run: two entries more, the copy of the store, entered where the block
/// left, and the run after the end.
#[test]
fn a_store_that_moves_the_slot_later_ends_no_run() {
    let entries = |delay: u32| {
        let mut core = machine(&armed(imm(ARM_PS), delay), 0);
        core.run_until(at(13));
        stats(translator(&core)).entries
    };
    let none = entries(0);
    assert_eq!([entries(1_000_000), entries(1)], [none, none + 2]);
}

/// An `STM` (T1, §C2.4.181) whose first word flips the line into the mirror, whose reaction moves the mirror's slot to
/// the store's own instant, makes its second word's callback come after the mirror's wake-up, at that instant: the
/// `STM` at cycle 4, 25 000 ps.
#[test]
fn an_stm_s_later_word_comes_after_a_wake_up_its_first_word_moved_to_its_instant() {
    let mut program = mov32(2, DEVICE + LINE).to_vec();
    program.extend(mov32(0, 1));
    program.extend([0xC203, BKPT]);
    let mut core = machine(&program, 0);
    core.run_until(Instant::from_ps(1_000_000));
    let want = [
        Seen::Access(at(4), LINE, 1),
        Seen::Mirror(at(4)),
        Seen::Access(at(4), MIRRORED, 1),
    ];
    assert_eq!(seen(&core), want);
}

/// The target of the branches that load the pc: a read of `FIRED`, and a halt.
fn landing() -> [u16; 2] {
    [ldr(1, 3, imm(FIRED)), BKPT]
}

/// A load of the pc whose read moves the slot 1 ps after it ends the run at the loaded pc: the read there, at cycle
/// `lands`, sees the wake-up. `r3` the Device probe at cycles 0 and 1, `r2` its `ARMED_WORD` at 2 and 3; then `load`,
/// whose read comes at cycle `read`, a read of `PLAIN` (`LDR`, T1) that a run which went on at the next instruction
/// would make, `between` more halfwords, and the landing.
fn pc_load_ends_at_the_loaded_pc(
    (load, between): (&[u16], &[u16]),
    (read, lands): (u64, u64),
    word: impl Fn(u32) -> u32,
) {
    let mut program = mov32(3, DEVICE).to_vec();
    program.extend(mov32(2, DEVICE + ARMED_WORD));
    program.extend(load);
    program.push(ldr(1, 3, imm(PLAIN)));
    program.extend(between);
    let landing_at = program.len();
    program.extend(landing());
    let target = ENTRY + 2 * u32::try_from(landing_at).expect("a short program");
    let mut core = machine(&program, word(target));
    core.run_until(Instant::from_ps(1_000_000));
    let seen = seen(&core);
    assert_eq!(seen[0], Seen::Access(at(read), ARMED_WORD, word(target)));
    let wake = Instant::from_ps(at(read).as_ps() + 1);
    assert_eq!(seen[1], Seen::Wake(wake));
    assert_eq!(seen[2..], [Seen::Access(at(lands), FIRED, 1)], "{seen:?}");
    assert_eq!(core.stop().map(|stop| stop.pc), Some(target + 2));
}

/// `LDR pc, [r2]` (T3, §C2.4.78) at cycle 4 loads the landing's address, Thumb: Load 2 and the refill P 2, the
/// landing at cycle 8.
#[test]
fn an_ldr_pc_whose_load_moves_the_slot_ends_the_run_at_the_loaded_pc() {
    pc_load_ends_at_the_loaded_pc((&[0xF8D2, 0xF000], &[]), (4, 8), |target| target | 1);
}

/// `MOV sp, r2` (T1, §C2.4.120) at cycle 4, Alu 1, then `POP {pc}` (T1, §C2.4.143) loads the landing's address,
/// Thumb, its read at cycle 5: `LoadMultiple(1)` 2 and P 2, the landing at cycle 9.
#[test]
fn a_pop_pc_whose_load_moves_the_slot_ends_the_run_at_the_loaded_pc() {
    pc_load_ends_at_the_loaded_pc((&[0x4695, 0xBD00], &[]), (5, 9), |target| target | 1);
}

/// `TBB [r2, r4]` (T1, §C2.4.267) at cycle 4, `r4` 0 from reset, loads the byte 2: the landing 2 halfwords past the
/// pc's 4, after the read of `PLAIN` and a `NOP` (T1, §C2.4.130); `TableBranch` 2 and P 2, the landing at cycle 8.
#[test]
fn a_tbb_whose_load_moves_the_slot_ends_the_run_at_the_loaded_pc() {
    pc_load_ends_at_the_loaded_pc((&[0xE8D2, 0xF004], &[0xBF00]), (4, 8), |_| 2);
}

/// The program that reads at `addr`, of `width` bytes, `r3` at cycles 0 and 1: `LDR r1, [r3]` (T1, §C2.4.78) at
/// cycle 2, 12 500 ps, whose fault goes to `HardFault`, a halt.
fn faulting(addr: u32) -> Vec<u16> {
    let mut program = mov32(3, addr).to_vec();
    program.extend([ldr(1, 3, 0), BKPT]);
    program
}

/// An access that moves the slot and faults ends the run at the exception's entry: the model wakes 1 ps after it, and
/// the core halts in the `HardFault` handler. The translator's first run alone shows the end, at the access's cycle, 2:
/// the model would wake at the halt either way. A single transfer that refuses; a split access whose second transfer
/// refuses, its first plain; and a split access whose first transfer, in Normal memory, is followed by the alignment
/// fault of the rest in Device memory.
#[test]
fn an_access_that_moves_the_slot_and_faults_ends_the_run_at_the_exception_s_entry() {
    let fault_at = Instant::from_ps(12_500);
    for (addr, transfers) in [
        (DEVICE + ARMED_FAULT, vec![(ARMED_FAULT, u32::MAX)]),
        (
            NORMAL + PLAIN + 2,
            vec![(PLAIN + 2, 0), (ARMED_FAULT_2, u32::MAX)],
        ),
        (NORMAL + 0xFE, vec![(0xFE, 0)]),
    ] {
        let mut core = machine(&faulting(addr), 0);
        let first = first_run(core.bus());
        assert_eq!(first, (2, CoreState::Running), "{addr:#x}");
        core.run_until(Instant::from_ps(1_000_000));
        let mut want: Vec<Seen> = transfers
            .into_iter()
            .map(|(offset, value)| Seen::Access(fault_at, offset, value))
            .collect();
        want.push(Seen::Wake(Instant::from_ps(12_501)));
        assert_eq!(seen(&core), want, "{addr:#x}");
        let stop = core.stop().expect("the core halted in HardFault");
        assert_eq!(stop.pc, handler(HARD_FAULT), "{addr:#x}");
    }
}

/// A core of the toy chip with `code` at `ENTRY`, for runs of the translator itself.
fn core(code: &[u16]) -> (Core<Armv8m>, TrackedBus<Probed>) {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, costs::m4).expect("the Armv8m configuration is valid");
    let mut bus = machine(code, 0).bus().clone();
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&Flash::table().code(ENTRY, code).0);
    arch.reset(&bus, FLASH, true);
    (Core::new(arch), TrackedBus::new(bus))
}

/// The first run of the translator alone on a clone of `bus`, from the core's reset with its vector table at [`FLASH`]:
/// the cycles that it spent, of 1 000, and how it ended. An access that ends the run ends it here, with no wake-up of
/// `CortexM`'s loop beside it.
pub(crate) fn first_run<C: Chip>(bus: &Bus<C>) -> (u64, CoreState<Reason>) {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, costs::m4).expect("the Armv8m configuration is valid");
    arch.reset(bus, FLASH, true);
    let (mut core, mut bus) = (Core::new(arch), TrackedBus::new(bus.clone()));
    let mut translator = Translator::<Armv8m, C>::new().expect("the translator builds");
    let run = translator.run(&mut core, &mut bus, budget(1_000));
    (run.cycles.get(), run.core)
}

/// A budget of `cycles` at 160 MHz.
pub(crate) fn budget(cycles: u64) -> Budget {
    Budget {
        clock: sim::time::CoreClock::new(grid()),
        first: CycleAt::ZERO,
        cycles: CycleCount::new(cycles),
    }
}

/// The word an access that faulted sets ends only its run: a later run of the same translator whose access faults with
/// no end goes on through the exception's entry to the handler's halt. The first run ends at the fault, cycle 2.
#[test]
fn a_later_run_is_not_ended_by_an_earlier_run_s_end() {
    let mut translator = Translator::<Armv8m, Probed>::new().expect("the translator builds");
    let (mut ended, mut bus) = core(&faulting(DEVICE + ARMED_FAULT));
    let first = translator.run(&mut ended, &mut bus, budget(1_000));
    assert_eq!((first.cycles.get(), first.core), (2, CoreState::Running));
    let (mut later, mut bus) = core(&faulting(DEVICE + FAULT));
    let second = translator.run(&mut later, &mut bus, budget(1_000));
    assert!(
        matches!(
            second.core,
            CoreState::Stopped {
                stop: Reason::Halted,
                ..
            }
        ),
        "{second:?}"
    );
}

/// Firmware that polls the two probes and rearms them: the Device probe by 48 MHz edges, the Normal one by picoseconds.
/// `r2` the Device probe, `r3` the Normal one, `r0` 2 edges, `r4` 9 000 ps, `r5` 4; then 4 times: a store of `r0` to
/// the Device probe's `ARM_EDGES`, a read of its `FIRED`, a store of `r4` to the Normal probe's `ARM_PS`, two reads
/// of the Device probe's `FIRED`, a count down of `r5`, a branch back while not 0; a halt.
fn polling() -> Vec<u16> {
    let mut program = mov32(2, DEVICE).to_vec();
    program.extend(mov32(3, NORMAL));
    program.extend(mov32(0, 2));
    program.extend(mov32(4, 9_000));
    program.extend(mov32(5, 4));
    program.extend([
        str(0, 2, imm(ARM_EDGES)),
        ldr(1, 2, imm(FIRED)),
        str(4, 3, imm(ARM_PS)),
        ldr(1, 2, imm(FIRED)),
        ldr(1, 2, imm(FIRED)),
        0x3D01, // SUBS r5, #1 (T2, §C2.4.231)
        0xD1F8, // BNE back 6 halfwords (T1, §C2.4.19)
        BKPT,
    ]);
    program
}

/// What a machine of [`polling`] ends with: what the probes saw, the bus, and the core's cycles.
fn polled(core: &CortexM<Probed>) -> (Vec<Seen>, Bus<Probed>, u64) {
    (seen(core).to_vec(), core.bus().clone(), core.cycles().get())
}

/// Runs split anywhere give the same observations: one run, a run per core cycle, and a run every 7 ps give each
/// access's instant and value, each wake-up's instant, the bytes, and the cycles alike. Both models wake in each loop.
#[test]
fn runs_split_anywhere_give_the_same_observations() {
    let end = Instant::from_ps(600_000);
    let mut whole = machine(&polling(), 0);
    whole.run_until(end);
    let want = polled(&whole);
    assert!(whole.stop().is_some());
    let wakes = want.0.iter().filter(|s| matches!(s, Seen::Wake(_))).count();
    assert_eq!(wakes, 8);
    for step in [6_250, 7] {
        let mut split = machine(&polling(), 0);
        let mut t = 0;
        while t < end.as_ps() {
            t = (t + step).min(end.as_ps());
            split.run_until(Instant::from_ps(t));
        }
        assert_eq!(polled(&split), want, "every {step} ps");
    }
}

/// Wake-ups, slot moves, and runs ended early, their cold copy compiled, allocate nothing once warm
/// (coding-guidelines.md, "Runtime hygiene"): a loop that reads the delay at `WORD`, rearms the Device probe that long
/// after its store, and reads `FIRED`. Warmed with 1 000 runs of a cycle and the delay 9 000 ps, which no run of a cycle
/// reaches; then the delay 1 ps, which `CortexM::drive` sets, forgetting the translations, and 1 000 runs of a cycle
/// counted: each store ends its run, the copy of the store compiled at the first and entered at each. The counted runs
/// enter the code once more per store than the warm ones, the copy, within two: the warm runs' wake-ups, 9 000 ps after
/// their stores, end runs of their own.
#[test]
fn wake_ups_and_runs_ended_early_allocate_nothing() {
    let mut program = mov32(2, DEVICE).to_vec();
    program.extend([
        ldr(4, 2, imm(WORD)),
        str(4, 2, imm(ARM_PS)),
        ldr(1, 2, imm(FIRED)),
        0xE7FB, // B back 3 halfwords (T2, §C2.4.19)
    ]);
    let mut core = machine(&program, 9_000);
    core.drive(|toy| toy.seen.reserve(10_000));
    let mut t = 0;
    let mut runs = |core: &mut CortexM<Probed>| {
        let before = stats(translator(core)).entries;
        for _ in 0..1_000 {
            t += 6_250;
            core.run_until(Instant::from_ps(t));
        }
        stats(translator(core)).entries - before
    };
    let warm = runs(&mut core);
    core.drive(|toy| toy.word = 1);
    let first = seen(&core).len();
    let mut ended = 0;
    let counted = allocations(|| ended = runs(&mut core));
    assert_eq!(counted, 0);
    let stores = seen(&core)[first..]
        .iter()
        .filter(|s| matches!(s, Seen::Access(_, ARM_PS, 1)))
        .count();
    assert!(stores > 100, "{stores}");
    let copies = ended - warm;
    assert!(
        (stores as u64 - 2..=stores as u64).contains(&copies),
        "{warm} {ended} {stores}"
    );
}

// K6's shape: the clock block's clock into the core and a timer, switched by the timer's update.

/// The switch chip's state: its flash, the timer's count of its clock's edges and its update, the clock block's clock,
/// the core's clock input, and the timer's reads.
#[derive(Clone, Debug, PartialEq)]
struct Switching {
    flash: sim_model_bench::memory::Flash<0x1000>,
    edges: Edges,
    timer: Input<Digital>,
    update: Outputs<Digital, 1>,
    updates: Input<Digital>,
    clock: Outputs<Digital, 1>,
    core: Input<Digital>,
    reads: Vec<Seen>,
}

/// The timer's and the clock block's bases.
const TIMER: u32 = 0x4000_2000;
const CLK: u32 = 0x4000_3000;

/// 160 MHz, edge 0 at 0.
fn mhz160() -> Clock {
    Clock::new(
        Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
        Instant::from_ps(0),
    )
}

/// The timer's output, its update.
struct FromTimer;

impl Producer<Switch> for FromTimer {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(TIMER);
    const OUTPUTS: fn(&mut Switching) -> &mut Self::Outputs = |s| &mut s.update;
}

/// The clock block's output, its clock.
struct FromBlock;

impl Producer<Switch> for FromBlock {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(CLK);
    const OUTPUTS: fn(&mut Switching) -> &mut Self::Outputs = |s| &mut s.clock;
}

/// The timer's update into the clock block.
struct Update;

impl Connect<Switch> for Update {
    type Value = Digital;
    type From = FromTimer;
    const LINE: usize = 0;
    const TO: Option<u32> = Some(CLK);
    const INPUT: fn(&mut Switching) -> &mut Input<Digital> = |s| &mut s.updates;
    const REACTION: fn(&mut Switching, &mut View<'_>, Change<Digital>) =
        |s, _, _| s.clock.set(0, Digital::clock(mhz48()));
}

/// The clock block's clock into the timer, whose count goes on across the switch.
struct TimerClock;

impl Connect<Switch> for TimerClock {
    type Value = Digital;
    type From = FromBlock;
    const LINE: usize = 0;
    const TO: Option<u32> = Some(TIMER);
    const INPUT: fn(&mut Switching) -> &mut Input<Digital> = |s| &mut s.timer;
    const REACTION: fn(&mut Switching, &mut View<'_>, Change<Digital>) =
        |s, _, change| s.edges.change(change);
}

/// The clock block's clock into the core.
struct CoreClock;

impl Connect<Switch> for CoreClock {
    type Value = Digital;
    type From = FromBlock;
    const LINE: usize = 0;
    const INPUT: fn(&mut Switching) -> &mut Input<Digital> = |s| &mut s.core;
}

/// The switch chip: the flash, the timer, whose write of its word at 4 arms its update at that edge of its count and
/// whose read answers its count, and the clock block.
struct Switch;

impl Chip for Switch {
    type State = Switching;
    const TARGETS: &'static [Target<Switching>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |s: &mut Switching, view, access| sim::memory::read(&mut s.flash, view, access),
            write: |s: &mut Switching, view, access, value| {
                sim::memory::write(&mut s.flash, view, access, value)
            },
        },
        Target {
            base: TIMER,
            shape: Shape::of::<ProbeShape>(),
            read: |s, _, access| {
                let count = u32::try_from(s.edges.count(access.instant())).expect("a short count");
                s.reads.push(Seen::Access(
                    access.instant().into(),
                    access.offset(),
                    count,
                ));
                Ok(count)
            },
            write: |s, view, _, value| {
                view.wake_at(s.edges.at(u64::from(value)));
                Ok(())
            },
        },
        Target {
            base: CLK,
            shape: Shape::of::<MirrorShape>(),
            read: |_, view, access| sim::memory::read(&mut MirrorShape, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut MirrorShape, view, access, value)
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Update>(),
        Connection::of::<TimerClock>(),
        Connection::of::<CoreClock>(),
    ];
    const MODELS: &'static [Model<Switching>] = &[Model {
        target: TIMER,
        wake: |s, _, at| {
            let cycle = mhz160().first_at_or_after(at);
            s.update.set(0, Digital::pulse(mhz160(), cycle));
            s.reads.push(Seen::Wake(at));
        },
    }];
}

impl CortexMChip for Switch {
    const CLOCK: fn(&Switching) -> &Input<Digital> = |s| &s.core;
    const FPU: Fpu = Fpu::NONE;
}

/// K6's shape: `r2` the timer at cycles 0 and 1, `MOVS r0, #20` at 2, a store arming the timer's update at its 20th
/// edge of 160 MHz, cycle 20 at 125 000 ps, at 3; then a loop of a read of its count, Load 2, at 5 and every 5 cycles,
/// and a branch back, 1 and the refill's 2. The update switches the clock block to 48 MHz: the timer counts 160 MHz's
/// 20 edges to the switch and 48 MHz's after it; the core's run ends before cycle 20, the read that would start there,
/// and its next instruction, that read, starts at 48 MHz's first edge at or after 125 000 ps, its edge 6 at 125 000
/// ps, and reads 20; then 48 MHz's edges 11 and 16.
#[test]
fn a_switch_at_a_timer_s_update_moves_the_timer_and_the_core_to_the_new_clock() {
    let mut program = mov32(2, TIMER).to_vec();
    program.extend([0x2014, str(0, 2, 4), ldr(1, 2, 0), 0xE7FD]);
    let state = Switching {
        flash: sim_model_bench::memory::Flash,
        edges: Edges::new(Digital::clock(mhz160()), Instant::from_ps(0)),
        timer: Input::new(Digital::clock(mhz160())),
        update: Outputs::new([Digital::LOW]),
        updates: Input::new(Digital::LOW),
        clock: Outputs::new([Digital::clock(mhz160())]),
        core: Input::new(Digital::clock(mhz160())),
        reads: Vec::new(),
    };
    let mut bus = Bus::<Switch>::new(state);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&Flash::table().code(ENTRY, &program).0);
    let mut core = CortexM::new(
        config(FLASH, true),
        bus,
        Translator::new().expect("the translator builds"),
    );
    core.run_until(Instant::from_ps(400_000));
    let switch = Instant::from_ps(125_000);
    let mut want: Vec<Seen> = (1..4)
        .map(|k| Seen::Access(at(5 * k), 0, u32::try_from(5 * k).expect("short")))
        .collect();
    want.push(Seen::Wake(switch));
    // 48 MHz's edges 6, 11, and 16 from the switch on: 125 000, 229 167, and 333 334 ps.
    for edge in [6_u64, 11, 16] {
        let instant = Instant::from_ps((edge * 1_000_000).div_ceil(48));
        want.push(Seen::Access(
            instant,
            0,
            u32::try_from(20 + edge - 6).expect("short"),
        ));
    }
    assert_eq!(core.bus().state().reads, want);
}

/// A stop is no exception to the loop's wake-ups: around the BKPT of [`armed`] from cycle 14, 87 500 ps, to the halt at
/// 93 750 ps, a model due at or before the halt has woken at the return, and one due 1 ps after it waits.
#[test]
fn a_model_due_up_to_the_halt_has_woken_at_it() {
    for wake in [87_500, 87_501, 93_749, 93_750, 93_751] {
        let mut core = machine(&armed(imm(ARM_PS), wake - 25_000), 0);
        core.run_until(Instant::from_ps(1_000_000));
        assert_eq!(core.stop().map(|stop| stop.at), Some(at(15)), "{wake}");
        let due = wake <= 93_750;
        let got = (core.bus().state().fired, core.bus().head());
        let waits = (!due).then_some(Instant::from_ps(u64::from(wake)));
        assert_eq!(got, (u32::from(due), waits), "{wake}");
    }
}
