//! The L1 vector runner (specs/architecture/testing.md "L1, instructions"): every stored vector of
//! `tests/vectors/thumb/` (format: tests/vectors/README.md) runs one instruction and gives its stored outcome. One test
//! per file on today's interpreter; the files this feature doesn't run are listed with their reasons, and a test
//! checks that every file of the directory is run or skipped. The runner has an executor seam: the descriptions run
//! the vectors of their instructions, chosen by today's decoder, on the reference evaluator of the description IR.
//! Unit tests, counted for coverage.
//!
//! The memory is the oracles' (legacy/crates/sim-harness/src/l1/oracle.rs:6-31): RAM `0x1000_0000..0x1040_0000`, all
//! zero but the vector's blocks, read-write except the code window `0x1010_0000 + 128K`, read-only, since code runs
//! only from read-only regions. The fixed context: Thread mode, privileged, MSP selected, CONTROL 0. The oracles run
//! in Secure state; with no Security Extension the PE is Non-secure, which no integer vector can tell apart (the
//! `mrs_msr` vectors read only the xPSR views).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a vector file that fails to read or parse fails its test"
)]

use core::num::NonZeroUsize;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use serde::Deserialize;
use sim::conformance::{Stop, evaluate};
use sim::desc::{CoreState as _, Isa as _, Reg, Slot, Word};
use sim::memory::{Access, AddressSpace, AddressSpaceBuilder, Align, FaultKind, Width};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CoreState, CycleBudget, Executor, RunEnd};
use sim_engine::Translator;
use sim_engine_interpreter::Interpreter;
use sim_isa_armv8m::descriptions::{Armv8mState, TABLES};
use sim_isa_armv8m::{
    Armv8m, Armv8mConfig, Armv8mSlot as S, Exception, PriorityBits, described_by_todays_decoder,
};

const RAM: u32 = 0x1000_0000;
const RAM_END: u32 = 0x1040_0000;
const CODE: u32 = 0x1010_0000;
const CODE_END: u32 = CODE + 0x2_0000;

/// The files of `tests/vectors/thumb/` this feature doesn't run, with the reason.
const SKIPPED: [(&str, &str); 14] = [
    ("fp_arith.json", FPU),
    ("fp_cmp.json", FPU),
    ("fp_context.json", FPU),
    ("fp_cvt.json", FPU),
    ("fp_cvt_dir.json", FPU),
    ("fp_cvt_fixed.json", FPU),
    ("fp_cvt_half.json", FPU),
    ("fp_ldst.json", FPU),
    ("fp_mac.json", FPU),
    ("fp_move.json", FPU),
    ("fp_rint.json", FPU),
    ("fp_sqrt.json", FPU),
    ("fp_v8.json", FPU),
    (
        "stkof.json",
        "the stack limits are stored, not checked: the check raises an exception, which waits for the exception model",
    ),
];
const FPU: &str = "the FPU comes with its own feature; without it, these instructions raise NOCP";

/// The files this feature runs: every integer file, and the NOCP vectors of an FPU-less core.
const RUN: [&str; 29] = [
    "bitfield.json",
    "branch.json",
    "divide.json",
    "dp_16.json",
    "dp_imm.json",
    "dp_plain_imm.json",
    "dp_shifted_reg-seed2.json",
    "dp_shifted_reg.json",
    "dsp_multiply.json",
    "exceptions.json",
    "extend.json",
    "fp_nocp.json",
    "fp_nocp2.json",
    "it.json",
    "ldst_dual.json",
    "ldst_exclusive-seed2.json",
    "ldst_exclusive.json",
    "ldst_imm.json",
    "ldst_lit.json",
    "ldst_multiple.json",
    "ldst_reg.json",
    "ldst_unpriv.json",
    "misc_bits.json",
    "mrs_msr.json",
    "multiply.json",
    "multiply_long.json",
    "packing.json",
    "saturate.json",
    "simd_addsub.json",
];

#[derive(Deserialize)]
struct File {
    tests: Vec<Vector>,
}

#[derive(Deserialize)]
struct Vector {
    name: String,
    insn: String,
    initial: Initial,
    outcome: Outcome,
}

