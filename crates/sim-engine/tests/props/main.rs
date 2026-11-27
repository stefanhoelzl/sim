//! Property tests of the translator (specs/architecture/testing.md "Concepts"): one binary, built only in the props
//! profile and not counted for coverage. Random programs of the described instructions:
//! - lockstep: each block on the translator, the same instructions on today's interpreter, the state, the memory,
//!   and the cycles compared after each block;
//! - slicing: the programs split at random deadlines, the final state equal to one run.
//!
//! The generator draws instruction words from the encodings' patterns, so every encoding's fields take random
//! values; it keeps the words that today's decoder decodes to the same described instruction (the L1 runner's
//! choice). Its IT blocks hold any of them, those UNPREDICTABLE there too: the translator runs with the Cortex-M33's
//! resolutions, which today's decoder shares. Where the translator raises UNDEFINSTR at an undescribed halfword (a
//! branch's target), or at a DSP instruction without the extension (a case's `dsp` false), which the interpreter
//! runs, the states before the raise are compared. A BKPT's `RunEnd::Breakpoint` is resolved as the core model
//! resolves it, `DebugEvent` without halting debug, which is what today's lowering writes. The memory has a
//! read-only code region, the RAM, a small region the fast paths don't cover, and unmapped addresses; the registers
//! point into them or hold random values.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: each raw value is first reduced into its type's range, so its conversion can't fail"
)]

use core::num::NonZeroUsize;

use proptest::prelude::*;
use sim::desc::Isa as _;
use sim::memory::{Access, AddressSpace, AddressSpaceBuilder, Width};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CoreState, CycleBudget, Executor, RunEnd};
use sim_engine::Translator;
use sim_engine_interpreter::Interpreter;
use sim_isa_armv8m::__private::with_block_cap;
use sim_isa_armv8m::descriptions::TABLES;
use sim_isa_armv8m::{
    Armv8m, Armv8mConfig, Armv8mSlot as S, CostClass, Exception, PriorityBits,
    described_by_todays_decoder,
};
use sim_model_cortex_m::unpredictable::m33;

const CODE: u32 = 0x0800_0000;
const CODE_SIZE: u32 = 0x1000;
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1000;
/// A read-write region beside the RAM: its accesses take the slow path.
const EXTRA: u32 = 0x3000_0000;
const EXTRA_SIZE: u32 = 0x100;
/// The most blocks a lockstep run compares.
const BLOCKS: usize = 300;
/// The deadline of a slicing run.
const DEADLINE: u64 = 4000;
/// `MOV r0, r0` (T1, §C2.4.120): the filler where a drawn word isn't kept.
const FILLER: u16 = 0x4600;

/// The cycles of the class `Exception`, which a raise charges.
const EXCEPTION: u64 = 40;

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
        CostClass::Exception => EXCEPTION,
        CostClass::Refill => 100,
        _ => 50,
    };
    Cycles1::new(cycles).unwrap()
}

/// The ISA with the test's costs, the UNPREDICTABLE cases resolved as the Cortex-M33 does.
fn isa() -> Armv8m {
    isa_with(true)
}

/// The ISA of [`isa`], the DSP extension present if `dsp`: today's interpreter runs it whatever the option says.
fn isa_with(dsp: bool) -> Armv8m {
    let priority_bits = PriorityBits::Four;
    Armv8m::new(Armv8mConfig { priority_bits, dsp }, cost)
        .unwrap()
        .with_unpredictable(m33)
}

/// The DSP instructions the translator describes, which raise UNDEFINSTR without the extension.
const DSP: [&str; 6] = [
    "SMULBB, SMULBT, SMULTB, SMULTT",
    "SMLABB, SMLABT, SMLATB, SMLATT",
    "UXTAB",
    "UXTAH",
    "SXTAB",
    "SXTAH",
];

/// An encoding of the tables: its instruction's name, its name, its pattern's mask, value, and width.
#[derive(Clone, Copy, Debug)]
struct Form {
    instruction: &'static str,
    encoding: &'static str,
    mask: u32,
    value: u32,
    wide: bool,
}

/// Every encoding of the described instructions.
fn forms() -> Vec<Form> {
    TABLES
        .instructions()
        .iter()
        .flat_map(|entry| {
            entry.encodings().iter().map(|e| Form {
                instruction: entry.name(),
                encoding: e.name(),
                mask: e.pattern().mask(),
                value: e.pattern().value(),
                wide: e.pattern().bits() == 32,
            })
        })
        .collect()
}

