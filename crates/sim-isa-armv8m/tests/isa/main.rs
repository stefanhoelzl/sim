//! The ISA vector runner (specs/architecture/testing.md "ISA tests: an instruction set and a core"): every stored
//! vector of `tests/vectors/thumb/` (format: tests/vectors/README.md) runs one instruction and gives its stored
//! outcome. One test per file and encoding on the translator (a file of format 2: per file), each instruction a block
//! of its own; each test has vectors, and each vector of format A decodes to its file's instruction and the test's
//! encoding. The files this feature doesn't run are listed with their reasons, and tests check that every file of the
//! directory is run or skipped and that every encoding of a file has its test. Unit tests, counted for coverage.
//!
//! A test's vectors share one memory: after a run, the bytes the vector's blocks, instruction, and outcome named are
//! zero again before the next vector's are written, which costs a vector its bytes rather than the whole memory; and one
//! translator, flushed before each vector, so that no block of the last vector runs in its place.
//!
//! The memory of format A is the oracles' windows (crates/sim-vectors/src/oracle.rs `layout`), all zero but the
//! vector's blocks: the code window `0x2000_0000 + 128K`, read-only, since code runs only from read-only regions, the
//! data window `0x2800_0000 + 12K` and the stack window `0x2800_3000 + 4K`, read-write, the rest unmapped. A JSON file of
//! format 2 keeps the AN505 map its generator had: RAM `0x1000_0000..0x1040_0000`, read-write but the code window
//! `0x1010_0000 + 128K`, read-only. Thread mode; a vector of format A (`.txt`) sets CONTROL, PRIMASK, FAULTMASK,
//! BASEPRI, and both stack pointers and compares them after the instruction, a JSON file of format 2 runs privileged on
//! the main stack with them 0. QEMU runs the cases of format A in Non-secure state and Unicorn in Secure state; with no
//! Security Extension the PE is Non-secure, which the generator's rules keep apart (an `_NS` register is UNPREDICTABLE
//! to MRS and MSR).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a vector file that fails to read or parse fails its test"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

use core::num::NonZeroUsize;
use std::collections::BTreeSet;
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

/// The windows of format A: code, data, and stack.
const CODE: u32 = 0x2000_0000;
const CODE_SIZE: u32 = 0x2_0000;
const DATA: u32 = 0x2800_0000;
const DATA_SIZE: u32 = 0x3000;
const STACK: u32 = 0x2800_3000;
const STACK_SIZE: u32 = 0x1000;
/// The AN505 map of format 2: its RAM and, inside it, its code window.
const AN505_RAM: u32 = 0x1000_0000;
const AN505_RAM_END: u32 = 0x1040_0000;
const AN505_CODE: u32 = 0x1010_0000;
const AN505_CODE_END: u32 = AN505_CODE + 0x2_0000;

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

/// The files this feature runs, [`RUN`]: a file per described instruction and the undefined words (format A), each
/// with a test per encoding that runs its vectors of that encoding (`str_immediate::t4`), and the NOCP vectors of an
/// FPU-less core (format 2), each file with a test of its own.
macro_rules! run_files {
    (
        text { $($test:ident => $file:literal [$($encoding:ident),+],)* }
        json { $($json:ident => $json_file:literal,)* }
    ) => {
        /// The files this feature runs, each file of format A with its encodings, in lower case.
        const RUN: &[(&str, &[&str])] = &[
            $(($file, &[$(stringify!($encoding)),+]),)*
            $(($json_file, &[]),)*
        ];

        $(
            mod $test {
                $(
                    #[test]
                    fn $encoding() {
                        super::run($file, Some(stringify!($encoding)));
                    }
                )+
            }
        )*

        $(
            #[test]
            fn $json() {
                run($json_file, None);
            }
        )*
    };
}

