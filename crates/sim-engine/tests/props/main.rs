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
//! point into them or hold random values. The start state also draws Q, GE, the local monitor, the event register,
//! CONTROL, IPSR (Thread and Handler mode), PRIMASK, BASEPRI, and FAULTMASK.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: each raw value is first reduced into its type's range, so its conversion can't fail"
)]

use core::num::NonZeroUsize;

use proptest::prelude::*;
use sim::desc::Isa as _;
use sim::memory::{Access, AccessKind, AddressSpace, AddressSpaceBuilder, Fault, FaultKind, Width};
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
const DSP: [&str; 69] = [
    "SMULBB, SMULBT, SMULTB, SMULTT",
    "SMLABB, SMLABT, SMLATB, SMLATT",
    "UXTAB",
    "UXTAH",
    "SXTAB",
    "SXTAH",
    "SMULWB, SMULWT",
    "SMLAWB, SMLAWT",
    "SMUAD, SMUADX",
    "SMUSD, SMUSDX",
    "SMLAD, SMLADX",
    "SMLSD, SMLSDX",
    "SMMUL, SMMULR",
    "SMMLA, SMMLAR",
    "SMMLS, SMMLSR",
    "SMLALBB, SMLALBT, SMLALTB, SMLALTT",
    "SMLALD, SMLALDX",
    "SMLSLD, SMLSLDX",
    "UMAAL",
    "USAD8",
    "USADA8",
    "SSAT16",
    "USAT16",
    "QADD",
    "QSUB",
    "QDADD",
    "QDSUB",
    "SADD8",
    "SADD16",
    "SSUB8",
    "SSUB16",
    "SASX",
    "SSAX",
    "QADD8",
    "QADD16",
    "QSUB8",
    "QSUB16",
    "QASX",
    "QSAX",
    "SHADD8",
    "SHADD16",
    "SHSUB8",
    "SHSUB16",
    "SHASX",
    "SHSAX",
    "UADD8",
    "UADD16",
    "USUB8",
    "USUB16",
    "UASX",
    "USAX",
    "UQADD8",
    "UQADD16",
    "UQSUB8",
    "UQSUB16",
    "UQASX",
    "UQSAX",
    "UHADD8",
    "UHADD16",
    "UHSUB8",
    "UHSUB16",
    "UHASX",
    "UHSAX",
    "SEL",
    "PKHBT, PKHTB",
    "SXTB16",
    "UXTB16",
    "SXTAB16",
    "UXTAB16",
];

