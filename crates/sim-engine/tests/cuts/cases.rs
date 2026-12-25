//! The cases of the translator's cut properties (specs/architecture/testing.md "Unit tests"), shared by the cut tests
//! (tests/cuts) and the fuzzer (examples/fuzz.rs).
//!
//! A systematic case is an encoding of the tables, a level of each column, and a seed. The seed's hash gives the rest:
//! the word's other bits, the neighbors, each register's value in its class, the system registers, and the flags each
//! cut leaves.
//!
//! ```text
//!  neighbors before ──► [IT] ──► neighbors in IT ──► word ──► three neighbors ──► B .
//! ```
//!
//! The neighbors before the word come first, then the IT instruction of a block of four, the word at the place the
//! row says, the block's neighbors before it, and three neighbors after it, which end the IT block; `B .` ends the
//! program. Each case runs both properties: cut at every cycle, every 2nd, every 5th, or once, as its row says, up to
//! the end of the word's block, then at the end deadline, it ends as one run, and it stops at each cut where the run
//! at block cap 1 does.

use std::borrow::Cow;

use core::num::NonZeroUsize;

use core::ops::{Deref, DerefMut};
use sim::memory::{Bus, Chip, Shape, Target};
use sim::time::{Clock, CoreClock, CycleAt, Cycles1, Freq};

use sim::time::Instant;
use sim::{Budget, CoreState};
use sim_arch_armv8m::__private::with_block_cap;
use sim_arch_armv8m::Stop;
use sim_arch_armv8m::descriptions::TABLES;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, CostClass, PriorityBits};
use sim_engine::__private::with_arena;
use sim_engine::Translator;
use sim_engine::{Core, TrackedBus};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::unpredictable::m33;
use sim_vectors::rng::Rng;

pub(crate) const CODE: u32 = 0x0800_0000;
pub(crate) const CODE_SIZE: u32 = 0x1000;
pub(crate) const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1000;
/// A read-write region beside the RAM: its accesses take the slow path.
pub(crate) const EXTRA: u32 = 0x3000_0000;
const EXTRA_SIZE: u32 = 0x100;
/// An address outside every region.
const UNMAPPED: u32 = 0x4000_0000;
/// `B .` (T2, §C2.4.15): the program's end.
pub(crate) const B_SELF: u16 = 0xE7FE;
/// The executed instructions after which the walk to the end of the word's block gives up: a loop the word made.
const WALK: usize = 24;
/// The cycles the runs go on after the end of the word's block.
const AFTER: u64 = 300;
/// The arena of each translator.
const ARENA: usize = 1 << 20;

/// The level counts of the columns: block cap, neighbors before the word, IT, condition, registers, flags at each
/// cut, DSP, mode, and cuts.
pub(crate) const COUNTS: [usize; 9] = [4, 3, 5, 2, 4, 2, 2, 3, 4];
const CAPS: [usize; 4] = [1, 2, 5, 48];
const BEFORE: [usize; 3] = [0, 1, 3];
/// IPSR's Handler mode starts: NMI (2), `HardFault` (3), `SVCall` (11), and an interrupt (16).
const HANDLER: [u32; 4] = [2, 3, 11, 16];

/// A neighbor: its name and its halfwords.
pub(crate) type Neighbor = (&'static str, &'static [u16]);

/// The neighbors that set no flags: straight-line instructions that don't access memory, write the pc, or change a
/// register, so that the word sees the registers' classes and its condition.
pub(crate) const QUIET: [Neighbor; 6] = [
    ("NOP T1", &[0xBF00]),
    ("MOV r1, r1 T1", &[0x4609]),
    ("MOV r8, r8 T1", &[0x46C0]),
    ("NOP.W T2", &[0xF3AF, 0x8000]),
    ("ORR.W r2, r2, r2 T2", &[0xEA42, 0x0202]),
    ("AND.W r10, r10, r10 T2", &[0xEA0A, 0x0A0A]),
];

