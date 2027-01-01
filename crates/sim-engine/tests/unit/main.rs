//! Unit tests of the translator (specs/architecture/testing.md "Concepts"): one binary, counted for coverage. Each
//! runs a short Armv8-M program on the translator and checks the state, the cycles, and what the translator did
//! through its inspection seam. Every expected value is worked out by hand from the program and the test's cost of
//! each class; the encodings follow DDI0553 rB.z, each at its instruction.

#![expect(
    clippy::expect_used,
    reason = "test helpers: a fixture that fails to build fails its test"
)]

/// The [`Field`] of the state's field `$field`, as `access!(r[0])` or `access!(z)`.
macro_rules! access {
    ($($field:tt)+) => {{
        fn field(state: &mut sim_arch_armv8m::Armv8mState) -> &mut u32 {
            &mut state.$($field)+
        }
        field as $crate::Field
    }};
}

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

mod allocations;
mod asleep;
mod beside;
mod callbacks;
mod clocks;
mod code;
mod conditions;
mod counted;
mod edges;
mod faulted;
mod forms;
mod framed;
mod general;
mod helper;
mod instants;
mod listed;
mod lowered;
mod maps;

mod one_code;
mod outputs;
mod patched;
mod ranges;
mod runs;
mod served;
mod signals;
mod stops;
mod stores;
mod synthetic;
mod turns;
mod undelivered;
mod wide;
mod windows;

use core::hint::black_box;
use core::num::NonZeroUsize;
use core::ops::{Deref, DerefMut, Range};
use std::os::unix::fs::FileExt;

use sim::memory::{Bus, BusFault, Chip, Shape, Target, Transfer};
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Cycles1, Freq, Instant};
use sim::{AccessKind, Fault, FaultKind};
use sim::{Budget, CoreState, FpForm, Progress};
use sim_arch_armv8m::{
    Armv8m, Armv8mConfig, Armv8mState, CostClass, Exception, ExecutionState, PriorityBits,
    Resolution, Resolutions, StatusRegister, Stop, Unpredictable,
};
use sim_engine::__private::{
    Stats, blocks, cache_range, code_range, code_stack, flush, fp_form, require_features, stats,
    with_arena,
};
use sim_engine::Translator;
use sim_engine::{Core, TrackedBus};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::unpredictable::m33;
use sim_test_support::allocations;

/// A field of the state, by its accessor.
type Field = fn(&mut Armv8mState) -> &mut u32;

/// The base of the read-only region that holds a test's code.
const CODE: u32 = 0x0800_0000;
const CODE_SIZE: u32 = 0x1_0000;
/// The base of the read-write region.
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1_0000;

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

/// The architecture with the test's costs, blocks of at most `cap` instructions, the UNPREDICTABLE cases resolved as
/// the Cortex-M33 does.
fn arch(cap: usize) -> Armv8m {
    arch_resolving(cap, m33)
}

/// The architecture with the test's costs, blocks of at most `cap` instructions, the UNPREDICTABLE cases resolved by
/// `resolutions`.
fn arch_resolving(cap: usize, resolutions: Resolutions) -> Armv8m {
    let priority_bits = PriorityBits::Four;
    let arch = Armv8m::new(
        Armv8mConfig {
            priority_bits,
            dsp: true,
        },
        cost,
    )
    .expect("the Armv8m configuration is valid")
    .with_unpredictable(resolutions);
    sim_arch_armv8m::__private::with_block_cap(
        arch,
        NonZeroUsize::new(cap).expect("a block cap of at least 1"),
    )
    .expect("the block cap is valid")
}

/// The memories of a test's chip: the flash of `CODE_BYTES` that holds the code, the RAM of `RAM_BYTES`, and the third
/// RAM some tests add. The tests' chip by default; the stop tests take a smaller one (stops.rs, `Small`), since they
/// clone and compare a core's every byte at each deadline.
#[derive(Clone, Debug, PartialEq)]
struct Memories<const CODE_BYTES: u32 = CODE_SIZE, const RAM_BYTES: u32 = RAM_SIZE> {
    code: Flash<CODE_BYTES>,
    ram: Ram<RAM_BYTES>,
    extra: Ram<EXTRA_SIZE>,
}

/// The base of the third RAM some tests add, beside the RAM.
const EXTRA: u32 = 0x3000_0000;
const EXTRA_SIZE: u32 = 0x100;

/// The test chip: the flash at [`CODE`], the RAM at [`RAM`], and the third RAM at [`EXTRA`], each window of the
/// largest size a test gives its memory, every byte of it the memory's; a test that gives fewer bytes leaves the rest
/// zero.
const DESCRIPTION: &[Target<Memories>] = <Memories as Chip>::TARGETS;

impl<const CODE_BYTES: u32, const RAM_BYTES: u32> Chip for Memories<CODE_BYTES, RAM_BYTES> {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: CODE,
            shape: Shape::of::<Flash<CODE_BYTES>>(),
            read: |m, view, access| sim::memory::read(&mut m.code, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_BYTES>>(),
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
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the flash's and the two
/// RAMs'.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = DESCRIPTION.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<Flash<CODE_SIZE>>(),
            Shape::of::<Ram<RAM_SIZE>>(),
            Shape::of::<Ram<EXTRA_SIZE>>()
        ]
    );
}

/// The bytes of a test chip's flash, RAM, and third RAM.
type Sizes = (u32, u32, u32);

/// The sizes the tests use, `(code, RAM, third RAM)`: the general tests', and the third RAM of the tests of an access
/// beside the RAM. The stop tests' sizes are those of their own chip (stops.rs).
const SIZES: [Sizes; 2] = [(CODE_SIZE, RAM_SIZE, 0), (CODE_SIZE, RAM_SIZE, 0x100)];

/// The test chip of `code`, `ram`, and `extra`: the flash at [`CODE`], the RAM at [`RAM`], and the third RAM at
/// [`EXTRA`], each given at its window's start.
fn chip(code: Vec<u8>, ram: Vec<u8>, extra: Vec<u8>) -> Bus<Memories> {
    chip_of(code, ram, extra)
}

/// [`chip`] with a flash of `CODE_BYTES` and a RAM of `RAM_BYTES`, its vector table at [`vectors`].
fn chip_of<const CODE_BYTES: u32, const RAM_BYTES: u32>(
    code: Vec<u8>,
    ram: Vec<u8>,
    extra: Vec<u8>,
) -> Bus<Memories<CODE_BYTES, RAM_BYTES>> {
    let memories = Memories {
        code: Flash,
        ram: Ram,
        extra: Ram,
    };
    let mut bus = Bus::new(memories);
    for (base, bytes) in [(CODE, code), (RAM, ram), (EXTRA, extra)] {
        bus.view_mut(base).expect("each window has a view")[..bytes.len()].copy_from_slice(&bytes);
    }
    install_vectors(&mut bus, vectors(CODE_BYTES));
    bus
}