/// The halfwords of a word of `form`, the first at the lower address.
fn halfwords(word: u32, wide: bool) -> Vec<u16> {
    let [b3, b2, b1, b0] = word.to_be_bytes();
    if wide {
        vec![u16::from_be_bytes([b3, b2]), u16::from_be_bytes([b1, b0])]
    } else {
        vec![u16::from_be_bytes([b1, b0])]
    }
}

/// The name the tables decode `halfwords` to, if they decode it.
fn described(halfwords: &[u16]) -> Option<&'static str> {
    let hw1 = halfwords[0];
    let found = match Armv8m::length(hw1) {
        Width::W16 => TABLES.lookup16(hw1),
        _ => TABLES.lookup32(hw1, *halfwords.get(1)?),
    };
    found.map(|(entry, _)| entry.name())
}

/// Whether today's decoder decodes `halfwords` to the instruction the tables decode them to, and the descriptions to
/// an instance: an UNDEFINED or UNPREDICTABLE encoding is one where today's decoder may choose otherwise.
fn agreed(halfwords: &[u16]) -> bool {
    let today = described_by_todays_decoder(halfwords[0], halfwords.get(1).copied());
    let decodes = match (Armv8m::length(halfwords[0]), halfwords.get(1)) {
        (Width::W16, _) => TABLES.decode16(halfwords[0]).is_ok(),
        (_, Some(&hw2)) => TABLES.decode32(halfwords[0], hw2).is_ok(),
        (_, None) => false,
    };
    decodes && today.is_some() && today == described(halfwords)
}

/// The word of `form` with the random bits `bits`; BXNS, UNDEFINED without the Security Extension (§C2.4.29),
/// which today's decoder runs as BX, made BX.
fn word(form: &Form, bits: u32) -> u32 {
    let word = bits & !form.mask | form.value;
    let word = if form.wide { word } else { word & 0xFFFF };
    match (form.instruction, form.encoding) {
        ("BX, BXNS", _) => word & !0b100,
        _ => word,
    }
}

/// The program of the raw draws: each an encoding and its bits; an IT block's instructions follow its IT, any
/// instruction among them, those UNPREDICTABLE there too, which the Cortex-M33's resolutions and today's decoder
/// treat alike. Without the DSP extension (`dsp` false) an IT block holds no DSP instruction: whose condition fails,
/// the translator takes the exception's cycles for it (benchmark-instructions.md, "The block code"), which the
/// interpreter doesn't.
fn program(forms: &[Form], draws: &[(usize, u32)], dsp: bool) -> Vec<u16> {
    let mut code = Vec::new();
    let mut it_left = 0_u32;
    for &(pick, bits) in draws {
        let form = &forms[pick % forms.len()];
        let w = word(form, bits);
        let hw = halfwords(w, form.wide);
        let keep = agreed(&hw) && (dsp || it_left == 0 || !DSP.contains(&form.instruction));
        let hw = if keep { hw } else { vec![FILLER] };
        it_left = it_left.saturating_sub(1);
        // The word decodes as the drawn form's instruction or as a more specific one (IT of mask 0 is NOP).
        if keep && described(&hw) == Some("IT") {
            it_left = 4 - (w & 0xF).trailing_zeros();
        }
        code.extend(hw);
    }
    code.extend(std::iter::repeat_n(FILLER, it_left as usize));
    code
}

/// A register's start: in the RAM, in the extra region, small, or any value.
fn register(selector: u8, value: u32) -> u32 {
    match selector % 4 {
        0 => RAM + ((value % RAM_SIZE) & !3),
        1 => EXTRA + ((value % EXTRA_SIZE) & !3),
        2 => value % 256,
        _ => value,
    }
}

/// The memory: the code, the RAM and the extra region with a pattern of words.
fn memory(code: &[u16]) -> AddressSpace {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    let pattern = |base: u32, size: u32| -> Vec<u8> {
        (0..size / 4)
            .flat_map(|i| (base + 4 * i).wrapping_mul(0x9E37_79B9).to_le_bytes())
            .collect()
    };
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, pattern(RAM, RAM_SIZE)))
        .and_then(|b| b.region(EXTRA, Access::ReadWrite, pattern(EXTRA, EXTRA_SIZE)))
        .unwrap();
    builder.build()
}

/// A random program with its start state and the translator's block cap.
#[derive(Clone, Debug)]
struct Case {
    code: Vec<u16>,
    registers: Vec<(u8, u32)>,
    flags: [bool; 4],
    cap: usize,
    dsp: bool,
}