/// The state before the instruction; a format 2 file's `fp` and `fixed` don't matter to an FPU-less core.
#[derive(Deserialize)]
struct Initial {
    regs: [u32; 16],
    xpsr: u32,
    #[serde(default)]
    mem: Vec<Block>,
    exclusive: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Block {
    addr: u32,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Final(Final),
    Exception(serde_json::Value),
}

#[derive(Deserialize)]
struct Final {
    regs: [u32; 16],
    xpsr: u32,
    #[serde(default)]
    writes: Vec<Block>,
}

/// The general registers r0 to r14 as slots: with MSP selected in Thread mode, r13 is `Sp`.
const REGISTERS: [S; 15] = [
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
    S::Sp,
    S::Lr,
];

fn hex(data: &str) -> Vec<u8> {
    (0..data.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&data[i..i + 2], 16).unwrap())
        .collect()
}

/// The instruction's bytes: its halfwords, each little-endian, the first at the lower address.
fn instruction(insn: &str) -> Vec<u8> {
    insn.split(' ')
        .flat_map(|h| u16::from_str_radix(h, 16).unwrap().to_le_bytes())
        .collect()
}

/// The three regions of the oracles' RAM, the bytes `(addr, byte)` written into them.
fn address_space(bytes: impl Iterator<Item = (u32, u8)>) -> AddressSpace {
    let mut below = vec![0; (CODE - RAM) as usize];
    let mut code = vec![0; (CODE_END - CODE) as usize];
    let mut above = vec![0; (RAM_END - CODE_END) as usize];
    for (addr, byte) in bytes {
        match addr {
            a if a < CODE => below[(a - RAM) as usize] = byte,
            a if a < CODE_END => code[(a - CODE) as usize] = byte,
            a => above[(a - CODE_END) as usize] = byte,
        }
    }
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(RAM, Access::ReadWrite, below)
        .and_then(|b| b.region(CODE, Access::ReadOnly, code))
        .and_then(|b| b.region(CODE_END, Access::ReadWrite, above))
        .unwrap();
    builder.build()
}

fn bytes_of(blocks: &[Block]) -> impl Iterator<Item = (u32, u8)> + '_ {
    blocks.iter().flat_map(|b| (b.addr..).zip(hex(&b.data)))
}

/// ITSTATE from the xPSR: IT\[1:0\] at bits 26:25, IT\[7:2\] at bits 15:10.
const fn itstate(xpsr: u32) -> u32 {
    ((xpsr >> 25) & 0b11) | (((xpsr >> 10) & 0x3F) << 2)
}

fn core(vector: &Vector) -> Core<Armv8m> {
    let initial = &vector.initial;
    let pc = initial.regs[15];
    let insn = (pc..).zip(instruction(&vector.insn));
    let address_space = address_space(bytes_of(&initial.mem).chain(insn));
    let mut state = CoreState::new();
    for (slot, &value) in REGISTERS.iter().zip(&initial.regs) {
        state[*slot] = value;
    }
    let xpsr = initial.xpsr;
    for (slot, bit) in [
        (S::N, 31),
        (S::Z, 30),
        (S::C, 29),
        (S::V, 28),
        (S::Q, 27),
        (S::T, 24),
    ] {
        state[slot] = (xpsr >> bit) & 1;
    }
    state[S::Ge] = (xpsr >> 16) & 0xF;
    state[S::ItState] = itstate(xpsr);
    state[S::Exclusive] = u32::from(initial.exclusive.is_some());
    state.set_pc(pc);
    let priority_bits = PriorityBits::new(4).unwrap();
    Core {
        isa: Armv8m::new(Armv8mConfig { priority_bits }, |_| Cycles1::ONE).unwrap(),
        state,
        address_space,
        budget: CycleBudget::new(CycleAt::new(1)),
    }
}

/// The xPSR of the state: APSR, EPSR (T and ITSTATE), and IPSR.
fn xpsr(state: &CoreState<S>) -> u32 {
    let it = state[S::ItState];
    let flags = [
        (S::N, 31),
        (S::Z, 30),
        (S::C, 29),
        (S::V, 28),
        (S::Q, 27),
        (S::T, 24),
    ]
    .iter()
    .fold(0, |x, &(slot, bit)| x | state[slot] << bit);
    flags | state[S::Ge] << 16 | (it & 0b11) << 25 | (it >> 2) << 10 | state[S::Ipsr]
}

