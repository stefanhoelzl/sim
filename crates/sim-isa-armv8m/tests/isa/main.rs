//! The ISA vector runner (specs/architecture/testing.md "ISA tests: an instruction set and a core"): every stored
//! vector of `tests/vectors/thumb/` (format: tests/vectors/README.md) runs one instruction and gives its stored
//! outcome. One test per file on the translator, each instruction a block of its own; the files this feature doesn't
//! run are listed with their reasons, and a test checks that every file of the directory is run or skipped. Each
//! described instruction has vectors, but those listed without. Unit tests, counted for coverage.
//!
//! The memory is the oracles' (crates/sim-vectors/src/oracle.rs `layout`): RAM `0x1000_0000..0x1040_0000`, all zero
//! but the vector's blocks, read-write except the code window `0x1010_0000 + 128K`, read-only, since code runs only
//! from read-only regions. Thread mode; a format 3 vector sets CONTROL, PRIMASK, FAULTMASK, BASEPRI, and both stack
//! pointers and compares them after the instruction, an earlier format runs privileged on the main stack with them
//! 0. The oracles run in Secure state; with no Security Extension the PE is Non-secure, which the generator's rules
//! keep apart (an `_NS` register is UNPREDICTABLE to MRS and MSR).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a vector file that fails to read or parse fails its test"
)]

use core::num::NonZeroUsize;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use serde::Deserialize;
use sim::desc::Isa as _;
use sim::memory::{Access, AddressSpace, AddressSpaceBuilder, Align, FaultKind, Width};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::Translator;
use sim_isa_armv8m::descriptions::TABLES;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, Exception, ExecutionState, PriorityBits};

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

/// The files this feature runs, [`RUN`], each with a test of its own that runs its vectors: a file per described
/// instruction and the undefined words (format 3), and the NOCP vectors of an FPU-less core (format 2).
macro_rules! run_files {
    ($($test:ident => $file:literal),* $(,)?) => {
        /// The files this feature runs.
        const RUN: &[&str] = &[$($file),*];

        $(
            #[test]
            fn $test() {
                run($file);
            }
        )*
    };
}