fn case() -> impl Strategy<Value = Case> {
    (
        prop::collection::vec((any::<usize>(), any::<u32>()), 1..48),
        prop::collection::vec((any::<u8>(), any::<u32>()), 14),
        any::<[bool; 4]>(),
        1..=48_usize,
        any::<bool>(),
    )
        .prop_map(|(draws, registers, flags, cap, dsp)| Case {
            code: program(&forms(), &draws, dsp),
            registers,
            flags,
            cap,
            dsp,
        })
}

/// The general registers other than SP, in the order of a case's registers.
const REGISTERS: [S; 14] = [
    S::R0,
    S::R1,
    S::R2,
    S::R3,
    S::R4,
    S::R5,
    S::R6,
    S::R7,
    S::R8,
    S::R9,
    S::R10,
    S::R11,
    S::R12,
    S::Lr,
];

/// The core of `case` at its code's start, in Thumb state, the SP in the middle of the RAM.
fn core(case: &Case) -> Core<Armv8m> {
    let mut state = CoreState::new();
    for (slot, &(selector, value)) in REGISTERS.iter().zip(&case.registers) {
        state[*slot] = register(selector, value);
    }
    state[S::Sp] = RAM + RAM_SIZE / 2;
    for (slot, &flag) in [S::N, S::Z, S::C, S::V].iter().zip(&case.flags) {
        state[*slot] = u32::from(flag);
    }
    state[S::T] = 1;
    state.set_pc(CODE);
    Core {
        isa: isa(),
        state,
        address_space: memory(&case.code),
        budget: CycleBudget::new(CycleAt::ZERO),
    }
}

/// The first difference between the translator's core and the interpreter's after block `block`.
fn difference(block: usize, ours: &Core<Armv8m>, reference: &Core<Armv8m>) -> Option<String> {
    let (a, b) = (&ours.state, &reference.state);
    if a.pc() != b.pc() {
        return Some(format!(
            "block {block}: pc {:#x}, the interpreter's {:#x}",
            a.pc(),
            b.pc()
        ));
    }
    if let Some(i) = (0..a.words().len()).find(|&i| a.words()[i] != b.words()[i]) {
        return Some(format!(
            "block {block} at {:#x}: word {i} {:#x}, the interpreter's {:#x}",
            a.pc(),
            a.words()[i],
            b.words()[i]
        ));
    }
    if ours.budget.now() != reference.budget.now() {
        return Some(format!(
            "block {block} at {:#x}: cycle {:?}, the interpreter's {:?}",
            a.pc(),
            ours.budget.now(),
            reference.budget.now()
        ));
    }
    (ours.address_space != reference.address_space)
        .then(|| format!("block {block} at {:#x}: the memory differs", a.pc()))
}

/// Whether the translator raised UNDEFINSTR at an instruction no description describes, which today's interpreter
/// runs: a branch can land on any halfword, the second of a 32-bit instruction too. Without the DSP extension (`dsp`
/// false), a DSP instruction is one too.
fn undescribed(ours: &Core<Armv8m>, dsp: bool) -> bool {
    let pc = ours.state.pc();
    let halfword = |addr: u32| {
        ours.address_space
            .read(addr, Width::W16, sim::memory::Align::Any)
            .ok()
            .and_then(|h| u16::try_from(h).ok())
    };
    let words: Vec<u16> = [halfword(pc), halfword(pc.wrapping_add(2))]
        .into_iter()
        .flatten()
        .collect();
    ours.state[S::Exception] == u32::from(Exception::UndefInstr)
        && !words.is_empty()
        && (!agreed(&words) || (!dsp && described(&words).is_some_and(|name| DSP.contains(&name))))
}

/// The end of a run that ended at a BKPT at the pc as the core model resolves it, and today's lowering does: without
/// halting debug, `DebugEvent` at the BKPT; any other end as it is.
fn resolved(end: RunEnd, ours: &mut Core<Armv8m>) -> RunEnd {
    match end {
        RunEnd::Breakpoint { pc } if pc == ours.state.pc() => {
            ours.state[S::Exception] = u32::from(Exception::DebugEvent);
            RunEnd::Sync
        }
        end => end,
    }
}

