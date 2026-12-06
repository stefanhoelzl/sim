//! Short programs of the instructions the benchmarks need, run on the translator
//! (specs/planned/handler-tier/benchmark-instructions.md, "Tests that decide done"): the shifter, the flag-clobbering
//! scope, the divide guards, the DSP option, the byte and halfword fast paths at the edges of the regions, LDRD and
//! STRD faulting on their second word, TBB and TBH, and the new UNPREDICTABLE cases. Every expected value is worked
//! out by hand from the DDI0553 rB.z pseudocode of the instruction, cited at its test, and the test's cost of each
//! class; the encodings were checked with the pinned `arm-none-eabi-as` (`./x env`).

/// The [`Field`] of the state's field `$field`, as `access!(r[0])` or `access!(sp)`.
macro_rules! access {
    ($($field:tt)+) => {{
        fn field(state: &mut $crate::Armv8mState) -> &mut u32 {
            &mut state.$($field)+
        }
        field as $crate::translate::runs::Field
    }};
}

mod cases;
mod dsp;
mod exclusive;
mod memory;
mod native;
mod operations;
mod rest;
mod shifts;
mod system;

use sim::Fault;
use sim::Transfers;
use sim::memory::{Bus, Chip, Width};
use sim::time::{Clock, CycleAt, Cycles1, Freq, Instant};
use sim::{CycleBudget, RunEnd, Translate as _};
use sim_engine::Core;
use sim_engine::Translator;

use super::tests::{Memories, Recorder};
use crate::{Armv8m, Armv8mConfig, Armv8mState, CostClass, PriorityBits, Resolutions};

/// A field of the state, by its accessor.
type Field = fn(&mut Armv8mState) -> &mut u32;

/// The read-only region of the code, 4 KiB.
const CODE: u32 = 0x0800_0000;
const CODE_SIZE: u32 = 0x1000;
/// The read-write region, 4 KiB.
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1000;

/// `B .` (T2, §C2.4.19 p.565): where a program ends.
const B_SELF: u16 = 0xE7FE;

/// The cycles of each class: a different number each, so that a sum tells which classes it holds.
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
        CostClass::Branch => 20,
        CostClass::TableBranch => 21,
        CostClass::It => 30,
        CostClass::Hint => 31,
        CostClass::Exception => 40,
        CostClass::Refill => 100,
        _ => 50,
    };
    Cycles1::new(cycles).expect("a nonzero cost")
}

/// The ISA with the test's costs, the DSP extension present if `dsp`, the UNPREDICTABLE cases resolved by
/// `resolutions`.
fn isa_with(dsp: bool, resolutions: Resolutions) -> Armv8m {
    let priority_bits = PriorityBits::Four;
    Armv8m::new(Armv8mConfig { priority_bits, dsp }, cost)
        .expect("the test's costs fit a charge")
        .with_unpredictable(resolutions)
}

/// The code region with `code` at its start, the flash's last bytes 0xF1 to 0xFF; the RAM with each byte its offset's
/// low byte plus 0x80, wrapping.
fn memory(code: &[u16]) -> Bus<Memories> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    for (i, byte) in (0xF1..=0xFF_u8).enumerate() {
        bytes[CODE_SIZE as usize - 15 + i] = byte;
    }
    let ram = (0..RAM_SIZE)
        .map(|i| i.to_le_bytes()[0].wrapping_add(0x80))
        .collect();
    super::tests::chip(bytes, ram)
}

/// The little-endian word of `width` at `addr` of `soc`, read on a clone: the test's memory as the run left it.
fn read<C: Chip>(soc: &Bus<C>, addr: u32, width: Width) -> Result<u32, Fault> {
    let mut soc = soc.clone();
    Transfers::split(addr, width).read(&mut |t| soc.read(t, || Instant::from_ps(0)).map(|(v, _)| v))
}

/// A core at the start of `code` on the test chip ([`memory`]), as [`core_on`] makes it.
fn core(code: &[u16], regs: &[(Field, u32)]) -> Core<Armv8m, Bus<Memories>> {
    core_on(memory(code), regs)
}

/// A core on `bus` at the flash's start, in Thumb state, the stack in the middle of the RAM, the registers `regs` set;
/// the DSP extension present, every UNPREDICTABLE case UNDEFINSTR after its condition test.
fn core_on<C: Chip>(bus: Bus<C>, regs: &[(Field, u32)]) -> Core<Armv8m, Bus<C>> {
    let mut state = Armv8mState {
        t: 1,
        sp: RAM + RAM_SIZE / 2,
        ..Armv8mState::default()
    };
    for &(field, value) in regs {
        *field(&mut state) = value;
    }
    state.pc = CODE;
    Core::new(
        isa_with(true, crate::unpredictable::undefined),
        state,
        Clock::new(Freq::from_hz(160_000_000).expect("a nonzero frequency"))
            .expect("a clock at 160 MHz"),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    )
}