/// Sorted and apart, checked at compile time, of the test chip: its windows in order, each window's ends
/// even, and each model's length of the chip built with each test's sizes even and no longer than its window.
#[test]
fn the_test_chip_s_description_is_sorted_and_its_ends_are_even() {
    check_sorted_and_even::<CODE_SIZE, RAM_SIZE>(&SIZES);
}

/// The checks of [`the_test_chip_s_description_is_sorted_and_its_ends_are_even`] on the chip of `CODE_BYTES` and
/// `RAM_BYTES`, built with each of `sizes`.
fn check_sorted_and_even<const CODE_BYTES: u32, const RAM_BYTES: u32>(sizes: &[Sizes]) {
    let description = <Memories<CODE_BYTES, RAM_BYTES> as Chip>::TARGETS;
    let sorted = description
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].shape.size()) <= u64::from(w[1].base));
    assert!(sorted);
    let even = description
        .iter()
        .all(|t| t.base % 4 == 0 && t.shape.size() % 4 == 0);
    assert!(even);
    for &(code, ram, extra) in sizes {
        let bytes = |n: u32| vec![0; n as usize];
        let soc = chip_of::<CODE_BYTES, RAM_BYTES>(bytes(code), bytes(ram), bytes(extra));
        let lengths =
            [CODE, RAM, EXTRA].map(|base| soc.view(base).expect("each window has a view").len());
        let label = format!("{code:#x} {ram:#x} {extra:#x}");
        assert_eq!(lengths.map(|n| n % 2), [0, 0, 0], "{label}");
        let windows = description.iter().map(|t| t.shape.size() as usize);
        assert!(
            lengths.into_iter().zip(windows).all(|(n, size)| n <= size),
            "{label}"
        );
    }
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = DESCRIPTION);

/// The word at `addr` of the RAM or the third RAM at `extra`, read from the memory's bytes: no access, no time.
fn word(soc: &Bus<Memories>, extra: u32, addr: u32) -> u32 {
    let base = if addr >= extra { extra } else { RAM };
    let bytes = soc
        .view(base)
        .expect("the window of the address has a view");
    let at = (addr - base) as usize;
    u32::from_le_bytes(
        bytes[at..at + 4]
            .try_into()
            .expect("four bytes make a word"),
    )
}

/// The code region with `code` at its start, and the RAM of `ram_size` bytes with `data` at its start.
fn memory(code: &[u16], ram_size: u32, data: &[(u32, u32)]) -> Bus<Memories> {
    let mut bytes = vec![0; CODE_SIZE as usize];
    assert!(
        2 * code.len() <= bytes.len(),
        "the program fits the code region"
    );
    for (at, h) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(code) {
        *at = h.to_le_bytes();
    }
    let mut ram = vec![0; ram_size as usize];
    for &(addr, word) in data {
        let at = (addr - RAM) as usize;
        ram[at..at + 4].copy_from_slice(&word.to_le_bytes());
    }
    chip(bytes, ram, Vec::new())
}

/// The core clock of the tests, 160 MHz.
fn clock() -> Clock {
    Clock::new(
        Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
        Instant::from_ps(0),
    )
}

/// A core at the start of `code`, in Thumb state, with the registers `regs` set.
fn core(code: &[u16], regs: &[(Field, u32)]) -> (Core<Armv8m>, TrackedBus<Memories>) {
    core_on(memory(code, RAM_SIZE, &[]), regs)
}

/// A core on `bus` at the start of its code, in Thumb state, the stack pointer in the middle of its RAM, with the
/// registers `regs` set; halting debug enabled, so that a `BKPT` halts at itself [DDI0553 rB.z §B13.4.4 p.334]; where the
/// chip has a flash at [`CODE`], the vector table of [`install_vectors`] in it, VTOR there.
fn core_on<C: Chip>(mut bus: Bus<C>, regs: &[(Field, u32)]) -> (Core<Armv8m>, TrackedBus<C>) {
    let ram = u32::try_from(bus.view(RAM).expect("the RAM has a view").len())
        .expect("the RAM's length fits a u32");
    let table = bus
        .view(CODE)
        .filter(|flash| flash.len() >= 0x200)
        .map(|flash| vectors(u32::try_from(flash.len()).expect("the flash's length fits a u32")));
    if let Some(table) = table {
        install_vectors(&mut bus, table);
    }
    let mut arch = arch(48);
    let state = arch.state_mut();
    (state.t, state.sp, state.halting_debug) = (1, RAM + ram / 2, 1);
    state.vtor = table.unwrap_or(0);
    for &(slot, value) in regs {
        *slot(state) = value;
    }
    state.pc = CODE;
    (Core::new(arch), TrackedBus::new(bus))
}

/// The vector table of a flash at [`CODE`] of `len` bytes: 0x100 bytes below its end, which leaves its last 0x80 bytes
/// as they were.
const fn vectors(len: u32) -> u32 {
    CODE + len - 0x100
}

/// The vector table of the tests' flash.
const VECTORS: u32 = vectors(CODE_SIZE);

/// The handler of exception `n` of the vector table at `table`: a `BKPT` after its 16 vectors.
const fn handler(table: u32, n: u32) -> u32 {
    table + 0x40 + 2 * n
}

/// Writes a vector table at `table`, 128-byte aligned, into the bytes of the target of `bus` that holds it: vector `n`
/// its handler with bit 0 set [DDI0553 rB.z §E2.1.426 p.2091], each handler a `BKPT`.
fn install_vectors<C: Chip>(bus: &mut Bus<C>, table: u32) {
    let target = C::TARGETS
        .iter()
        .find(|t| t.base <= table && table - t.base < t.shape.size())
        .expect("a target holds the vector table");
    let view = bus
        .view_mut(target.base)
        .expect("the table's target has a view");
    let at = (table - target.base) as usize;
    for n in 0..16_u32 {
        let vector = (handler(table, n) | 1).to_le_bytes();
        view[at + 4 * n as usize..][..4].copy_from_slice(&vector);
        view[at + 0x40 + 2 * n as usize..][..2].copy_from_slice(&BKPT.to_le_bytes());
    }
}

/// `BKPT #0` (§C2.4.25).
const BKPT: u16 = 0xBE00;

/// The exception numbers of `HardFault` and `SVCall` [DDI0553 rB.z §B3.9 p.80].
const HARD_FAULT: u32 = 3;
const SV_CALL: u32 = 11;

