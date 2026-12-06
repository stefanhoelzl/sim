//! The ISA vector runner (specs/architecture/testing.md "ISA tests: an instruction set and a core"): every case of
//! `tests/vectors/inputs/` with an outcome in `tests/vectors/expected/` (the files: tests/vectors/README.md) runs one
//! instruction and gives that outcome; a line `-<reason>` has none and is skipped. One test per class and encoding on
//! the translator (a JSON file of format 2 in `tests/vectors/thumb/`: per file), each instruction a block of its own;
//! each test has vectors, and each vector decodes to its class's instruction and the test's encoding. The JSON files
//! this feature doesn't run are listed with their reasons, and tests check that every file is run or skipped and that
//! every encoding of a class has its test. Unit tests, counted for coverage.
//!
//! A test's vectors share one memory and one translator, flushed before a vector whose pc it holds a block at, so that
//! no block of an earlier vector runs in its place. Before a vector runs, only the regions that differ from the last
//! vector's and the bytes its instruction and writes changed are written: its memory is all zero but the three regions
//! around its pc, which its pattern fills, and its instruction at the pc (format 2: its blocks and its instruction).
//! After a completed run the memory must be the one before it with the outcome's writes: a store the outcome doesn't
//! name diverges.
//!
//! The memory is the oracles' windows (crates/sim-vectors/src/oracle.rs `layout`): the code window `0x2000_0000 +
//! 128K`, read-only, since code runs only from read-only regions, the data window `0x2800_0000 + 12K` and the stack
//! window `0x2800_3000 + 4K`, read-write, the rest unmapped. A JSON file of format 2 keeps the AN505 map its generator
//! had: RAM `0x1000_0000..0x1040_0000`, read-write but the code window `0x1010_0000 + 128K`, read-only. Thread mode; a
//! case of the inputs sets CONTROL, PRIMASK, FAULTMASK (those its expected line holds with), BASEPRI, and both stack
//! pointers and compares them after the instruction, a JSON file of format 2 runs privileged on the main stack with
//! them 0. QEMU runs the cases in Non-secure state and Unicorn in Secure state; with no Security Extension the PE is
//! Non-secure, which the generator's rules keep apart (an `_NS` register is UNPREDICTABLE to MRS and MSR).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a vector file that fails to read or parse fails its test"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

use core::num::NonZeroUsize;
use std::collections::{BTreeMap, BTreeSet};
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

mod old;

/// The windows of the inputs: code, data, and stack.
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

/// The JSON files of `tests/vectors/thumb/` this feature doesn't run, with the reason.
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