/// After the translator raised UNDEFINSTR at an undescribed instruction in block `block`, which today's interpreter
/// runs, the comparison ends with the states before the raise: the interpreter's from `reference`, the core at the
/// block's start, run to the raise's start, and the translator's without the raise.
fn before_undescribed(
    block: usize,
    ours: &Core<Armv8m>,
    mut reference: Core<Armv8m>,
    interpreter: &mut Interpreter<Armv8m>,
) -> Result<(), String> {
    let start = ours.budget.now().get() - EXCEPTION;
    reference.budget.set_deadline(CycleAt::new(start));
    interpreter.run(&mut reference);
    if reference.budget.now() != CycleAt::new(start) {
        return Err(format!(
            "block {block}: the raise at {:#x} starts at cycle {start}, the interpreter's boundary {:?}",
            ours.state.pc(),
            reference.budget.now()
        ));
    }
    let mut raised = ours.clone();
    raised.state[S::Exception] = u32::from(Exception::None);
    raised.budget = reference.budget;
    difference(block, &raised, &reference).map_or(Ok(()), Err)
}

/// Runs `case` block by block on the translator and the same instructions on the interpreter; the first difference.
fn lockstep(case: &Case) -> Result<(), String> {
    let mut ours = core(case);
    ours.isa = with_block_cap(isa_with(case.dsp), NonZeroUsize::new(case.cap).unwrap());
    let mut reference = core(case);
    let mut translator = Translator::new().unwrap();
    let mut interpreter = Interpreter::new();
    for block in 0..BLOCKS {
        let deadline = CycleAt::new(ours.budget.now().get() + 1);
        ours.budget.set_deadline(deadline);
        let start = reference.clone();
        let end = translator.run(&mut ours);
        let end = resolved(end, &mut ours);
        if end == RunEnd::BudgetSpent && ours.budget.now() < deadline {
            return Err(format!(
                "block {block}: the budget isn't spent at {:?}",
                ours.budget.now()
            ));
        }
        if end == RunEnd::Sync && undescribed(&ours, case.dsp) {
            return before_undescribed(block, &ours, start, &mut interpreter);
        }
        reference.budget.set_deadline(ours.budget.now());
        let mut reference_end = interpreter.run(&mut reference);
        if matches!(end, RunEnd::Fault { .. }) && reference_end == RunEnd::BudgetSpent {
            // The fault charged nothing: the interpreter runs the faulting instruction.
            reference
                .budget
                .set_deadline(CycleAt::new(reference.budget.now().get() + 1));
            reference_end = interpreter.run(&mut reference);
        }
        if end != reference_end {
            return Err(format!(
                "block {block} at {:#x}: {end:?}, the interpreter's {reference_end:?}",
                ours.state.pc()
            ));
        }
        if let Some(d) = difference(block, &ours, &reference) {
            return Err(d);
        }
        if end != RunEnd::BudgetSpent || ours.state[S::Exception] != u32::from(Exception::None) {
            return Ok(());
        }
    }
    Ok(())
}

/// Runs `core` on a fresh translator to each deadline in turn, until one run ends otherwise than by the budget; a
/// run that ends by the budget ends at or after its deadline.
fn sliced(mut core: Core<Armv8m>, deadlines: &[u64]) -> Result<(Core<Armv8m>, RunEnd), String> {
    let mut translator = Translator::new().unwrap();
    let mut end = RunEnd::BudgetSpent;
    for &deadline in deadlines {
        core.budget.set_deadline(CycleAt::new(deadline));
        end = translator.run(&mut core);
        if end != RunEnd::BudgetSpent {
            break;
        }
        if core.budget.now() < CycleAt::new(deadline) {
            return Err(format!("the budget isn't spent at {:?}", core.budget.now()));
        }
    }
    Ok((core, end))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn each_block_matches_todays_interpreter(case in case()) {
        lockstep(&case).map_err(TestCaseError::fail)?;
    }

    #[test]
    fn a_run_split_at_random_deadlines_ends_as_one_run(
        case in case(),
        cuts in prop::collection::vec(1..DEADLINE, 0..16),
    ) {
        let mut ours = core(&case);
        ours.isa = with_block_cap(isa_with(case.dsp), NonZeroUsize::new(case.cap).unwrap());
        let (one, one_end) = sliced(ours.clone(), &[DEADLINE]).map_err(TestCaseError::fail)?;
        let mut deadlines = cuts;
        deadlines.sort_unstable();
        deadlines.push(DEADLINE);
        let (split, split_end) = sliced(ours, &deadlines).map_err(TestCaseError::fail)?;
        prop_assert_eq!(split_end, one_end);
        prop_assert_eq!(difference(0, &split, &one), None);
    }
}