/// The neighbors that set flags, else like [`QUIET`]'s: after the word they overwrite flags that no one read, where a
/// stop resumes at the last boundary whose flags the code computed.
pub(crate) const SETTING: [Neighbor; 4] = [
    ("CMP r0, #0 T1", &[0x2800]),
    ("TST r1, r2 T1", &[0x4211]),
    ("CMP.W r9, #1 T2", &[0xF1B9, 0x0F01]),
    ("CMN.W r3, r4 T2", &[0xEB13, 0x0F04]),
];

/// The cycles of each class: a different number each, so that a sum tells which classes it holds.
fn cost(class: CostClass) -> Cycles1 {
    let cycles = match class {
        CostClass::Alu => 1,
        CostClass::Multiply => 2,
        CostClass::Load => 3,
        CostClass::Store => 4,
        CostClass::LoadMultiple(n) => 5 + u64::from(n),
        CostClass::StoreMultiple(n) => 10 + u64::from(n),
        CostClass::Branch => 20,
        CostClass::It => 30,
        CostClass::Exception => 40,
        CostClass::Refill => 100,
        _ => 50,
    };
    Cycles1::new(cycles).expect("each class costs at least a cycle")
}

/// The architecture with the test's costs, the DSP extension present if `dsp`, the UNPREDICTABLE cases resolved as the
/// Cortex-M33 does.
pub(crate) fn arch_with(dsp: bool) -> Armv8m {
    let priority_bits = PriorityBits::Four;
    Armv8m::new(Armv8mConfig { priority_bits, dsp }, cost)
        .expect("the Armv8m configuration is valid")
        .with_unpredictable(m33)
}

/// An encoding of the tables: its instruction's and its own name, its pattern's mask and value, and its width.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Form {
    pub(crate) name: &'static str,
    pub(crate) encoding: &'static str,
    mask: u32,
    value: u32,
    wide: bool,
}

/// Every encoding of the described instructions.
pub(crate) fn forms() -> Vec<Form> {
    TABLES
        .instructions()
        .iter()
        .flat_map(|entry| {
            entry.encodings().iter().map(|e| Form {
                name: entry.name(),
                encoding: e.name(),
                mask: e.pattern().mask(),
                value: e.pattern().value(),
                wide: e.pattern().bits() == 32,
            })
        })
        .collect()
}

/// The halfwords of `word`, the first at the lower address.
fn halfwords(word: u32, wide: bool) -> Vec<u16> {
    let [b3, b2, b1, b0] = word.to_be_bytes();
    if wide {
        vec![u16::from_be_bytes([b3, b2]), u16::from_be_bytes([b1, b0])]
    } else {
        vec![u16::from_be_bytes([b1, b0])]
    }
}

/// A raw case: the program, R0 to R12 and LR, the flags N, Z, C, V, the block cap, the DSP option, and the system
/// registers.
#[derive(Clone, Debug)]
pub(crate) struct Case {
    pub(crate) code: Cow<'static, [u16]>,
    pub(crate) registers: [u32; 14],
    pub(crate) flags: [bool; 4],
    pub(crate) cap: usize,
    pub(crate) dsp: bool,
    pub(crate) system: System,
}

/// The state beyond the registers and the flags: Q, GE, the local monitor, the event register, CONTROL, IPSR, and the
/// masks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct System {
    pub(crate) q: u32,
    pub(crate) ge: u32,
    pub(crate) exclusive: u32,
    pub(crate) event: u32,
    pub(crate) control: u32,
    pub(crate) ipsr: u32,
    pub(crate) primask: u32,
    pub(crate) basepri: u32,
    pub(crate) faultmask: u32,
}

/// The cuts of a case: at every `every`-th cycle from `first` to `last`, then at `end`; after each cut the flags drawn
/// from the seed `flags`, where it is set.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cuts {
    pub(crate) first: u64,
    pub(crate) every: u64,
    pub(crate) last: u64,
    pub(crate) end: u64,
    pub(crate) flags: Option<u64>,
}