/// The classes and files this feature runs, [`RUN`]: a class per described instruction and the undefined words, each
/// with a test per encoding that runs its vectors of that encoding (`str_immediate::t4`), and the NOCP vectors of an
/// FPU-less core (format 2), each file with a test of its own.
macro_rules! run_files {
    (
        text { $($test:ident => $file:literal [$($encoding:ident),+],)* }
        json { $($json:ident => $json_file:literal,)* }
    ) => {
        /// The classes this feature runs, each with its encodings, in lower case, then the JSON files.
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
        adc_immediate => "adc-immediate" [t1],
        adc_register => "adc-register" [t1, t2],
        add_immediate => "add-immediate" [t1, t2, t3, t4],
        add_register => "add-register" [t1, t2, t3],
        add_sp_plus_immediate => "add-sp-plus-immediate" [t1, t2, t3, t4],
        add_sp_plus_register => "add-sp-plus-register" [t1, t2, t3],
        adr => "adr" [t1, t2, t3],
        and_immediate => "and-immediate" [t1],
        and_register => "and-register" [t1, t2],
        b => "b" [t1, t2, t3, t4],
        bfc => "bfc" [t1],
        bfi => "bfi" [t1],
        bic_immediate => "bic-immediate" [t1],
        bic_register => "bic-register" [t1, t2],
        bkpt => "bkpt" [t1],
        bl => "bl" [t1],
        blx_blxns => "blx-blxns" [t1],
        bx_bxns => "bx-bxns" [t1],
        cbnz_cbz => "cbnz-cbz" [t1],
        clrex => "clrex" [t1],
        clz => "clz" [t1],
        cmn_immediate => "cmn-immediate" [t1],
        cmn_register => "cmn-register" [t1, t2],
        cmp_immediate => "cmp-immediate" [t1, t2],
        cmp_register => "cmp-register" [t1, t2, t3],
        cps => "cps" [t1],
        csdb => "csdb" [t1],
        dmb => "dmb" [t1],
        dsb => "dsb" [t1],
        eor_immediate => "eor-immediate" [t1],
        eor_register => "eor-register" [t1, t2],
        isb => "isb" [t1],
        it => "it" [t1],
        lda => "lda" [t1],
        ldab => "ldab" [t1],
        ldaex => "ldaex" [t1],
        ldaexb => "ldaexb" [t1],
        ldaexh => "ldaexh" [t1],
        ldah => "ldah" [t1],
        ldm_ldmia_ldmfd => "ldm-ldmia-ldmfd" [t1, t2, t3],
        ldmdb_ldmea => "ldmdb-ldmea" [t1],
        ldr_immediate => "ldr-immediate" [t1, t2, t3, t4],
        ldr_literal => "ldr-literal" [t1, t2],
        ldr_register => "ldr-register" [t1, t2],
        ldrb_immediate => "ldrb-immediate" [t1, t2, t3],
        ldrb_literal => "ldrb-literal" [t1],
        ldrb_register => "ldrb-register" [t1, t2],
        ldrbt => "ldrbt" [t1],
        ldrd_immediate => "ldrd-immediate" [t1],
        ldrd_literal => "ldrd-literal" [t1],
        ldrex => "ldrex" [t1],
        ldrexb => "ldrexb" [t1],
        ldrexh => "ldrexh" [t1],
        ldrh_immediate => "ldrh-immediate" [t1, t2, t3],
        ldrh_literal => "ldrh-literal" [t1],
        ldrh_register => "ldrh-register" [t1, t2],
        ldrht => "ldrht" [t1],
        ldrsb_immediate => "ldrsb-immediate" [t1, t2],
        ldrsb_literal => "ldrsb-literal" [t1],
        ldrsb_register => "ldrsb-register" [t1, t2],
        ldrsbt => "ldrsbt" [t1],
        ldrsh_immediate => "ldrsh-immediate" [t1, t2],
        ldrsh_literal => "ldrsh-literal" [t1],
        ldrsh_register => "ldrsh-register" [t1, t2],
        ldrsht => "ldrsht" [t1],
        ldrt => "ldrt" [t1],
        mla => "mla" [t1],
        mls => "mls" [t1],
        mov_immediate => "mov-immediate" [t1, t2, t3],
        mov_movs_register_shifted_register => "mov-movs-register-shifted-register" [t1, t2],
        mov_register => "mov-register" [t1, t2, t3],
        movt => "movt" [t1],
        mrs => "mrs" [t1],
        msr_register => "msr-register" [t1],
        mul => "mul" [t1, t2],
        mvn_immediate => "mvn-immediate" [t1],
        mvn_register => "mvn-register" [t1, t2],
        nocp => "nocp" [t1, t2],
        nop => "nop" [t1, t2],
        orn_immediate => "orn-immediate" [t1],
        orn_register => "orn-register" [t1],
        orr_immediate => "orr-immediate" [t1],
        orr_register => "orr-register" [t1, t2],
        pkhbt_pkhtb => "pkhbt-pkhtb" [t1],
        pld_literal => "pld-literal" [t1],
        pld_pldw_immediate => "pld-pldw-immediate" [t1, t2],
        pld_pldw_register => "pld-pldw-register" [t1],
        pli_immediate_literal => "pli-immediate-literal" [t1, t2, t3],
        pli_register => "pli-register" [t1],
        pssbb => "pssbb" [t1],
        qadd => "qadd" [t1],
        qadd16 => "qadd16" [t1],
        qadd8 => "qadd8" [t1],
        qasx => "qasx" [t1],
        qdadd => "qdadd" [t1],
        qdsub => "qdsub" [t1],
        qsax => "qsax" [t1],
        qsub => "qsub" [t1],
        qsub16 => "qsub16" [t1],
        qsub8 => "qsub8" [t1],
        rbit => "rbit" [t1],
        reserved_hint => "reserved-hint" [literal, negative, positive, register, t1, t2],
        rev => "rev" [t1, t2],
        rev16 => "rev16" [t1, t2],
        revsh => "revsh" [t1, t2],
        rsb_immediate => "rsb-immediate" [t1, t2],
        rsb_register => "rsb-register" [t1],
        sadd16 => "sadd16" [t1],
        sadd8 => "sadd8" [t1],
        sasx => "sasx" [t1],
        sbc_immediate => "sbc-immediate" [t1],
        sbc_register => "sbc-register" [t1, t2],
        sbfx => "sbfx" [t1],
        sdiv => "sdiv" [t1],
        sel => "sel" [t1],
        sev => "sev" [t1, t2],
        shadd16 => "shadd16" [t1],
        shadd8 => "shadd8" [t1],
        shasx => "shasx" [t1],
        shsax => "shsax" [t1],
        shsub16 => "shsub16" [t1],
        shsub8 => "shsub8" [t1],
        smlabb_smlabt_smlatb_smlatt => "smlabb-smlabt-smlatb-smlatt" [t1],
        smlad_smladx => "smlad-smladx" [t1],
        smlal => "smlal" [t1],
        smlalbb_smlalbt_smlaltb_smlaltt => "smlalbb-smlalbt-smlaltb-smlaltt" [t1],
        smlald_smlaldx => "smlald-smlaldx" [t1],
        smlawb_smlawt => "smlawb-smlawt" [t1],
        smlsd_smlsdx => "smlsd-smlsdx" [t1],
        smlsld_smlsldx => "smlsld-smlsldx" [t1],
        smmla_smmlar => "smmla-smmlar" [t1],
        smmls_smmlsr => "smmls-smmlsr" [t1],
        smmul_smmulr => "smmul-smmulr" [t1],
        smuad_smuadx => "smuad-smuadx" [t1],
        smulbb_smulbt_smultb_smultt => "smulbb-smulbt-smultb-smultt" [t1],
        smull => "smull" [t1],
        smulwb_smulwt => "smulwb-smulwt" [t1],
        smusd_smusdx => "smusd-smusdx" [t1],
        ssat => "ssat" [t1],
        ssat16 => "ssat16" [t1],
        ssax => "ssax" [t1],
        ssbb => "ssbb" [t1],
        ssub16 => "ssub16" [t1],
        ssub8 => "ssub8" [t1],
        stl => "stl" [t1],
        stlb => "stlb" [t1],
        stlex => "stlex" [t1],
        stlexb => "stlexb" [t1],
        stlexh => "stlexh" [t1],
        stlh => "stlh" [t1],
        stm_stmia_stmea => "stm-stmia-stmea" [t1, t2],
        stmdb_stmfd => "stmdb-stmfd" [t1, t2],
        str_immediate => "str-immediate" [t1, t2, t3, t4],
        str_register => "str-register" [t1, t2],
        strb_immediate => "strb-immediate" [t1, t2, t3],
        strb_register => "strb-register" [t1, t2],
        strbt => "strbt" [t1],
        strd_immediate => "strd-immediate" [t1],
        strex => "strex" [t1],
        strexb => "strexb" [t1],
        strexh => "strexh" [t1],
        strh_immediate => "strh-immediate" [t1, t2, t3],
        strh_register => "strh-register" [t1, t2],
        strht => "strht" [t1],
        strt => "strt" [t1],
        sub_immediate => "sub-immediate" [t1, t2, t3, t4],
        sub_register => "sub-register" [t1, t2],
        sub_sp_minus_immediate => "sub-sp-minus-immediate" [t1, t2, t3],
        sub_sp_minus_register => "sub-sp-minus-register" [t1],
        svc => "svc" [t1],
        sxtab => "sxtab" [t1],
        sxtab16 => "sxtab16" [t1],
        sxtah => "sxtah" [t1],
        sxtb => "sxtb" [t1, t2],
        sxtb16 => "sxtb16" [t1],
        sxth => "sxth" [t1, t2],
        tbb_tbh => "tbb-tbh" [t1],
        teq_immediate => "teq-immediate" [t1],
        teq_register => "teq-register" [t1],
        tst_immediate => "tst-immediate" [t1],
        tst_register => "tst-register" [t1, t2],
        uadd16 => "uadd16" [t1],
        uadd8 => "uadd8" [t1],
        uasx => "uasx" [t1],
        ubfx => "ubfx" [t1],
        udf => "udf" [t1, t2],
        udiv => "udiv" [t1],
        uhadd16 => "uhadd16" [t1],
        uhadd8 => "uhadd8" [t1],
        uhasx => "uhasx" [t1],
        uhsax => "uhsax" [t1],
        uhsub16 => "uhsub16" [t1],
        uhsub8 => "uhsub8" [t1],
        umaal => "umaal" [t1],
        umlal => "umlal" [t1],
        umull => "umull" [t1],
        undefined => "undefined" [t16, t32],
        uqadd16 => "uqadd16" [t1],
        uqadd8 => "uqadd8" [t1],
        uqasx => "uqasx" [t1],
        uqsax => "uqsax" [t1],
        uqsub16 => "uqsub16" [t1],
        uqsub8 => "uqsub8" [t1],
        usad8 => "usad8" [t1],
        usada8 => "usada8" [t1],
        usat => "usat" [t1],
        usat16 => "usat16" [t1],
        usax => "usax" [t1],
        usub16 => "usub16" [t1],
        usub8 => "usub8" [t1],
        uxtab => "uxtab" [t1],
        uxtab16 => "uxtab16" [t1],
        uxtah => "uxtah" [t1],
        uxtb => "uxtb" [t1, t2],
        uxtb16 => "uxtb16" [t1],
        uxth => "uxth" [t1, t2],
        wfe => "wfe" [t1, t2],
        r#yield => "yield" [t1, t2],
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

/// A vector: a case of the inputs with its expected outcome, or one of a JSON file of format 2.
#[derive(Deserialize)]
struct Vector {
    name: String,
    insn: String,
    initial: Initial,
    outcome: Outcome,
    /// What the three regions around the pc hold, of a case of the inputs; format 2 has blocks instead.
    #[serde(skip)]
    pattern: Option<Pattern>,
}

/// The state before the instruction; a format 2 file's `fp` and `fixed` don't matter to an FPU-less core. The inputs
/// add the special registers and both stack pointers; a file of format 2 has CONTROL, the masks, and the inactive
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

/// The special registers and both stack pointers of a case of the inputs.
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

/// What the words of an input's memory hold (tests/vectors/README.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fill {
    /// `w<word>`: every word that word.
    Word(u32),
    /// `f<k>`: the function `k`.
    Function(u32),
    /// `t<bits>`: the branch-target words.
    Targets(u32),
    /// `s`: the store bytes.
    Store,
}

/// An input's memory: its fill, and whether the `/sp` suffix clears the low two bits of every byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Pattern {
    fill: Fill,
    sp: bool,
}