run_files! {
    adc_immediate => "adc-immediate.json",
    adc_register => "adc-register.json",
    add_immediate => "add-immediate.json",
    add_register => "add-register.json",
    add_sp_plus_immediate => "add-sp-plus-immediate.json",
    add_sp_plus_register => "add-sp-plus-register.json",
    adr => "adr.json",
    and_immediate => "and-immediate.json",
    and_register => "and-register.json",
    b => "b.json",
    bfc => "bfc.json",
    bfi => "bfi.json",
    bic_immediate => "bic-immediate.json",
    bic_register => "bic-register.json",
    bkpt => "bkpt.json",
    bl => "bl.json",
    blx_blxns => "blx-blxns.json",
    bx_bxns => "bx-bxns.json",
    cbnz_cbz => "cbnz-cbz.json",
    clrex => "clrex.json",
    clz => "clz.json",
    cmn_immediate => "cmn-immediate.json",
    cmn_register => "cmn-register.json",
    cmp_immediate => "cmp-immediate.json",
    cmp_register => "cmp-register.json",
    cps => "cps.json",
    csdb => "csdb.json",
    dmb => "dmb.json",
    dsb => "dsb.json",
    eor_immediate => "eor-immediate.json",
    eor_register => "eor-register.json",
    fp_nocp => "fp_nocp.json",
    fp_nocp2 => "fp_nocp2.json",
    isb => "isb.json",
    it => "it.json",
    lda => "lda.json",
    ldab => "ldab.json",
    ldaex => "ldaex.json",
    ldaexb => "ldaexb.json",
    ldaexh => "ldaexh.json",
    ldah => "ldah.json",
    ldm_ldmia_ldmfd => "ldm-ldmia-ldmfd.json",
    ldmdb_ldmea => "ldmdb-ldmea.json",
    ldr_immediate => "ldr-immediate.json",
    ldr_literal => "ldr-literal.json",
    ldr_register => "ldr-register.json",
    ldrb_immediate => "ldrb-immediate.json",
    ldrb_literal => "ldrb-literal.json",
    ldrb_register => "ldrb-register.json",
    ldrbt => "ldrbt.json",
    ldrd_immediate => "ldrd-immediate.json",
    ldrd_literal => "ldrd-literal.json",
    ldrex => "ldrex.json",
    ldrexb => "ldrexb.json",
    ldrexh => "ldrexh.json",
    ldrh_immediate => "ldrh-immediate.json",
    ldrh_literal => "ldrh-literal.json",
    ldrh_register => "ldrh-register.json",
    ldrht => "ldrht.json",
    ldrsb_immediate => "ldrsb-immediate.json",
    ldrsb_literal => "ldrsb-literal.json",
    ldrsb_register => "ldrsb-register.json",
    ldrsbt => "ldrsbt.json",
    ldrsh_immediate => "ldrsh-immediate.json",
    ldrsh_literal => "ldrsh-literal.json",
    ldrsh_register => "ldrsh-register.json",
    ldrsht => "ldrsht.json",
    ldrt => "ldrt.json",
    mla => "mla.json",
    mls => "mls.json",
    mov_immediate => "mov-immediate.json",
    mov_movs_register_shifted_register => "mov-movs-register-shifted-register.json",
    mov_register => "mov-register.json",
    movt => "movt.json",
    mrs => "mrs.json",
    msr_register => "msr-register.json",
    mul => "mul.json",
    mvn_immediate => "mvn-immediate.json",
    mvn_register => "mvn-register.json",
    nocp => "nocp.json",
    nop => "nop.json",
    orn_immediate => "orn-immediate.json",
    orn_register => "orn-register.json",
    orr_immediate => "orr-immediate.json",
    orr_register => "orr-register.json",
    pkhbt_pkhtb => "pkhbt-pkhtb.json",
    pld_literal => "pld-literal.json",
    pld_pldw_immediate => "pld-pldw-immediate.json",
    pld_pldw_register => "pld-pldw-register.json",
    pli_immediate_literal => "pli-immediate-literal.json",
    pli_register => "pli-register.json",
    pssbb => "pssbb.json",
    qadd => "qadd.json",
    qadd16 => "qadd16.json",
    qadd8 => "qadd8.json",
    qasx => "qasx.json",
    qdadd => "qdadd.json",
    qdsub => "qdsub.json",
    qsax => "qsax.json",
    qsub => "qsub.json",
    qsub16 => "qsub16.json",
    qsub8 => "qsub8.json",
    rbit => "rbit.json",
    reserved_hint => "reserved-hint.json",
    rev => "rev.json",
    rev16 => "rev16.json",
    revsh => "revsh.json",
    rsb_immediate => "rsb-immediate.json",
    rsb_register => "rsb-register.json",
    sadd16 => "sadd16.json",
    sadd8 => "sadd8.json",
    sasx => "sasx.json",
    sbc_immediate => "sbc-immediate.json",
    sbc_register => "sbc-register.json",
    sbfx => "sbfx.json",
    sdiv => "sdiv.json",
    sel => "sel.json",
    sev => "sev.json",
    shadd16 => "shadd16.json",
    shadd8 => "shadd8.json",
    shasx => "shasx.json",
    shsax => "shsax.json",
    shsub16 => "shsub16.json",
    shsub8 => "shsub8.json",
    smlabb_smlabt_smlatb_smlatt => "smlabb-smlabt-smlatb-smlatt.json",
    smlad_smladx => "smlad-smladx.json",
    smlal => "smlal.json",
    smlalbb_smlalbt_smlaltb_smlaltt => "smlalbb-smlalbt-smlaltb-smlaltt.json",
    smlald_smlaldx => "smlald-smlaldx.json",
    smlawb_smlawt => "smlawb-smlawt.json",
    smlsd_smlsdx => "smlsd-smlsdx.json",
    smlsld_smlsldx => "smlsld-smlsldx.json",
    smmla_smmlar => "smmla-smmlar.json",
    smmls_smmlsr => "smmls-smmlsr.json",
    smmul_smmulr => "smmul-smmulr.json",
    smuad_smuadx => "smuad-smuadx.json",
    smulbb_smulbt_smultb_smultt => "smulbb-smulbt-smultb-smultt.json",
    smull => "smull.json",
    smulwb_smulwt => "smulwb-smulwt.json",
    smusd_smusdx => "smusd-smusdx.json",
    ssat => "ssat.json",
    ssat16 => "ssat16.json",
    ssax => "ssax.json",
    ssbb => "ssbb.json",
    ssub16 => "ssub16.json",
    ssub8 => "ssub8.json",
    stl => "stl.json",
    stlb => "stlb.json",
    stlex => "stlex.json",
    stlex_seed5 => "stlex-seed5.json",
    stlexb => "stlexb.json",
    stlexh => "stlexh.json",
    stlh => "stlh.json",
    stm_stmia_stmea => "stm-stmia-stmea.json",
    stmdb_stmfd => "stmdb-stmfd.json",
    str_immediate => "str-immediate.json",
    str_register => "str-register.json",
    strb_immediate => "strb-immediate.json",
    strb_register => "strb-register.json",
    strbt => "strbt.json",
    strd_immediate => "strd-immediate.json",
    strex => "strex.json",
    strex_seed8 => "strex-seed8.json",
    strexb => "strexb.json",
    strexh => "strexh.json",
    strh_immediate => "strh-immediate.json",
    strh_register => "strh-register.json",
    strht => "strht.json",
    strt => "strt.json",
    sub_immediate => "sub-immediate.json",
    sub_register => "sub-register.json",
    sub_sp_minus_immediate => "sub-sp-minus-immediate.json",
    sub_sp_minus_register => "sub-sp-minus-register.json",
    svc => "svc.json",
    sxtab => "sxtab.json",
    sxtab16 => "sxtab16.json",
    sxtah => "sxtah.json",
    sxtb => "sxtb.json",
    sxtb16 => "sxtb16.json",
    sxth => "sxth.json",
    tbb_tbh => "tbb-tbh.json",
    teq_immediate => "teq-immediate.json",
    teq_register => "teq-register.json",
    tst_immediate => "tst-immediate.json",
    tst_register => "tst-register.json",
    uadd16 => "uadd16.json",
    uadd8 => "uadd8.json",
    uasx => "uasx.json",
    ubfx => "ubfx.json",
    udf => "udf.json",
    udiv => "udiv.json",
    uhadd16 => "uhadd16.json",
    uhadd8 => "uhadd8.json",
    uhasx => "uhasx.json",
    uhsax => "uhsax.json",
    uhsub16 => "uhsub16.json",
    uhsub8 => "uhsub8.json",
    umaal => "umaal.json",
    umlal => "umlal.json",
    umull => "umull.json",
    undefined => "undefined.json",
    uqadd16 => "uqadd16.json",
    uqadd8 => "uqadd8.json",
    uqasx => "uqasx.json",
    uqsax => "uqsax.json",
    uqsub16 => "uqsub16.json",
    uqsub8 => "uqsub8.json",
    usad8 => "usad8.json",
    usada8 => "usada8.json",
    usat => "usat.json",
    usat16 => "usat16.json",
    usax => "usax.json",
    usub16 => "usub16.json",
    usub8 => "usub8.json",
    uxtab => "uxtab.json",
    uxtab16 => "uxtab16.json",
    uxtah => "uxtah.json",
    uxtb => "uxtb.json",
    uxtb16 => "uxtb16.json",
    uxth => "uxth.json",
    wfe => "wfe.json",
    r#yield => "yield.json",
}