impl Cuts {
    fn deadlines(self) -> impl Iterator<Item = CycleAt> {
        let every = usize::try_from(self.every).expect("the step between cuts fits a usize");
        (self.first..=self.last)
            .step_by(every)
            .chain([self.end])
            .map(CycleAt::new)
    }
}

/// The levels of a row, by column.
#[derive(Clone, Copy, Debug)]
struct Levels {
    cap: usize,
    before: usize,
    /// 0 outside an IT block, else the word's place in a block of four.
    place: usize,
    passes: bool,
    class: usize,
    overwrite: bool,
    dsp: bool,
    mode: usize,
    /// The cuts: every cycle, every 2nd, every 5th, or once at a cycle the seed picks.
    cuts: usize,
}

impl Levels {
    fn of(row: &[usize]) -> Self {
        Self {
            cap: CAPS[row[0]],
            before: BEFORE[row[1]],
            place: row[2],
            passes: row[3] == 0,
            class: row[4],
            overwrite: row[5] == 1,
            dsp: row[6] == 1,
            mode: row[7],
            cuts: row[8],
        }
    }
}

/// Whether the condition `cond` (0 to 13) holds for the flags N, Z, C, V.
fn holds(cond: u16, [n, z, c, v]: [bool; 4]) -> bool {
    let base = match cond >> 1 {
        0 => z,
        1 => c,
        2 => n,
        3 => v,
        4 => c && !z,
        5 => n == v,
        _ => !z && n == v,
    };
    base != (cond & 1 == 1)
}

/// The flags N, Z, C, V of the four bits `bits`, N the highest.
fn flags_of(bits: u32) -> [bool; 4] {
    [8, 4, 2, 1].map(|b| bits & b != 0)
}

/// A neighbor of `list` drawn from `rng`, at the end of `code`.
fn neighbor(code: &mut Vec<u16>, list: &[Neighbor], rng: &mut Rng) {
    code.extend(rng.pick(list).1);
}

/// The program of `levels` around the word `word`, the neighbors drawn from `rng`, and the flags at its start: inside
/// an IT block ones for which its condition passes or fails as the row says, outside all clear or all set, and the word's
/// address.
fn program(levels: &Levels, word: &[u16], rng: &mut Rng) -> (Vec<u16>, [bool; 4], u32) {
    let mut code = Vec::new();
    for _ in 0..levels.before {
        neighbor(&mut code, &QUIET, rng);
    }
    let flags = if levels.place == 0 {
        flags_of(if levels.passes { 0 } else { 0xF })
    } else {
        let cond = u16::try_from(rng.below(14)).expect("a condition below 14 fits a u16");
        // ITTTT: every mask bit the condition's low bit, then the end bit.
        let mask = if cond & 1 == 1 { 0xF } else { 0x1 };
        code.push(0xBF00 | cond << 4 | mask);
        for _ in 1..levels.place {
            neighbor(&mut code, &QUIET, rng);
        }
        let settings: Vec<u32> = (0..16)
            .filter(|&b| holds(cond, flags_of(b)) == levels.passes)
            .collect();
        flags_of(rng.pick(&settings))
    };
    let at = CODE + 2 * u32::try_from(code.len()).expect("the code's length fits a u32");
    code.extend(word);
    for _ in 0..3 {
        let list: &[Neighbor] = if rng.chance(50) { &SETTING } else { &QUIET };
        neighbor(&mut code, list, rng);
    }
    code.push(B_SELF);
    (code, flags, at)
}

/// A register's start in the class `class`: in the RAM, in the extra region, small, or unmapped.
fn register(class: usize, value: u32) -> u32 {
    match class {
        0 => RAM + ((value % RAM_SIZE) & !3),
        1 => EXTRA + ((value % EXTRA_SIZE) & !3),
        2 => value % 256,
        _ => UNMAPPED + (value % 0x100),
    }
}