impl Pattern {
    /// The pattern of its token.
    fn parse(token: &str) -> Result<Self, String> {
        let (fill, sp) = token
            .strip_suffix("/sp")
            .map_or((token, false), |t| (t, true));
        let (kind, value) = fill.split_at_checked(1).unwrap_or_default();
        let fill = match (kind, numbers::<1>(value)) {
            ("w", Ok([word])) => Fill::Word(word),
            ("f", Ok([k @ 0..=3])) => Fill::Function(k),
            ("t", Ok([bits @ 0..=3])) => Fill::Targets(bits),
            ("s", _) if value.is_empty() => Fill::Store,
            _ => return Err(format!("{token:?}: no memory pattern")),
        };
        Ok(Self { fill, sp })
    }

    /// The byte at `addr`, as tests/vectors/README.md writes it out.
    fn byte(self, addr: u32) -> u8 {
        let lane = |word: u32| word.to_le_bytes()[(addr % 4) as usize];
        let byte = match self.fill {
            Fill::Word(word) => lane(word),
            Fill::Function(k) => {
                let sign = [addr, addr.wrapping_add(1), addr >> 1, addr >> 2][k as usize] & 1;
                let low = 2 + (u64::from(addr) * 37 % 125);
                u8::try_from(low).unwrap() | u8::try_from(sign).unwrap() << 7
            }
            Fill::Targets(bits) => lane(CODE + 0x4000 + ((addr >> 2 & 0xFF) << 6) + bits),
            Fill::Store => u8::try_from((addr % 16 * 5 + 3) % 16).unwrap() << 4 | 6,
        };
        if self.sp { byte & !3 } else { byte }
    }
}