/// The name a vector gives the exception of the run, if it raised one.
fn exception(end: RunEnd, state: &CoreState<S>) -> Option<&'static str> {
    let raised = state[S::Exception];
    match end {
        RunEnd::Fault { fault, .. } if fault.kind == FaultKind::Unaligned => Some("unaligned"),
        RunEnd::Fault { .. } => Some("a memory fault"),
        _ if raised == u32::from(Exception::Svc) => Some("svc"),
        _ if raised == u32::from(Exception::UndefInstr) => Some("undef_instr"),
        _ if raised == u32::from(Exception::NoCp) => Some("no_cp"),
        _ if raised == u32::from(Exception::InvState) => Some("inv_state"),
        _ => None,
    }
}

/// What one vector's run gives: the exception it raised, or the registers, the xPSR, and the memory it left.
enum Ran {
    Exception(&'static str),
    Final {
        regs: [u32; 16],
        xpsr: u32,
        memory: AddressSpace,
    },
}

/// An executor of the runner: it runs one vector.
type Run = fn(&Vector) -> Ran;

/// The vector on today's ISA and interpreter.
fn interpreter(vector: &Vector) -> Ran {
    let mut core = core(vector);
    let end = Interpreter::new().run(&mut core);
    if let Some(name) = exception(end, &core.state) {
        return Ran::Exception(name);
    }
    let state = &core.state;
    let mut regs = [0; 16];
    for (r, slot) in regs.iter_mut().zip(REGISTERS) {
        *r = state[slot];
    }
    regs[15] = state.pc();
    Ran::Final {
        regs,
        xpsr: xpsr(state),
        memory: core.address_space,
    }
}

/// The vector on the translator, its instruction a block of its own: the state and memory of today's ISA, so the
/// outcome reads as the interpreter's does. The UNPREDICTABLE cases resolve as the Cortex-M33's.
fn translator(vector: &Vector) -> Ran {
    let mut core = core(vector);
    let isa = core
        .isa
        .with_unpredictable(sim_model_cortex_m::unpredictable::m33);
    core.isa = sim_isa_armv8m::__private::with_block_cap(isa, NonZeroUsize::MIN);
    let end = Translator::new().unwrap().run(&mut core);
    if let Some(name) = exception(end, &core.state) {
        return Ran::Exception(name);
    }
    let state = &core.state;
    let mut regs = [0; 16];
    for (r, slot) in regs.iter_mut().zip(REGISTERS) {
        *r = state[slot];
    }
    regs[15] = state.pc();
    Ran::Final {
        regs,
        xpsr: xpsr(state),
        memory: core.address_space,
    }
}

/// The flags of the xPSR, as the descriptions' state slots, with their bits.
fn described_flags() -> [(usize, u32); 6] {
    [
        (Armv8mState::APSR_N.index(), 31),
        (Armv8mState::APSR_Z.index(), 30),
        (Armv8mState::APSR_C.index(), 29),
        (Armv8mState::APSR_V.index(), 28),
        (Armv8mState::APSR_Q.index(), 27),
        (Armv8mState::EPSR_T.index(), 24),
    ]
}

/// The slot of register `n` of the descriptions; R15 is the pc.
fn register(n: u32) -> Slot<Word> {
    Armv8mState::R.slot(Reg::new(n))
}

/// The vector on the descriptions: decoded through their tables and run through the ISA's step on the reference
/// evaluator. The runner resolves an UNPREDICTABLE instance as the M33 does: UNDEFINSTR.
fn reference(vector: &Vector) -> Ran {
    let initial = &vector.initial;
    let halfwords = halfwords(&vector.insn);
    let decoded = match Armv8m::length(halfwords[0]) {
        Width::W16 => (TABLES.decode16(halfwords[0]), 2),
        _ => (TABLES.decode32(halfwords[0], halfwords[1]), 4),
    };
    let mut state = vec![0; Armv8mState::SLOTS];
    for (n, &value) in (0..16).zip(&initial.regs) {
        state[register(n).index()] = value;
    }
    for (slot, bit) in described_flags() {
        state[slot] = (initial.xpsr >> bit) & 1;
    }
    state[Armv8mState::APSR_GE.index()] = (initial.xpsr >> 16) & 0xF;
    state[Armv8mState::ITSTATE.index()] = itstate(initial.xpsr);
    let pc = initial.regs[15];
    let insn = (pc..).zip(instruction(&vector.insn));
    let mut memory = address_space(bytes_of(&initial.mem).chain(insn));
    match evaluate(&decoded.0, decoded.1, &mut state, &mut memory) {
        Err(Stop::Fault(fault)) if fault.kind == FaultKind::Unaligned => {
            Ran::Exception("unaligned")
        }
        Err(Stop::Fault(_)) => Ran::Exception("a memory fault"),
        Err(Stop::Raise(kind)) => Ran::Exception(raised(kind)),
        Err(Stop::Unpredictable) => Ran::Exception("undef_instr"),
        Ok(()) => {
            let mut regs = [0; 16];
            for (n, r) in (0..16).zip(regs.iter_mut()) {
                *r = state[register(n).index()];
            }
            let it = state[Armv8mState::ITSTATE.index()];
            let flags = described_flags()
                .iter()
                .fold(0, |x, &(slot, bit)| x | state[slot] << bit);
            let xpsr = flags
                | state[Armv8mState::APSR_GE.index()] << 16
                | (it & 0b11) << 25
                | (it >> 2) << 10;
            Ran::Final { regs, xpsr, memory }
        }
    }
}

/// The name a vector gives the exception the descriptions raised.
fn raised(kind: u32) -> &'static str {
    [
        (Exception::UndefInstr, "undef_instr"),
        (Exception::InvState, "inv_state"),
    ]
    .iter()
    .find(|(e, _)| *e as u32 == kind)
    .map_or("another exception", |(_, name)| name)
}