run_files! {
    text {
        adc_immediate => "adc-immediate.txt" [t1],
        adc_register => "adc-register.txt" [t1, t2],
        add_immediate => "add-immediate.txt" [t1, t2, t3, t4],
        add_register => "add-register.txt" [t1, t2, t3],
        add_sp_plus_immediate => "add-sp-plus-immediate.txt" [t1, t2, t3, t4],
        add_sp_plus_register => "add-sp-plus-register.txt" [t1, t2, t3],
        adr => "adr.txt" [t1, t2, t3],
        and_immediate => "and-immediate.txt" [t1],
        and_register => "and-register.txt" [t1, t2],
        b => "b.txt" [t1, t2, t3, t4],
        bfc => "bfc.txt" [t1],
        bfi => "bfi.txt" [t1],
        bic_immediate => "bic-immediate.txt" [t1],
        bic_register => "bic-register.txt" [t1, t2],
        bkpt => "bkpt.txt" [t1],
        bl => "bl.txt" [t1],
        blx_blxns => "blx-blxns.txt" [t1],
        bx_bxns => "bx-bxns.txt" [t1],
        cbnz_cbz => "cbnz-cbz.txt" [t1],
        clrex => "clrex.txt" [t1],
        clz => "clz.txt" [t1],
        cmn_immediate => "cmn-immediate.txt" [t1],
        cmn_register => "cmn-register.txt" [t1, t2],
        cmp_immediate => "cmp-immediate.txt" [t1, t2],
        cmp_register => "cmp-register.txt" [t1, t2, t3],
        cps => "cps.txt" [t1],
        csdb => "csdb.txt" [t1],
        dmb => "dmb.txt" [t1],
        dsb => "dsb.txt" [t1],
        eor_immediate => "eor-immediate.txt" [t1],
        eor_register => "eor-register.txt" [t1, t2],
        isb => "isb.txt" [t1],
        it => "it.txt" [t1],
        lda => "lda.txt" [t1],
        ldab => "ldab.txt" [t1],
        ldaex => "ldaex.txt" [t1],
        ldaexb => "ldaexb.txt" [t1],
        ldaexh => "ldaexh.txt" [t1],
        ldah => "ldah.txt" [t1],
        ldm_ldmia_ldmfd => "ldm-ldmia-ldmfd.txt" [t1, t2, t3],
        ldmdb_ldmea => "ldmdb-ldmea.txt" [t1],
        ldr_immediate => "ldr-immediate.txt" [t1, t2, t3, t4],
        ldr_literal => "ldr-literal.txt" [t1, t2],
        ldr_register => "ldr-register.txt" [t1, t2],
        ldrb_immediate => "ldrb-immediate.txt" [t1, t2, t3],
        ldrb_literal => "ldrb-literal.txt" [t1],
        ldrb_register => "ldrb-register.txt" [t1, t2],
        ldrbt => "ldrbt.txt" [t1],
        ldrd_immediate => "ldrd-immediate.txt" [t1],
        ldrd_literal => "ldrd-literal.txt" [t1],
        ldrex => "ldrex.txt" [t1],
        ldrexb => "ldrexb.txt" [t1],
        ldrexh => "ldrexh.txt" [t1],
        ldrh_immediate => "ldrh-immediate.txt" [t1, t2, t3],
        ldrh_literal => "ldrh-literal.txt" [t1],
        ldrh_register => "ldrh-register.txt" [t1, t2],
        ldrht => "ldrht.txt" [t1],
        ldrsb_immediate => "ldrsb-immediate.txt" [t1, t2],
        ldrsb_literal => "ldrsb-literal.txt" [t1],
        ldrsb_register => "ldrsb-register.txt" [t1, t2],
        ldrsbt => "ldrsbt.txt" [t1],
        ldrsh_immediate => "ldrsh-immediate.txt" [t1, t2],
        ldrsh_literal => "ldrsh-literal.txt" [t1],
        ldrsh_register => "ldrsh-register.txt" [t1, t2],
        ldrsht => "ldrsht.txt" [t1],
        ldrt => "ldrt.txt" [t1],
        mla => "mla.txt" [t1],
        mls => "mls.txt" [t1],
        mov_immediate => "mov-immediate.txt" [t1, t2, t3],
        mov_movs_register_shifted_register => "mov-movs-register-shifted-register.txt" [t1, t2],
        mov_register => "mov-register.txt" [t1, t2, t3],
        movt => "movt.txt" [t1],
        mrs => "mrs.txt" [t1],
        msr_register => "msr-register.txt" [t1],
        mul => "mul.txt" [t1, t2],
        mvn_immediate => "mvn-immediate.txt" [t1],
        mvn_register => "mvn-register.txt" [t1, t2],
        nocp => "nocp.txt" [t1, t2],
        nop => "nop.txt" [t1, t2],
        orn_immediate => "orn-immediate.txt" [t1],
        orn_register => "orn-register.txt" [t1],
        orr_immediate => "orr-immediate.txt" [t1],
        orr_register => "orr-register.txt" [t1, t2],
        pkhbt_pkhtb => "pkhbt-pkhtb.txt" [t1],
        pld_literal => "pld-literal.txt" [t1],
        pld_pldw_immediate => "pld-pldw-immediate.txt" [t1, t2],
        pld_pldw_register => "pld-pldw-register.txt" [t1],
        pli_immediate_literal => "pli-immediate-literal.txt" [t1, t2, t3],
        pli_register => "pli-register.txt" [t1],
        pssbb => "pssbb.txt" [t1],
        qadd => "qadd.txt" [t1],
        qadd16 => "qadd16.txt" [t1],
        qadd8 => "qadd8.txt" [t1],
        qasx => "qasx.txt" [t1],
        qdadd => "qdadd.txt" [t1],
        qdsub => "qdsub.txt" [t1],
        qsax => "qsax.txt" [t1],
        qsub => "qsub.txt" [t1],
        qsub16 => "qsub16.txt" [t1],
        qsub8 => "qsub8.txt" [t1],
        rbit => "rbit.txt" [t1],
        reserved_hint => "reserved-hint.txt" [literal, negative, positive, register, t1, t2],
        rev => "rev.txt" [t1, t2],
        rev16 => "rev16.txt" [t1, t2],
        revsh => "revsh.txt" [t1, t2],
        rsb_immediate => "rsb-immediate.txt" [t1, t2],
        rsb_register => "rsb-register.txt" [t1],
        sadd16 => "sadd16.txt" [t1],
        sadd8 => "sadd8.txt" [t1],
        sasx => "sasx.txt" [t1],
        sbc_immediate => "sbc-immediate.txt" [t1],
        sbc_register => "sbc-register.txt" [t1, t2],
        sbfx => "sbfx.txt" [t1],
        sdiv => "sdiv.txt" [t1],
        sel => "sel.txt" [t1],
        sev => "sev.txt" [t1, t2],
        shadd16 => "shadd16.txt" [t1],
        shadd8 => "shadd8.txt" [t1],
        shasx => "shasx.txt" [t1],
        shsax => "shsax.txt" [t1],
        shsub16 => "shsub16.txt" [t1],
        shsub8 => "shsub8.txt" [t1],
        smlabb_smlabt_smlatb_smlatt => "smlabb-smlabt-smlatb-smlatt.txt" [t1],
        smlad_smladx => "smlad-smladx.txt" [t1],
        smlal => "smlal.txt" [t1],
        smlalbb_smlalbt_smlaltb_smlaltt => "smlalbb-smlalbt-smlaltb-smlaltt.txt" [t1],
        smlald_smlaldx => "smlald-smlaldx.txt" [t1],
        smlawb_smlawt => "smlawb-smlawt.txt" [t1],
        smlsd_smlsdx => "smlsd-smlsdx.txt" [t1],
        smlsld_smlsldx => "smlsld-smlsldx.txt" [t1],
        smmla_smmlar => "smmla-smmlar.txt" [t1],
        smmls_smmlsr => "smmls-smmlsr.txt" [t1],
        smmul_smmulr => "smmul-smmulr.txt" [t1],
        smuad_smuadx => "smuad-smuadx.txt" [t1],
        smulbb_smulbt_smultb_smultt => "smulbb-smulbt-smultb-smultt.txt" [t1],
        smull => "smull.txt" [t1],
        smulwb_smulwt => "smulwb-smulwt.txt" [t1],
        smusd_smusdx => "smusd-smusdx.txt" [t1],
        ssat => "ssat.txt" [t1],
        ssat16 => "ssat16.txt" [t1],
        ssax => "ssax.txt" [t1],
        ssbb => "ssbb.txt" [t1],
        ssub16 => "ssub16.txt" [t1],
        ssub8 => "ssub8.txt" [t1],
        stl => "stl.txt" [t1],
        stlb => "stlb.txt" [t1],
        stlex => "stlex.txt" [t1],
        stlexb => "stlexb.txt" [t1],
        stlexh => "stlexh.txt" [t1],
        stlh => "stlh.txt" [t1],
        stm_stmia_stmea => "stm-stmia-stmea.txt" [t1, t2],
        stmdb_stmfd => "stmdb-stmfd.txt" [t1, t2],
        str_immediate => "str-immediate.txt" [t1, t2, t3, t4],
        str_register => "str-register.txt" [t1, t2],
        strb_immediate => "strb-immediate.txt" [t1, t2, t3],
        strb_register => "strb-register.txt" [t1, t2],
        strbt => "strbt.txt" [t1],
        strd_immediate => "strd-immediate.txt" [t1],
        strex => "strex.txt" [t1],
        strexb => "strexb.txt" [t1],
        strexh => "strexh.txt" [t1],
        strh_immediate => "strh-immediate.txt" [t1, t2, t3],
        strh_register => "strh-register.txt" [t1, t2],
        strht => "strht.txt" [t1],
        strt => "strt.txt" [t1],
        sub_immediate => "sub-immediate.txt" [t1, t2, t3, t4],
        sub_register => "sub-register.txt" [t1, t2],
        sub_sp_minus_immediate => "sub-sp-minus-immediate.txt" [t1, t2, t3],
        sub_sp_minus_register => "sub-sp-minus-register.txt" [t1],
        svc => "svc.txt" [t1],
        sxtab => "sxtab.txt" [t1],
        sxtab16 => "sxtab16.txt" [t1],
        sxtah => "sxtah.txt" [t1],
        sxtb => "sxtb.txt" [t1, t2],
        sxtb16 => "sxtb16.txt" [t1],
        sxth => "sxth.txt" [t1, t2],
        tbb_tbh => "tbb-tbh.txt" [t1],
        teq_immediate => "teq-immediate.txt" [t1],
        teq_register => "teq-register.txt" [t1],
        tst_immediate => "tst-immediate.txt" [t1],
        tst_register => "tst-register.txt" [t1, t2],
        uadd16 => "uadd16.txt" [t1],
        uadd8 => "uadd8.txt" [t1],
        uasx => "uasx.txt" [t1],
        ubfx => "ubfx.txt" [t1],
        udf => "udf.txt" [t1, t2],
        udiv => "udiv.txt" [t1],
        uhadd16 => "uhadd16.txt" [t1],
        uhadd8 => "uhadd8.txt" [t1],
        uhasx => "uhasx.txt" [t1],
        uhsax => "uhsax.txt" [t1],
        uhsub16 => "uhsub16.txt" [t1],
        uhsub8 => "uhsub8.txt" [t1],
        umaal => "umaal.txt" [t1],
        umlal => "umlal.txt" [t1],
        umull => "umull.txt" [t1],
        undefined => "undefined.txt" [t16, t32],
        uqadd16 => "uqadd16.txt" [t1],
        uqadd8 => "uqadd8.txt" [t1],
        uqasx => "uqasx.txt" [t1],
        uqsax => "uqsax.txt" [t1],
        uqsub16 => "uqsub16.txt" [t1],
        uqsub8 => "uqsub8.txt" [t1],
        usad8 => "usad8.txt" [t1],
        usada8 => "usada8.txt" [t1],
        usat => "usat.txt" [t1],
        usat16 => "usat16.txt" [t1],
        usax => "usax.txt" [t1],
        usub16 => "usub16.txt" [t1],
        usub8 => "usub8.txt" [t1],
        uxtab => "uxtab.txt" [t1],
        uxtab16 => "uxtab16.txt" [t1],
        uxtah => "uxtah.txt" [t1],
        uxtb => "uxtb.txt" [t1, t2],
        uxtb16 => "uxtb16.txt" [t1],
        uxth => "uxth.txt" [t1, t2],
        wfe => "wfe.txt" [t1, t2],
        r#yield => "yield.txt" [t1, t2],
    }
    json {
        fp_nocp => "fp_nocp.json",
        fp_nocp2 => "fp_nocp2.json",
    }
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

/// The fields of a line of format A, in order.
fn fields(text: &str) -> core::str::Split<'_, char> {
    text.split('|')
}