/// The regions of a case whose pc is `pc`, start and end: from the pc rounded down to 4 minus 0x1010, 0x2030 bytes
/// within the code window; the whole data window; the whole stack window.
fn regions(pc: u32) -> [(u32, u32); 3] {
    let low = (pc & !3).saturating_sub(0x1010);
    let start = low.clamp(CODE, CODE + CODE_SIZE);
    [
        (start, (low + 0x2030).clamp(start, CODE + CODE_SIZE)),
        (DATA, DATA + DATA_SIZE),
        (STACK, STACK + STACK_SIZE),
    ]
}

/// Whether `text` is lower-case hex digits only: no sign, no upper case.
fn lower_hex(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The `N` hex numbers of a field, in lower case.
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

/// A block `<addr>:<bytes>`.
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

/// The encoding of an id `<encoding> <row>`, in lower case.
fn encoding(id: &str) -> String {
    id.split(' ').next().unwrap_or_default().to_lowercase()
}

/// The vector of an input's line and its expected line, of the class `slug`, named `<slug>/<id>`; `None` where the
/// expected line has no outcome (`-<reason>`).
fn vector(slug: &str, input: &str, expected: &str) -> Result<Option<Vector>, String> {
    let fields: Vec<&str> = input.split('|').collect();
    let [id, insn, regs, special, memory, exclusive] = fields[..] else {
        return Err(format!("{} fields of an input, not 6", fields.len()));
    };
    let lines: Vec<&str> = expected.split('|').collect();
    if lines[0] != id {
        return Err(format!("expected {:?}, not the input's {id:?}", lines[0]));
    }
    let (masks, end, ruled) = match lines[1..] {
        [reason] if reason.starts_with('-') => return Ok(None),
        [masks, end, ref ruled @ ..] if ruled.len() >= 2 => (masks, end, ruled),
        _ => return Err(format!("{expected:?}: not an expected line")),
    };
    let [xpsr, msp, psp, _, _, basepri, control] = numbers::<7>(special)?;
    let [primask, faultmask] = numbers::<2>(masks)?;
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
        mem: Vec::new(),
        exclusive: (!exclusive.is_empty()).then(|| exclusive.into()),
    };
    // R13 is the stack pointer CONTROL.SPSEL selects, as the generator's reader has it.
    let selected = if control & SPSEL == 0 { msp } else { psp };
    if initial.regs[13] != selected {
        return Err("r13 isn't the stack pointer CONTROL.SPSEL selects".into());
    }
    let outcome = outcome(end, &initial, insn)?;
    others(ruled, &initial, insn)?;
    Ok(Some(Vector {
        name: format!("{slug}/{id}"),
        insn: insn.into(),
        initial,
        outcome,
        pattern: Some(Pattern::parse(memory)?),
    }))
}

/// Checks the fields after the outcome: both empty, or the rule and at least one `<oracle>=<outcome>`; the runner
/// compares the expected outcome only.
fn others(fields: &[&str], initial: &Initial, insn: &str) -> Result<(), String> {
    match fields {
        ["", ""] => Ok(()),
        [rule, others @ ..] if !rule.is_empty() => others.iter().try_for_each(|other| {
            let (_, o) = other
                .split_once('=')
                .ok_or(format!("{other:?}: no oracle"))?;
            outcome(o, initial, insn).map(|_| ())
        }),
        _ => Err("a rule without the others' outcomes, or the reverse".into()),
    }
}

/// The outcome of `insn` from `initial` of its text: `!<exception>`, or the changes of the state, each named once but
/// `w`.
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

/// The memory is the oracles' windows to the byte (crates/sim-vectors/src/oracle.rs `layout`): the code window's
/// 128 KiB from `0x2000_0000`, read-only, the data window's 12 KiB from `0x2800_0000` and the stack window's 4 KiB after
/// it, read-write; nothing mapped around them. Format 2 keeps the AN505 map: the RAM's 4 MiB from `0x1000_0000`,
/// read-write but the code window's 128 KiB from `0x1010_0000`, read-only; nothing mapped on either side.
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

/// The oracles' windows, all zero.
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

/// The memory of `vector`'s format, all zero: an input's carries a pattern, format 2's doesn't.
fn zeros_of(vector: &Vector) -> AddressSpace {
    if vector.pattern.is_some() {
        zeros()
    } else {
        an505_zeros()
    }
}

/// A region an input's pattern fills: its start, its end, and the pattern.
type Filled = (u32, u32, Pattern);

/// What a test keeps from vector to vector: the bytes of each region and pattern it met, and what the last vector put
/// into the memory: the regions its pattern filled, and the bytes its blocks, its instruction, and its outcome's
/// writes changed, each with the byte to put back.
#[derive(Default)]
struct Memory {
    bytes: BTreeMap<Filled, Vec<u8>>,
    regions: Vec<Filled>,
    points: Vec<(u32, u8)>,
}

impl Memory {
    /// The bytes of the region and pattern `filled`.
    fn region(&mut self, filled: Filled) -> &[u8] {
        let (start, end, pattern) = filled;
        self.bytes
            .entry(filled)
            .or_insert_with(|| (start..end).map(|a| pattern.byte(a)).collect())
    }

    /// The memory of `vector` made from zero, from the bytes of the regions kept: what [`Memory::before`] makes from
    /// the last run's must be it.
    fn fresh(&mut self, vector: &Vector) -> AddressSpace {
        let kept = (
            std::mem::take(&mut self.regions),
            std::mem::take(&mut self.points),
        );
        let space = self.before(None, vector);
        (self.regions, self.points) = kept;
        space
    }