/// The system registers of `mode` (Thread privileged, Thread unprivileged, Handler), the rest from `rng`.
fn system(mode: usize, rng: &mut Rng) -> System {
    let spsel = rng.below(2) << 1;
    let (control, ipsr) = match mode {
        0 => (spsel, 0),
        1 => (spsel | 1, 0),
        _ => (spsel | rng.below(2), rng.pick(&HANDLER)),
    };
    System {
        q: rng.below(2),
        ge: rng.below(16),
        exclusive: rng.below(2),
        event: rng.below(2),
        control,
        ipsr,
        primask: rng.below(2),
        basepri: rng.below(16) << 4,
        faultmask: rng.below(2),
    }
}

/// A systematic case with its cuts, and whether the run at block cap 1 retires its word without an exception.
#[derive(Clone, Debug)]
pub(crate) struct Planned {
    pub(crate) case: Case,
    pub(crate) cuts: Cuts,
    pub(crate) retired: bool,
}

/// The case of `form` at the levels `row` and the seed `seed`, with its cuts up to the end of the word's block, which
/// the run at block cap 1 finds, then that end plus [`AFTER`].
pub(crate) fn systematic(form: &Form, row: &[usize], seed: u64) -> Planned {
    let levels = Levels::of(row);
    let mut rng = Rng::new(seed);
    let bits = rng.next_u32() & !form.mask | form.value;
    let word = halfwords(if form.wide { bits } else { bits & 0xFFFF }, form.wide);
    let (code, flags, at) = program(&levels, &word, &mut rng);
    let registers = core::array::from_fn(|_| register(levels.class, rng.next_u32()));
    let case = Case {
        code: Cow::Owned(code),
        registers,
        flags,
        cap: levels.cap,
        dsp: levels.dsp,
        system: system(levels.mode, &mut rng),
    };
    let (last, retired) = block_end(&case, at);
    let cuts = schedule(&levels, last, &mut rng);
    Planned {
        case,
        cuts,
        retired,
    }
}

/// The cuts of `levels` up to `last`, the end of the word's block: every cycle, every 2nd, every 5th, or once at a
/// cycle drawn from `rng`; the flags each cut leaves drawn from a seed of `rng` where the row overwrites them.
fn schedule(levels: &Levels, last: u64, rng: &mut Rng) -> Cuts {
    let (first, every, until) = match levels.cuts {
        0 => (1, 1, last),
        1 => (2, 2, last),
        2 => (5, 5, last),
        _ => {
            let once = 1 + u64::from(
                rng.below(u32::try_from(last).expect("the last cycle of the block fits a u32")),
            );
            (once, 1, once)
        }
    };
    Cuts {
        first,
        every,
        last: until,
        end: last + AFTER,
        flags: levels.overwrite.then(|| rng.next_u64()),
    }
}

/// The memories: the code's flash, the RAM, and the extra region.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Memories {
    code: Flash<CODE_SIZE>,
    ram: Ram<RAM_SIZE>,
    extra: Ram<EXTRA_SIZE>,
}

/// The chip: the flash at [`CODE`], the RAM at [`RAM`], and the extra region at [`EXTRA`].
const CHIP: &[Target<Memories>] = &[
    Target {
        base: CODE,
        shape: Shape::of::<Flash<CODE_SIZE>>(),
        read: |m, view, access| sim::memory::read(&mut m.code, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<RAM_SIZE>>(),
        read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
    },
    Target {
        base: EXTRA,
        shape: Shape::of::<Ram<EXTRA_SIZE>>(),
        read: |m, view, access| sim::memory::read(&mut m.extra, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.extra, view, access, value),
    },
];

/// Sorted and apart, checked at compile time; the bus holds bytes over each whole window of the chip.
#[test]
fn the_chip_s_description_is_sorted_and_the_bus_holds_each_window_s_bytes() {
    let sorted = CHIP
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].shape.size()) <= u64::from(w[1].base));
    assert!(sorted);
    let soc = memory(&[]);
    let lengths =
        [CODE, RAM, EXTRA].map(|base| soc.view(base).expect("each window has a view").len());
    let sizes: Vec<usize> = CHIP.iter().map(|t| t.shape.size() as usize).collect();
    assert_eq!(sizes, lengths);
}