/// The cycles a taken exception adds before its handler halts: the entry, `ExceptionEntry`, 50 by the tests' costs,
/// and the handler's `BKPT`, 40.
const TAKEN: u64 = 50 + 40;

/// A test's core and the cycles it ran from the machine's start at its clock, which the test keeps: a core holds no
/// clock and no budget, and a run counts its cycles from its own start. It is the core, by `Deref`.
#[derive(Debug)]
struct Timed<C: Chip> {
    core: Core<Armv8m>,
    bus: TrackedBus<C>,
    now: u64,
    clock: Clock,
}

impl<C: Chip> Timed<C> {
    /// `core` at cycle 0 at the tests' clock.
    fn new((core, bus): (Core<Armv8m>, TrackedBus<C>)) -> Self {
        Self {
            core,
            bus,
            now: 0,
            clock: clock(),
        }
    }

    /// The bus.
    const fn bus(&self) -> &Bus<C> {
        self.bus.bus()
    }

    /// The bus, to change it outside a run.
    fn bus_mut(&mut self) -> &mut Bus<C> {
        self.bus.bus_mut()
    }

    /// The cycles the core ran.
    const fn now(&self) -> CycleAt {
        CycleAt::new(self.now)
    }

    /// The core's state, through the `testing` seam.
    const fn state(&self) -> &Armv8mState {
        self.core.arch().state()
    }

    /// The core's state, to set it, through the `testing` seam.
    fn state_mut(&mut self) -> &mut Armv8mState {
        self.core.arch_mut().state_mut()
    }

    /// Moves the core to `pc`, running, with no exception raised, as a debugger does: a run that ended at a `BKPT`
    /// left the core halted, which would stop the next run at its start.
    fn jump(&mut self, pc: u32) {
        let state = self.state_mut();
        (state.pc, state.exception) = (pc, Exception::None.into());
        state.execution_state = ExecutionState::Running.into();
    }

    /// The frame of the exception the core took last, at its SP: R0 to R3, R12, LR, the return address, and RETPSR
    /// [DDI0553 rB.z §E2.1.335 p.2061 lines 32-41], read from the RAM's bytes.
    fn frame(&self) -> [u32; 8] {
        let sp = self.state().sp;
        let ram = self.bus.bus().view(RAM).expect("the RAM has a view");
        core::array::from_fn(|k| {
            let at = (sp - RAM) as usize + 4 * k;
            u32::from_le_bytes(ram[at..at + 4].try_into().expect("four bytes"))
        })
    }

    /// Asserts that the core took the exception of `cause` raised by the instruction at `pc`: the frame's return
    /// address `pc` [DDI0553 rB.z §B3.18 p.105], and the cause's syndrome bit in CFSR [DDI0553 rB.z §D1.2.11 p.1477];
    /// the end of a run that took it: halted at the `BKPT` of the handler of `HardFault`, to which every fault escalates
    /// with the enables 0 of reset [DDI0553 rB.z §E2.1.117 p.1969-1970], or of `SVCall`, which from Thread mode with no
    /// mask doesn't.
    fn took(&self, cause: Exception, pc: u32) -> End {
        assert_eq!(self.frame()[6], pc, "the frame's return address");
        let taken = if cause == Exception::Svc {
            SV_CALL
        } else {
            let syndrome = cause.syndrome().expect("a fault's syndrome");
            let shift = [
                (StatusRegister::Mmfsr, 0),
                (StatusRegister::Bfsr, 8),
                (StatusRegister::Ufsr, 16),
            ]
            .into_iter()
            .find(|&(register, _)| register == syndrome.register)
            .map(|(_, shift)| shift)
            .expect("a syndrome bit of CFSR");
            assert_ne!(
                self.state().cfsr & 1 << (shift + u32::from(syndrome.bit)),
                0
            );
            HARD_FAULT
        };
        assert_eq!(self.state().ipsr, taken);
        halted(handler(self.state().vtor, taken))
    }

    /// [`Timed::took`] of the exception of `fault`.
    fn faulted(&self, pc: u32, fault: Fault) -> End {
        self.took(Armv8m::exception_for(fault), pc)
    }

    /// Puts `arch` in the place of the architecture's value in the core, with the core's state.
    fn set_arch(&mut self, mut arch: Armv8m) {
        *arch.state_mut() = *self.state();
        *self.core.arch_mut() = arch;
    }

    /// The instant of the cycles the core ran; past the instants' range, the last instant.
    fn instant(&self) -> Instant {
        self.clock
            .edge(CycleAt::new(self.now))
            .unwrap_or(Instant::MAX)
    }

    /// The core's write of `value` in `transfer` from Rust, at the instant of the cycles it ran.
    fn write(&mut self, transfer: Transfer, value: u32) -> Result<(), BusFault> {
        let at = self.instant();
        sim_engine::__private::write(&mut self.bus, transfer, value, at)
    }

    /// The budget of a run to the cycle `deadline`: the clock renumbered at the cycles the core ran, none past it.
    fn budget(&self, deadline: u64) -> Budget {
        Budget {
            clock: CoreClock::new(self.clock.renumbered(CycleAt::new(self.now))),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(deadline.saturating_sub(self.now)),
        }
    }

    /// Counts the cycles of a run's `progress`; the core's state after it.
    fn ran(&mut self, progress: Progress<Stop>) -> End {
        self.now = self.now.saturating_add(progress.cycles.get());
        progress.core
    }
}

/// A clone with its cycles: a clone of the core and one of the bus, whose code has a fresh key.
impl<C: Chip> Clone for Timed<C> {
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            bus: self.bus.clone(),
            now: self.now,
            clock: self.clock,
        }
    }
}