    /// The memory of `vector` before its run from `space`, the memory the last vector's run left (none for the first:
    /// all zero): the last vector's instruction and writes put back, then only the regions that differ from the last
    /// vector's written, a region it no longer has zeroed, and the vector's blocks (format 2) and instruction.
    fn before(&mut self, space: Option<AddressSpace>, vector: &Vector) -> AddressSpace {
        let mut b = AddressSpaceBuilder::from(space.unwrap_or_else(|| zeros_of(vector)));
        for (addr, byte) in std::mem::take(&mut self.points).into_iter().rev() {
            b.write(addr, &[byte]).unwrap();
        }
        let pc = vector.initial.regs[15];
        let filled: Vec<Filled> = vector.pattern.map_or_else(Vec::new, |p| {
            let all = regions(pc).into_iter().filter(|(start, end)| start < end);
            all.map(|(start, end)| (start, end, p)).collect()
        });
        let last = std::mem::take(&mut self.regions);
        for &(start, end, _) in last.iter().filter(|r| !filled.contains(r)) {
            b.write(start, &vec![0; (end - start) as usize]).unwrap();
        }
        for &region in filled.iter().filter(|r| !last.contains(r)) {
            b.write(region.0, self.region(region)).unwrap();
        }
        let mut points = Vec::new();
        for (addr, byte) in bytes_of(&vector.initial.mem) {
            b.write(addr, &[byte]).unwrap();
            points.push((addr, 0));
        }
        let blocks: BTreeMap<u32, u8> = bytes_of(&vector.initial.mem).collect();
        let fill = |memory: &mut Self, addr: u32| {
            let region = filled
                .iter()
                .find(|(start, end, _)| (*start..*end).contains(&addr));
            match region {
                Some(&r) => memory.region(r)[(addr - r.0) as usize],
                None => blocks.get(&addr).copied().unwrap_or(0),
            }
        };
        for (addr, byte) in (pc..).zip(instruction(&vector.insn)) {
            points.push((addr, fill(self, addr)));
            b.write(addr, &[byte]).unwrap();
        }
        for addr in writes_of(vector).into_keys() {
            points.push((addr, fill(self, addr)));
        }
        self.regions = filled;
        self.points = points;
        b.build()
    }
}

/// The bytes the outcome of `vector` writes, by address.
fn writes_of(vector: &Vector) -> BTreeMap<u32, u8> {
    match &vector.outcome {
        Outcome::Final(end) => bytes_of(&end.writes).collect(),
        Outcome::Exception(_) => BTreeMap::new(),
    }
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
    core_on(vector, Memory::default().before(None, vector))
}