/// The instruction's halfwords, the first at the lower address.
fn halfwords(insn: &str) -> Vec<u16> {
    insn.split(' ')
        .map(|h| u16::from_str_radix(h, 16).unwrap())
        .collect()
}

/// The first difference of the run of `vector` on `run` from `outcome`.
fn check(vector: &Vector, outcome: &Outcome, run: Run) -> Result<(), String> {
    match (outcome, run(vector)) {
        (Outcome::Exception(kind), Ran::Exception(name)) if kind.as_str() == Some(name) => Ok(()),
        (Outcome::Exception(kind), Ran::Exception(name)) => {
            Err(format!("expected the exception {kind}, got {name}"))
        }
        (Outcome::Exception(kind), Ran::Final { .. }) => {
            Err(format!("expected the exception {kind}, got completion"))
        }
        (Outcome::Final(_), Ran::Exception(name)) => {
            Err(format!("expected completion, got the exception {name}"))
        }
        (Outcome::Final(expected), Ran::Final { regs, xpsr, memory }) => {
            compare(vector, expected, (&regs, xpsr, &memory))
        }
    }
}

fn compare(
    vector: &Vector,
    expected: &Final,
    (regs, xpsr, memory): (&[u32; 16], u32, &AddressSpace),
) -> Result<(), String> {
    if let Some(r) = (0..16).find(|&r| regs[r] != expected.regs[r]) {
        return Err(format!(
            "r{r}: expected {:#010x}, got {:#010x}",
            expected.regs[r], regs[r]
        ));
    }
    if xpsr != expected.xpsr {
        return Err(format!(
            "xpsr: expected {:#010x}, got {xpsr:#010x}",
            expected.xpsr
        ));
    }
    let mut bytes: Vec<(u32, u8)> = bytes_of(&vector.initial.mem).collect();
    for (addr, byte) in bytes_of(&expected.writes) {
        if let Some(b) = bytes.iter_mut().find(|(a, _)| *a == addr) {
            b.1 = byte;
        }
    }
    bytes.iter().try_for_each(|&(addr, byte)| {
        let actual = memory.read(addr, Width::W8, Align::Any);
        if actual == Ok(u32::from(byte)) {
            Ok(())
        } else {
            Err(format!(
                "byte at {addr:#010x}: expected {byte:#04x}, got {actual:x?}"
            ))
        }
    })
}

/// A stored vector whose expected outcome the vendor document overrides: the vector files stay untouched (add-only).
struct Override {
    file: &'static str,
    name: &'static str,
    /// The exception the document requires.
    exception: &'static str,
    reason: &'static str,
}