impl Chip for Memories {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// The memory: the code, the RAM and the extra region with a pattern of words.
fn memory(code: &[u16]) -> Bus<Memories> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    let pattern = |base: u32, size: u32| -> Vec<u8> {
        (0..size / 4)
            .flat_map(|i| (base + 4 * i).wrapping_mul(0x9E37_79B9).to_le_bytes())
            .collect()
    };
    let memories = Memories {
        code: Flash,
        ram: Ram,
        extra: Ram,
    };
    let mut bus = Bus::new(memories);
    bus.view_mut(CODE).expect("the code has a view")[..bytes.len()].copy_from_slice(&bytes);
    bus.view_mut(RAM)
        .expect("the RAM has a view")
        .copy_from_slice(&pattern(RAM, RAM_SIZE));
    bus.view_mut(EXTRA)
        .expect("the extra RAM has a view")
        .copy_from_slice(&pattern(EXTRA, EXTRA_SIZE));
    bus
}

/// A core and the cycles it ran from the machine's start at its clock, which the cuts keep: a core holds no clock and no
/// budget, and a run counts its cycles from its own start. It is the core, by `Deref`.
#[derive(Debug)]
pub(crate) struct Clocked<C: Chip> {
    core: Core<Armv8m>,
    pub(crate) bus: TrackedBus<C>,
    pub(crate) now: CycleAt,
    pub(crate) clock: Clock,
}

impl<C: Chip> Clocked<C> {
    /// The core of `arch` with the state `state` on `bus`, at cycle 0 at 160 MHz.
    pub(crate) fn new(mut arch: Armv8m, state: &Armv8mState, bus: Bus<C>) -> Self {
        *arch.state_mut() = *state;
        Self {
            core: Core::new(arch),
            bus: TrackedBus::new(bus),
            now: CycleAt::ZERO,
            clock: Clock::new(
                Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
                Instant::from_ps(0),
            ),
        }
    }

    /// The core's state, through the `testing` seam.
    pub(crate) const fn state(&self) -> &Armv8mState {
        self.core.arch().state()
    }

    /// The core's state, to set it, through the `testing` seam.
    pub(crate) fn state_mut(&mut self) -> &mut Armv8mState {
        self.core.arch_mut().state_mut()
    }

    /// The bus.
    pub(crate) const fn bus(&self) -> &Bus<C> {
        self.bus.bus()
    }

    /// Runs the core on `translator` until the cycle `deadline`, none past it, its clock renumbered at the cycles it ran:
    /// the core's state at the end, the cycles counted.
    pub(crate) fn run(
        &mut self,
        translator: &mut Translator<Armv8m, C>,
        deadline: CycleAt,
    ) -> CoreState<Stop> {
        let budget = Budget {
            clock: CoreClock::new(self.clock.renumbered(self.now)),
            first: CycleAt::ZERO,
            cycles: deadline - self.now,
        };
        let progress = translator.run(&mut self.core, &mut self.bus, budget);
        self.now = self.now + progress.cycles;
        progress.core
    }
}

/// A clone with its cycles: a clone of the core and one of the bus, whose code has a fresh key.
impl<C: Chip> Clone for Clocked<C> {
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            bus: self.bus.clone(),
            now: self.now,
            clock: self.clock,
        }
    }
}

