//! Unit tests of sim-isa-armv8m (specs/architecture/testing.md "Concepts"): one binary, counted for coverage. They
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
        fn field(state: &mut sim_isa_armv8m::Armv8mState) -> &mut u32 {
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
use sim::time::{Clock, CycleAt, Cycles1, Freq, Instant};
use sim::{CycleBudget, RunEnd};
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::__private::with_block_cap;
use sim_isa_armv8m::{
    Armv8m, Armv8mConfig, Armv8mState, CostClass, Exception, ExecutionState, PriorityBits,
};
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
    };
    Cycles1::new(cycles).expect("a nonzero cost")
}

/// The ISA of the U585's M33: 4 priority bits, the UNPREDICTABLE cases resolved as the Cortex-M33 does; translated
/// blocks of one instruction, so that a run stops at every instruction boundary at or after its deadline, and a step
/// is a run to one cycle after now.
fn isa() -> Armv8m {
    let priority_bits = PriorityBits::new(4).expect("4 priority bits are valid");
    let isa = Armv8m::new(
        Armv8mConfig {
            priority_bits,
            dsp: true,
        },
        cost,
    )
    .expect("the test's costs fit a charge")
    .with_unpredictable(m33);
    with_block_cap(isa, NonZeroUsize::MIN).expect("the ISA with blocks of one instruction")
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

/// The test chip with `code` at the flash's start, zero after it.
fn chip(mut code: Vec<u8>) -> Bus<Memories> {
    assert!(
        code.len() <= CODE_SIZE as usize,
        "{} bytes of code",
        code.len()
    );
    code.resize(CODE_SIZE as usize, 0);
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

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// A core in Thread mode, privileged, with MSP selected and EPSR.T 1, the pc at `CODE`, which holds `code`, and the
/// stack pointer at `STACK`; halting debug enabled, so that the BKPT that ends a test halts [DDI0553 rB.z §B13.4.4
/// p.334].
fn core(code: &[u16]) -> Core<Armv8m, Bus<Memories>> {
    let bytes = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    let state = Armv8mState {
        t: 1,
        halting_debug: 1,
        sp: STACK,
        pc: CODE,
        ..Armv8mState::default()
    };
    Core::new(
        isa(),
        state,
        Clock::new(Freq::from_hz(160_000_000).expect("a nonzero frequency"))
            .expect("a clock at 160 MHz"),
        CycleBudget::new(CycleAt::ZERO),
        chip(bytes),
    )
}

/// Runs `core` once, to `deadline`, on a translator of its own.
fn run(core: &mut Core<Armv8m, Bus<Memories>>, deadline: u64) -> RunEnd {
    core.budget.set_deadline(CycleAt::new(deadline));
    Translator::new().expect("the translator builds").run(core)
}

/// Runs one instruction: the deadline one cycle after now.
fn step(core: &mut Core<Armv8m, Bus<Memories>>) -> RunEnd {
    let deadline = core.budget.now().get() + 1;
    run(core, deadline)
}

/// The cycles of the core so far.
fn now(core: &Core<Armv8m, Bus<Memories>>) -> u64 {
    core.budget.now().get()
}

/// The word at `addr`, read on a clone of the chip: the memory as the run left it.
fn word(core: &Core<Armv8m, Bus<Memories>>, addr: u32) -> u32 {
    let mut soc = core.bus().clone();
    Transfers::split(addr, Width::W32)
        .read(&mut |t| soc.read(t, || Instant::from_ps(0)).map(|(v, _)| v))
        .expect("the word at the address reads")
}

fn set_word(core: &mut Core<Armv8m, Bus<Memories>>, addr: u32, value: u32) {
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

/// Whether the last instruction raised `exception`.
fn raised(core: &Core<Armv8m, Bus<Memories>>, exception: Exception) -> bool {
    core.state.exception == u32::from(exception)
}

fn state_is(core: &Core<Armv8m, Bus<Memories>>, state: ExecutionState) -> bool {
    core.state.execution_state == u32::from(state)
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

/// Runs `core` until it ends at a BKPT, one run per deadline of `slices`; a run that ends with a sync is run again
/// to the same deadline.
///
/// # Errors
/// A fault, or the slices end before the BKPT.
fn run_to_halt(
    core: &mut Core<Armv8m, Bus<Memories>>,
    slices: impl IntoIterator<Item = u64>,
) -> Result<(), String> {
    let mut translator = Translator::new().expect("the translator builds");
    for deadline in slices {
        core.budget.set_deadline(CycleAt::new(deadline));
        loop {
            match translator.run(core) {
                RunEnd::Breakpoint { .. } => return Ok(()),
                RunEnd::Sync => {}
                RunEnd::BudgetSpent => break,
                fault @ RunEnd::Fault { .. } => {
                    return Err(format!("{fault:x?} at cycle {}", now(core)));
                }
            }
        }
    }
    Err(format!("not halted by cycle {}", now(core)))
}

/// Runs `core` to its BKPT in one run.
fn halt(core: &mut Core<Armv8m, Bus<Memories>>) {
    run_to_halt(core, [100_000]).expect("the core halts at its BKPT");
}

/// The halfwords of `parts`, then BKPT.
fn program(parts: &[&[u16]]) -> Vec<u16> {
    let mut code = parts.concat();
    code.push(BKPT);
    code
}