const STREX_ALIGNMENT: &str = "DDI0553 rB.z §E2.1.125 lines 11-19: the alignment check precedes the monitor; both \
                               oracles complete with status 1 (QEMU's order); queued for a hardware capture";

const OVERRIDES: [Override; 4] = [
    Override {
        file: "ldst_exclusive.json",
        name: "ldst_exclusive/0073 STREX_T1 e84e c8ae",
        exception: "unaligned",
        reason: STREX_ALIGNMENT,
    },
    Override {
        file: "ldst_exclusive-seed2.json",
        name: "ldst_exclusive/0083 STLEX_T1 e8c9 3fe6",
        exception: "unaligned",
        reason: STREX_ALIGNMENT,
    },
    Override {
        file: "ldst_exclusive-seed2.json",
        name: "ldst_exclusive/0191 STLEX_T1 e8c4 0feb",
        exception: "unaligned",
        reason: STREX_ALIGNMENT,
    },
    Override {
        file: "ldst_exclusive-seed2.json",
        name: "ldst_exclusive/0245 STLEX_T1 e8ce 2fe1",
        exception: "unaligned",
        reason: STREX_ALIGNMENT,
    },
];

/// The outcome that overrides the stored one of `vector` of `file`, if any; reported by name.
fn overridden(file: &str, vector: &Vector) -> Option<Outcome> {
    let o = OVERRIDES
        .iter()
        .find(|o| o.file == file && o.name == vector.name)?;
    println!(
        "{}: expects {} instead of the stored outcome: {}",
        o.name, o.exception, o.reason
    );
    Some(Outcome::Exception(o.exception.into()))
}

fn load(file: &str) -> Vec<Vector> {
    let text = std::fs::read_to_string(directory().join(file)).unwrap();
    serde_json::from_str::<File>(&text).unwrap().tests
}

/// Each override names a stored vector, and its stored outcome differs from the override: a corrected vector file
/// shows up here.
#[test]
fn every_override_names_a_stored_vector_whose_outcome_differs() {
    for o in &OVERRIDES {
        let vectors = load(o.file);
        let vector = vectors.iter().find(|v| v.name == o.name);
        let stored = vector.map(|v| match &v.outcome {
            Outcome::Exception(kind) => kind.as_str() == Some(o.exception),
            Outcome::Final(_) => false,
        });
        assert_eq!(stored, Some(false), "{}", o.name);
    }
}

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/thumb")
}

/// Runs every vector of `file`; fails with the first few divergences.
fn run(file: &str) {
    let vectors = load(file);
    let failures: Vec<String> = vectors
        .iter()
        .filter_map(|v| {
            let overridden = overridden(file, v);
            let outcome = overridden.as_ref().unwrap_or(&v.outcome);
            check(v, outcome, interpreter)
                .err()
                .map(|e| format!("{}: {e}", v.name))
        })
        .collect();
    let mut report = String::new();
    for failure in failures.iter().take(10) {
        writeln!(report, "{failure}").unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} of {} vectors of {file} diverge; the first ones:\n{report}",
        failures.len(),
        vectors.len()
    );
}

/// The described instruction today's decoder decodes `vector` to, if any.
fn described(vector: &Vector) -> Option<&'static str> {
    let halfwords = halfwords(&vector.insn);
    let name = described_by_todays_decoder(halfwords[0], halfwords.get(1).copied())?;
    TABLES
        .instructions()
        .iter()
        .any(|entry| entry.name() == name)
        .then_some(name)
}

/// Every vector of the files this feature runs whose instruction today's decoder decodes to one the descriptions
/// describe, and that passes on today's interpreter, passes on the descriptions; each described instruction has
/// vectors.
#[test]
fn the_described_instructions_pass_their_vectors_on_the_reference_evaluator() {
    let mut vectors: BTreeMap<&str, usize> = TABLES
        .instructions()
        .iter()
        .map(|entry| (entry.name(), 0))
        .collect();
    let mut failures = Vec::new();
    for file in RUN {
        for v in load(file) {
            let Some(name) = described(&v) else { continue };
            let overridden = overridden(file, &v);
            let outcome = overridden.as_ref().unwrap_or(&v.outcome);
            if check(&v, outcome, interpreter).is_err() {
                continue;
            }
            *vectors.entry(name).or_default() += 1;
            if let Err(e) = check(&v, outcome, reference) {
                failures.push(format!("{file} {} ({name}): {e}", v.name));
            }
        }
    }
    let mut report = String::new();
    for failure in failures.iter().take(10) {
        writeln!(report, "{failure}").unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} vectors diverge; the first ones:\n{report}",
        failures.len()
    );
    assert!(vectors.values().all(|&n| n > 0), "{vectors:?}");
}