/// The encoding of a line of format A, the first word of its first field, in lower case.
fn encoding(text: &str) -> String {
    let name = fields(text).next().unwrap_or_default();
    name.split(' ').next().unwrap_or_default().to_lowercase()
}

/// The vector of a line of format A of the class `slug` (tests/vectors/README.md): its name `<slug>/<encoding> <row>`.
fn line(slug: &str, text: &str) -> Result<Vector, String> {
    let fields: Vec<&str> = fields(text).collect();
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

/// The memory of format A is the oracles' windows to the byte (crates/sim-vectors/src/oracle.rs `layout`): the code
/// window's 128 KiB from `0x2000_0000`, read-only, the data window's 12 KiB from `0x2800_0000` and the stack window's
/// 4 KiB after it, read-write; nothing mapped around them. Format 2 keeps the AN505 map: the RAM's 4 MiB from
/// `0x1000_0000`, read-write but the code window's 128 KiB from `0x1010_0000`, read-only; nothing mapped on either side.
#[test]
fn the_memory_is_the_oracles_layout() {
    let check = |mut space: AddressSpace, cases: &[(u32, Result<(), FaultKind>)]| {
        for &(addr, access) in cases {
            let wrote = space
                .write(addr, Width::W8, 1, Align::Any)
                .map_err(|f| f.kind);
            assert_eq!(wrote, access, "{addr:#010x}");
        }
    };
    check(
        zeros(),
        &[
            (0x1FFF_FFFF, Err(FaultKind::Unmapped)),
            (0x2000_0000, Err(FaultKind::ReadOnly)),
            (0x2001_FFFF, Err(FaultKind::ReadOnly)),
            (0x2002_0000, Err(FaultKind::Unmapped)),
            (0x27FF_FFFF, Err(FaultKind::Unmapped)),
            (0x2800_0000, Ok(())),
            (0x2800_2FFF, Ok(())),
            (0x2800_3000, Ok(())),
            (0x2800_3FFF, Ok(())),
            (0x2800_4000, Err(FaultKind::Unmapped)),
        ],
    );
    check(
        an505_zeros(),
        &[
            (0x0FFF_FFFF, Err(FaultKind::Unmapped)),
            (0x1000_0000, Ok(())),
            (0x100F_FFFF, Ok(())),
            (0x1010_0000, Err(FaultKind::ReadOnly)),
            (0x1011_FFFF, Err(FaultKind::ReadOnly)),
            (0x1012_0000, Ok(())),
            (0x103F_FFFF, Ok(())),
            (0x1040_0000, Err(FaultKind::Unmapped)),
        ],
    );
}

/// The oracles' windows of format A, all zero.
fn zeros() -> AddressSpace {
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, vec![0; CODE_SIZE as usize])
        .and_then(|b| b.region(DATA, Access::ReadWrite, vec![0; DATA_SIZE as usize]))
        .and_then(|b| b.region(STACK, Access::ReadWrite, vec![0; STACK_SIZE as usize]))
        .unwrap();
    builder.build()
}

