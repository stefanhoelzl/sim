//! Short programs of the instructions the benchmarks need, run on the translator
//! (specs/planned/handler-tier/benchmark-instructions.md, "Tests that decide done"): the shifter, the flag-clobbering
//! scope, the divide guards, the DSP option, the byte and halfword fast paths at the edges of the regions, LDRD and
//! STRD faulting on their second word, TBB and TBH, and the new UNPREDICTABLE cases. Every expected value is worked
//! out by hand from the DDI0553 rB.z pseudocode of the instruction, cited at its test, and the test's cost of each
//! class; the encodings were checked with the pinned `arm-none-eabi-as` (`./x env`).

mod cases;
mod dsp;
mod exclusive;
mod memory;
mod operations;
mod rest;
mod shifts;
mod system;

use sim::memory::{Access, AddressSpace, AddressSpaceBuilder};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CoreState, CycleBudget, Executor, RunEnd};
use sim_engine::Translator;

use crate::{Armv8m, Armv8mConfig, Armv8mSlot as S, CostClass, PriorityBits, Resolutions};

/// The read-only region of the code, 4 KiB.
const CODE: u32 = 0x0800_0000;
const CODE_SIZE: u32 = 0x1000;
/// The read-write region, 4 KiB.
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1000;

/// `B .` (T2, §C2.4.19 p.565): where a program ends; a run to cycle 1 stops at it after the first block.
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
    Cycles1::new(cycles).unwrap()
}

/// The ISA with the test's costs, the DSP extension present if `dsp`, the UNPREDICTABLE cases resolved by
/// `resolutions`.
fn isa_with(dsp: bool, resolutions: Resolutions) -> Armv8m {
    let priority_bits = PriorityBits::Four;
    Armv8m::new(Armv8mConfig { priority_bits, dsp }, cost)
        .unwrap()
        .with_unpredictable(resolutions)
}

/// The code region with `code` at its start, the flash's last bytes 0xF1 to 0xFF; the RAM with each byte its offset's
/// low byte plus 0x80, wrapping.
fn memory(code: &[u16]) -> AddressSpace {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    for (i, byte) in (0xF1..=0xFF_u8).enumerate() {
        bytes[CODE_SIZE as usize - 15 + i] = byte;
    }
    let ram = (0..RAM_SIZE)
        .map(|i| i.to_le_bytes()[0].wrapping_add(0x80))
        .collect();
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, ram))
        .unwrap();
    builder.build()
}

/// A core at the start of `code`, in Thumb state, the stack in the middle of the RAM, the registers `regs` set; the
/// DSP extension present, every UNPREDICTABLE case UNDEFINSTR after its condition test.
fn core(code: &[u16], regs: &[(S, u32)]) -> Core<Armv8m> {
    let mut state = CoreState::new();
    state[S::T] = 1;
    state[S::Sp] = RAM + RAM_SIZE / 2;
    for &(slot, value) in regs {
        state[slot] = value;
    }
    state.set_pc(CODE);
    Core {
        isa: isa_with(true, crate::unpredictable::undefined),
        state,
        address_space: memory(code),
        budget: CycleBudget::new(CycleAt::ZERO),
    }
}

/// Runs `core` on a new translator until the cycle `deadline`.
fn run(core: &mut Core<Armv8m>, deadline: u64) -> RunEnd {
    core.budget.set_deadline(CycleAt::new(deadline));
    Translator::new().unwrap().run(core)
}

/// Runs the first block of `core`, which a program ends with `B .`: the run stops at its first boundary.
fn first_block(core: &mut Core<Armv8m>) -> RunEnd {
    run(core, 1)
}

/// The flags N, Z, C, V of the state, each 0 or 1.
fn flags(state: &CoreState<S>) -> [u32; 4] {
    [S::N, S::Z, S::C, S::V].map(|f| state[f])
}

/// The flags N, Z, C, V as the slots to set.
fn with_flags([n, z, c, v]: [u32; 4]) -> [(S, u32); 4] {
    [(S::N, n), (S::Z, z), (S::C, c), (S::V, v)]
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

/// Each instruction of the scope is described, and nothing else beside the sixteen: the effects test and the L1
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

/// The L1 runner's names of the instructions without L1 vectors, as today's decoder decodes them: NOP T1 and T2
/// [DDI0553 rB.z §C2.4.130 p.770], the other hints by their own names (YIELD T1 and T2 [DDI0553 rB.z §C2.4.493
/// p.1440]), UDF T1 and T2 [DDI0553 rB.z §C2.4.259 p.971], and BKPT [DDI0553 rB.z §C2.4.25 p.579]; the others' by
/// the instruction (`ADDS r0, r0, r0`).
#[test]
fn todays_decoder_names_the_instructions_without_vectors() {
    for (hw1, hw2, name) in [
        (0xBF00, None, Some("NOP")),
        (0xBF10, None, Some("YIELD")),
        (0xF3AF, Some(0x8000), Some("NOP")),
        (0xF3AF, Some(0x8001), Some("YIELD")),
        (0xDE00, None, Some("UDF")),
        (0xF7F0, Some(0xA000), Some("UDF")),
        (0xBE00, None, Some("BKPT")),
        (0x1800, None, Some("ADD (register)")),
    ] {
        let got = crate::described_by_todays_decoder(hw1, hw2);
        assert_eq!(got, name, "{hw1:04x} {hw2:04x?}");
    }
}