/// The vectors of the described instructions that pass on today's interpreter, as the reference evaluator's test
/// chooses them, pass on the translator, each instruction a block of its own; each described instruction has
/// vectors.
#[test]
fn the_described_instructions_pass_their_vectors_on_the_translator() {
    let mut vectors: BTreeMap<&str, usize> = TABLES
        .instructions()
        .iter()
        .map(|entry| (entry.name(), 0))
        .collect();
    let mut failures = Vec::new();
    for file in RUN {
        for v in load(file) {
            let Some(name) = described(&v) else { continue };
            let overridden = overridden(file, &v);
            let outcome = overridden.as_ref().unwrap_or(&v.outcome);
            if check(&v, outcome, interpreter).is_err() {
                continue;
            }
            *vectors.entry(name).or_default() += 1;
            if let Err(e) = check(&v, outcome, translator) {
                failures.push(format!("{file} {} ({name}): {e}", v.name));
            }
        }
    }
    let mut report = String::new();
    for failure in failures.iter().take(10) {
        writeln!(report, "{failure}").unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} vectors diverge; the first ones:\n{report}",
        failures.len()
    );
    assert!(vectors.values().all(|&n| n > 0), "{vectors:?}");
}

#[test]
fn every_vector_file_is_run_or_skipped_with_its_reason() {
    let mut found: Vec<String> = std::fs::read_dir(directory())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    found.sort();
    let mut listed: Vec<String> = RUN
        .iter()
        .chain(SKIPPED.iter().map(|(file, _)| file))
        .map(|file| (*file).to_owned())
        .collect();
    listed.sort();
    assert_eq!(found, listed);
}

#[test]
fn bitfield() {
    run("bitfield.json");
}

#[test]
fn branch() {
    run("branch.json");
}

#[test]
fn divide() {
    run("divide.json");
}

#[test]
fn dp_16() {
    run("dp_16.json");
}

#[test]
fn dp_imm() {
    run("dp_imm.json");
}

#[test]
fn dp_plain_imm() {
    run("dp_plain_imm.json");
}

#[test]
fn dp_shifted_reg_seed2() {
    run("dp_shifted_reg-seed2.json");
}

#[test]
fn dp_shifted_reg() {
    run("dp_shifted_reg.json");
}

#[test]
fn dsp_multiply() {
    run("dsp_multiply.json");
}

#[test]
fn exceptions() {
    run("exceptions.json");
}

#[test]
fn extend() {
    run("extend.json");
}

#[test]
fn fp_nocp() {
    run("fp_nocp.json");
}

#[test]
fn fp_nocp2() {
    run("fp_nocp2.json");
}

#[test]
fn it() {
    run("it.json");
}

#[test]
fn ldst_dual() {
    run("ldst_dual.json");
}

#[test]
fn ldst_exclusive_seed2() {
    run("ldst_exclusive-seed2.json");
}

#[test]
fn ldst_exclusive() {
    run("ldst_exclusive.json");
}

#[test]
fn ldst_imm() {
    run("ldst_imm.json");
}

#[test]
fn ldst_lit() {
    run("ldst_lit.json");
}

#[test]
fn ldst_multiple() {
    run("ldst_multiple.json");
}

#[test]
fn ldst_reg() {
    run("ldst_reg.json");
}

#[test]
fn ldst_unpriv() {
    run("ldst_unpriv.json");
}

#[test]
fn misc_bits() {
    run("misc_bits.json");
}

#[test]
fn mrs_msr() {
    run("mrs_msr.json");
}

#[test]
fn multiply() {
    run("multiply.json");
}

#[test]
fn multiply_long() {
    run("multiply_long.json");
}

#[test]
fn packing() {
    run("packing.json");
}

#[test]
fn saturate() {
    run("saturate.json");
}

#[test]
fn simd_addsub() {
    run("simd_addsub.json");
}