#[derive(Deserialize)]
struct File {
    format: u32,
    tests: Vec<Vector>,
}

#[derive(Deserialize)]
struct Vector {
    name: String,
    insn: String,
    initial: Initial,
    outcome: Outcome,
}

/// The state before the instruction; a format 2 file's `fp` and `fixed` don't matter to an FPU-less core. Format 3
/// adds the special registers and both stack pointers; a file of an earlier format has CONTROL, the masks, and the
/// inactive stack pointer 0.
#[derive(Deserialize)]
struct Initial {
    regs: [u32; 16],
    xpsr: u32,
    #[serde(flatten)]
    special: Option<Special>,
    #[serde(default)]
    mem: Vec<Block>,
    exclusive: Option<serde_json::Value>,
}

/// The special registers and both stack pointers of a format 3 state.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
struct Special {
    msp: u32,
    psp: u32,
    primask: u32,
    faultmask: u32,
    basepri: u32,
    control: u32,
}

/// CONTROL.SPSEL: the process stack is R13 in Thread mode.
const SPSEL: u32 = 1 << 1;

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
    #[serde(flatten)]
    special: Option<Special>,
    #[serde(default)]
    writes: Vec<Block>,
}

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
    let (regs, xpsr) = (&initial.regs, initial.xpsr);
    let bit = |n: u32| (xpsr >> n) & 1;
    // R13 is the stack pointer CONTROL.SPSEL selects, `sp`; the other is `other_sp`.
    let mut state = Armv8mState {
        sp: regs[13],
        lr: regs[14],
        n: bit(31),
        z: bit(30),
        c: bit(29),
        v: bit(28),
        q: bit(27),
        t: bit(24),
        ..Armv8mState::default()
    };
    state.r.copy_from_slice(&regs[..13]);
    if let Some(s) = initial.special {
        state.other_sp = if s.control & SPSEL == 0 { s.psp } else { s.msp };
        state.primask = s.primask;
        state.faultmask = s.faultmask;
        state.basepri = s.basepri;
        state.control = s.control;
    }
    state.ge = (xpsr >> 16) & 0xF;
    state.itstate = itstate(xpsr);
    state.exclusive = u32::from(initial.exclusive.is_some());
    // The oracles' prelude starts with a SEV.
    state.event = 1;
    state.pc = pc;
    let priority_bits = PriorityBits::new(4).unwrap();
    Core {
        isa: Armv8m::new(
            Armv8mConfig {
                priority_bits,
                dsp: true,
            },
            |_| Cycles1::ONE,
        )
        .unwrap(),
        state,
        address_space,
        budget: CycleBudget::new(CycleAt::new(1)),
    }
}