/// The three regions of the AN505 RAM of format 2, all zero.
fn an505_zeros() -> AddressSpace {
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(
            AN505_RAM,
            Access::ReadWrite,
            vec![0; (AN505_CODE - AN505_RAM) as usize],
        )
        .and_then(|b| {
            b.region(
                AN505_CODE,
                Access::ReadOnly,
                vec![0; (AN505_CODE_END - AN505_CODE) as usize],
            )
        })
        .and_then(|b| {
            b.region(
                AN505_CODE_END,
                Access::ReadWrite,
                vec![0; (AN505_RAM_END - AN505_CODE_END) as usize],
            )
        })
        .unwrap();
    builder.build()
}

/// The memory of `vector`'s format, all zero: format A carries the special registers, format 2 doesn't.
fn zeros_of(vector: &Vector) -> AddressSpace {
    if vector.initial.special.is_some() {
        zeros()
    } else {
        an505_zeros()
    }
}

/// `space` with the bytes `(addr, byte)` written into it.
fn written(space: AddressSpace, bytes: impl Iterator<Item = (u32, u8)>) -> AddressSpace {
    let mut builder = AddressSpaceBuilder::from(space);
    for (addr, byte) in bytes {
        builder.write(addr, &[byte]).unwrap();
    }
    builder.build()
}