/// The core of `vector` on `address_space`, which holds the vector's bytes.
fn core_on(vector: &Vector, address_space: AddressSpace) -> Core<Armv8m> {
    let initial = &vector.initial;
    let pc = initial.regs[15];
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

/// The translator of a test's vectors, of the smallest arena, since a vector is one block of one instruction, and the
/// pcs of the blocks it holds.
struct Runner {
    translator: Translator<Armv8m>,
    pcs: BTreeSet<u32>,
}

impl Runner {
    fn new() -> Self {
        Self {
            translator: sim_engine::__private::with_arena(256 << 10).unwrap(),
            pcs: BTreeSet::new(),
        }
    }
}

/// The run of `core` on a translator of its own, as [`translator`].
fn ran(core: Core<Armv8m>) -> Run {
    ran_on(&mut Runner::new(), core)
}

/// The run of `core` on `runner`'s translator, flushed first where it holds a block at the core's pc: no block of
/// another vector at the same pc runs in its place. A block is translated where it runs, one instruction at its pc, so
/// one at another pc never runs.
fn ran_on(runner: &mut Runner, mut core: Core<Armv8m>) -> Run {
    let isa = core
        .isa
        .with_unpredictable(sim_model_cortex_m::unpredictable::m33);
    core.isa = sim_isa_armv8m::__private::with_block_cap(isa, NonZeroUsize::MIN).unwrap();
    if !runner.pcs.insert(core.state.pc) {
        sim_engine::__private::flush(&mut runner.translator);
        runner.pcs = BTreeSet::from([core.state.pc]);
    }
    let end = runner.translator.run(&mut core);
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

/// The registers, the xPSR, and the memory a completed run left against `expected`: each byte of the outcome's writes,
/// and each byte of format 2's blocks the outcome doesn't write, as before the run.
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
    let blocks: BTreeMap<u32, u8> = bytes_of(&vector.initial.mem).collect();
    let mut bytes: BTreeMap<u32, u8> = blocks;
    bytes.extend(bytes_of(&expected.writes));
    bytes.into_iter().try_for_each(|(addr, byte)| {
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

/// The directory of the vector files.
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors")
}

/// The text of the file `name` of the directory `dir` of the root.
fn read(dir: &str, name: &str) -> String {
    std::fs::read_to_string(root().join(dir).join(name)).unwrap()
}

/// Whether `file` is a JSON file of format 2.
fn json(file: &str) -> bool {
    std::path::Path::new(file)
        .extension()
        .is_some_and(|x| x == "json")
}

/// The vectors of `file`, a class's slug or a JSON file of format 2; of a class, those of `encoding` alone, where given.
fn load(file: &str, encoding: Option<&str>) -> Vec<Vector> {
    if json(file) {
        return serde_json::from_str::<File>(&read("thumb", file))
            .unwrap()
            .tests;
    }
    let name = format!("{file}.txt");
    parse(
        file,
        &read("inputs", &name),
        &read("expected", &name),
        |id| encoding.is_none_or(|e| self::encoding(id) == e),
    )
    .unwrap()
}

/// The vectors of the class `slug` of the texts of its inputs and its expected file, the lines whose id `keep` takes:
/// each input with its expected line, in order, those without an outcome left out.
fn parse(
    slug: &str,
    inputs: &str,
    expected: &str,
    keep: impl Fn(&str) -> bool,
) -> Result<Vec<Vector>, String> {
    let (mut inputs, mut expected) = (inputs.lines(), expected.lines());
    let (i, e) = (
        inputs.next().unwrap_or_default(),
        expected.next().unwrap_or_default(),
    );
    if !i.starts_with("I|") || !e.starts_with("E|") {
        return Err(format!(
            "{slug}: not the headers of the inputs and the expected outcomes: {i:?}, {e:?}"
        ));
    }
    let (inputs, expected): (Vec<&str>, Vec<&str>) = (inputs.collect(), expected.collect());
    if inputs.len() != expected.len() {
        return Err(format!(
            "{slug}: {} inputs, {} expected lines",
            inputs.len(),
            expected.len()
        ));
    }
    let lines = (2..).zip(inputs.into_iter().zip(expected));
    let kept = lines.filter(|(_, (i, _))| keep(i.split('|').next().unwrap_or_default()));
    kept.filter_map(|(n, (i, e))| {
        vector(slug, i, e)
            .map_err(|e| format!("{slug} line {n}: {e}"))
            .transpose()
    })
    .collect()
}

/// Two inputs and their expected lines: a completion with a monitor, a memory pattern, and changes, with the masks it
/// holds with; a ruled exception; and one with no outcome.
const INPUTS: &str = "I|ADD (immediate)|armv8m.main+dsp\n\
    T3 0c5|f102 0301|0 1 2 3 4 5 6 7 8 9 a b c 28003840 e 2000a5ac|1000000 28003840 28003984 1 0 20 0|w78563412|28001a58:4\n\
    T3 0c6|f102 0301|0 0 0 0 0 0 0 0 0 0 0 0 0 28003984 0 2000a5ae|1000000 28003840 28003984 0 0 0 3|f2/sp|\n\
    T3 0c7|f102 0301|0 0 0 0 0 0 0 0 0 0 0 0 0 28003840 0 2000a5ae|1000000 28003840 28003984 0 0 0 0|s|\n";
const EXPECTED: &str = "E|ADD (immediate)|unicorn qemu\n\
    T3 0c5|1 0|r3=2 xpsr=81000000 basepri=40 w=28000001:aa||\n\
    T3 0c6|0 0|!undef_instr|a rule|unicorn=\n\
    T3 0c7|-disagree\n";

/// An input and its expected line give the state and the outcome their fields hold; a line without an outcome isn't
/// a vector.
#[test]
fn an_input_and_its_expected_line_are_read_as_the_readme_says() {
    let vectors = parse("add-immediate", INPUTS, EXPECTED, |_| true).unwrap();
    assert_eq!(vectors.len(), 2);
    let v = &vectors[0];
    assert_eq!(v.name, "add-immediate/T3 0c5");
    assert_eq!(v.initial.regs[13], 0x2800_3840);
    let special = v.initial.special.unwrap();
    assert_eq!(
        (special.basepri, special.primask, special.faultmask),
        (0x20, 1, 0)
    );
    assert_eq!(
        v.pattern,
        Some(Pattern {
            fill: Fill::Word(0x7856_3412),
            sp: false
        })
    );
    assert!(v.initial.exclusive.is_some() && vectors[1].initial.exclusive.is_none());
    assert_eq!(
        vectors[1].pattern,
        Some(Pattern {
            fill: Fill::Function(2),
            sp: true
        })
    );
}

/// An expected line's outcome holds with its masks; a line of an id `keep` leaves out isn't read.
#[test]
fn an_expected_lines_outcome_is_read_as_the_readme_says() {
    let vectors = parse("add-immediate", INPUTS, EXPECTED, |_| true).unwrap();
    let v = &vectors[0];
    let Outcome::Final(end) = &v.outcome else {
        panic!("a completion")
    };
    assert_eq!((end.regs[3], end.regs[15]), (2, 0x2000_a5b0));
    assert_eq!(
        (end.xpsr, end.special.unwrap().basepri),
        (0x8100_0000, 0x40)
    );
    assert_eq!(end.writes[0].addr, 0x2800_0001);
    let Outcome::Exception(kind) = &vectors[1].outcome else {
        panic!("an exception")
    };
    assert_eq!(kind.as_str(), Some("undef_instr"));
    let only = parse("add-immediate", INPUTS, EXPECTED, |id| id.ends_with("0c6")).unwrap();
    assert_eq!(only.len(), 1);
}

/// A malformed line is an error with its line's number, as are files of another format or of other lengths.
#[test]
fn a_malformed_line_is_an_error() {
    let bad_inputs = [
        INPUTS.replacen("|0 1 2 3 4", "|0 1 2 3", 1),
        INPUTS.replacen("|w78563412|", "|x1|", 1),
        INPUTS.replacen("|w78563412|", "|f4|", 1),
        INPUTS.replacen("|w78563412|", "|sx|", 1),
        INPUTS.replacen("|w78563412|", "|wA|", 1),
        INPUTS.replacen("|28001a58:4", "", 1),
        INPUTS.replacen("1000000 28003840 28003984 1 0 20 0", "1000000 28003840 28003984 1 0 20 2", 1),
        INPUTS.replacen("I|", "A|", 1),
        INPUTS.replacen("T3 0c7", "T3 0c8", 1),
        INPUTS.replacen("T3 0c7|f102 0301|0 0 0 0 0 0 0 0 0 0 0 0 0 28003840 0 2000a5ae|1000000 28003840 28003984 0 0 0 0|s|\n", "", 1),
    ];
    let bad_expected = [
        EXPECTED.replacen("r3=2", "r15=2", 1),
        EXPECTED.replacen("w=28000001:aa", "w=28000001:a", 1),
        EXPECTED.replacen("r3=2", "r3=2 r3=5", 1),
        EXPECTED.replacen("|a rule|unicorn=", "|a rule|", 1),
        EXPECTED.replacen("unicorn=", "unicorn", 1),
        EXPECTED.replacen("|unicorn=", "|unicorn=r1=x", 1),
        EXPECTED.replacen("r3=2", "r3=2 r03=5", 1),
        EXPECTED.replacen("r3=2", "r3=A", 1),
        EXPECTED.replacen("||\n", "|x|\n", 1),
        EXPECTED.replacen("|1 0|", "|1|", 1),
        EXPECTED.replacen("-disagree", "disagree", 1),
        EXPECTED.replacen("E|", "A|", 1),
    ];
    for bad in &bad_inputs {
        assert!(
            parse("add-immediate", bad, EXPECTED, |_| true).is_err(),
            "{bad}"
        );
    }
    for bad in &bad_expected {
        assert!(
            parse("add-immediate", INPUTS, bad, |_| true).is_err(),
            "{bad}"
        );
    }
    let err = parse(
        "add-immediate",
        INPUTS,
        &EXPECTED.replacen("r3=2", "r3=x", 1),
        |_| true,
    );
    assert!(err.err().unwrap().contains("line 2"));
}

/// tests/vectors/README.md's patterns, a byte of each written out, and the regions around a pc.
#[test]
fn a_pattern_fills_its_bytes_as_the_readme_writes_them() {
    let p = |token: &str| Pattern::parse(token).unwrap();
    assert_eq!(
        [0, 1, 2, 3].map(|a| p("w12345678").byte(DATA + a)),
        [0x78, 0x56, 0x34, 0x12]
    );
    // 0x2800_0005 * 37 % 125 is 115: 117 (0x75), with the sign of an odd address, of an even one's successor, of the
    // halfword's number, and of the word's.
    let at = DATA + 5;
    assert_eq!(
        [0, 1, 2, 3].map(|k| p(&format!("f{k}")).byte(at)),
        [0xF5, 0x75, 0x75, 0xF5]
    );
    assert_eq!(p("f0/sp").byte(at), 0xF4);
    // The word at 0x2800_0008, number 2: 0x2000_4000 + 2 * 64 + 3.
    let target = [0, 1, 2, 3].map(|a| p("t3").byte(DATA + 8 + a));
    assert_eq!(u32::from_le_bytes(target), 0x2000_4083);
    assert_eq!(
        [0, 1, 15].map(|a| p("s").byte(DATA + a)),
        [0x36, 0x86, 0xE6]
    );
    assert_eq!(
        regions(CODE + 0xA5AE),
        [
            (CODE + 0x959C, CODE + 0xB5CC),
            (DATA, DATA + DATA_SIZE),
            (STACK, STACK + STACK_SIZE)
        ]
    );
    assert_eq!(regions(CODE + 2)[0], (CODE, CODE + 0x1020));
    let end = CODE + CODE_SIZE;
    assert_eq!(regions(end - 2)[0], (end - 0x1014, end));
}

/// Runs the vectors of `file`, of `encoding` alone where given, on the translator, in order on one memory; fails with
/// no vector, with a vector of a class that doesn't decode to the class's instruction and the encoding, and with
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

/// The first difference of each of `vectors` from its outcome, run in order on one memory of their format, each
/// vector's bytes written where they differ from what the last run left, and on one translator, flushed between them.
fn divergences<'v>(vectors: impl Iterator<Item = &'v Vector>) -> Vec<String> {
    let mut memory = Memory::default();
    let mut space = None;
    let mut failures = Vec::new();
    let mut runner = Runner::new();
    for v in vectors {
        let before = memory.before(space.take(), v);
        let expected = after(&before, v);
        let run = ran_on(&mut runner, core_on(v, before));
        let checked = verdict(v, &v.outcome, &run).and_then(|()| strays(expected.as_ref(), &run));
        if let Err(e) = checked {
            failures.push(format!("{}: {e}", v.name));
        }
        space = Some(run.memory);
    }
    failures
}

/// The memory a completed run of `vector` from `before` must leave: `before` with the outcome's writes; none for an
/// exception, whose state after the entry isn't compared.
fn after(before: &AddressSpace, vector: &Vector) -> Option<AddressSpace> {
    let Outcome::Final(end) = &vector.outcome else {
        return None;
    };
    let mut b = AddressSpaceBuilder::from(before.clone());
    for (addr, byte) in bytes_of(&end.writes) {
        b.write(addr, &[byte]).unwrap();
    }
    Some(b.build())
}

/// Fails where `run` left another memory than `expected`, the memory before it with its outcome's writes: a store the
/// outcome doesn't name, at the first such byte of the data and stack windows.
fn strays(expected: Option<&AddressSpace>, run: &Run) -> Result<(), String> {
    match expected {
        Some(e) if *e != run.memory => {
            let byte = |m: &AddressSpace, a| m.read(a, Width::W8, Align::Any);
            let first = (DATA..STACK + STACK_SIZE).find(|&a| byte(e, a) != byte(&run.memory, a));
            Err(match first {
                Some(a) => format!("a store the outcome doesn't name at {a:#010x}"),
                None => "a store the outcome doesn't name".to_owned(),
            })
        }
        _ => Ok(()),
    }
}

/// The vectors of a class of stores and of one of loads, run in reverse order on one memory, give their outcomes and
/// leave no store their outcome doesn't name, and before each run the memory made from the last run's is the one made
/// from zero: no vector's run sees another's bytes.
#[test]
fn a_classs_vectors_give_their_outcomes_in_reverse_order_on_one_memory() {
    for slug in ["stmdb-stmfd", "ldr-immediate"] {
        let vectors = load(slug, None);
        assert!(vectors.len() > 50, "{slug}");
        let mut memory = Memory::default();
        let mut space = None;
        let mut runner = Runner::new();
        for v in vectors.iter().rev() {
            let before = memory.before(space.take(), v);
            assert!(before == memory.fresh(v), "{}: not its memory", v.name);
            let expected = after(&before, v);
            let run = ran_on(&mut runner, core_on(v, before));
            assert_eq!(verdict(v, &v.outcome, &run), Ok(()), "{}", v.name);
            assert_eq!(strays(expected.as_ref(), &run), Ok(()), "{}", v.name);
            space = Some(run.memory);
        }
    }
}

/// A store the outcome doesn't name diverges: a byte of the stack window changed, or of the code window.
#[test]
fn a_store_the_outcome_does_not_name_diverges() {
    let v = load("str-immediate", None)
        .into_iter()
        .find(|v| matches!(v.outcome, Outcome::Final(_)))
        .unwrap();
    let before = Memory::default().before(None, &v);
    let expected = after(&before, &v);
    let mut run = ran(core_on(&v, before));
    assert_eq!(strays(expected.as_ref(), &run), Ok(()));
    let at = STACK + 4;
    let was = run.memory.read(at, Width::W8, Align::Any).unwrap();
    run.memory
        .write(at, Width::W8, was ^ 1, Align::Any)
        .unwrap();
    let stray = strays(expected.as_ref(), &run).unwrap_err();
    assert_eq!(stray, "a store the outcome doesn't name at 0x28003004");
    run.memory.write(at, Width::W8, was, Align::Any).unwrap();
    let mut b = AddressSpaceBuilder::from(run.memory);
    b.write(CODE, &[1]).unwrap();
    run.memory = b.build();
    let elsewhere = strays(expected.as_ref(), &run).unwrap_err();
    assert_eq!(elsewhere, "a store the outcome doesn't name");
    assert_eq!(strays(None, &run), Ok(()));
}

/// A run that leaves a byte of the outcome's writes other than the outcome has it diverges.
#[test]
fn a_write_the_run_does_not_make_diverges() {
    let v = load("str-immediate", None)
        .into_iter()
        .find(|v| matches!(&v.outcome, Outcome::Final(end) if !end.writes.is_empty()))
        .unwrap();
    let mut run = translator(&v);
    assert_eq!(verdict(&v, &v.outcome, &run), Ok(()));
    let Outcome::Final(end) = &v.outcome else {
        panic!("a completion")
    };
    let at = end.writes[0].addr;
    let was = run.memory.read(at, Width::W8, Align::Any).unwrap();
    run.memory
        .write(at, Width::W8, was ^ 1, Align::Any)
        .unwrap();
    let diverged = verdict(&v, &v.outcome, &run).unwrap_err();
    assert!(
        diverged.starts_with(&format!("byte at {at:#010x}")),
        "{diverged}"
    );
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

/// The class `slug`, the second field of its inputs' header: a described instruction or `undefined`.
fn class(slug: &str) -> String {
    let text = read("inputs", &format!("{slug}.txt"));
    let header = text.lines().next().unwrap_or_default();
    header.split('|').nth(1).unwrap_or_default().to_owned()
}

/// Each encoding of a class with an outcome has its test: the encodings [`run_files!`] lists for the class are those of
/// its vectors.
#[test]
fn each_encoding_of_a_class_has_its_test() {
    for (slug, listed) in RUN.iter().filter(|(file, _)| !json(file)) {
        let expected = read("expected", &format!("{slug}.txt"));
        let with_outcome = expected.lines().skip(1).filter(|l| !l.contains("|-"));
        let found: BTreeSet<String> = with_outcome
            .map(|l| encoding(l.split('|').next().unwrap()))
            .collect();
        let listed: BTreeSet<String> = listed.iter().map(|e| (*e).to_owned()).collect();
        assert_eq!(found, listed, "{slug}");
    }
}

/// The encoding of an id is its first word, in lower case.
#[test]
fn an_ids_encoding_is_its_first_word() {
    assert_eq!(encoding("REGISTER 00"), "register");
    assert_eq!(encoding("T3 0c5"), "t3");
}

/// A run that ends with the PE sleeping hasn't completed: a WFE vector, which starts with the event register set as
/// the oracles' prelude leaves it, fails where the run ignores the register.
#[test]
fn a_run_that_ends_sleeping_has_not_completed() {
    let v = load("wfe", None)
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
    let v = load("bkpt", None).into_iter().next().unwrap();
    assert!(matches!(translator(&v).ran, Ran::Exception("bkpt")));
}

/// The names of the files of the directory `dir` of the root, sorted.
fn names(dir: &str) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(root().join(dir))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    found.sort();
    found
}

/// Every class of `inputs/` and every JSON file of `thumb/` is run or skipped with its reason, and every class run has
/// its expected file.
#[test]
fn every_vector_file_is_run_or_skipped_with_its_reason() {
    let mut listed: Vec<String> = RUN
        .iter()
        .filter(|(file, _)| json(file))
        .map(|(file, _)| file)
        .chain(SKIPPED.iter().map(|(file, _)| file))
        .map(|file| (*file).to_owned())
        .collect();
    listed.sort();
    assert_eq!(names("thumb"), listed);
    let mut classes: Vec<String> = RUN
        .iter()
        .filter(|(file, _)| !json(file))
        .map(|(slug, _)| format!("{slug}.txt"))
        .collect();
    classes.sort();
    assert_eq!(names("inputs"), classes);
    assert_eq!(names("expected"), classes);
}