/// The xPSR of the state: APSR, EPSR (T and ITSTATE), and IPSR.
fn xpsr(state: &Armv8mState) -> u32 {
    let it = state.itstate;
    let flags = state.n << 31
        | state.z << 30
        | state.c << 29
        | state.v << 28
        | state.q << 27
        | state.t << 24;
    flags | state.ge << 16 | (it & 0b11) << 25 | (it >> 2) << 10 | state.ipsr
}

/// The name a vector gives the exception of the run, if it raised one. A breakpoint is `bkpt`: with halting debug
/// off, the core model escalates it to a `HardFault` with HFSR.DEBUGEVT [DDI0553 rB.z §B13.4.1 p.322 RDVCR].
fn exception(end: RunEnd, state: &Armv8mState) -> Option<&'static str> {
    let raised = state.exception;
    match end {
        RunEnd::Fault { fault, .. } if fault.kind == FaultKind::Unaligned => Some("unaligned"),
        RunEnd::Fault { .. } => Some("a memory fault"),
        RunEnd::Breakpoint { .. } => Some("bkpt"),
        _ if raised == u32::from(Exception::Svc) => Some("svc"),
        _ if raised == u32::from(Exception::UndefInstr) => Some("undef_instr"),
        _ if raised == u32::from(Exception::NoCp) => Some("no_cp"),
        _ if raised == u32::from(Exception::InvState) => Some("inv_state"),
        _ => None,
    }
}