/// The bytes `vector` writes before its run: its blocks, then its instruction at its pc.
fn bytes_before(vector: &Vector) -> impl Iterator<Item = (u32, u8)> + '_ {
    let pc = vector.initial.regs[15];
    bytes_of(&vector.initial.mem).chain((pc..).zip(instruction(&vector.insn)))
}

/// `space` after a run of `vector`, with every byte its blocks, its instruction, and its outcome name zero again: all
/// zero where the run wrote only what its outcome names.
fn cleared(space: AddressSpace, vector: &Vector) -> AddressSpace {
    let writes = match &vector.outcome {
        Outcome::Final(end) => &end.writes[..],
        Outcome::Exception(_) => &[],
    };
    let named = bytes_before(vector).chain(bytes_of(writes));
    written(space, named.map(|(addr, _)| (addr, 0)))
}

fn bytes_of(blocks: &[Block]) -> impl Iterator<Item = (u32, u8)> + '_ {
    blocks.iter().flat_map(|b| (b.addr..).zip(hex(&b.data)))
}

/// ITSTATE from the xPSR: IT\[1:0\] at bits 26:25, IT\[7:2\] at bits 15:10.
const fn itstate(xpsr: u32) -> u32 {
    ((xpsr >> 25) & 0b11) | (((xpsr >> 10) & 0x3F) << 2)
}

