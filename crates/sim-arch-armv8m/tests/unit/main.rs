//! Unit tests of sim-arch-armv8m (specs/architecture/testing.md "Concepts"): one binary, counted for coverage. They
//! cover what no ISA vector covers. Every expected value is worked out by hand from DDI0553 rB.z or the Cortex-M33
//! TRM (100230 r1p0-08), cited at its test, never taken from a run of the code. The instruction encodings were
//! checked with the pinned `arm-none-eabi-as`.

#![expect(
    clippy::expect_used,
    reason = "test helpers: a fixture that fails to build fails its test"
)]

/// The [`Field`] of the state's field `$field`, as `access!(r[0])` or `access!(sp)`.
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

mod align;
mod bus;
mod code;
mod costs;
mod decode;
mod descriptions;
mod encodings;
mod kinds;
mod lists;
mod power;
mod reset;
mod sequences;
mod system;

use core::num::NonZeroUsize;

use sim::Transfers;
use sim::memory::{Bus, Chip, Shape, Target, Width};
use sim::time::{Clock, CoreClock, CycleAt, Cycles1, Freq, Instant};
use sim::{Budget, CoreState};
use sim_arch_armv8m::__private::with_block_cap;
use sim_arch_armv8m::{
    Armv8m, Armv8mConfig, Armv8mState, CostClass, Exception, ExecutionState, PriorityBits, Stop,
};
use sim_engine::Translator;
use sim_engine::{Core, TrackedBus};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::unpredictable::m33;

/// A field of the state, by its accessor.
type Field = fn(&mut Armv8mState) -> &mut u32;

/// The base of the read-only region that holds a test's code.
const CODE: u32 = 0x0800_0000;
/// The base of the 64 KiB read-write region.
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1_0000;
/// The stack pointer at the start: the middle of the RAM.
const STACK: u32 = RAM + 0x8000;

/// The test's cycles of each class: a different number each, so that a sum tells which classes it holds.
fn cost(class: CostClass) -> Cycles1 {
    let cycles = match class {
        CostClass::Alu => 1,
        CostClass::Multiply => 2,
        CostClass::MultiplyAccumulate => 3,
        CostClass::MultiplyLong => 4,
        CostClass::Divide => 5,
        CostClass::Load => 6,
        CostClass::LoadDual => 7,
        CostClass::Store => 8,
        CostClass::StoreDual => 9,
        CostClass::LoadMultiple(n) => 10 + u64::from(n),
        CostClass::StoreMultiple(n) => 30 + u64::from(n),
        CostClass::LoadExclusive => 50,
        CostClass::StoreExclusive => 51,
        CostClass::Branch => 52,
        CostClass::TableBranch => 53,
        CostClass::It => 54,
        CostClass::System => 55,
        CostClass::Barrier => 56,
        CostClass::Hint => 57,
        CostClass::Wait => 58,
        CostClass::Exception => 59,
        CostClass::Refill => 60,
        CostClass::ExceptionEntry => 61,
        CostClass::ExceptionReturn => 62,
        CostClass::ExceptionEntryFp => 68,
        CostClass::ExceptionReturnFp => 69,
        CostClass::FpMove => 63,
        CostClass::FpTransfer => 64,
        CostClass::FpArithmetic => 65,
        CostClass::FpMultiplyAccumulate => 66,
        CostClass::FpDivide => 67,
        CostClass::FpLoadMultiple(n) => 70 + u64::from(n),
        CostClass::FpStoreMultiple(n) => 110 + u64::from(n),
    };
    Cycles1::new(cycles).expect("a nonzero cost")
}

/// The architecture of the U585's M33: 4 priority bits, the UNPREDICTABLE cases resolved as the Cortex-M33 does;
/// translated blocks of one instruction, so that a run stops at every instruction boundary at or after its deadline,
/// and a step is a run to one cycle after now.
fn arch() -> Armv8m {
    let priority_bits = PriorityBits::new(4).expect("4 priority bits are valid");
    let arch = Armv8m::new(
        Armv8mConfig {
            priority_bits,
            dsp: true,
        },
        cost,
    )
    .expect("the test's costs fit a charge")
    .with_unpredictable(m33);
    with_block_cap(arch, NonZeroUsize::MIN).expect("Armv8m with blocks of one instruction")
}