/// Whether `halfwords` are an MSR that writes GE (mask\[0\], hw2 bit 10), which the translator does only with the DSP
/// extension [DDI0553 rB.z §C2.4.126 p.762] and today's interpreter does always: without the extension the generator
/// keeps none, and GE stays 0, so that no MRS reads a GE the two differ in (L18).
fn writes_ge(halfwords: &[u16]) -> bool {
    described(halfwords) == Some("MSR (register)") && halfwords[1] & 1 << 10 != 0
}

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
/// interpreter doesn't; nor does a program hold an MSR that writes GE ([`writes_ge`]).
fn program(forms: &[Form], draws: &[(usize, u32)], dsp: bool) -> Vec<u16> {
    let mut code = Vec::new();
    let mut it_left = 0_u32;
    for &(pick, bits) in draws {
        let form = &forms[pick % forms.len()];
        let w = word(form, bits);
        let hw = halfwords(w, form.wide);
        let keep = agreed(&hw)
            && (dsp || it_left == 0 || !DSP.contains(&form.instruction))
            && (dsp || !writes_ge(&hw));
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
    system: System,
}

/// The start of the state beyond the registers and the flags, as slot words: Q, GE, the local monitor, the event register,
/// CONTROL (nPRIV and SPSEL), IPSR (Thread mode, or Handler mode at a priority of -2, -1, or above), the masks, and
/// the inactive stack pointer.
#[derive(Clone, Copy, Debug)]
struct System {
    q: u32,
    ge: u32,
    exclusive: u32,
    event: u32,
    control: u32,
    ipsr: u32,
    primask: u32,
    basepri: u8,
    faultmask: u32,
}

/// IPSR's starts: Thread mode, NMI (2), `HardFault` (3), `SVCall` (11), and an interrupt (16).
const IPSR: [u32; 6] = [0, 0, 2, 3, 11, 16];

fn system() -> impl Strategy<Value = System> {
    (
        0..2_u32,
        0..16_u32,
        0..2_u32,
        0..2_u32,
        0..4_u32,
        prop::sample::select(&IPSR[..]),
        0..2_u32,
        any::<u8>(),
        0..2_u32,
    )
        .prop_map(
            |(q, ge, exclusive, event, control, ipsr, primask, basepri, faultmask)| System {
                q,
                ge,
                exclusive,
                event,
                control,
                ipsr,
                primask,
                basepri,
                faultmask,
            },
        )
}

fn case() -> impl Strategy<Value = Case> {
    (
        prop::collection::vec((any::<usize>(), any::<u32>()), 1..48),
        prop::collection::vec((any::<u8>(), any::<u32>()), 14),
        any::<[bool; 4]>(),
        1..=48_usize,
        any::<bool>(),
        system(),
    )
        .prop_map(|(draws, registers, flags, cap, dsp, system)| Case {
            code: program(&forms(), &draws, dsp),
            registers,
            flags,
            cap,
            dsp,
            system,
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
    set_system(&mut state, case.system, case.dsp);
    Core {
        isa: isa(),
        state,
        address_space: memory(&case.code),
        budget: CycleBudget::new(CycleAt::ZERO),
    }
}

/// The system registers of `system` in `state`: GE only with the DSP extension (`dsp`), else 0 ([`writes_ge`]);
/// BASEPRI's implemented bits, four; the inactive stack pointer in the RAM's last quarter.
fn set_system(state: &mut CoreState<S>, system: System, dsp: bool) {
    state[S::Q] = system.q;
    state[S::Ge] = if dsp { system.ge } else { 0 };
    state[S::Exclusive] = system.exclusive;
    state[S::Event] = system.event;
    state[S::Control] = system.control;
    state[S::Ipsr] = system.ipsr;
    state[S::Primask] = system.primask;
    state[S::Basepri] = u32::from(system.basepri & 0xF0);
    state[S::Faultmask] = system.faultmask;
    state[S::OtherSp] = RAM + 3 * RAM_SIZE / 4;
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
/// block's start, run to the raise's start, and the translator's without the raise. Where the interpreter faults at
/// an exclusive store on the way, the comparison is [`before_exclusive_store`]'s, from the translator's block start
/// `restart`.
fn before_undescribed(
    block: usize,
    ours: &Core<Armv8m>,
    mut reference: Core<Armv8m>,
    interpreter: &mut Interpreter<Armv8m>,
    restart: (Core<Armv8m>, bool),
) -> Result<(), String> {
    let start = ours.budget.now().get() - EXCEPTION;
    reference.budget.set_deadline(CycleAt::new(start));
    let reference_end = interpreter.run(&mut reference);
    if let Some(at) = excused(&reference, reference_end) {
        return before_exclusive_store(block, restart, &reference, at);
    }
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

/// The exclusive stores, where today's interpreter differs from DDI0553 (L21): it loads from the address before it
/// tests the monitor (lower/mem.rs, `store_exclusive`), so it faults, as a read, at an unmapped address with the
/// monitor open, where `ExclusiveMonitorsPass` accesses nothing and fails the store [DDI0553 rB.z §E2.1.125
/// p.1976], and reads where the store faults as a write. Feature 5 deletes this with the lockstep test.
const EXCLUSIVE_STORES: [&str; 6] = ["STREX", "STREXB", "STREXH", "STLEX", "STLEXB", "STLEXH"];

/// The status register of the exclusive store at `pc` of `core`'s memory, if one is there: Rd is `hw2[11:8]` of
/// STREX [DDI0553 rB.z §C2.4.230 p.924], `hw2[3:0]` of the others [DDI0553 rB.z §C2.4.231 p.926].
fn exclusive_store(core: &Core<Armv8m>, pc: u32) -> Option<S> {
    let halfword = |addr: u32| {
        core.address_space
            .read(addr, Width::W16, sim::memory::Align::Any)
            .ok()
            .and_then(|h| u16::try_from(h).ok())
    };
    let words: Vec<u16> = [halfword(pc), halfword(pc.wrapping_add(2))]
        .into_iter()
        .flatten()
        .collect();
    let name = (words.len() == 2)
        .then(|| described(&words))
        .flatten()
        .filter(|name| EXCLUSIVE_STORES.contains(name))?;
    let d = if name == "STREX" {
        words[1] >> 8 & 0xF
    } else {
        words[1] & 0xF
    };
    // Rd is never 13 or 15, which the decoding rejects: R0 to R12 and LR are the registers in a case's order.
    REGISTERS.get(usize::from(d.min(13))).copied()
}

/// The fault of the interpreter's run that L21 excuses: a read at an exclusive store that isn't UNALIGNED, the load
/// today's interpreter does before the monitor; its pc, the store's status register, and the fault. Any other run
/// is compared as it ends, an unaligned exclusive store's too.
fn excused(reference: &Core<Armv8m>, end: RunEnd) -> Option<(u32, S, Fault)> {
    let RunEnd::Fault { pc, fault } = end else {
        return None;
    };
    let read = fault.access == AccessKind::Read && fault.kind != FaultKind::Unaligned;
    let status = exclusive_store(reference, pc).filter(|_| read)?;
    Some((pc, status, fault))
}

/// Whether the two runs end at the same UNALIGNED fault of an exclusive store, the same pc and address, but for
/// the access: the translator's the store's write, the interpreter's its read before the monitor (L21). The states
/// are compared as for any other end.
fn unaligned_alike(reference: &Core<Armv8m>, ours: RunEnd, theirs: RunEnd) -> bool {
    match (ours, theirs) {
        (RunEnd::Fault { pc, fault: a }, RunEnd::Fault { pc: p, fault: b }) => {
            pc == p
                && a.kind == FaultKind::Unaligned
                && b.kind == FaultKind::Unaligned
                && a.addr == b.addr
                && (a.access, b.access) == (AccessKind::Write, AccessKind::Read)
                && exclusive_store(reference, pc).is_some()
        }
        _ => false,
    }
}

/// Where the interpreter's run ends at a fault L21 excuses (`at`) and the translator's block differs at it, the
/// translator runs from the block's start (`ours`, with its `dsp`) one instruction a block to the interpreter's
/// cycle, which the fault left as before the store, and the states are compared; then its run of the store must be
/// what DDI0553 gives there: a fault at the same pc and address, a write, or no fault and the status 1 (the monitor
/// open, nothing accessed) [DDI0553 rB.z §E2.1.125 p.1976].
fn before_exclusive_store(
    block: usize,
    (mut ours, dsp): (Core<Armv8m>, bool),
    reference: &Core<Armv8m>,
    (pc, status, fault): (u32, S, Fault),
) -> Result<(), String> {
    ours.isa = with_block_cap(isa_with(dsp), NonZeroUsize::MIN);
    ours.budget.set_deadline(reference.budget.now());
    let mut translator = Translator::new().unwrap();
    translator.run(&mut ours);
    if let Some(d) = difference(block, &ours, reference) {
        return Err(d);
    }
    ours.budget
        .set_deadline(CycleAt::new(ours.budget.now().get() + 1));
    let end = translator.run(&mut ours);
    let ok = match end {
        RunEnd::Fault { pc: at, fault: f } => {
            at == pc && f.addr == fault.addr && f.access == AccessKind::Write
        }
        _ => ours.state[status] == 1,
    };
    ok.then_some(()).ok_or_else(|| {
        format!(
            "block {block} at {pc:#x}: the exclusive store ends {end:?} with the status {:#x}, the interpreter's \
             {fault:?}",
            ours.state[status]
        )
    })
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
        let ours_start = ours.clone();
        let end = translator.run(&mut ours);
        let end = resolved(end, &mut ours);
        if end == RunEnd::BudgetSpent && ours.budget.now() < deadline {
            return Err(format!(
                "block {block}: the budget isn't spent at {:?}",
                ours.budget.now()
            ));
        }
        if end == RunEnd::Sync && undescribed(&ours, case.dsp) {
            return before_undescribed(
                block,
                &ours,
                start,
                &mut interpreter,
                (ours_start, case.dsp),
            );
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
        if let Some(at) = excused(&reference, reference_end)
            && (end != reference_end || difference(block, &ours, &reference).is_some())
        {
            return before_exclusive_store(block, (ours_start, case.dsp), &reference, at);
        }
        if end != reference_end && !unaligned_alike(&reference, end, reference_end) {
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

/// The draws of the coverage test per encoding.
const COVERAGE_DRAWS: usize = 4096;

/// Each described instruction has a word the generator keeps: drawn from one of its encodings' patterns (or a less
/// specific one), today's decoder decodes it to the same instruction as the tables, and the descriptions to an
/// instance. So the lockstep and slicing properties can draw every instruction.
#[test]
fn each_described_instruction_has_a_word_the_generator_keeps() {
    let mut kept = std::collections::BTreeSet::new();
    let mut seed = 0x2545_F491_u32;
    for form in &forms() {
        for _ in 0..COVERAGE_DRAWS {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hw = halfwords(word(form, seed), form.wide);
            if agreed(&hw) {
                kept.extend(described(&hw));
            }
        }
    }
    let missing: Vec<&str> = TABLES
        .instructions()
        .iter()
        .map(|entry| entry.name())
        .filter(|name| !kept.contains(name))
        .collect();
    assert_eq!(missing, Vec::<&str>::new());
}