/// What one vector's run gives: the exception it raised, a sleeping PE (WFE with the event register clear, or WFI),
/// which hasn't completed, or the registers, the xPSR, the special registers, and the memory it left.
enum Ran {
    Exception(&'static str),
    Sleeping,
    Final {
        regs: [u32; 16],
        xpsr: u32,
        special: Special,
        memory: AddressSpace,
    },
}

/// The special registers and both stack pointers of `state`, in Thread mode.
const fn special(state: &Armv8mState) -> Special {
    let (msp, psp) = if state.control & SPSEL == 0 {
        (state.sp, state.other_sp)
    } else {
        (state.other_sp, state.sp)
    };
    Special {
        msp,
        psp,
        primask: state.primask,
        faultmask: state.faultmask,
        basepri: state.basepri,
        control: state.control,
    }
}

/// The vector on the translator, its instruction a block of its own; the UNPREDICTABLE cases resolve as the
/// Cortex-M33's.
fn translator(vector: &Vector) -> Ran {
    ran(core(vector))
}

/// The run of `core` on the translator, as [`translator`].
fn ran(mut core: Core<Armv8m>) -> Ran {
    let isa = core
        .isa
        .with_unpredictable(sim_model_cortex_m::unpredictable::m33);
    core.isa = sim_isa_armv8m::__private::with_block_cap(isa, NonZeroUsize::MIN).unwrap();
    let end = Translator::new().unwrap().run(&mut core);
    if let Some(name) = exception(end, &core.state) {
        return Ran::Exception(name);
    }
    if core.state.execution_state == u32::from(ExecutionState::Sleeping) {
        return Ran::Sleeping;
    }
    let state = &core.state;
    let mut regs = [0; 16];
    regs[..13].copy_from_slice(&state.r);
    regs[13..].copy_from_slice(&[state.sp, state.lr, state.pc]);
    Ran::Final {
        regs,
        xpsr: xpsr(state),
        special: special(state),
        memory: core.address_space,
    }
}

/// The instruction's halfwords, the first at the lower address.
fn halfwords(insn: &str) -> Vec<u16> {
    insn.split(' ')
        .map(|h| u16::from_str_radix(h, 16).unwrap())
        .collect()
}

/// The first difference of the run of `vector` from `outcome`.
fn check(vector: &Vector, outcome: &Outcome) -> Result<(), String> {
    verdict(vector, outcome, translator(vector))
}

/// The first difference of `ran`, a run of `vector`, from `outcome`.
fn verdict(vector: &Vector, outcome: &Outcome, ran: Ran) -> Result<(), String> {
    match (outcome, ran) {
        (Outcome::Exception(kind), Ran::Sleeping) => {
            Err(format!("expected the exception {kind}, got a sleeping PE"))
        }
        (Outcome::Final(_), Ran::Sleeping) => {
            Err("expected completion, got a sleeping PE".to_owned())
        }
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
        (
            Outcome::Final(expected),
            Ran::Final {
                regs,
                xpsr,
                special,
                memory,
            },
        ) => match expected.special {
            Some(want) if want != special => Err(format!(
                "special registers: expected {want:x?}, got {special:x?}"
            )),
            _ => compare(vector, expected, (&regs, xpsr, &memory)),
        },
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
        file: "strex-seed8.json",
        name: "strex/0000 T1 e843 9ee4",
        exception: "unaligned",
        reason: STREX_ALIGNMENT,
    },
    Override {
        file: "stlex-seed5.json",
        name: "stlex/0020 T1 e8ca 8fee",
        exception: "unaligned",
        reason: STREX_ALIGNMENT,
    },
    Override {
        file: "stlex.json",
        name: "stlex/0030 T1 e8ce 4feb",
        exception: "unaligned",
        reason: STREX_ALIGNMENT,
    },
    Override {
        file: "ldrd-immediate.json",
        name: "ldrd-immediate/0031 T1 e8d0 ecff",
        exception: "undef_instr",
        reason: "DDI0553 rB.z §C2.3.2.2.3: P 0 and W 0 is the load-acquire/store-release group, where op 1 and sz 11 \
                 is no instruction, UNDEFINED; both oracles, QEMU's decoders, raise UNALIGNED",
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
    parse(&text).unwrap()
}

/// The vectors of a file's `text`; a format 3 state, initial or final, without all six special-register fields is
/// an error, not a state of an earlier format.
fn parse(text: &str) -> Result<Vec<Vector>, String> {
    let file = serde_json::from_str::<File>(text).map_err(|e| e.to_string())?;
    if file.format >= 3 {
        for v in &file.tests {
            let final_special = match &v.outcome {
                Outcome::Final(f) => f.special.is_some(),
                Outcome::Exception(_) => true,
            };
            if v.initial.special.is_none() || !final_special {
                return Err(format!(
                    "{}: a format 3 state without msp, psp, primask, faultmask, basepri, and control",
                    v.name
                ));
            }
        }
    }
    Ok(file.tests)
}

#[test]
fn a_format_3_state_without_a_special_register_is_an_error() {
    let text = std::fs::read_to_string(directory().join("add-immediate.json")).unwrap();
    assert!(parse(&text).is_ok());
    let initial = text.replacen("\"basepri\":", "\"basepri_\":", 1);
    let err = parse(&initial).err().unwrap();
    assert!(err.contains("add-immediate/0000"), "{err}");
    let at = text.find("\"final\"").unwrap();
    let (head, tail) = text.split_at(at);
    let last = format!(
        "{head}{}",
        tail.replacen("\"control\":", "\"control_\":", 1)
    );
    assert!(parse(&last).is_err());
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

/// Runs every vector of `file` on the translator; fails with the first few divergences.
fn run(file: &str) {
    let vectors = load(file);
    let failures: Vec<String> = vectors
        .iter()
        .filter_map(|v| {
            let overridden = overridden(file, v);
            let outcome = overridden.as_ref().unwrap_or(&v.outcome);
            check(v, outcome).err().map(|e| format!("{}: {e}", v.name))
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

/// The described instruction the tables decode `vector` to, if any.
fn described(vector: &Vector) -> Option<&'static str> {
    let halfwords = halfwords(&vector.insn);
    let found = match Armv8m::length(halfwords[0]) {
        Width::W16 => TABLES.lookup16(halfwords[0]),
        _ => TABLES.lookup32(halfwords[0], *halfwords.get(1)?),
    };
    found.map(|(entry, _)| entry.name())
}

/// Each described instruction but those of [`WITHOUT_VECTORS`] has vectors in the RUN files, counted by the
/// instruction the tables decode each to; the tests of the files run them.
#[test]
fn each_described_instruction_has_vectors() {
    let mut vectors: BTreeMap<&str, usize> = TABLES
        .instructions()
        .iter()
        .map(|entry| (entry.name(), 0))
        .collect();
    for v in RUN.iter().flat_map(|file| load(file)) {
        if let Some(name) = described(&v) {
            *vectors.entry(name).or_default() += 1;
        }
    }
    let without: Vec<&str> = vectors
        .iter()
        .filter(|&(name, &n)| n == 0 && !WITHOUT_VECTORS.iter().any(|(w, _)| w == name))
        .map(|(name, _)| *name)
        .collect();
    assert!(
        without.is_empty(),
        "{without:?} without vectors: {vectors:?}"
    );
}

/// The described instructions the test doesn't require vectors of, each with its reason, agreed by the human. Their
/// unit tests are the translator's runs (translate/runs).
const WITHOUT_VECTORS: [(&str, &str); 1] = [(
    "WFI",
    "no case completes on both oracles: Unicorn completes WFI on its own, QEMU's PE sleeps unless an interrupt is \
     pending, which needs an NVIC write Unicorn doesn't map; format 3 and this runner have no pending interrupt",
)];

/// A run that ends with the PE sleeping hasn't completed: a WFE vector, which starts with the event register set as
/// the oracles' prelude leaves it, fails where the run ignores the register.
#[test]
fn a_run_that_ends_sleeping_has_not_completed() {
    let v = load("wfe.json")
        .into_iter()
        .find(|v| itstate(v.initial.xpsr) == 0)
        .unwrap();
    assert_eq!(verdict(&v, &v.outcome, translator(&v)), Ok(()));
    let mut asleep = core(&v);
    asleep.state.event = 0;
    assert_eq!(
        verdict(&v, &v.outcome, ran(asleep)),
        Err("expected completion, got a sleeping PE".to_owned())
    );
    let undefined = Outcome::Exception("undef_instr".into());
    let mut asleep = core(&v);
    asleep.state.event = 0;
    assert_eq!(
        verdict(&v, &undefined, ran(asleep)),
        Err("expected the exception \"undef_instr\", got a sleeping PE".to_owned())
    );
}

/// A run that ends at a breakpoint reports `bkpt`.
#[test]
fn a_breakpoint_end_reports_bkpt() {
    let state = Armv8mState::default();
    assert_eq!(
        exception(RunEnd::Breakpoint { pc: CODE }, &state),
        Some("bkpt")
    );
    let v = load("bkpt.json").into_iter().next().unwrap();
    assert!(matches!(translator(&v), Ran::Exception("bkpt")));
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