/// The memories of a test's chip: the flash that holds the code and the RAM.
#[derive(Clone, Debug, PartialEq)]
struct Memories {
    code: Flash<CODE_SIZE>,
    ram: Ram<RAM_SIZE>,
}

/// The bytes of the test chip's flash: every test's code, zero after it.
const CODE_SIZE: u32 = 0x1000;

/// The test chip: the flash at [`CODE`], [`CODE_SIZE`] bytes, and the RAM at [`RAM`], [`RAM_SIZE`] bytes.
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
];

impl Chip for Memories {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

/// The vector table at VTOR, in the flash past every test's code, and the handlers after it, each a BKPT, which halts:
/// a taken exception ends a run at its handler (specs/planned/exceptions/synchronous-exceptions.md at 53b89502d,
/// "Oracle tests").
const VECTORS: u32 = CODE + 0xE00;
const HANDLERS: u32 = VECTORS + 0x80;

/// The address of the handler of exception `n`.
const fn handler(n: u32) -> u32 {
    HANDLERS + 4 * n
}

/// The test chip with `code` at the flash's start, zero after it but the vector table and its handlers.
fn chip(mut code: Vec<u8>) -> Bus<Memories> {
    assert!(
        code.len() <= (VECTORS - CODE) as usize,
        "{} bytes of code",
        code.len()
    );
    code.resize(CODE_SIZE as usize, 0);
    for n in 2..16 {
        let vector = (VECTORS - CODE + 4 * n) as usize;
        code[vector..vector + 4].copy_from_slice(&(handler(n) | 1).to_le_bytes());
        let at = (handler(n) - CODE) as usize;
        code[at..at + 2].copy_from_slice(&BKPT.to_le_bytes());
    }
    let memories = Memories {
        code: Flash,
        ram: Ram,
    };
    let mut bus = Bus::new(memories);
    bus.view_mut(CODE)
        .expect("the code window has a view")
        .copy_from_slice(&code);
    bus
}

/// Sorted and apart, checked at compile time, of the test chip: each base and size a multiple of 4, and its
/// bytes of even lengths.
#[test]
fn the_test_chip_s_description_is_sorted_and_its_ends_are_even() {
    assert!(CHIP[0].base + CHIP[0].shape.size() <= CHIP[1].base);
    let soc = chip(Vec::new());
    let lengths = [
        soc.view(CODE).expect("the code window has a view").len(),
        soc.view(RAM).expect("the RAM window has a view").len(),
    ];
    for target in CHIP {
        assert_eq!((target.base % 4, target.shape.size() % 4), (0, 0));
    }
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// A core in Thread mode, privileged, with MSP selected and EPSR.T 1, the pc at `CODE`, which holds `code`, and the
/// stack pointer at `STACK`; halting debug enabled, so that the BKPT that ends a test halts [DDI0553 rB.z §B13.4.4
/// p.334].
fn core(code: &[u16]) -> TestCore<Memories> {
    let bytes = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    let state = Armv8mState {
        t: 1,
        halting_debug: 1,
        vtor: VECTORS,
        sp: STACK,
        pc: CODE,
        ..Armv8mState::default()
    };
    let mut arch = arch();
    *arch.state_mut() = state;
    TestCore::new((Core::new(arch), TrackedBus::new(chip(bytes))))
}

/// The end of a run: the core running, or stopped with its stop and pc.
type End = CoreState<Stop>;

/// A core with the cycles it used and its clock, which the tests keep beside it, since a core holds neither: its runs
/// end at a cycle counted from the core's start.
#[derive(Clone, Debug)]
struct TestCore<C: Chip> {
    core: Core<Armv8m>,
    bus: TrackedBus<C>,
    clock: Clock,
    now: CycleAt,
}

impl<C: Chip> TestCore<C> {
    /// `core` at cycle 0 at 160 MHz.
    fn new((core, bus): (Core<Armv8m>, TrackedBus<C>)) -> Self {
        Self {
            core,
            bus,
            clock: Clock::new(
                Freq::from_hz(160_000_000).expect("a nonzero frequency"),
                Instant::from_ps(0),
            ),
            now: CycleAt::ZERO,
        }
    }

    /// The core's state, through the `testing` seam.
    fn state(&self) -> &Armv8mState {
        self.core.arch().state()
    }

    /// The core's state, to set it.
    fn state_mut(&mut self) -> &mut Armv8mState {
        self.core.arch_mut().state_mut()
    }

    /// Replaces the architecture's value in the core by `arch`, the state kept.
    fn set_arch(&mut self, mut arch: Armv8m) {
        *arch.state_mut() = *self.state();
        *self.core.arch_mut() = arch;
    }

    /// The bus.
    fn bus(&self) -> &Bus<C> {
        self.bus.bus()
    }

    /// The bus, to change it outside a run.
    fn bus_mut(&mut self) -> &mut Bus<C> {
        self.bus.bus_mut()
    }

    /// The cycles the core used.
    const fn now(&self) -> CycleAt {
        self.now
    }

    /// Runs the core on `translator` until the cycle `deadline`.
    fn run_on(&mut self, translator: &mut Translator<Armv8m, C>, deadline: u64) -> End {
        let budget = Budget {
            clock: CoreClock::new(self.clock.renumbered(self.now)),
            first: CycleAt::ZERO,
            cycles: CycleAt::new(deadline) - self.now,
        };
        let progress = translator.run(&mut self.core, &mut self.bus, budget);
        self.now = self.now + progress.cycles;
        progress.core
    }
}

/// The end of a run of `core` that raised an exception: running, where the exception block's entry lies past the
/// deadline, the exception raised in the state; else the exception taken, halted at its handler's BKPT.
fn sync<C: Chip>(core: &TestCore<C>) -> End {
    let state = core.state();
    if state.exception == u32::from(Exception::None) {
        halted_at(handler(state.ipsr))
    } else {
        CoreState::Running
    }
}

/// The exception of `fault` at the instruction at `pc`: its cause and its return address, as [`took`] gives them.
fn fault_at(pc: u32, fault: sim::Fault) -> (Exception, u32) {
    (Armv8m::exception_for(fault), pc)
}

/// The cause of the exception `core` took, and its return address in the frame at the stack pointer [DDI0553 rB.z
/// §E2.1.335 p.2061 line 40]; from reset every fault escalates to `HardFault` with FORCED [DDI0553 rB.z §E2.1.117
/// p.1969-1970, §E2.1.195 p.2011], SVC is taken as `SVCall`; `None` where it took none.
fn took(core: &TestCore<Memories>) -> Option<(Exception, u32)> {
    let state = core.state();
    let cause = match state.ipsr {
        0 => return None,
        11 => Exception::Svc,
        _ => cause(state),
    };
    Some((cause, word(core, state.sp + 0x18)))
}

/// The return address and ITSTATE of the frame of the exception `core` took, at its stack pointer: IT\[1:0\] at RETPSR's
/// bits 26:25, IT\[7:2\] at 15:10 [DDI0553 rB.z §E2.1.335 p.2061 lines 26, 40] [§D1.2.221 p.1817].
fn stacked(core: &TestCore<Memories>) -> (u32, u32) {
    let sp = core.state().sp;
    let retpsr = word(core, sp + 0x1C);
    let itstate = (retpsr >> 25 & 3) | (retpsr >> 10 & 0x3F) << 2;
    (word(core, sp + 0x18), itstate)
}

/// The cause the fault status registers of `state` record: the one CFSR bit, or HFSR.DEBUGEVT.
fn cause(state: &Armv8mState) -> Exception {
    if state.hfsr == 1 << 31 {
        return Exception::DebugEvent;
    }
    assert_eq!(state.hfsr, 1 << 30, "an escalation, FORCED");
    let causes = [
        Exception::UndefInstr,
        Exception::NoCp,
        Exception::InvState,
        Exception::Unaligned,
        Exception::InstructionBusError,
        Exception::PreciseBusError,
        Exception::InstructionAccessViolation,
    ];
    let bit = |cause: Exception| {
        let syndrome = cause.syndrome().expect("a fault's syndrome");
        let shift = match syndrome.register {
            sim_arch_armv8m::StatusRegister::Mmfsr => 0,
            sim_arch_armv8m::StatusRegister::Bfsr => 8,
            _ => 16,
        };
        1 << (shift + u32::from(syndrome.bit))
    };
    causes
        .into_iter()
        .find(|&cause| state.cfsr & bit(cause) != 0)
        .expect("a cause recorded")
}

/// The end of a run halted at the breakpoint at `pc`: halting debug is enabled.
const fn halted_at(pc: u32) -> End {
    CoreState::Stopped {
        stop: Stop::Halted,
        pc,
    }
}

/// Runs `core` once, to `deadline`, on a translator of its own.
fn run(core: &mut TestCore<Memories>, deadline: u64) -> End {
    core.run_on(
        &mut Translator::new().expect("the translator builds"),
        deadline,
    )
}

/// Runs one instruction: the deadline one cycle after now.
fn step(core: &mut TestCore<Memories>) -> End {
    let deadline = core.now().get() + 1;
    run(core, deadline)
}

/// The cycles of the core so far.
const fn now(core: &TestCore<Memories>) -> u64 {
    core.now().get()
}

/// The word at `addr`, read on a clone of the chip: the memory as the run left it.
fn word(core: &TestCore<Memories>, addr: u32) -> u32 {
    let mut soc = core.bus().clone();
    Transfers::split(addr, Width::W32)
        .read(&mut |t| soc.read(t, || Instant::from_ps(0)).map(|(v, _)| v))
        .expect("the word at the address reads")
}

fn set_word(core: &mut TestCore<Memories>, addr: u32, value: u32) {
    Transfers::split(addr, Width::W32)
        .write(value, &mut |t, v| {
            core.bus_mut().write(t, v, || Instant::from_ps(0))
        })
        .expect("the word at the address writes");
}

/// The cycles of `class`.
fn cycles(class: CostClass) -> u64 {
    cost(class).get()
}

/// Whether the last instruction raised `exception`: in the state still, or taken; `Exception::None`, that the core
/// neither holds nor took one.
fn raised(core: &TestCore<Memories>, exception: Exception) -> bool {
    let pending = core.state().exception == u32::from(exception);
    match took(core) {
        Some((cause, _)) => cause == exception,
        None => pending,
    }
}

fn state_is(core: &TestCore<Memories>, state: ExecutionState) -> bool {
    core.state().execution_state == u32::from(state)
}

/// The two halfwords of `MRS Rd, <SYSm>` [DDI0553 rB.z §C2.4.125 p.755].
const fn mrs(rd: u16, sysm: u16) -> [u16; 2] {
    [0xF3EF, 0x8000 | rd << 8 | sysm]
}

/// The two halfwords of `MSR <SYSm>, Rn` with mask 0b10 [DDI0553 rB.z §C2.4.126 p.760].
const fn msr(sysm: u16, rn: u16) -> [u16; 2] {
    [0xF380 | rn, 0x8800 | sysm]
}

/// The `SYSm` values of the special registers [DDI0553 rB.z §C2.4.125 p.755-756].
mod sysm {
    pub(crate) const XPSR: u16 = 3;
    pub(crate) const IPSR: u16 = 5;
    pub(crate) const MSP: u16 = 8;
    pub(crate) const PSP: u16 = 9;
    pub(crate) const MSPLIM: u16 = 10;
    pub(crate) const PSPLIM: u16 = 11;
    pub(crate) const PRIMASK: u16 = 16;
    pub(crate) const BASEPRI: u16 = 17;
    pub(crate) const BASEPRI_MAX: u16 = 18;
    pub(crate) const FAULTMASK: u16 = 19;
    pub(crate) const CONTROL: u16 = 20;
}

/// `BKPT #0`: halts the core at its own address; the tests end their code with it.
const BKPT: u16 = 0xBE00;

/// Runs `core` until it halts at a BKPT, one run per deadline of `slices`.
///
/// # Errors
/// Another stop, or the slices end before the BKPT.
fn run_to_halt(
    core: &mut TestCore<Memories>,
    slices: impl IntoIterator<Item = u64>,
) -> Result<(), String> {
    let mut translator = Translator::new().expect("the translator builds");
    for deadline in slices {
        match core.run_on(&mut translator, deadline) {
            CoreState::Stopped {
                stop: Stop::Halted, ..
            } => return Ok(()),
            CoreState::Running => {}
            stop @ CoreState::Stopped { .. } => {
                return Err(format!("{stop:x?} at cycle {}", now(core)));
            }
        }
    }
    Err(format!("not halted by cycle {}", now(core)))
}

/// Runs `core` to its BKPT in one run.
fn halt(core: &mut TestCore<Memories>) {
    run_to_halt(core, [100_000]).expect("the core halts at its BKPT");
}

/// The halfwords of `parts`, then BKPT.
fn program(parts: &[&[u16]]) -> Vec<u16> {
    let mut code = parts.concat();
    code.push(BKPT);
    code
}