impl<C: Chip> Deref for Timed<C> {
    type Target = Core<Armv8m>;

    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl<C: Chip> DerefMut for Timed<C> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

/// Whether the byte at `addr` lies in a translated range of the bus of `core`: the read-only seam `__private::marked`.
fn marked<C: Chip>(core: &Timed<C>, addr: u32) -> bool {
    sim_engine::__private::marked(&core.bus, addr)
}

/// [`core`] with its cycles.
fn timed(code: &[u16], regs: &[(Field, u32)]) -> Timed<Memories> {
    Timed::new(core(code, regs))
}

/// The core of `arch` with the state `state` on `bus`, halting debug enabled, with its cycles.
fn timed_of<C: Chip>(mut arch: Armv8m, mut state: Armv8mState, bus: Bus<C>) -> Timed<C> {
    state.halting_debug = 1;
    *arch.state_mut() = state;
    Timed::new((Core::new(arch), TrackedBus::new(bus)))
}

/// [`core_on`] with its cycles.
fn timed_on<C: Chip>(bus: Bus<C>, regs: &[(Field, u32)]) -> Timed<C> {
    Timed::new(core_on(bus, regs))
}

/// The core's state at the end of a run.
type End = CoreState<Stop>;

/// The end of a run at the `BKPT` at `pc`: with halting debug, halted there [DDI0553 rB.z §B13.4.4 p.334].
const fn bkpt(pc: u32) -> End {
    halted(pc)
}

/// The end of a run whose fault, escalated to `HardFault`, couldn't stack its frame, the chip with no memory at the stack
/// pointer: the store's STKERR, a `BusFault` escalated to `HardFault` too, doesn't beat the `HardFault` being entered,
/// which is taken [DDI0553 rB.z §E2.1.103 p.1962 lines 47-50]; where no memory holds its vector, VECTTBL can't beat it
/// either (lines 17-31), and where one does, a vector with bit 0 clear takes INVSTATE in `HardFault`, which escalates
/// [§E2.1.78 p.1950 lines 43-44]: either way the core locks up [§B3.33 p.148], at 0xEFFFFFFE.
const fn locked_up() -> End {
    CoreState::Stopped {
        stop: Stop::Lockup,
        pc: 0xEFFF_FFFE,
    }
}

/// CFSR's STKERR, the derived fault of a frame that can't be stacked [DDI0553 rB.z §D1.2.7 p.1468].
const STKERR: u32 = 1 << 12;

/// The end of a run halted at `pc`.
const fn halted(pc: u32) -> End {
    CoreState::Stopped {
        stop: Stop::Halted,
        pc,
    }
}

/// Whether the run ended halted, at a `BKPT` at any pc.
const fn at_bkpt(end: End) -> bool {
    matches!(
        end,
        CoreState::Stopped {
            stop: Stop::Halted,
            ..
        }
    )
}

/// Runs `core` on `translator` until the cycle `deadline`.
fn run<C: Chip>(translator: &mut Translator<Armv8m, C>, core: &mut Timed<C>, deadline: u64) -> End {
    let budget = core.budget(deadline);
    let progress = translator.run(&mut core.core, &mut core.bus, budget);
    core.ran(progress)
}

/// `ADDS r0, #1` (T2, §C2.4.5) and `B` back to it (T2, §C2.4.19: -6 from the pc of 4 past it).
const ADDS_LOOP: [u16; 2] = [0x3001, 0xE7FD];

/// `BL f`, `B` back to it, and `f`: `ADDS r0, #1; BX LR` (§C2.4.26, §C2.4.19, §C2.4.5, §C2.4.29).
const CALL_LOOP: [u16; 5] = [0xF000, 0xF801, 0xE7FC, 0x3001, 0x4770];

/// `B .` (T2, §C2.4.19).
const B_SELF: u16 = 0xE7FE;

#[test]
fn a_direct_exit_is_patched_at_its_first_use_and_then_chained() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&ADDS_LOOP, &[]);
    // An iteration: ADDS 1, B 20 and its refill 100: 121 cycles; the first boundary at or after 1000 is 9 * 121.
    assert_eq!(run(&mut translator, &mut core, 1000), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(1089));
    assert_eq!((core.state().pc, core.state().r[0]), (CODE, 9));
    let stats = stats(&translator);
    // One block; its back edge leaves to Rust once and is patched; the second entry runs to the block's start at 968,
    // whose 121 cycles don't fit the 32 left: its stepping version, compiled there and the block's check patched to it,
    // runs the last iteration from the third.
    assert_eq!((stats.blocks, stats.patches, stats.entries), (2, 2, 3));
}

#[test]
fn an_indirect_exit_misses_the_table_once_then_hits() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&CALL_LOOP, &[]);
    // BL 120, ADDS and BX 121, B 120: 361 a loop. Boundaries at 361k + 120, 361k + 241, 361(k + 1); the first at or
    // after 1000 is 963 + 120 = 1083, after the third loop's B.
    assert_eq!(run(&mut translator, &mut core, 1000), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(1083));
    assert_eq!(core.state().pc, CODE);
    assert_eq!((core.state().r[0], core.state().lr), (3, CODE + 5));
    // Entries: the first, after BL's and B's unchained exits, after the BX's miss, and from the start of B's block at 963,
    // whose 120 cycles don't fit the 37 left: B's stepping version, compiled there, its block's check patched to it.
    assert_eq!(
        stats(&translator),
        Stats {
            blocks: 4,
            entries: 5,
            patches: 3,
            misses: 1,
            flushes: 0
        }
    );
}

#[test]
fn a_run_stops_at_the_first_instruction_boundary_at_or_after_its_deadline() {
    // MOVS r0, #1; MOVS r1, #2; MOVS r2, #3 (T1, §C2.4.119); B .
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0x2001, 0x2102, 0x2203, B_SELF], &[]);
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    // The first MOVS, 1.
    let stopped = (core.now(), core.state().pc, core.state().r[1]);
    assert_eq!(stopped, (CycleAt::new(1), CODE + 2, 0));
    assert_eq!(run(&mut translator, &mut core, 4), CoreState::Running);
    // The deadline falls in the B: the whole block, 1 + 1 + 1 + 20 + 100.
    assert_eq!(core.now(), CycleAt::new(123));
    assert_eq!(core.state().pc, CODE + 6);
    let regs = (core.state().r[0], core.state().r[1], core.state().r[2]);
    assert_eq!(regs, (1, 2, 3));
    assert_eq!(run(&mut translator, &mut core, 124), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(243));
    assert_eq!(core.state().pc, CODE + 6);
}

#[test]
fn a_fault_mid_block_leaves_the_state_before_the_instruction() {
    // MOVS r0, #5; LDR r1, [r2] (T1, §C2.4.78) at an unmapped address; MOVS r3, #1.
    let mut translator = Translator::new().expect("the translator builds");
    let regs = [
        (access!(r[1]), 0x1111),
        (access!(r[2]), 0x4000_0000),
        (access!(z), 1),
        (access!(c), 1),
    ];
    let mut core = timed(&[0x2005, 0x6811, 0x2301], &regs);
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: 0x4000_0000,
        access: AccessKind::Read,
    };
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.faulted(CODE + 2, fault)
    );
    // MOVS #5 ran: N and Z clear, C kept; the LDR charged nothing, then the exception was taken. The entry keeps the
    // UNKNOWN registers and flags [DDI0553 rB.z §E2.1.122 p.1973 lines 43-50].
    assert_eq!(core.now(), CycleAt::new(1 + TAKEN));
    let regs = (core.state().r[0], core.state().r[1], core.state().r[3]);
    assert_eq!(regs, (5, 0x1111, 0));
    let flags = (core.state().n, core.state().z, core.state().c);
    assert_eq!(flags, (0, 0, 1));
}