/// Runs `core` on a new translator until the cycle `deadline`.
fn run<C: Chip>(core: &mut Core<Armv8m, Bus<C>>, deadline: u64) -> RunEnd {
    core.budget.set_deadline(CycleAt::new(deadline));
    Translator::new().expect("the translator builds").run(core)
}

/// Runs the first block of `core`, which a program ends with `B .`, to its end: the deadline falls in its last
/// instruction, a cycle after the cycles of those before it.
fn first_block<C: Chip>(core: &mut Core<Armv8m, Bus<C>>) -> RunEnd {
    let mut items = super::Items::new();
    let key = core.isa.key(&core.state);
    core.isa
        .form(&mut Recorder::new(core.bus()), key, &mut items)
        .expect("the first block forms");
    let last = items.len() - 1;
    let before: u64 = items[..last].iter().map(|i| u64::from(i.cost)).sum();
    run(core, before + 1)
}

/// The flags N, Z, C, V of the state, each 0 or 1.
const fn flags(state: &Armv8mState) -> [u32; 4] {
    [state.n, state.z, state.c, state.v]
}

/// The flags N, Z, C, V as the fields to set.
fn with_flags([n, z, c, v]: [u32; 4]) -> [(Field, u32); 4] {
    [
        (access!(n), n),
        (access!(z), z),
        (access!(c), c),
        (access!(v), v),
    ]
}

/// The instructions of the benchmarks' `.text` sections (benchmark-instructions.md, "Scope") beside feature 1's
/// sixteen, by their DDI0553 rB.z section titles. ASR, LSL, LSR, ROR, and RRX are aliases of MOV (register) and of
/// MOV, MOVS (register-shifted register); ADDW and SUBW are encodings of ADD and SUB (immediate), MOVW one of MOV
/// (immediate); POP and PUSH are aliases of LDM, LDR, STMDB, and STR.
const SCOPE: [&str; 89] = [
    "ADC (immediate)",
    "ADC (register)",
    "ADD (SP plus register)",
    "ADR",
    "AND (immediate)",
    "AND (register)",
    "BFC",
    "BFI",
    "BIC (immediate)",
    "BIC (register)",
    "BKPT",
    "BLX, BLXNS",
    "CBNZ, CBZ",
    "CLZ",
    "CMN (register)",
    "CMP (register)",
    "EOR (immediate)",
    "EOR (register)",
    "LDMDB, LDMEA",
    "LDR (literal)",
    "LDR (register)",
    "LDRB (immediate)",
    "LDRB (literal)",
    "LDRB (register)",
    "LDRD (immediate)",
    "LDRD (literal)",
    "LDRH (immediate)",
    "LDRH (literal)",
    "LDRH (register)",
    "LDRSB (immediate)",
    "LDRSB (literal)",
    "LDRSB (register)",
    "LDRSH (immediate)",
    "LDRSH (literal)",
    "LDRSH (register)",
    "MLA",
    "MLS",
    "MOV, MOVS (register-shifted register)",
    "MOVT",
    "MVN (immediate)",
    "MVN (register)",
    "NOP",
    "ORN (immediate)",
    "ORN (register)",
    "ORR (immediate)",
    "ORR (register)",
    "RBIT",
    "REV",
    "REV16",
    "REVSH",
    "RSB (immediate)",
    "RSB (register)",
    "SBC (immediate)",
    "SBC (register)",
    "SBFX",
    "SDIV",
    "SMLABB, SMLABT, SMLATB, SMLATT",
    "SMLAL",
    "SMULBB, SMULBT, SMULTB, SMULTT",
    "SMULL",
    "STM, STMIA, STMEA",
    "STR (register)",
    "STRB (immediate)",
    "STRB (register)",
    "STRD (immediate)",
    "STRH (immediate)",
    "STRH (register)",
    "SUB (SP minus immediate)",
    "SUB (SP minus register)",
    "SUB (immediate)",
    "SUB (register)",
    "SXTAB",
    "SXTAH",
    "SXTB",
    "SXTH",
    "TBB, TBH",
    "TEQ (immediate)",
    "TEQ (register)",
    "TST (immediate)",
    "TST (register)",
    "UBFX",
    "UDF",
    "UDIV",
    "UMLAL",
    "UMULL",
    "UXTAB",
    "UXTAH",
    "UXTB",
    "UXTH",
];

/// Each instruction of the scope is described, and nothing else beside the sixteen: the effects test and the ISA
/// vectors check their encodings.
#[test]
fn every_instruction_the_benchmarks_need_is_described() {
    let described: Vec<&str> = crate::descriptions::TABLES
        .instructions()
        .iter()
        .map(|entry| entry.name())
        .collect();
    let missing: Vec<&str> = SCOPE
        .into_iter()
        .filter(|name| !described.contains(name))
        .collect();
    assert_eq!(missing, Vec::<&str>::new());
    let rest = rest::CLASS_A.len() + rest::CLASS_B.len() + rest::CLASS_C.len();
    assert_eq!(described.len(), SCOPE.len() + 16 + rest);
}