/// The core of `vector`, its memory all zero but the vector's bytes.
fn core(vector: &Vector) -> Core<Armv8m> {
    core_on(vector, zeros_of(vector))
}

/// The core of `vector` on `space`, all zero, with the vector's bytes written into it.
fn core_on(vector: &Vector, space: AddressSpace) -> Core<Armv8m> {
    let initial = &vector.initial;
    let pc = initial.regs[15];
    let address_space = written(space, bytes_before(vector));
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
/// which hasn't completed, or the registers, the xPSR, and the special registers it left.
enum Ran {
    Exception(&'static str),
    Sleeping,
    Final {
        regs: [u32; 16],
        xpsr: u32,
        special: Special,
    },
}

/// A vector's run: what it gave, and the memory it left.
struct Run {
    ran: Ran,
    memory: AddressSpace,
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
fn translator(vector: &Vector) -> Run {
    ran(core(vector))
}

/// A translator for the vectors of a test: of the smallest arena, since a vector is one block of one instruction.
fn translator_of_a_test() -> Translator<Armv8m> {
    sim_engine::__private::with_arena(256 << 10).unwrap()
}

/// The run of `core` on a translator of its own, as [`translator`].
fn ran(core: Core<Armv8m>) -> Run {
    ran_on(&mut translator_of_a_test(), core)
}

/// The run of `core` on `translator`, flushed first: no block of another vector at the same pc runs in its place.
fn ran_on(translator: &mut Translator<Armv8m>, mut core: Core<Armv8m>) -> Run {
    let isa = core
        .isa
        .with_unpredictable(sim_model_cortex_m::unpredictable::m33);
    core.isa = sim_isa_armv8m::__private::with_block_cap(isa, NonZeroUsize::MIN).unwrap();
    sim_engine::__private::flush(translator);
    let end = translator.run(&mut core);
    let state = &core.state;
    let ran = if let Some(name) = exception(end, state) {
        Ran::Exception(name)
    } else if state.execution_state == u32::from(ExecutionState::Sleeping) {
        Ran::Sleeping
    } else {
        let mut regs = [0; 16];
        regs[..13].copy_from_slice(&state.r);
        regs[13..].copy_from_slice(&[state.sp, state.lr, state.pc]);
        Ran::Final {
            regs,
            xpsr: xpsr(state),
            special: special(state),
        }
    };
    Run {
        ran,
        memory: core.address_space,
    }
}

/// The instruction's halfwords, the first at the lower address.
fn halfwords(insn: &str) -> Vec<u16> {
    insn.split(' ')
        .map(|h| u16::from_str_radix(h, 16).unwrap())
        .collect()
}

/// The first difference of `run`, a run of `vector`, from `outcome`.
fn verdict(vector: &Vector, outcome: &Outcome, run: &Run) -> Result<(), String> {
    match (outcome, &run.ran) {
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
            },
        ) => match expected.special {
            Some(want) if want != *special => Err(format!(
                "special registers: expected {want:x?}, got {special:x?}"
            )),
            _ => compare(vector, expected, (regs, *xpsr, &run.memory)),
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

/// The vectors of `file`; of a file of format A, those of `encoding` alone, where given.
fn load(file: &str, encoding: Option<&str>) -> Vec<Vector> {
    let text = std::fs::read_to_string(directory().join(file)).unwrap();
    parse_where(file, &text, |line| {
        encoding.is_none_or(|e| self::encoding(line) == e)
    })
    .unwrap()
}

/// The vectors of the text of `file`: a JSON file of format 2, else format A, whose first line is its header.
fn parse(file: &str, text: &str) -> Result<Vec<Vector>, String> {
    parse_where(file, text, |_| true)
}

/// Whether `file` is a JSON file of format 2.
fn json(file: &str) -> bool {
    std::path::Path::new(file)
        .extension()
        .is_some_and(|x| x == "json")
}

/// As [`parse`], of a text of format A only the lines `keep` takes.
fn parse_where(file: &str, text: &str, keep: impl Fn(&str) -> bool) -> Result<Vec<Vector>, String> {
    if json(file) {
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
        .filter(|(_, l)| keep(l))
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

/// Runs the vectors of `file`, of `encoding` alone where given, on the translator, in order on one memory; fails with
/// no vector, with a vector of format A that doesn't decode to the file's instruction and the encoding, and with
/// the first few divergences.
fn run(file: &str, encoding: Option<&str>) {
    let vectors = load(file, encoding);
    assert!(!vectors.is_empty(), "{file} {encoding:?}: no vector");
    if let Some(encoding) = encoding {
        let class = class(file);
        let expected = (class != "undefined").then(|| (class.as_str(), encoding.to_owned()));
        for v in &vectors {
            assert_eq!(decoded(&v.insn), expected, "{}: decodes to", v.name);
        }
    }
    let failures = divergences(vectors.iter());
    let mut report = String::new();
    for failure in failures.iter().take(10) {
        writeln!(report, "{failure}").unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} of {} vectors of {file} {encoding:?} diverge; the first ones:\n{report}",
        failures.len(),
        vectors.len()
    );
}

/// The first difference of each of `vectors` from its outcome, run in order on one memory of their format: each
/// vector's bytes are written into it, and after its run the bytes it named are zero again; and one translator,
/// flushed between them.
fn divergences<'v>(vectors: impl Iterator<Item = &'v Vector>) -> Vec<String> {
    let mut space = None;
    let mut failures = Vec::new();
    let mut translator = translator_of_a_test();
    for v in vectors {
        let memory = space.take().unwrap_or_else(|| zeros_of(v));
        let run = ran_on(&mut translator, core_on(v, memory));
        if let Err(e) = verdict(v, &v.outcome, &run) {
            failures.push(format!("{}: {e}", v.name));
        }
        space = Some(cleared(run.memory, v));
    }
    failures
}

/// The vectors of a file of stores, run in reverse order on one memory, give their outcomes, and each run leaves the
/// memory all zero once the bytes its vector named are cleared: no vector's run sees another's bytes or blocks.
#[test]
fn a_file_s_vectors_give_their_outcomes_in_reverse_order() {
    let vectors = load("stmdb-stmfd.txt", None);
    assert!(vectors.len() > 50);
    let zeros = zeros();
    let mut space = zeros.clone();
    let mut translator = translator_of_a_test();
    for v in vectors.iter().rev() {
        let run = ran_on(&mut translator, core_on(v, space));
        assert_eq!(verdict(v, &v.outcome, &run), Ok(()), "{}", v.name);
        space = cleared(run.memory, v);
        assert!(space == zeros, "{}: a byte not zero again", v.name);
    }
}

/// The described instruction and its encoding, in lower case, the tables decode the instruction `insn` to, if any.
fn decoded(insn: &str) -> Option<(&'static str, String)> {
    let halfwords = halfwords(insn);
    let found = match Armv8m::length(halfwords[0]) {
        Width::W16 => TABLES.lookup16(halfwords[0]),
        _ => TABLES.lookup32(halfwords[0], *halfwords.get(1)?),
    };
    found.map(|(entry, encoding)| (entry.name(), encoding.name().to_lowercase()))
}

/// The class of the file of format A `file`, the second field of its header: a described instruction or `undefined`.
fn class(file: &str) -> String {
    let text = std::fs::read_to_string(directory().join(file)).unwrap();
    let header = text.lines().next().unwrap_or_default();
    fields(header).nth(1).unwrap_or_default().to_owned()
}

/// Each encoding of a RUN file of format A has its test: the encodings [`run_files!`] lists for the file are those of
/// its lines.
#[test]
fn each_encoding_of_a_file_has_its_test() {
    for (file, listed) in RUN.iter().filter(|(file, _)| !json(file)) {
        let text = std::fs::read_to_string(directory().join(file)).unwrap();
        let found: BTreeSet<String> = text.lines().skip(1).map(encoding).collect();
        let listed: BTreeSet<String> = listed.iter().map(|e| (*e).to_owned()).collect();
        assert_eq!(found, listed, "{file}");
    }
}

/// The encoding of a line is the first word of its name, in lower case.
#[test]
fn a_line_s_encoding_is_the_first_word_of_its_name() {
    assert_eq!(encoding("REGISTER 00|4408|"), "register");
    assert_eq!(encoding(TEXT.lines().nth(1).unwrap()), "t3");
}

/// A run that ends with the PE sleeping hasn't completed: a WFE vector, which starts with the event register set as
/// the oracles' prelude leaves it, fails where the run ignores the register.
#[test]
fn a_run_that_ends_sleeping_has_not_completed() {
    let v = load("wfe.txt", None)
        .into_iter()
        .find(|v| itstate(v.initial.xpsr) == 0)
        .unwrap();
    assert_eq!(verdict(&v, &v.outcome, &translator(&v)), Ok(()));
    let mut asleep = core(&v);
    asleep.state.event = 0;
    assert_eq!(
        verdict(&v, &v.outcome, &ran(asleep)),
        Err("expected completion, got a sleeping PE".to_owned())
    );
    let undefined = Outcome::Exception("undef_instr".into());
    let mut asleep = core(&v);
    asleep.state.event = 0;
    assert_eq!(
        verdict(&v, &undefined, &ran(asleep)),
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
    let v = load("bkpt.txt", None).into_iter().next().unwrap();
    assert!(matches!(translator(&v).ran, Ran::Exception("bkpt")));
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
        .map(|(file, _)| file)
        .chain(SKIPPED.iter().map(|(file, _)| file))
        .map(|file| (*file).to_owned())
        .collect();
    listed.sort();
    assert_eq!(found, listed);
}