#[test]
fn a_fault_mid_ldm_leaves_every_register_and_the_base() {
    // MOVS r4, #7; LDM r0!, {r1-r3} (T1, §C2.4.76) from the last two words of the RAM: the third load faults.
    let base = RAM + RAM_SIZE - 8;
    let regs = [
        (access!(r[0]), base),
        (access!(r[1]), 0x11),
        (access!(r[2]), 0x22),
        (access!(r[3]), 0x33),
    ];
    let mut core = timed(&[0x2407, 0xC80E], &regs);
    *core.bus_mut() = memory(
        &[0x2407, 0xC80E],
        RAM_SIZE,
        &[(base, 0xAAAA_AAAA), (base + 4, 0xBBBB_BBBB)],
    );
    let mut translator = Translator::new().expect("the translator builds");
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: RAM + RAM_SIZE,
        access: AccessKind::Read,
    };
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.faulted(CODE + 2, fault)
    );
    assert_eq!(core.now(), CycleAt::new(1 + TAKEN));
    let regs = [0, 1, 2, 3, 4].map(|r| core.state().r[r]);
    assert_eq!(regs, [base, 0x11, 0x22, 0x33, 7]);
}

#[test]
fn a_block_entered_with_epsr_t_clear_raises_invstate() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0x2001], &[(access!(t), 0)]);
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.took(Exception::InvState, CODE)
    );
    // RETPSR.T 0, as the core ran [DDI0553 rB.z §E2.1.335 p.2061 line 26]; the MOVS didn't run.
    assert_eq!((core.frame()[7] >> 24 & 1, core.state().r[0]), (0, 0));
    assert_eq!(core.now(), CycleAt::new(40 + TAKEN));
}

#[test]
fn an_interworking_branch_to_epsr_t_clear_raises_invstate_at_its_target() {
    // BX r0 (§C2.4.29) to an even address: EPSR.T 0, then INVSTATE there.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0x4700, 0x2001, 0x2002], &[(access!(r[0]), CODE + 4)]);
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.took(Exception::InvState, CODE + 4)
    );
    assert_eq!(core.frame()[7] >> 24 & 1, 0, "RETPSR.T");
    // BX 20 and its refill 100, then INVSTATE 40, then the entry and the handler's BKPT.
    assert_eq!(core.now(), CycleAt::new(160 + TAKEN));
}

#[test]
fn an_undescribed_instruction_raises_undefined_at_its_address() {
    // MOVS r0, #1; 0xB650, an unallocated encoding of the miscellaneous 16-bit space (op0 0110 but op2 0, not CPS,
    // §C2.2.9 p.485), which no description describes.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0x2001, 0xB650], &[]);
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.took(Exception::UndefInstr, CODE + 2)
    );
    assert_eq!(core.state().r[0], 1);
    assert_eq!(core.now(), CycleAt::new(41 + TAKEN));
}

/// `MOVS r0, #1; ADD.W sp, r0, #1` (T3, §C2.4.5: Rd 13 UNPREDICTABLE, no instance); `MOVS r1, #2; B .`.
const UNPREDICTABLE_ADD: [u16; 5] = [0x2001, 0xF100, 0x0D01, 0x2102, B_SELF];

#[test]
fn an_unpredictable_encoding_raises_undefined_after_its_condition_test_on_the_m33() {
    // The M33 raises UNDEFINSTR [100230 r1p0-08 §C.3 p.121]: at the ADD, its cycles the exception's, 40.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&UNPREDICTABLE_ADD, &[]);
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.took(Exception::UndefInstr, CODE + 2)
    );
    assert_eq!(core.state().r[0], 1);
    assert_eq!(core.now(), CycleAt::new(41 + TAKEN));
    // In an IT block whose condition fails (EQ, Z clear), it is a NOP, and its block ends after it: IT EQ (§C2.4.66),
    // the ADD; IT 30, the ADD 40, in which the deadline falls; ITSTATE advanced past the last instruction.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = self::timed(
        &[0xBF08, 0xF100, 0x0D01, 0x2101, B_SELF],
        &[(access!(z), 0)],
    );
    assert_eq!(run(&mut translator, &mut core, 31), CoreState::Running);
    assert_eq!(core.state().exception, u32::from(Exception::None));
    assert_eq!((core.state().pc, core.state().itstate), (CODE + 6, 0));
    assert_eq!(core.now(), CycleAt::new(70));
}

/// Every case a NOP.
const fn nop(_: Unpredictable) -> Resolution {
    Resolution::Nop
}

/// Every case executed as the ISA describes it.
const fn execute(_: Unpredictable) -> Resolution {
    Resolution::Execute
}

/// Every case UNDEFINSTR whatever the condition.
const fn undefined_first(_: Unpredictable) -> Resolution {
    Resolution::UndefinedFirst
}

#[test]
fn an_unpredictable_encoding_a_core_executes_raises_undefined() {
    // No instance to execute: UNDEFINSTR after the condition test, at the ADD.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&UNPREDICTABLE_ADD, &[]);
    core.set_arch(arch_resolving(48, execute));
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.took(Exception::UndefInstr, CODE + 2)
    );
}

#[test]
fn an_unpredictable_encoding_a_core_skips_is_a_nop() {
    // The ADD a NOP of the exception's cycles, it having no class of its own: MOVS 1, ADD 40, MOVS 1, B 20 and 100, in
    // which the deadline falls.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&UNPREDICTABLE_ADD, &[]);
    core.set_arch(arch_resolving(48, nop));
    let sp = core.state().sp;
    assert_eq!(run(&mut translator, &mut core, 43), CoreState::Running);
    assert_eq!(core.state().exception, u32::from(Exception::None));
    assert_eq!((core.state().pc, core.state().sp), (CODE + 8, sp));
    assert_eq!((core.state().r[0], core.state().r[1]), (1, 2));
    assert_eq!(core.now(), CycleAt::new(162));
}

#[test]
fn a_push_of_no_register_is_a_nop_on_the_m33() {
    // PUSH {} (T1, §C2.4.223 p.908: UNPREDICTABLE), a NOP [100230 r1p0-08 §C.4 p.122] of its class's cycles, 10;
    // MOVS r0, #1; B ., in which the deadline falls: then the flags MOVS wrote, live past the NOP, are stored.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0xB400, 0x2001, B_SELF], &[(access!(z), 1)]);
    let sp = core.state().sp;
    assert_eq!(run(&mut translator, &mut core, 12), CoreState::Running);
    assert_eq!((core.state().pc, core.state().sp), (CODE + 4, sp));
    assert_eq!((core.state().r[0], core.state().z), (1, 0));
    assert_eq!(core.now(), CycleAt::new(131));
}