impl<C: Chip> Deref for Clocked<C> {
    type Target = Core<Armv8m>;

    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl<C: Chip> DerefMut for Clocked<C> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

/// The core of `case` at its code's start, in Thumb state, the SP in the middle of the RAM, the inactive one in its
/// last quarter, its architecture with the case's DSP option and block cap.
pub(crate) fn core(case: &Case) -> Clocked<Memories> {
    let mut state = Armv8mState::default();
    for (r, &value) in state
        .r
        .iter_mut()
        .chain([&mut state.lr])
        .zip(&case.registers)
    {
        *r = value;
    }
    state.sp = RAM + RAM_SIZE / 2;
    state.other_sp = RAM + 3 * RAM_SIZE / 4;
    set_flags(&mut state, case.flags);
    state.t = 1;
    state.pc = CODE;
    let s = case.system;
    (state.q, state.ge, state.exclusive, state.event) = (s.q, s.ge, s.exclusive, s.event);
    (state.control, state.ipsr) = (s.control, s.ipsr);
    (state.primask, state.basepri, state.faultmask) = (s.primask, s.basepri, s.faultmask);
    let cap = NonZeroUsize::new(case.cap).expect("a block cap of at least 1");
    Clocked::new(
        with_block_cap(arch_with(case.dsp), cap).expect("the block cap is valid"),
        &state,
        memory(&case.code),
    )
}

fn set_flags(state: &mut Armv8mState, flags: [bool; 4]) {
    let fields = [&mut state.n, &mut state.z, &mut state.c, &mut state.v];
    for (field, flag) in fields.into_iter().zip(flags) {
        *field = u32::from(flag);
    }
}

/// Runs `core` on `translator` one instruction further, by a deadline one cycle on: each instruction is a block at
/// block cap 1.
pub(crate) fn step(
    translator: &mut Translator<Armv8m, Memories>,
    core: &mut Clocked<Memories>,
) -> CoreState<Stop> {
    let deadline = CycleAt::new(core.now.get() + 1);
    core.run(translator, deadline)
}

/// The cycle at which the run of `case` at block cap 1 on a fresh translator leaves the program or reaches its last
/// halfword, the end of the word's block, a run that ends otherwise ending it there; and whether a step from the
/// word at `at` ended by the budget, the word retired: without an exception, or with one raised at the next pc.
fn block_end(case: &Case, at: u32) -> (u64, bool) {
    let mut translator = translator();
    let mut core = core(&Case {
        cap: 1,
        ..case.clone()
    });
    let last = CODE + 2 * u32::try_from(case.code.len() - 1).expect("the code's length fits a u32");
    let mut retired = false;
    for _ in 0..WALK {
        let from = core.state().pc;
        let end = step(&mut translator, &mut core);
        // An exception raised at the word itself, its return address the pc, didn't retire it; one raised at the next
        // pc, SVC's, did (specs/architecture/exceptions.md, "Taking an exception").
        let raised_here = core.state().exception != 0 && core.state().pc == at;
        retired |= from == at && end == CoreState::Running && !raised_here;
        if end != CoreState::Running || !(CODE..last).contains(&core.state().pc) {
            break;
        }
    }
    (core.now.get(), retired)
}

/// A fresh translator with the test's arena.
pub(crate) fn translator<C: Chip>() -> Translator<Armv8m, C> {
    with_arena(ARENA).expect("the translator with the test's arena builds")
}

/// The first field, by name, in which the state `a` differs from `b`, with both values: an element of R0 to R12 by
/// its number, any other field by its line of the states' pretty `Debug` form.
fn differing_field(a: &Armv8mState, b: &Armv8mState) -> Option<String> {
    if let Some(i) = (0..a.r.len()).find(|&i| a.r[i] != b.r[i]) {
        return Some(format!("r{i} {:#x}, the reference's {:#x}", a.r[i], b.r[i]));
    }
    let (ours, reference) = (format!("{a:#x?}"), format!("{b:#x?}"));
    ours.lines()
        .zip(reference.lines())
        .find(|(x, y)| x != y)
        .map(|(x, y)| {
            let (x, y) = (
                x.trim().trim_end_matches(','),
                y.trim().trim_end_matches(','),
            );
            format!("{x}, the reference's {y}")
        })
}

/// The first difference between the core `ours` and the reference's.
pub(crate) fn difference<C: Chip>(ours: &Clocked<C>, reference: &Clocked<C>) -> Option<String> {
    let (a, b) = (ours.state(), reference.state());
    if a.pc != b.pc {
        return Some(format!("pc {:#x}, the reference's {:#x}", a.pc, b.pc));
    }
    if let Some(field) = differing_field(a, b) {
        return Some(format!("at {:#x}: {field}", a.pc));
    }
    if ours.now != reference.now {
        return Some(format!(
            "at {:#x}: cycle {:?}, the reference's {:?}",
            a.pc, ours.now, reference.now
        ));
    }
    (ours.bus() != reference.bus()).then(|| format!("at {:#x}: the memory differs", a.pc))
}

/// Runs `core` on a fresh translator to each of `deadlines` after its now in turn, until one run ends otherwise than
/// by the budget; a run that ends by the budget ends at or after its deadline.
fn sliced(
    mut core: Clocked<Memories>,
    deadlines: impl Iterator<Item = CycleAt>,
) -> Result<(Clocked<Memories>, CoreState<Stop>), String> {
    let mut translator = translator();
    let mut end = CoreState::Running;
    for deadline in deadlines {
        if core.now >= deadline {
            continue;
        }
        end = core.run(&mut translator, deadline);
        if end != CoreState::Running {
            break;
        }
        if core.now < deadline {
            return Err(format!("the budget isn't spent at {:?}", core.now));
        }
    }
    Ok((core, end))
}

/// The run of `case` cut at `cuts` ends as one run to the last cut.
pub(crate) fn ends_as_one_run(case: &Case, cuts: Cuts) -> Result<(), String> {
    let start = core(case);
    let (one, one_end) = sliced(start.clone(), [CycleAt::new(cuts.end)].into_iter())?;
    let (split, split_end) = sliced(start, cuts.deadlines())?;
    if split_end != one_end {
        return Err(format!("end {split_end:?}, the one run's {one_end:?}"));
    }
    difference(&split, &one).map_or(Ok(()), |d| Err(format!("cut and one run: {d}")))
}

/// Each cut of `case` stops where the run at block cap 1 does, the flags overwritten after each cut
/// where `cuts` says; both runs go on to the last cut.
pub(crate) fn stops_as_cap_1(case: &Case, cuts: Cuts) -> Result<(), String> {
    let mut ours = core(case);
    let mut theirs = core(&Case {
        cap: 1,
        ..case.clone()
    });
    let (mut translator, mut reference) = (translator(), translator());
    let mut flags = cuts.flags.map(Rng::new);
    for deadline in cuts.deadlines() {
        if ours.now >= deadline {
            continue;
        }
        let ends = (
            ours.run(&mut translator, deadline),
            theirs.run(&mut reference, deadline),
        );
        if ends.0 != ends.1 {
            return Err(format!(
                "cut {deadline:?}: end {:?}, at cap 1 {:?}",
                ends.0, ends.1
            ));
        }
        if let Some(d) = difference(&ours, &theirs) {
            return Err(format!("cut {deadline:?}, at cap 1: {d}"));
        }
        if ends.0 != CoreState::Running {
            break;
        }
        if let Some(rng) = &mut flags {
            let drawn = flags_of(rng.below(16));
            set_flags(ours.state_mut(), drawn);
            set_flags(theirs.state_mut(), drawn);
        }
    }
    Ok(())
}

/// Both properties of `case` at `cuts`, each run on a fresh translator.
pub(crate) fn check(case: &Case, cuts: Cuts) -> Result<(), String> {
    ends_as_one_run(case, cuts).and_then(|()| stops_as_cap_1(case, cuts))
}
