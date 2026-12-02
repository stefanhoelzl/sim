//! The ISA vector runner (specs/architecture/testing.md "ISA tests: an instruction set and a core"): every stored
//! vector of `tests/vectors/thumb/` (format: tests/vectors/README.md) runs one instruction and gives its stored
//! outcome. One test per file on the translator, each instruction a block of its own; the files this feature doesn't
//! run are listed with their reasons, and a test checks that every file of the directory is run or skipped. Each
//! described instruction has vectors, but those listed without. Unit tests, counted for coverage.
//!
//! The memory is the oracles' (crates/sim-vectors/src/oracle.rs `layout`): RAM `0x1000_0000..0x1040_0000`, all zero
//! but the vector's blocks, read-write except the code window `0x1010_0000 + 128K`, read-only, since code runs only
//! from read-only regions. Thread mode; a vector of format A (`.txt`) sets CONTROL, PRIMASK, FAULTMASK, BASEPRI, and
//! both stack pointers and compares them after the instruction, a JSON file of format 2 runs privileged on the main
//! stack with them 0. The oracles run in Secure state; with no Security Extension the PE is Non-secure, which the
//! generator's rules keep apart (an `_NS` register is UNPREDICTABLE to MRS and MSR).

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
/// instruction and the undefined words (format A), and the NOCP vectors of an FPU-less core (format 2).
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
    adc_immediate => "adc-immediate.txt",
    adc_register => "adc-register.txt",
    add_immediate => "add-immediate.txt",
    add_register => "add-register.txt",
    add_sp_plus_immediate => "add-sp-plus-immediate.txt",
    add_sp_plus_register => "add-sp-plus-register.txt",
    adr => "adr.txt",
    and_immediate => "and-immediate.txt",
    and_register => "and-register.txt",
    b => "b.txt",
    bfc => "bfc.txt",
    bfi => "bfi.txt",
    bic_immediate => "bic-immediate.txt",
    bic_register => "bic-register.txt",
    bkpt => "bkpt.txt",
    bl => "bl.txt",
    blx_blxns => "blx-blxns.txt",
    bx_bxns => "bx-bxns.txt",
    cbnz_cbz => "cbnz-cbz.txt",
    clrex => "clrex.txt",
    clz => "clz.txt",
    cmn_immediate => "cmn-immediate.txt",
    cmn_register => "cmn-register.txt",
    cmp_immediate => "cmp-immediate.txt",
    cmp_register => "cmp-register.txt",
    cps => "cps.txt",
    csdb => "csdb.txt",
    dmb => "dmb.txt",
    dsb => "dsb.txt",
    eor_immediate => "eor-immediate.txt",
    eor_register => "eor-register.txt",
    fp_nocp => "fp_nocp.json",
    fp_nocp2 => "fp_nocp2.json",
    isb => "isb.txt",
    it => "it.txt",
    lda => "lda.txt",
    ldab => "ldab.txt",
    ldaex => "ldaex.txt",
    ldaexb => "ldaexb.txt",
    ldaexh => "ldaexh.txt",
    ldah => "ldah.txt",
    ldm_ldmia_ldmfd => "ldm-ldmia-ldmfd.txt",
    ldmdb_ldmea => "ldmdb-ldmea.txt",
    ldr_immediate => "ldr-immediate.txt",
    ldr_literal => "ldr-literal.txt",
    ldr_register => "ldr-register.txt",
    ldrb_immediate => "ldrb-immediate.txt",
    ldrb_literal => "ldrb-literal.txt",
    ldrb_register => "ldrb-register.txt",
    ldrbt => "ldrbt.txt",
    ldrd_immediate => "ldrd-immediate.txt",
    ldrd_literal => "ldrd-literal.txt",
    ldrex => "ldrex.txt",
    ldrexb => "ldrexb.txt",
    ldrexh => "ldrexh.txt",
    ldrh_immediate => "ldrh-immediate.txt",
    ldrh_literal => "ldrh-literal.txt",
    ldrh_register => "ldrh-register.txt",
    ldrht => "ldrht.txt",
    ldrsb_immediate => "ldrsb-immediate.txt",
    ldrsb_literal => "ldrsb-literal.txt",
    ldrsb_register => "ldrsb-register.txt",
    ldrsbt => "ldrsbt.txt",
    ldrsh_immediate => "ldrsh-immediate.txt",
    ldrsh_literal => "ldrsh-literal.txt",
    ldrsh_register => "ldrsh-register.txt",
    ldrsht => "ldrsht.txt",
    ldrt => "ldrt.txt",
    mla => "mla.txt",
    mls => "mls.txt",
    mov_immediate => "mov-immediate.txt",
    mov_movs_register_shifted_register => "mov-movs-register-shifted-register.txt",
    mov_register => "mov-register.txt",
    movt => "movt.txt",
    mrs => "mrs.txt",
    msr_register => "msr-register.txt",
    mul => "mul.txt",
    mvn_immediate => "mvn-immediate.txt",
    mvn_register => "mvn-register.txt",
    nocp => "nocp.txt",
    nop => "nop.txt",
    orn_immediate => "orn-immediate.txt",
    orn_register => "orn-register.txt",
    orr_immediate => "orr-immediate.txt",
    orr_register => "orr-register.txt",
    pkhbt_pkhtb => "pkhbt-pkhtb.txt",
    pld_literal => "pld-literal.txt",
    pld_pldw_immediate => "pld-pldw-immediate.txt",
    pld_pldw_register => "pld-pldw-register.txt",
    pli_immediate_literal => "pli-immediate-literal.txt",
    pli_register => "pli-register.txt",
    pssbb => "pssbb.txt",
    qadd => "qadd.txt",
    qadd16 => "qadd16.txt",
    qadd8 => "qadd8.txt",
    qasx => "qasx.txt",
    qdadd => "qdadd.txt",
    qdsub => "qdsub.txt",
    qsax => "qsax.txt",
    qsub => "qsub.txt",
    qsub16 => "qsub16.txt",
    qsub8 => "qsub8.txt",
    rbit => "rbit.txt",
    reserved_hint => "reserved-hint.txt",
    rev => "rev.txt",
    rev16 => "rev16.txt",
    revsh => "revsh.txt",
    rsb_immediate => "rsb-immediate.txt",
    rsb_register => "rsb-register.txt",
    sadd16 => "sadd16.txt",
    sadd8 => "sadd8.txt",
    sasx => "sasx.txt",
    sbc_immediate => "sbc-immediate.txt",
    sbc_register => "sbc-register.txt",
    sbfx => "sbfx.txt",
    sdiv => "sdiv.txt",
    sel => "sel.txt",
    sev => "sev.txt",
    shadd16 => "shadd16.txt",
    shadd8 => "shadd8.txt",
    shasx => "shasx.txt",
    shsax => "shsax.txt",
    shsub16 => "shsub16.txt",
    shsub8 => "shsub8.txt",
    smlabb_smlabt_smlatb_smlatt => "smlabb-smlabt-smlatb-smlatt.txt",
    smlad_smladx => "smlad-smladx.txt",
    smlal => "smlal.txt",
    smlalbb_smlalbt_smlaltb_smlaltt => "smlalbb-smlalbt-smlaltb-smlaltt.txt",
    smlald_smlaldx => "smlald-smlaldx.txt",
    smlawb_smlawt => "smlawb-smlawt.txt",
    smlsd_smlsdx => "smlsd-smlsdx.txt",
    smlsld_smlsldx => "smlsld-smlsldx.txt",
    smmla_smmlar => "smmla-smmlar.txt",
    smmls_smmlsr => "smmls-smmlsr.txt",
    smmul_smmulr => "smmul-smmulr.txt",
    smuad_smuadx => "smuad-smuadx.txt",
    smulbb_smulbt_smultb_smultt => "smulbb-smulbt-smultb-smultt.txt",
    smull => "smull.txt",
    smulwb_smulwt => "smulwb-smulwt.txt",
    smusd_smusdx => "smusd-smusdx.txt",
    ssat => "ssat.txt",
    ssat16 => "ssat16.txt",
    ssax => "ssax.txt",
    ssbb => "ssbb.txt",
    ssub16 => "ssub16.txt",
    ssub8 => "ssub8.txt",
    stl => "stl.txt",
    stlb => "stlb.txt",
    stlex => "stlex.txt",
    stlexb => "stlexb.txt",
    stlexh => "stlexh.txt",
    stlh => "stlh.txt",
    stm_stmia_stmea => "stm-stmia-stmea.txt",
    stmdb_stmfd => "stmdb-stmfd.txt",
    str_immediate => "str-immediate.txt",
    str_register => "str-register.txt",
    strb_immediate => "strb-immediate.txt",
    strb_register => "strb-register.txt",
    strbt => "strbt.txt",
    strd_immediate => "strd-immediate.txt",
    strex => "strex.txt",
    strexb => "strexb.txt",
    strexh => "strexh.txt",
    strh_immediate => "strh-immediate.txt",
    strh_register => "strh-register.txt",
    strht => "strht.txt",
    strt => "strt.txt",
    sub_immediate => "sub-immediate.txt",
    sub_register => "sub-register.txt",
    sub_sp_minus_immediate => "sub-sp-minus-immediate.txt",
    sub_sp_minus_register => "sub-sp-minus-register.txt",
    svc => "svc.txt",
    sxtab => "sxtab.txt",
    sxtab16 => "sxtab16.txt",
    sxtah => "sxtah.txt",
    sxtb => "sxtb.txt",
    sxtb16 => "sxtb16.txt",
    sxth => "sxth.txt",
    tbb_tbh => "tbb-tbh.txt",
    teq_immediate => "teq-immediate.txt",
    teq_register => "teq-register.txt",
    tst_immediate => "tst-immediate.txt",
    tst_register => "tst-register.txt",
    uadd16 => "uadd16.txt",
    uadd8 => "uadd8.txt",
    uasx => "uasx.txt",
    ubfx => "ubfx.txt",
    udf => "udf.txt",
    udiv => "udiv.txt",
    uhadd16 => "uhadd16.txt",
    uhadd8 => "uhadd8.txt",
    uhasx => "uhasx.txt",
    uhsax => "uhsax.txt",
    uhsub16 => "uhsub16.txt",
    uhsub8 => "uhsub8.txt",
    umaal => "umaal.txt",
    umlal => "umlal.txt",
    umull => "umull.txt",
    undefined => "undefined.txt",
    uqadd16 => "uqadd16.txt",
    uqadd8 => "uqadd8.txt",
    uqasx => "uqasx.txt",
    uqsax => "uqsax.txt",
    uqsub16 => "uqsub16.txt",
    uqsub8 => "uqsub8.txt",
    usad8 => "usad8.txt",
    usada8 => "usada8.txt",
    usat => "usat.txt",
    usat16 => "usat16.txt",
    usax => "usax.txt",
    usub16 => "usub16.txt",
    usub8 => "usub8.txt",
    uxtab => "uxtab.txt",
    uxtab16 => "uxtab16.txt",
    uxtah => "uxtah.txt",
    uxtb => "uxtb.txt",
    uxtb16 => "uxtb16.txt",
    uxth => "uxth.txt",
    wfe => "wfe.txt",
    r#yield => "yield.txt",
}