#[test]
fn a_32_bit_load_or_store_multiple_of_one_register_transfers_it_on_the_m33() {
    // LDM.W r0, {r1} (T2, §C2.4.76 p.660) and STMDB r0, {r2} (T1, §C2.4.223 p.908), each of one register,
    // UNPREDICTABLE: the M33 transfers the one register [100230 r1p0-08 §C.4 p.122]. LDM 5 + 1, STMDB 10 + 1, then
    // B . 20 and 100, in which the deadline falls.
    let program = [0xE890, 0x0002, 0xE900, 0x0004, B_SELF];
    let base = RAM + 0x100;
    let mut core = timed(&program, &[(access!(r[0]), base), (access!(r[2]), 0x2222)]);
    *core.bus_mut() = memory(&program, RAM_SIZE, &[(base, 0x1111)]);
    let mut translator = Translator::new().expect("the translator builds");
    assert_eq!(run(&mut translator, &mut core, 18), CoreState::Running);
    assert_eq!((core.state().pc, core.state().r[1]), (CODE + 8, 0x1111));
    assert_eq!(word(core.bus(), u32::MAX, base - 4), 0x2222);
    assert_eq!(core.now(), CycleAt::new(137));
}

#[test]
fn an_instruction_misplaced_in_an_it_block_raises_whatever_the_condition_where_a_core_says_so() {
    // ITT EQ (mask 0100), 30; MOV r0, #1 and MOV r1, #2, in their place, skipped (Z clear), 1 each; B ., in which the
    // deadline falls.
    let program = [0xBF04, 0x2001, 0x2102, B_SELF];
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&program, &[(access!(z), 0)]);
    core.set_arch(arch_resolving(48, undefined_first));
    assert_eq!(run(&mut translator, &mut core, 33), CoreState::Running);
    assert_eq!((core.state().pc, core.state().r[0]), (CODE + 6, 0));
    // IT EQ (§C2.4.66) misplaced in the IT block of ITT EQ raises at once, though its condition fails.
    let program = [0xBF04, 0xBF08, 0x2001, B_SELF];
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = self::timed(&program, &[(access!(z), 0)]);
    core.set_arch(arch_resolving(48, undefined_first));
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.took(Exception::UndefInstr, CODE + 2)
    );
    // RETPSR holds ITSTATE 0x04, IT[7:2] at bits 15:10 [DDI0553 rB.z §D1.2.221 p.1817-1818].
    assert_eq!(core.frame()[7] & 0x0600_FC00, 1 << 10);
    assert_eq!(core.now(), CycleAt::new(70 + TAKEN));
}

/// `LDR.W pc, [r0]` (T3, §C2.4.78), r0 2 past a word of the RAM that holds `CODE + 9`: the address of `MOVS r1, #7`
/// with bit 0 set; `MOVS r1, #7; B .` there.
fn unaligned_pc_load(resolutions: Resolutions) -> Timed<Memories> {
    let program = [0xF8D0, 0xF000, B_SELF, B_SELF, 0x2107, B_SELF];
    let mut core = timed(&program, &[(access!(r[0]), RAM + 2)]);
    *core.bus_mut() = memory(&program, RAM_SIZE, &[(RAM + 2, CODE + 9)]);
    core.set_arch(arch_resolving(48, resolutions));
    core
}

#[test]
fn a_load_of_the_pc_from_an_unaligned_address_branches_on_the_m33() {
    // The M33 loads it (100230 names no other behavior): LDR 3, its refill 100; then the MOVS, at the stop.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = unaligned_pc_load(m33);
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    assert_eq!((core.state().pc, core.state().t), (CODE + 8, 1));
    assert_eq!(core.now(), CycleAt::new(103));
    assert_eq!(run(&mut translator, &mut core, 104), CoreState::Running);
    assert_eq!((core.state().pc, core.state().r[1]), (CODE + 10, 7));
}

#[test]
fn a_load_of_the_pc_from_an_unaligned_address_raises_or_skips_where_a_core_says_so() {
    // UNDEFINSTR at the LDR, the state before it, the exception's cycles.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = unaligned_pc_load(undefined_first);
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.took(Exception::UndefInstr, CODE)
    );
    assert_eq!(core.state().r[0], RAM + 2);
    assert_eq!(core.now(), CycleAt::new(40 + TAKEN));
    // A NOP: the next instruction, the LDR's cycles, no refill.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = unaligned_pc_load(nop);
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    assert_eq!((core.state().pc, core.state().exception), (CODE + 4, 0));
    assert_eq!(core.now(), CycleAt::new(3));
}

#[test]
fn a_host_without_bmi2_or_sse4_1_has_no_translator() {
    let error = require_features(false).expect_err("a host without one of them has no translator");
    assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
    assert!(require_features(true).is_ok());
}

/// The FP operations use FMA and F16C only on a host with both.
#[test]
fn a_host_without_fma_or_f16c_has_the_form_without_them() {
    assert_eq!(fp_form(true, true), FpForm::Fma);
    for (fma, f16c) in [(false, false), (true, false), (false, true)] {
        assert_eq!(fp_form(fma, f16c), FpForm::NoFma);
    }
}

/// `CMP r0, #0` (T1, §C2.4.40), a cycle; `BEQ` 2 past the pc (T1, §C2.4.19) to `MOVS r2, #2`; else `MOVS r1, #1`. A
/// deadline at cycle 2 falls in the BEQ.
const BEQ: [u16; 6] = [0x2800, 0xD001, 0x2101, B_SELF, 0x2202, B_SELF];

#[test]
fn a_taken_branch_charges_the_refill() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&BEQ, &[(access!(r[0]), 0)]);
    assert_eq!(run(&mut translator, &mut core, 2), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(121));
    assert_eq!(core.state().pc, CODE + 8);
}

#[test]
fn a_branch_not_taken_charges_no_refill() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&BEQ, &[(access!(r[0]), 1)]);
    assert_eq!(run(&mut translator, &mut core, 2), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(21));
    assert_eq!(core.state().pc, CODE + 4);
}

#[test]
fn a_cap_cut_inside_an_it_block_carries_itstate_into_the_next_block() {
    // ITT EQ (§C2.4.66: firstcond 0000, mask 0100); MOVEQ r0, #1; MOVEQ r1, #2; B .
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0xBF04, 0x2001, 0x2102, B_SELF], &[(access!(z), 1)]);
    core.set_arch(arch(2));
    assert_eq!(run(&mut translator, &mut core, 31), CoreState::Running);
    // IT 30 and the first MOV 1; ITSTATE 0x04 advanced once (§E2.1.268): 0x08, the last instruction's.
    assert_eq!(core.now(), CycleAt::new(31));
    assert_eq!((core.state().pc, core.state().itstate), (CODE + 4, 0x08));
    assert_eq!((core.state().r[0], core.state().r[1]), (1, 0));
    // The second MOV 1, then B ., 120, in which the deadline falls.
    assert_eq!(run(&mut translator, &mut core, 33), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(152));
    assert_eq!((core.state().pc, core.state().itstate), (CODE + 6, 0));
    assert_eq!(core.state().r[1], 2);
}

/// A flushed translator forgets its blocks: other code at the same addresses runs as written, not as the code before.
#[test]
fn a_flushed_translator_runs_other_code_at_the_same_addresses() {
    // MOVS r0, #1; B ., then MOVS r0, #2; B .: each MOVS 1, then B . 120, in which the deadline falls.
    let mut translator = Translator::new().expect("the translator builds");
    let mut first = timed(&[0x2001, B_SELF], &[]);
    assert_eq!(run(&mut translator, &mut first, 2), CoreState::Running);
    flush(&mut translator);
    let mut second = timed(&[0x2002, B_SELF], &[]);
    assert_eq!(run(&mut translator, &mut second, 2), CoreState::Running);
    assert_eq!((first.state().r[0], second.state().r[0]), (1, 2));
    // Two flushes: the seam's, and the one at the second chip's code key; each core's block and its stepping version.
    let stats = stats(&translator);
    assert_eq!((stats.blocks, stats.flushes), (4, 2));
}

#[test]
fn a_full_arena_flushes_the_cache() {
    // 8192 blocks `MOVS r0, #k; B` to the next one (T2, -2: the next halfword pair), then B .: each takes at least a
    // line of 64 bytes, more than the smallest arena, 512 KiB, holds past its stubs.
    let blocks = 8192;
    let movs = |k: u32| 0x2000 | u16::try_from(k % 256).expect("a value below 256 fits a u16");
    let mut program: Vec<u16> = (0..blocks).flat_map(|k| [movs(k), 0xE7FF]).collect();
    program.push(B_SELF);
    let mut translator =
        with_arena(512 << 10).expect("the translator with an arena of 512 KiB builds");
    let mut core = timed(&program, &[]);
    // A block: MOVS 1, B 20, refill 100.
    let end = 121 * u64::from(blocks);
    assert_eq!(run(&mut translator, &mut core, end), CoreState::Running);
    assert_eq!(core.now(), CycleAt::new(end));
    let last = (blocks - 1) % 256;
    assert_eq!(
        (core.state().pc, core.state().r[0]),
        (CODE + 4 * blocks, last)
    );
    assert!(stats(&translator).flushes > 0, "{:?}", stats(&translator));
}

/// The permissions of the mapping of `/proc/self/maps` that holds `addr`.
fn permissions(addr: usize) -> String {
    let maps = std::fs::read_to_string("/proc/self/maps").expect("/proc/self/maps reads");
    maps.lines()
        .find_map(|line| {
            let (range, rest) = line.split_once(' ')?;
            let (start, end) = range.split_once('-')?;
            let (start, end) = (
                usize::from_str_radix(start, 16).ok()?,
                usize::from_str_radix(end, 16).ok()?,
            );
            (start..end)
                .contains(&addr)
                .then(|| rest.split(' ').next().unwrap_or_default().to_owned())
        })
        .unwrap_or_default()
}

#[test]
fn a_block_of_the_cap_of_the_longest_emitter_fits_the_smallest_arena_past_the_stubs() {
    // 48 `STMDB r0, {r0-r12, lr}` (T1, §C2.4.223), the emitter that writes the most code: 14 stores, each with its
    // call of the access; then B . A store multiple of 14 registers costs 10 + 14; the deadline falls in the
    // last one, after 47 * 24 = 1128 cycles.
    let mut program = [0xE900, 0x5FFF].repeat(48);
    program.push(B_SELF);
    let mut translator =
        with_arena(512 << 10).expect("the translator with an arena of 512 KiB builds");
    let mut core = timed(&program, &[(access!(r[0]), RAM + 0x100)]);
    assert_eq!(run(&mut translator, &mut core, 1129), CoreState::Running);
    assert_eq!(core.state().pc, CODE + 4 * 48);
    // The stubs, the block, and its stepping version, which the stop compiles, in the smallest arena, with no flush:
    // they take 322 752 bytes, under three quarters of it, so that a quarter, 128 KiB, stays for a chip's routines.
    let range = code_range(&translator);
    assert!(range.end - range.start < (512 << 10) / 4 * 3, "{range:x?}");
    assert_eq!(
        (stats(&translator).blocks, stats(&translator).flushes),
        (2, 0)
    );
}

#[test]
fn the_code_is_executable_and_never_writable_while_it_runs() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&CALL_LOOP, &[]);
    assert_eq!(run(&mut translator, &mut core, 1000), CoreState::Running);
    assert_eq!(permissions(code_range(&translator).start), "r-xs");
}

/// The bytes of this process at the host addresses `range`, read through `/proc/self/mem`, not through the
/// translator.
fn host_bytes(range: Range<usize>) -> Vec<u8> {
    let mem = std::fs::File::open("/proc/self/mem").expect("/proc/self/mem opens");
    let mut bytes = vec![0; range.len()];
    mem.read_exact_at(&mut bytes, range.start as u64)
        .expect("the host bytes of the range read");
    bytes
}

/// `CALL_LOOP`'s first loop compiles BL's block at `CODE`, then `f` at `CODE + 6` (BL's unchained exit), then B's
/// at `CODE + 4` (the BX's miss), then the stepping version of B's at the stop inside it; with no flush the arena holds
/// them in that order, after the stubs. The map lists each with the range from its start to the next one's, the last to
/// the end of the code, and the bytes there.
#[test]
fn the_block_map_lists_each_cached_block_in_the_arena_s_order_with_its_bytes() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&CALL_LOOP, &[]);
    assert_eq!(run(&mut translator, &mut core, 1000), CoreState::Running);
    let map = blocks(&translator);
    let pcs: Vec<u32> = map.iter().map(|b| b.pc).collect();
    assert_eq!(pcs, [CODE, CODE + 6, CODE + 4, CODE + 4]);
    assert_eq!(stats(&translator).blocks, 4);
    let arena = code_range(&translator);
    for pair in map.windows(2) {
        assert_eq!(pair[0].range.end, pair[1].range.start, "{map:x?}");
    }
    for block in &map {
        let range = block.range.clone();
        assert!(
            arena.start < range.start && range.start < range.end && range.end <= arena.end,
            "{range:x?}"
        );
        assert_eq!(block.code, host_bytes(range), "{:#x}", block.pc);
    }
}