/// A JSON file of format 2.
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

/// The state before the instruction; a format 2 file's `fp` and `fixed` don't matter to an FPU-less core. Format A
/// adds the special registers and both stack pointers; a file of format 2 has CONTROL, the masks, and the inactive
/// stack pointer 0.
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

/// The special registers and both stack pointers of a format A state.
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

/// Whether `text` is lower-case hex digits only: no sign, no upper case.
fn lower_hex(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The `N` hex numbers of a field of format A, in lower case.
fn numbers<const N: usize>(text: &str) -> Result<[u32; N], String> {
    let values: Result<Vec<u32>, String> = text
        .split(' ')
        .map(|n| {
            if !lower_hex(n) {
                return Err(format!("{n:?}: not lower-case hex"));
            }
            u32::from_str_radix(n, 16).map_err(|e| format!("{n:?}: {e}"))
        })
        .collect();
    values?
        .try_into()
        .map_err(|v: Vec<u32>| format!("{} numbers, not {N}", v.len()))
}

/// A block `<addr>:<bytes>` of format A.
fn block(text: &str) -> Result<Block, String> {
    let (addr, data) = text
        .split_once(':')
        .ok_or(format!("{text:?}: no address"))?;
    let [addr] = numbers::<1>(addr)?;
    if data.len() % 2 != 0 || !lower_hex(data) {
        return Err(format!("{data:?}: not bytes in hex"));
    }
    Ok(Block {
        addr,
        data: data.into(),
    })
}

/// The vector of a line of format A of the class `slug` (tests/vectors/README.md): its name `<slug>/<encoding> <row>`.
fn line(slug: &str, text: &str) -> Result<Vector, String> {
    let fields: Vec<&str> = text.split('|').collect();
    let [name, insn, regs, special, mem, exclusive, end, ..] = fields[..] else {
        return Err(format!("{} fields, not 7 or more", fields.len()));
    };
    let [xpsr, msp, psp, primask, faultmask, basepri, control] = numbers::<7>(special)?;
    let special = Special {
        msp,
        psp,
        primask,
        faultmask,
        basepri,
        control,
    };
    let initial = Initial {
        regs: numbers::<16>(regs)?,
        xpsr,
        special: Some(special),
        mem: mem
            .split(' ')
            .filter(|b| !b.is_empty())
            .map(block)
            .collect::<Result<_, _>>()?,
        exclusive: (!exclusive.is_empty()).then(|| exclusive.into()),
    };
    // R13 is the stack pointer CONTROL.SPSEL selects, as the generator's reader has it.
    let selected = if control & 2 == 0 { msp } else { psp };
    if initial.regs[13] != selected {
        return Err("r13 isn't the stack pointer CONTROL.SPSEL selects".into());
    }
    let outcome = outcome(end, &initial, insn)?;
    ruled(&fields[7..], &initial, insn)?;
    Ok(Vector {
        name: format!("{slug}/{name}"),
        insn: insn.into(),
        initial,
        outcome,
    })
}

/// Checks the fields after the outcome: none, or the rule and at least one `<oracle>=<outcome>`; the runner compares
/// the stored outcome only.
fn ruled(fields: &[&str], initial: &Initial, insn: &str) -> Result<(), String> {
    let [_, others @ ..] = fields else {
        return Ok(());
    };
    if others.is_empty() {
        return Err("a rule without the others' outcomes".into());
    }
    for other in others {
        let (_, o) = other
            .split_once('=')
            .ok_or(format!("{other:?}: no oracle"))?;
        outcome(o, initial, insn)?;
    }
    Ok(())
}

/// The outcome of `insn` from `initial` of its text in format A: `!<exception>`, or the changes of the state, each
/// named once but `w`.
fn outcome(text: &str, initial: &Initial, insn: &str) -> Result<Outcome, String> {
    if let Some(name) = text.strip_prefix('!') {
        let kind = match name.strip_prefix("other:") {
            Some(other) => serde_json::json!({ "other": other }),
            None => name.into(),
        };
        return Ok(Outcome::Exception(kind));
    }
    let size = u32::try_from(instruction(insn).len()).unwrap();
    let mut end = Final {
        regs: initial.regs,
        xpsr: initial.xpsr,
        special: initial.special,
        writes: Vec::new(),
    };
    end.regs[15] = initial.regs[15].wrapping_add(size);
    let mut named = Vec::new();
    for change in text.split(' ').filter(|c| !c.is_empty()) {
        let (name, value) = change
            .split_once('=')
            .ok_or(format!("{change:?}: no value"))?;
        if name != "w" && named.contains(&name) {
            return Err(format!("{name} named twice"));
        }
        named.push(name);
        if name == "w" {
            end.writes.push(block(value)?);
            continue;
        }
        let [v] = numbers::<1>(value)?;
        let special = end.special.as_mut().unwrap();
        *match name {
            "pc" => &mut end.regs[15],
            "xpsr" => &mut end.xpsr,
            "msp" => &mut special.msp,
            "psp" => &mut special.psp,
            "primask" => &mut special.primask,
            "faultmask" => &mut special.faultmask,
            "basepri" => &mut special.basepri,
            "control" => &mut special.control,
            r => {
                // Decimal, as written: no sign, no leading zero.
                let n = r
                    .strip_prefix('r')
                    .and_then(|n| n.parse::<usize>().ok().filter(|k| k.to_string() == n));
                &mut end.regs[n
                    .filter(|&n| n < 15)
                    .ok_or(format!("{change:?}: no such register"))?]
            }
        } = v;
    }
    Ok(Outcome::Final(end))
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

fn load(file: &str) -> Vec<Vector> {
    let text = std::fs::read_to_string(directory().join(file)).unwrap();
    parse(file, &text).unwrap()
}

/// The vectors of the text of `file`: a JSON file of format 2, else format A, whose first line is its header.
fn parse(file: &str, text: &str) -> Result<Vec<Vector>, String> {
    if std::path::Path::new(file)
        .extension()
        .is_some_and(|x| x == "json")
    {
        let file = serde_json::from_str::<File>(text).map_err(|e| e.to_string())?;
        return Ok(file.tests);
    }
    let slug = file.trim_end_matches(".txt");
    let mut lines = text.lines();
    let header = lines.next().unwrap_or_default();
    if !header.starts_with("A|") {
        return Err(format!("{file}: not format A: {header:?}"));
    }
    (2..)
        .zip(lines)
        .map(|(n, l)| line(slug, l).map_err(|e| format!("{file} line {n}: {e}")))
        .collect()
}

/// Two vectors of format A: a completion with a monitor, a block, and changes, and a ruled exception.
const TEXT: &str = "A|ADD (immediate)|armv8m.main+dsp|unicorn qemu\n\
    T3 0c5|f102 0301|0 1 2 3 4 5 6 7 8 9 a b c 10300ff0 e 10102000|1000000 10300ff0 10300c00 0 0 20 0|\
    10200000:78563412|10200000:4|r3=2 xpsr=81000000 basepri=40 w=10200001:aa\n\
    T3 0c6|f102 0301|0 0 0 0 0 0 0 0 0 0 0 0 0 10300c00 0 10102002|1000000 10300ff0 10300c00 1 0 0 3|||\
    !undef_instr|a rule|unicorn=";

/// A line of format A gives the state and the outcome its fields hold.
#[test]
fn a_line_of_format_a_is_read_as_the_readme_says() {
    let vectors = parse("add-immediate.txt", TEXT).unwrap();
    let v = &vectors[0];
    assert_eq!(v.name, "add-immediate/T3 0c5");
    assert_eq!(v.initial.regs[13], 0x1030_0FF0);
    assert_eq!(v.initial.special.unwrap().basepri, 0x20);
    assert_eq!(v.initial.mem[0].data, "78563412");
    assert!(v.initial.exclusive.is_some() && vectors[1].initial.exclusive.is_none());
    let Outcome::Final(end) = &v.outcome else {
        panic!("a completion")
    };
    assert_eq!((end.regs[3], end.regs[15]), (2, 0x1010_2004));
    assert_eq!(
        (end.xpsr, end.special.unwrap().basepri),
        (0x8100_0000, 0x40)
    );
    assert_eq!(end.writes[0].addr, 0x1020_0001);
    let Outcome::Exception(kind) = &vectors[1].outcome else {
        panic!("an exception")
    };
    assert_eq!(kind.as_str(), Some("undef_instr"));
}

/// A malformed line of format A is an error with its line's number, as is a file of another format.
#[test]
fn a_malformed_line_of_format_a_is_an_error() {
    let text = TEXT;
    for bad in [
        text.replacen("|0 1 2 3 4", "|0 1 2 3", 1),
        text.replacen("r3=2", "r15=2", 1),
        text.replacen("w=10200001:aa", "w=10200001:a", 1),
        text.replacen("T3 0c6|f102 0301|", "", 1),
        text.replacen("r3=2", "r3=2 r3=5", 1),
        text.replacen("|unicorn=", "", 1),
        text.replacen("unicorn=", "unicorn", 1),
        text.replacen("|unicorn=", "|unicorn=|qemu=r1=x", 1),
        text.replacen("r3=2", "r3=2 r+3=5", 1),
        text.replacen("r3=2", "r3=2 r03=5", 1),
        text.replacen("r3=2", "r3=+2", 1),
        text.replacen("r3=2", "r3=A", 1),
        text.replacen("10200000:78563412", "10200000:785634AB", 1),
        text.replacen(
            "|1000000 10300ff0 10300c00 0 0 20 0|",
            "|1000000 10300ff0 10300c00 0 0 20 2|",
            1,
        ),
    ] {
        assert!(parse("add-immediate.txt", &bad).is_err(), "{bad}");
    }
    let err = parse(
        "add-immediate.txt",
        &text.replacen("c 10300ff0", "c 1030xff0", 1),
    );
    assert!(err.err().unwrap().contains("line 2"));
    assert!(parse("add-immediate.txt", "{\"format\":3}").is_err());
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
            check(v, &v.outcome)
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
     pending, which needs an NVIC write Unicorn doesn't map; format A and this runner have no pending interrupt",
)];

/// A run that ends with the PE sleeping hasn't completed: a WFE vector, which starts with the event register set as
/// the oracles' prelude leaves it, fails where the run ignores the register.
#[test]
fn a_run_that_ends_sleeping_has_not_completed() {
    let v = load("wfe.txt")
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
    let v = load("bkpt.txt").into_iter().next().unwrap();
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