/// The first core runs the program's first block, at `CODE`, to its `B .`, in which the deadline falls; the filler then
/// fills the arena (`one_code.rs`), whose flush leaves the filler's last block at the arena's first byte after the stubs,
/// where the first core's block was; the second core, of another key, flushes it and runs the same block there. The map
/// lists only the blocks compiled since the last flush: the second core's.
#[test]
fn the_block_map_after_a_flush_lists_only_the_blocks_compiled_since() {
    let program = [0x2001, 0x2102, 0x2203, B_SELF];
    let mut translator =
        with_arena(512 << 10).expect("the translator with an arena of 512 KiB builds");
    let mut first = timed(&program, &[]);
    assert_eq!(run(&mut translator, &mut first, 4), CoreState::Running);
    let before = blocks(&translator);
    crate::one_code::fill(&mut translator);
    let filled = blocks(&translator);
    let at = (filled.len(), filled[0].range.start);
    assert_eq!(at, (1, before[0].range.start));
    assert!(filled[0].pc >= crate::one_code::FILL, "{:#x}", filled[0].pc);
    let mut second = timed(&program, &[]);
    assert_eq!(run(&mut translator, &mut second, 4), CoreState::Running);
    let after = blocks(&translator);
    let flushes = stats(&translator).flushes;
    // Each core's block and the stepping version its stop compiled.
    assert_eq!((flushes, before.len(), after.len()), (3, 2, 2));
    let at = (after[0].range.start, after[0].pc);
    assert_eq!(at, (before[0].range.start, CODE));
    for block in &after {
        assert_eq!(
            block.code,
            host_bytes(block.range.clone()),
            "{:#x}",
            block.pc
        );
    }
}

#[test]
fn the_steady_state_allocates_nothing() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&CALL_LOOP, &[]);
    assert_eq!(run(&mut translator, &mut core, 10_000), CoreState::Running);
    let budget = core.budget(1_000_000);
    let mut end = None;
    let counted =
        allocations(|| end = Some(translator.run(&mut core.core, &mut core.bus, budget).core));
    assert_eq!(end, Some(CoreState::Running));
    assert!(core.state().r[0] > 2_000, "{}", core.state().r[0]);
    assert_eq!(counted, 0);
}

/// The bytes of the pages of `range` in memory: their entries of `/proc/self/pagemap`, 8 bytes a page of 4 KiB, whose
/// bit 63 is set for a page in memory.
fn resident(range: Range<usize>) -> usize {
    const PAGE: usize = 4096;
    let (first, end) = (range.start / PAGE, range.end.div_ceil(PAGE));
    let mut entries = vec![0_u8; (end - first) * 8];
    let pagemap = std::fs::File::open("/proc/self/pagemap").expect("the pagemap opens");
    pagemap
        .read_exact_at(
            &mut entries,
            u64::try_from(first * 8).expect("the pagemap offset fits a u64"),
        )
        .expect("the pagemap entries read");
    let present = entries
        .as_chunks::<8>()
        .0
        .iter()
        .filter(|entry| entry[7] & 0x80 != 0)
        .count();
    present * PAGE
}

/// A translator's translation cache is an anonymous mapping (32 MiB for the default arena) and costs only the pages it
/// uses: after a translator runs a small program, under 4 MiB of the pages it touches are in memory: its cache's, its
/// arena's code, and its code's stack. A cache that writes its table puts all 32 MiB of it there. The pages are the
/// translator's own mappings, so the other tests of the process don't count.
#[test]
fn a_translator_costs_only_the_pages_it_uses() {
    let mut core = timed(&ADDS_LOOP, &[]);
    let mut translator = Translator::new().expect("the translator builds");
    assert_eq!(cache_range(&translator).len(), 32 << 20);
    let used = used_by_a_run(&mut translator, &mut core);
    assert!(used < 4 << 20, "{used} bytes");
}

/// The bytes of the pages in memory of the mappings of `translator`: its cache's, its arena's code, and its code's
/// stack.
fn used_by(translator: &Translator<Armv8m, Memories>) -> usize {
    resident(cache_range(translator))
        + resident(code_range(translator))
        + resident(code_stack(translator))
}

/// The bytes of the pages in memory of a translator's mappings ([`used_by`]) after it runs the small program of
/// `core`.
fn used_by_a_run(
    translator: &mut Translator<Armv8m, Memories>,
    core: &mut Timed<Memories>,
) -> usize {
    assert_eq!(run(translator, core, 1_000), CoreState::Running);
    // Nine iterations of 121 cycles, as in the first test.
    assert_eq!(core.state().r[0], 9);
    used_by(translator)
}

/// Each of eight translators made, run, and dropped one after another costs only the pages it uses, as the first does
/// ([`a_translator_costs_only_the_pages_it_uses`]).
#[test]
fn each_translator_of_a_process_costs_only_the_pages_it_uses() {
    let start = timed(&ADDS_LOOP, &[]);
    for nth in 1..=8 {
        let mut core = start.clone();
        let mut translator = Translator::new().expect("the translator builds");
        let used = used_by_a_run(&mut translator, &mut core);
        assert!(used < 4 << 20, "translator {nth}: {used} bytes");
    }
}

/// A translator made where 40 MiB lie free in the heap costs only the pages it uses: glibc's `calloc` clears heap that
/// was used before. The freed 24 MiB raise the size from which glibc maps an allocation; the two reservations of
/// 20 MiB, below it, then come from the heap, side by side, and stay there when freed.
#[test]
fn a_translator_made_on_a_used_heap_costs_only_the_pages_it_uses() {
    let mut core = timed(&ADDS_LOOP, &[]);
    let reserve = |mib: usize| black_box(Vec::<u8>::with_capacity(mib << 20));
    drop(reserve(24));
    drop([reserve(20), reserve(20)]);
    let mut translator = Translator::new().expect("the translator builds");
    let used = used_by_a_run(&mut translator, &mut core);
    assert!(used < 4 << 20, "{used} bytes");
}

/// A flush writes no slot the translator didn't fill: a translator that runs the small program and is flushed costs
/// only the pages it uses.
#[test]
fn a_flushed_translator_costs_only_the_pages_it_uses() {
    let mut core = timed(&ADDS_LOOP, &[]);
    let mut translator = Translator::new().expect("the translator builds");
    used_by_a_run(&mut translator, &mut core);
    flush(&mut translator);
    let used = used_by(&translator);
    assert!(used < 4 << 20, "{used} bytes");
}
