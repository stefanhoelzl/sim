//! The ISA vector runner (specs/architecture/testing.md "ISA tests: an instruction set and a core"): every case of
//! `tests/vectors/inputs/` with an outcome in `tests/vectors/expected/` (the files: tests/vectors/README.md) runs one
//! instruction and gives that outcome. One test per class and encoding on the translator (a JSON file of format 2 in
//! `tests/vectors/thumb/`: per file; the undefined words of 32 bits: per pc), each instruction a block of its own; each
//! test has vectors, and each vector decodes to its class's instruction and the test's encoding. The JSON files the
//! tests don't run are listed with their reasons, and tests check that every file is run or skipped, that every
//! encoding of a class has its test, and that the tests of an encoding split by pc hold each of its vectors. Unit
//! tests, counted for coverage.
//!
//! A test's vectors share one memory and one translator, flushed before a vector whose pc it holds a block at, so that
//! no block of an earlier vector runs in its place. Before a vector runs, only the regions that differ from the last
//! vector's and the bytes its instruction and writes changed are written: its memory is all zero but the three regions
//! around its pc, which its pattern fills, and its instruction at the pc (format 2: its blocks and its instruction).
//! After a completed run the memory must be the one before it with the outcome's writes: a store the outcome doesn't
//! name diverges.
//!
//! The memory is the vector windows (crates/sim-vectors-format/src/lib.rs `regions`): the code window `0x2000_0000 +
//! 64K`, read-only, since code runs only from read-only regions, the data window `0x2001_8000 + 12K` and the stack
//! window `0x2001_B000 + 8K`, read-write, the rest unmapped. A JSON file of format 2 keeps the AN505 map its generator
//! had: RAM `0x1000_0000..0x1040_0000`, read-write but the code window `0x1010_0000 + 128K`, read-only. Thread mode; a
//! case of the inputs sets CONTROL, PRIMASK, FAULTMASK (those its expected line holds with), BASEPRI, both stack
//! pointers, and their limits, and compares them after the instruction, a JSON file of format 2 runs privileged on the main stack with
//! them 0. The board runs with TZEN 0, so the PE is Non-secure; an `_NS` register of MRS and MSR, which the decoder
//! rejects, is among the rows of UNPREDICTABLE words, as every forbidden value of a field
//! (specs/architecture/isa-vectors.md, "The rows of UNPREDICTABLE words"). A WFI that sleeps on the board is `!sleep`,
//! which a sleeping PE matches.

#![expect(
    clippy::expect_used,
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
use sim::memory::{Bus, Chip, Shape, Target, Width};
use sim::time::{Clock, CycleCount, Cycles1, Freq, Instant};
use sim::{Budget, CoreState, FaultKind, Transfers};
use sim_arch_armv8m::descriptions::TABLES;
use sim_arch_armv8m::{
    Armv8m, Armv8mConfig, Armv8mState, CostClass, Exception, ExecutionState, FpState, Fpu,
    PriorityBits, Stop,
};
use sim_engine::Core;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};

mod fp;
mod old;
mod scattered;

/// The windows of the inputs: code, data, and stack (`sim_vectors_format::layout`).
use sim_vectors_format::layout::{CODE, CODE_SIZE, DATA, DATA_SIZE, STACK, STACK_SIZE};
use sim_vectors_format::{self as format, Pattern, regions};
/// The AN505 map of format 2: its RAM and, inside it, its code window.
const AN505_RAM: u32 = 0x1000_0000;
const AN505_RAM_END: u32 = 0x1040_0000;
const AN505_CODE: u32 = 0x1010_0000;
const AN505_CODE_END: u32 = AN505_CODE + 0x2_0000;
/// The 64 KiB parts of its RAM that the vectors' data and stacks lie in ([`Used`]).
const AN505_DATA: u32 = 0x1020_0000;
const AN505_STACK: u32 = 0x1030_0000;
const AN505_USED: u32 = 0x1_0000;

/// The JSON files of `tests/vectors/thumb/` this feature doesn't run, with the reason.
const SKIPPED: [(&str, &str); 11] = [
    ("fp_arith.json", FPU),
    ("fp_cmp.json", FPU),
    ("fp_context.json", FPU),
    ("fp_cvt.json", FPU),
    ("fp_cvt_dir.json", FPU),
    ("fp_cvt_fixed.json", FPU),
    ("fp_cvt_half.json", FPU),
    ("fp_mac.json", FPU),
    ("fp_rint.json", FPU),
    ("fp_sqrt.json", FPU),
    ("fp_v8.json", FPU),
];
const FPU: &str = "the FP arithmetic comes with its own feature; until then its words are UNDEFINED (fp.rs runs the \
                   moves of fp_context.json and fp_v8.json)";

/// The classes and files this feature runs, [`RUN`]: a class per described instruction and the undefined words, each
/// with a test per encoding that runs its vectors of that encoding (`str_immediate::t4`), and the vectors of an FPU
/// (format 2), each file with a test of its own. An encoding listed with its pcs
/// (`t32 { pc_20002000 = 0x2000_2000, ... }`) has a test per pc instead, which runs its vectors at that pc
/// (`undefined::t32::pc_20002000`): each test keeps the unit tests' limits where the encoding's vectors together
/// would pass them, and [`SHARDS`] lists the pcs, which together hold each of the encoding's vectors.
macro_rules! run_files {
    (
        text {
            $($test:ident => $file:literal [
                $($encoding:ident $({ $($shard:ident = $pc:literal),+ $(,)? })?),+
            ],)*
        }
        json { $($json:ident => $json_file:literal,)* }
    ) => {
        /// The classes this feature runs, each with its encodings, in lower case, then the JSON files.
        const RUN: &[(&str, &[&str])] = &[
            $(($file, &[$(stringify!($encoding)),+]),)*
            $(($json_file, &[]),)*
        ];

        /// The encodings with a test per pc: the class, the encoding, and the pcs.
        const SHARDS: &[(&str, &str, &[u32])] = &[
            $($($(($file, stringify!($encoding), &[$($pc),+]),)?)+)*
        ];

        $(
            mod $test {
                $(run_files!(@test $file, crate::Variant::Map, $encoding $({ $($shard = $pc),+ })?);)+

                /// With the data in the map's second memory.
                mod second {
                    $(run_files!(@test $file, crate::Variant::Second, $encoding $({ $($shard = $pc),+ })?);)+
                }

                /// With the fast path off.
                mod off {
                    $(run_files!(@test $file, crate::Variant::Off, $encoding $({ $($shard = $pc),+ })?);)+
                }
            }
        )*

        $(
            /// The file's vectors in eighths, so that each test keeps the unit tests' limits.
            mod $json {
                #[test]
                fn first() {
                    crate::run_eighth($json_file, 0);
                }

                #[test]
                fn second() {
                    crate::run_eighth($json_file, 1);
                }

                #[test]
                fn third() {
                    crate::run_eighth($json_file, 2);
                }

                #[test]
                fn fourth() {
                    crate::run_eighth($json_file, 3);
                }

                #[test]
                fn fifth() {
                    crate::run_eighth($json_file, 4);
                }

                #[test]
                fn sixth() {
                    crate::run_eighth($json_file, 5);
                }

                #[test]
                fn seventh() {
                    crate::run_eighth($json_file, 6);
                }

                #[test]
                fn eighth() {
                    crate::run_eighth($json_file, 7);
                }
            }
        )*
    };
    (@test $file:literal, $variant:expr, $encoding:ident) => {
        #[test]
        fn $encoding() {
            crate::run_on($file, Some(stringify!($encoding)), $variant, None);
        }
    };
    (@test $file:literal, $variant:expr, $encoding:ident { $($shard:ident = $pc:literal),+ }) => {
        mod $encoding {
            $(
                #[test]
                fn $shard() {
                    crate::run_on($file, Some(stringify!($encoding)), $variant, Some($pc));
                }
            )+
        }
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
        // 1,621 words of 32 bits, each raising its exception: a test per pc of the code window.
        undefined => "undefined" [t16, t32 {
            pc_20002000 = 0x2000_2000,
            pc_20002002 = 0x2000_2002,
            pc_20006ffc = 0x2000_6FFC,
            pc_20006ffe = 0x2000_6FFE,
            pc_2000a5ac = 0x2000_A5AC,
            pc_2000a5ae = 0x2000_A5AE,
            pc_2000dffc = 0x2000_DFFC,
            pc_2000dffe = 0x2000_DFFE,
        }],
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
        wfi => "wfi" [t1, t2],
        r#yield => "yield" [t1, t2],
    }
    json {
        fp_ldst => "fp_ldst.json",
        fp_move => "fp_move.json",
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
    /// The encoding of a vector of format 2; empty for a case of the inputs, whose name holds it.
    #[serde(default)]
    encoding: String,
    /// What the three regions around the pc hold, of a case of the inputs; format 2 has blocks instead.
    #[serde(skip)]
    pattern: Option<Pattern>,
}

/// The state before the instruction. The inputs add the special registers and both stack pointers; a file of format 2
/// has CONTROL, the masks, and the inactive stack pointer 0, and adds the FP registers and the context they stand in,
/// with which its core has the FPU.
#[derive(Deserialize)]
struct Initial {
    regs: [u32; 16],
    xpsr: u32,
    #[serde(flatten)]
    special: Option<Special>,
    #[serde(default)]
    mem: Vec<Block>,
    exclusive: Option<serde_json::Value>,
    fp: Option<Box<FpRegisters>>,
    #[serde(default)]
    fixed: FpContext,
}

/// S0 to S31 and FPSCR of a vector of format 2.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
struct FpRegisters {
    s: [u32; 32],
    fpscr: u32,
}

/// The FP context of a vector of format 2 where it differs from the others': CP10 and CP11 on, a context active, and
/// FPDSCR 0.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
struct FpContext {
    cpacr: Option<u32>,
    fpdscr: Option<u32>,
    control_fpca: Option<bool>,
}

/// CPACR with CP10 and CP11 on for both privileges [DDI0553 rB.z §D1.2.14 p.1483].
const CP10_CP11: u32 = 0xF << 20;

/// CONTROL.FPCA: an FP context is active [DDI0553 rB.z §D1.2.29 p.1517].
const FPCA: u32 = 1 << 2;

/// The special registers, both stack pointers, and their limits of a case of the inputs.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
struct Special {
    msp: u32,
    psp: u32,
    primask: u32,
    faultmask: u32,
    basepri: u32,
    control: u32,
    msplim: u32,
    psplim: u32,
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
    fp: Option<Box<FpRegisters>>,
}

/// The encoding of an id `<encoding> <row>`, in lower case.
fn encoding(id: &str) -> String {
    id.split(' ').next().unwrap_or_default().to_lowercase()
}

/// The name the runs give an exception ([`exception`]): the format's.
fn exception_name(e: &format::Exception) -> serde_json::Value {
    match e {
        format::Exception::Other(other) => serde_json::json!({ "other": other }),
        named => named.name().unwrap_or_default().into(),
    }
}

/// The vector of `input` and its expected line `e`, of the class `slug`, named `<slug>/<id>`: the input's state with the
/// line's masks, and its outcome.
fn vector(slug: &str, input: &format::Input, e: &format::Expected) -> Vector {
    let s = input.state.with_masks(e.masks);
    let initial = Initial {
        regs: s.regs,
        xpsr: s.xpsr,
        special: Some(Special {
            msp: s.msp,
            psp: s.psp,
            primask: s.primask,
            faultmask: s.faultmask,
            basepri: s.basepri,
            control: s.control,
            msplim: s.msplim,
            psplim: s.psplim,
        }),
        mem: Vec::new(),
        exclusive: s
            .exclusive
            .map(|x| serde_json::json!({ "addr": x.addr, "size": x.size })),
        fp: None,
        fixed: FpContext::default(),
    };
    let outcome = match &e.outcome {
        format::Outcome::Exception(x) => Outcome::Exception(exception_name(x)),
        format::Outcome::Final(end) => Outcome::Final(Final {
            regs: end.regs,
            xpsr: end.xpsr,
            special: Some(Special {
                msp: end.msp,
                psp: end.psp,
                primask: end.primask,
                faultmask: end.faultmask,
                basepri: end.basepri,
                control: end.control,
                msplim: end.msplim,
                psplim: end.psplim,
            }),
            writes: end
                .writes
                .iter()
                .map(|b| Block {
                    addr: b.addr,
                    data: format::to_hex(&b.data),
                })
                .collect(),
            fp: None,
        }),
    };
    Vector {
        name: format!("{slug}/{}", input.id()),
        insn: input.insn.to_string(),
        initial,
        outcome,
        encoding: String::new(),
        pattern: Some(input.pattern),
    }
}

fn hex(data: &str) -> Vec<u8> {
    (0..data.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&data[i..i + 2], 16).expect("a hex byte"))
        .collect()
}

/// The instruction's bytes: its halfwords, each little-endian, the first at the lower address.
fn instruction(insn: &str) -> Vec<u8> {
    insn.split(' ')
        .flat_map(|h| {
            u16::from_str_radix(h, 16)
                .expect("a hex halfword")
                .to_le_bytes()
        })
        .collect()
}

/// The memory is the windows to the byte (`sim_vectors_format::layout`): the code window's 64 KiB from `0x2000_0000`,
/// a flash, which keeps its bytes under a write, the data window's 12 KiB from `0x2001_8000` and the stack window's
/// 8 KiB after it, RAMs; nothing mapped around them, 32 KiB unmapped after the code window. Format 2 keeps the AN505
/// map: the RAM's 4 MiB from `0x1000_0000`, a RAM but the code window's 128 KiB from `0x1010_0000`, a flash; nothing
/// mapped on either side.
#[test]
fn the_memory_is_the_windows_layout() {
    fn check<C: Format>(cases: &[(u32, Result<(), FaultKind>, Option<u8>)]) {
        let mut bus = C::zeros();
        for &(addr, access, byte) in cases {
            let written = Transfers::split(addr, Width::W8)
                .write(1, &mut |t, v| bus.write(t, v, || Instant::from_ps(0)));
            assert_eq!(written.map_err(|f| f.kind), access, "{addr:#010x}");
            assert_eq!(byte_at(&bus, addr), byte, "{addr:#010x}");
        }
    }
    check::<Windows>(&[
        (0x1FFF_FFFF, Err(FaultKind::Bus), None),
        (0x2000_0000, Ok(()), Some(0)),
        (0x2000_FFFF, Ok(()), Some(0)),
        (0x2001_0000, Err(FaultKind::Bus), None),
        (0x2001_7FFF, Err(FaultKind::Bus), None),
        (0x2001_8000, Ok(()), Some(1)),
        (0x2001_AFFF, Ok(()), Some(1)),
        (0x2001_B000, Ok(()), Some(1)),
        (0x2001_CFFF, Ok(()), Some(1)),
        (0x2001_D000, Err(FaultKind::Bus), None),
    ]);
    check::<An505>(&[
        (0x0FFF_FFFF, Err(FaultKind::Bus), None),
        (0x1000_0000, Ok(()), Some(1)),
        (0x100F_FFFF, Ok(()), Some(1)),
        (0x1010_0000, Ok(()), Some(0)),
        (0x1011_FFFF, Ok(()), Some(0)),
        (0x1012_0000, Ok(()), Some(1)),
        (0x103F_FFFF, Ok(()), Some(1)),
        (0x1040_0000, Err(FaultKind::Bus), None),
    ]);
}

/// The memory of a format as a chip: its windows, all zero on a new bus, and the vector table.
trait Format: Chip + Sized {
    /// The chip's bus, every window all zero, the vector table at [`TABLE`].
    fn zeros() -> Bus<Self>;
}

/// The vector table, VTOR, in a flash of its own, which no vector's code, data, or access reaches: the entry of
/// exception `n` the address of its handler, each a `BKPT`, which halts, with halting debug on, at the handler of the
/// exception taken (specs/planned/exceptions/synchronous-exceptions.md, "Oracle tests").
const TABLE: u32 = 0x0F00_0000;
const TABLE_SIZE: u32 = 0x100;

/// The address of the handler of exception `n`, after the table's 16 entries.
const fn handler(n: u32) -> u32 {
    TABLE + 0x80 + 4 * n
}

/// The target of the vector table of a chip whose state `S` holds its flash at `table`.
macro_rules! table {
    ($s:ty) => {
        Target {
            base: TABLE,
            shape: Shape::of::<Flash<TABLE_SIZE>>(),
            read: |s: &mut $s, view, access| sim::memory::read(&mut s.table, view, access),
            write: |s: &mut $s, view, access, value| {
                sim::memory::write(&mut s.table, view, access, value)
            },
        }
    };
}

/// Writes the vector table into `bus`: entry `n`, 1 to 15, the Thumb address of `handler(n)`, which holds a `BKPT`.
fn with_table<C: Chip>(mut bus: Bus<C>) -> Bus<C> {
    let view = bus.view_mut(TABLE).expect("the table has a view");
    for n in 1..16 {
        let (entry, at) = ((4 * n) as usize, (handler(n) - TABLE) as usize);
        view[entry..entry + 4].copy_from_slice(&(handler(n) | 1).to_le_bytes());
        view[at..at + 2].copy_from_slice(&0xBE00_u16.to_le_bytes());
    }
    bus
}

/// The oracles' windows as a chip's state: the code window's flash, the data window's RAM, and the stack window's.
#[derive(Clone, Debug, PartialEq)]
struct Windows {
    table: Flash<TABLE_SIZE>,
    code: Flash<CODE_SIZE>,
    data: Ram<DATA_SIZE>,
    stack: Ram<STACK_SIZE>,
}

impl Chip for Windows {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        table!(Windows),
        Target {
            base: CODE,
            shape: Shape::of::<Flash<CODE_SIZE>>(),
            read: |w, view, access| sim::memory::read(&mut w.code, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.code, view, access, value),
        },
        Target {
            base: DATA,
            shape: Shape::of::<Ram<DATA_SIZE>>(),
            read: |w, view, access| sim::memory::read(&mut w.data, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.data, view, access, value),
        },
        Target {
            base: STACK,
            shape: Shape::of::<Ram<STACK_SIZE>>(),
            read: |w, view, access| sim::memory::read(&mut w.stack, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.stack, view, access, value),
        },
    ];
}

impl Format for Windows {
    fn zeros() -> Bus<Self> {
        with_table(Bus::new(Self {
            table: Flash,
            code: Flash,
            data: Ram,
            stack: Ram,
        }))
    }
}

/// The bytes of RAM above the stack window of [`Second`]: the data and the stack windows with them 64 KiB, a memory.
/// Above, not below: the code window's end lies less than 64 KiB below the data window.
const ABOVE_SIZE: u32 = 0x1_0000 - DATA_SIZE - STACK_SIZE;
/// The base and the bytes of the larger RAM of [`Second`], the map's first memory.
const FIRST: u32 = 0x3000_0000;
const FIRST_SIZE: u32 = 0x2_0000;

/// The windows with RAM above the stack window, so that the data and the stack lie in a memory of 64 KiB, and a larger
/// RAM apart, the map's first memory: the data in the map's second memory, which an access tests in its cold path
/// (specs/planned/memory-access/fast-path.md, "Coverage").
#[derive(Clone, Debug, PartialEq)]
struct Second {
    table: Flash<TABLE_SIZE>,
    code: Flash<CODE_SIZE>,
    data: Ram<DATA_SIZE>,
    stack: Ram<STACK_SIZE>,
    above: Ram<ABOVE_SIZE>,
    first: Ram<FIRST_SIZE>,
}

impl Chip for Second {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        table!(Second),
        Target {
            base: CODE,
            shape: Shape::of::<Flash<CODE_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.code, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.code, view, access, value),
        },
        Target {
            base: DATA,
            shape: Shape::of::<Ram<DATA_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.data, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.data, view, access, value),
        },
        Target {
            base: STACK,
            shape: Shape::of::<Ram<STACK_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.stack, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.stack, view, access, value),
        },
        Target {
            base: STACK + STACK_SIZE,
            shape: Shape::of::<Ram<ABOVE_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.above, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.above, view, access, value),
        },
        Target {
            base: FIRST,
            shape: Shape::of::<Ram<FIRST_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.first, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.first, view, access, value),
        },
    ];
}

impl Format for Second {
    fn zeros() -> Bus<Self> {
        with_table(Bus::new(Self {
            table: Flash,
            code: Flash,
            data: Ram,
            stack: Ram,
            above: Ram,
            first: Ram,
        }))
    }
}

/// The bus of [`Second`] holds each window's bytes, and each target's shape is its model's (`shape-is-the-model-s`).
#[test]
fn the_second_memory_chip_holds_each_window_s_bytes_of_its_model_s_shape() {
    let bus = Second::zeros();
    let lengths: Vec<usize> = Second::TARGETS
        .iter()
        .map(|t| bus.view(t.base).expect("each window has a view").len())
        .collect();
    assert_eq!(
        lengths,
        [
            TABLE_SIZE, CODE_SIZE, DATA_SIZE, STACK_SIZE, ABOVE_SIZE, FIRST_SIZE
        ]
        .map(|n| n as usize)
    );
    let shapes: Vec<Shape> = Second::TARGETS.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<Flash<TABLE_SIZE>>(),
            Shape::of::<Flash<CODE_SIZE>>(),
            Shape::of::<Ram<DATA_SIZE>>(),
            Shape::of::<Ram<STACK_SIZE>>(),
            Shape::of::<Ram<ABOVE_SIZE>>(),
            Shape::of::<Ram<FIRST_SIZE>>(),
        ]
    );
}

/// The AN505 map of format 2 as a chip's state: the RAM below the code window, the code window's flash, and the RAM
/// above.
#[derive(Clone, Debug, PartialEq)]
struct An505 {
    table: Flash<TABLE_SIZE>,
    below: Ram<{ AN505_CODE - AN505_RAM }>,
    code: Flash<{ AN505_CODE_END - AN505_CODE }>,
    above: Ram<{ AN505_RAM_END - AN505_CODE_END }>,
}

impl Chip for An505 {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        table!(An505),
        Target {
            base: AN505_RAM,
            shape: Shape::of::<Ram<{ AN505_CODE - AN505_RAM }>>(),
            read: |m, view, access| sim::memory::read(&mut m.below, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.below, view, access, value),
        },
        Target {
            base: AN505_CODE,
            shape: Shape::of::<Flash<{ AN505_CODE_END - AN505_CODE }>>(),
            read: |m, view, access| sim::memory::read(&mut m.code, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
        },
        Target {
            base: AN505_CODE_END,
            shape: Shape::of::<Ram<{ AN505_RAM_END - AN505_CODE_END }>>(),
            read: |m, view, access| sim::memory::read(&mut m.above, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.above, view, access, value),
        },
    ];
}

impl Format for An505 {
    fn zeros() -> Bus<Self> {
        with_table(Bus::new(Self {
            table: Flash,
            below: Ram,
            code: Flash,
            above: Ram,
        }))
    }
}

/// The parts of the AN505 map that the vectors of format 2 use: the code window, and the 64 KiB of the RAM at each of
/// [`AN505_DATA`] and [`AN505_STACK`]. An access anywhere else faults, and the comparison of the memory after each
/// completion reads 256 KiB in place of [`An505`]'s 4 MiB, which keeps the unit tests' limits on a busy machine.
#[derive(Clone, Debug, PartialEq)]
struct Used {
    table: Flash<TABLE_SIZE>,
    code: Flash<{ AN505_CODE_END - AN505_CODE }>,
    data: Ram<AN505_USED>,
    stack: Ram<AN505_USED>,
}

impl Chip for Used {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        table!(Used),
        Target {
            base: AN505_CODE,
            shape: Shape::of::<Flash<{ AN505_CODE_END - AN505_CODE }>>(),
            read: |m, view, access| sim::memory::read(&mut m.code, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
        },
        Target {
            base: AN505_DATA,
            shape: Shape::of::<Ram<AN505_USED>>(),
            read: |m, view, access| sim::memory::read(&mut m.data, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.data, view, access, value),
        },
        Target {
            base: AN505_STACK,
            shape: Shape::of::<Ram<AN505_USED>>(),
            read: |m, view, access| sim::memory::read(&mut m.stack, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.stack, view, access, value),
        },
    ];
}

impl Format for Used {
    fn zeros() -> Bus<Self> {
        with_table(Bus::new(Self {
            table: Flash,
            code: Flash,
            data: Ram,
            stack: Ram,
        }))
    }
}

/// Sorted and apart, checked at compile time; the bus holds bytes over each whole window of both formats' chips.
#[test]
fn each_format_s_bus_holds_each_window_s_bytes() {
    fn lengths_and_sizes<C: Format>() -> (Vec<usize>, Vec<usize>) {
        let bus = C::zeros();
        let lengths = C::TARGETS.iter().map(|t| {
            let view = bus.view(t.base).expect("each window has a view");
            view.len()
        });
        let sizes = C::TARGETS.iter().map(|t| t.shape.size() as usize);
        (lengths.collect(), sizes.collect())
    }
    let (lengths, sizes) = lengths_and_sizes::<Windows>();
    assert_eq!(lengths, sizes);
    let (lengths, sizes) = lengths_and_sizes::<An505>();
    assert_eq!(lengths, sizes);
}

/// The base of the window of `C` that holds `addr`, if one does.
fn window_of<C: Chip>(addr: u32) -> Option<u32> {
    let target = C::TARGETS
        .iter()
        .find(|t| addr >= t.base && addr - t.base < t.shape.size())?;
    Some(target.base)
}

/// The byte at `addr` of `bus`, read from the bus's bytes: no access, no time; `None` outside its windows.
fn byte_at<C: Chip>(bus: &Bus<C>, addr: u32) -> Option<u8> {
    let base = window_of::<C>(addr)?;
    bus.view(addr)?.get((addr - base) as usize).copied()
}

/// Writes `bytes` from `addr` on into the bus's bytes, inside one window: no access, no time.
fn poke<C: Chip>(bus: &mut Bus<C>, addr: u32, bytes: &[u8]) {
    let base = window_of::<C>(addr).expect("a vector's bytes lie in a window");
    let view = bus.view_mut(addr).expect("each window has a view");
    view[(addr - base) as usize..][..bytes.len()].copy_from_slice(bytes);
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
    fn fresh<C: Format>(&mut self, vector: &Vector) -> Bus<C> {
        let kept = (
            std::mem::take(&mut self.regions),
            std::mem::take(&mut self.points),
        );
        let space = self.before(None, vector);
        (self.regions, self.points) = kept;
        space
    }

    /// The memory the next vector starts from: `left`, the memory the last run left where it completed; else none, a
    /// fresh memory, which holds nothing the last vector put there.
    fn left<C: Chip>(&mut self, left: Option<Bus<C>>) -> Option<Bus<C>> {
        if left.is_none() {
            (self.regions, self.points) = (Vec::new(), Vec::new());
        }
        left
    }

    /// The memory of `vector` before its run from `space`, the memory the last vector's run left (none for the first
    /// and after a run that didn't complete: all zero): the last vector's instruction and writes put back, then only
    /// the regions that differ from the last vector's written, a region it no longer has zeroed, and the vector's
    /// blocks (format 2) and instruction.
    fn before<C: Format>(&mut self, space: Option<Bus<C>>, vector: &Vector) -> Bus<C> {
        let mut b = space.unwrap_or_else(C::zeros);
        for (addr, byte) in std::mem::take(&mut self.points).into_iter().rev() {
            poke(&mut b, addr, &[byte]);
        }
        let pc = vector.initial.regs[15];
        let filled: Vec<Filled> = vector.pattern.map_or_else(Vec::new, |p| {
            let all = regions(pc).into_iter().filter(|(start, end)| start < end);
            all.map(|(start, end)| (start, end, p)).collect()
        });
        let last = std::mem::take(&mut self.regions);
        for &(start, end, _) in last.iter().filter(|r| !filled.contains(r)) {
            poke(&mut b, start, &vec![0; (end - start) as usize]);
        }
        for &region in filled.iter().filter(|r| !last.contains(r)) {
            poke(&mut b, region.0, self.region(region));
        }
        let mut points = Vec::new();
        for (addr, byte) in bytes_of(&vector.initial.mem) {
            poke(&mut b, addr, &[byte]);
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
            poke(&mut b, addr, &[byte]);
        }
        for addr in writes_of(vector).into_keys() {
            points.push((addr, fill(self, addr)));
        }
        self.regions = filled;
        self.points = points;
        b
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

/// The core of `vector`, an input's, its memory all zero but the vector's bytes.
fn core(vector: &Vector) -> Core<Armv8m, Bus<Windows>> {
    core_on(vector, Memory::default().before(None, vector))
}

/// The core of `vector` on `bus`, which holds the vector's bytes.
fn core_on<C: Chip>(vector: &Vector, bus: Bus<C>) -> Core<Armv8m, Bus<C>> {
    core_costing(vector, bus, |_| Cycles1::ONE)
}

/// The FP state of `vector`: that of a core with the FPU where the vector has FP registers, else of one without.
fn fp_state(initial: &Initial) -> FpState {
    let Some(fp) = &initial.fp else {
        return FpState::new(Fpu::NONE);
    };
    let mut state = FpState::new(Fpu::FPV5_SINGLE);
    state.set_s(fp.s);
    state.set_fpscr(fp.fpscr);
    state.set_cpacr(initial.fixed.cpacr.unwrap_or(CP10_CP11));
    state.set_fpdscr(initial.fixed.fpdscr.unwrap_or(0));
    state
}

/// [`core_on`] with the cycles of each class that `cost` gives.
fn core_costing<C: Chip>(
    vector: &Vector,
    bus: Bus<C>,
    cost: fn(CostClass) -> Cycles1,
) -> Core<Armv8m, Bus<C>> {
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
        fp: fp_state(initial),
        ..Armv8mState::default()
    };
    state.r.copy_from_slice(&regs[..13]);
    if initial.fp.is_some() && initial.fixed.control_fpca != Some(false) {
        state.control = FPCA;
    }
    if let Some(s) = initial.special {
        state.other_sp = if s.control & SPSEL == 0 { s.psp } else { s.msp };
        state.primask = s.primask;
        state.faultmask = s.faultmask;
        state.basepri = s.basepri;
        state.control = s.control;
        // The stack limits, which the instructions that write SP and the exception entry check.
        state.limits.set_msplim(s.msplim);
        state.limits.set_psplim(s.psplim);
    }
    state.ge = (xpsr >> 16) & 0xF;
    state.itstate = itstate(xpsr);
    state.exclusive = u32::from(initial.exclusive.is_some());
    // The oracles' prelude starts with a SEV.
    state.event = 1;
    // The vector table, and halting debug, so that a taken exception halts at its handler.
    (state.vtor, state.halting_debug) = (TABLE, 1);
    state.pc = pc;
    let priority_bits = PriorityBits::new(4).expect("4 priority bits are valid");
    let mut arch = Armv8m::new(
        Armv8mConfig {
            priority_bits,
            dsp: true,
        },
        cost,
    )
    .expect("a valid Armv8-M configuration");
    *arch.state_mut() = state;
    Core::new(arch, bus)
}

/// The budget of a run of `cycles` at 160 MHz from the machine's start: one for a vector's instruction.
fn budget(cycles: u64) -> Budget {
    Budget {
        clock: Clock::new(
            Freq::from_hz(160_000_000).expect("a nonzero frequency"),
            Instant::from_ps(0),
        ),
        cycles: CycleCount::new(cycles),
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

/// The name a vector gives the exception of a run that ended at `end` in `state`, its instruction at `pc`: a BKPT, with
/// halting debug on, halts at its own address, `bkpt` [DDI0553 rB.z §B13.4.4 p.334]; an exception taken, in its
/// handler: `SVCall`, IPSR 11, is `svc`; every fault, escalated from reset to `HardFault`, its cause in CFSR, read
/// through the `testing` seam [DDI0553 rB.z §D1.2.11 p.1477]. `None` for a run that took none.
fn exception(end: CoreState<Stop>, pc: u32, state: &Armv8mState) -> Option<&'static str> {
    let halted = CoreState::Stopped {
        stop: Stop::Halted,
        pc,
    };
    if end == halted {
        return Some("bkpt");
    }
    match state.ipsr {
        0 => return None,
        11 => return Some("svc"),
        _ => {}
    }
    // UFSR's bits [DDI0553 rB.z §D1.2.270 p.1897-1899]; any of BFSR or MMFSR, a fault of an access.
    let ufsr = [
        (0, "undef_instr"),
        (1, "inv_state"),
        (2, "inv_pc"),
        (3, "no_cp"),
        (4, "stack_overflow"),
        (8, "unaligned"),
        (9, "div_by_zero"),
    ];
    ufsr.into_iter()
        .find(|&(bit, _)| state.cfsr & 1 << (16 + bit) != 0)
        .map(|(_, name)| name)
        .or((state.cfsr & 0xFFFF != 0).then_some("a memory fault"))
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
        fp: Box<FpRegisters>,
    },
}

/// A vector's run: what it gave, and the memory it left where it completed: after an exception or a sleep none, so that
/// a run that ends otherwise copies no memory, and the next vector starts from a fresh one.
struct Run<C: Chip = Windows> {
    ran: Ran,
    memory: Option<Bus<C>>,
}

/// The memory a completed `run` left.
fn left<C: Chip>(run: &mut Run<C>) -> &mut Bus<C> {
    run.memory
        .as_mut()
        .expect("a completed run keeps its memory")
}

/// The special registers, both stack pointers, and their limits of `state`, in Thread mode.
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
        msplim: state.limits.msplim(),
        psplim: state.limits.psplim(),
    }
}

/// The vector on the translator, its instruction a block of its own; the UNPREDICTABLE cases resolve as the
/// Cortex-M33's.
fn translator(vector: &Vector) -> Run {
    ran(core(vector))
}

/// The translator of a test's vectors, of the smallest arena, since a vector is one block of one instruction, and the
/// pcs of the blocks it holds.
struct Runner<C: Chip = Windows> {
    translator: Translator<Armv8m, C>,
    pcs: BTreeSet<u32>,
}

impl<C: Chip> Runner<C> {
    fn new() -> Self {
        Self {
            translator: sim_engine::__private::with_arena(512 << 10)
                .expect("a translator with an arena of 512 KiB"),
            pcs: BTreeSet::new(),
        }
    }

    /// A runner whose translator has the fast path off, every access through the helper: the oracle of the fast path
    /// (specs/planned/memory-access/fast-path.md, "Tests that decide done").
    fn off() -> Self {
        Self {
            translator: sim_engine::__private::without_fast_path()
                .expect("a translator with the fast path off"),
            pcs: BTreeSet::new(),
        }
    }
}

/// The run of `core` on a translator of its own, as [`translator`].
fn ran(core: Core<Armv8m, Bus<Windows>>) -> Run {
    ran_on(&mut Runner::new(), core)
}

/// The run of `core` on `runner`'s translator, flushed first where it holds a block at the core's pc: no block of
/// another vector at the same pc runs in its place. A block is translated where it runs, one instruction at its pc, so
/// one at another pc never runs.
fn ran_on<C: Chip>(runner: &mut Runner<C>, mut core: Core<Armv8m, Bus<C>>) -> Run<C> {
    let arch = core
        .arch()
        .clone()
        .with_unpredictable(sim_model_cortex_m::unpredictable::m33);
    *core.arch_mut() = sim_arch_armv8m::__private::with_block_cap(arch, NonZeroUsize::MIN)
        .expect("Armv8m with blocks of one instruction");
    let pc = core.arch().state().pc;
    if !runner.pcs.insert(pc) {
        sim_engine::__private::flush(&mut runner.translator);
        runner.pcs = BTreeSet::from([pc]);
    }
    let mut end = runner.translator.run(&mut core, budget(1)).core;
    // An exception the instruction raised, at its own address or, SVC's, at the next one's, its entry past the one
    // cycle, or one taken: run on for the entry's cycle, which stops in its handler, with the cause in CFSR. One raised
    // at another address, the fetch's at a branch's target, is the next instruction's: the instruction completed.
    let state = core.arch().state();
    let raised = state.exception == u32::from(Exception::Svc)
        || (state.exception != u32::from(Exception::None) && state.ret == pc);
    if raised || state.ipsr != 0 {
        end = runner.translator.run(&mut core, budget(1)).core;
    }
    let state = core.arch().state();
    let ran = if let Some(name) = exception(end, pc, state) {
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
            fp: Box::new(FpRegisters {
                s: state.fp.s(),
                fpscr: state.fp.fpscr(),
            }),
        }
    };
    let memory = matches!(ran, Ran::Final { .. }).then(|| core.bus().clone());
    Run { ran, memory }
}

/// The instruction's halfwords, the first at the lower address.
fn halfwords(insn: &str) -> Vec<u16> {
    insn.split(' ')
        .map(|h| u16::from_str_radix(h, 16).expect("a hex halfword"))
        .collect()
}

/// The first difference of `run`, a run of `vector`, from `outcome`.
fn verdict<C: Chip>(vector: &Vector, outcome: &Outcome, run: &Run<C>) -> Result<(), String> {
    match (outcome, &run.ran) {
        (Outcome::Exception(kind), Ran::Sleeping) if kind.as_str() == Some("sleep") => Ok(()),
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
                fp,
            },
        ) => match (expected.special, &expected.fp) {
            (Some(want), _) if want != *special => Err(format!(
                "special registers: expected {want:x?}, got {special:x?}"
            )),
            (_, Some(want)) if want != fp => {
                Err(format!("FP registers: expected {want:x?}, got {fp:x?}"))
            }
            _ => {
                let left = run.memory.as_ref();
                let left = left.expect("a completed run keeps its memory");
                compare(vector, expected, (regs, *xpsr, left))
            }
        },
    }
}

/// The registers, the xPSR, and the memory a completed run left against `expected`: each byte of the outcome's writes,
/// and each byte of format 2's blocks the outcome doesn't write, as before the run.
fn compare<C: Chip>(
    vector: &Vector,
    expected: &Final,
    (regs, xpsr, memory): (&[u32; 16], u32, &Bus<C>),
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
        let actual = byte_at(memory, addr);
        if actual == Some(byte) {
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
    std::fs::read_to_string(root().join(dir).join(name)).expect("the vector file reads")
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
            .expect("the JSON vector file parses")
            .tests;
    }
    let name = format!("{file}.txt");
    parse(
        file,
        &read("inputs", &name),
        &read("expected", &name),
        |id| encoding.is_none_or(|e| self::encoding(id) == e),
    )
    .expect("the vector files parse")
}

/// The vectors of the class `slug` of the texts of its inputs and its expected file, the lines whose id `keep` takes:
/// each input with its expected line, in order.
fn parse(
    slug: &str,
    inputs: &str,
    expected: &str,
    keep: impl Fn(&str) -> bool,
) -> Result<Vec<Vector>, String> {
    let inputs = format::InputFile::parse(inputs).map_err(|e| format!("{slug}: inputs: {e}"))?;
    let expected = format::ExpectedFile::parse(expected, &inputs)
        .map_err(|e| format!("{slug}: expected: {e}"))?;
    Ok(inputs
        .inputs
        .iter()
        .zip(&expected.lines)
        .filter(|(i, _)| keep(&i.id()))
        .map(|(i, e)| vector(slug, i, e))
        .collect())
}

/// Three inputs and their expected lines: a completion with a monitor, a memory pattern, and changes, with the masks it
/// holds with; an exception; and a lockup.
const INPUTS: &str = "I|ADD (immediate)|armv8m.main+dsp\n\
    enc=T3,i=0c5,insn=f102 0301,r0=0,r1=1,r2=2,r3=3,r4=4,r5=5,r6=6,r7=7,r8=8,r9=9,r10=a,r11=b,r12=c,r14=e,\
    r15=2000a5ac,xpsr=1000000,primask=1,basepri=20,mem=w78563412,mon=20019a58:4\n\
    enc=T3,i=0c6,insn=f102 0301,r0=0,r1=0,r2=0,r3=0,r4=0,r5=0,r6=0,r7=0,r8=0,r9=0,r10=0,r11=0,r12=0,\
    r14=0,r15=2000a5ae,xpsr=1000000,control=3,mem=f2/sp\n\
    enc=T3,i=0c7,insn=f102 0301,r0=0,r1=0,r2=0,r3=0,r4=0,r5=0,r6=0,r7=0,r8=0,r9=0,r10=0,r11=0,r12=0,\
    r14=0,r15=2000a5ae,xpsr=1000000,faultmask=1,mem=s\n";
const EXPECTED: &str = "E|ADD (immediate)|stm32u575\n\
    T3 0c5|1 0|r3=2 xpsr=81000000 basepri=40 w=20018001:aa\n\
    T3 0c6|0 0|!undef_instr\n\
    T3 0c7|0 1|!lockup\n";

/// An input and its expected line give the state and the outcome their fields hold.
#[test]
fn an_input_and_its_expected_line_are_read_as_the_readme_says() {
    let vectors =
        parse("add-immediate", INPUTS, EXPECTED, |_| true).expect("the example vectors parse");
    assert_eq!(vectors.len(), 3);
    let v = &vectors[0];
    assert_eq!(v.name, "add-immediate/T3 0c5");
    assert_eq!(v.initial.regs[13], 0x2001_B840);
    let special = v
        .initial
        .special
        .expect("the input sets the special registers");
    assert_eq!(
        (special.basepri, special.primask, special.faultmask),
        (0x20, 1, 0)
    );
    assert_eq!(
        v.pattern,
        Some("w78563412".parse().expect("the file parses"))
    );
    assert!(v.initial.exclusive.is_some() && vectors[1].initial.exclusive.is_none());
    assert_eq!(
        vectors[1].pattern,
        Some("f2/sp".parse().expect("the file parses"))
    );
    assert_eq!(
        vectors[2]
            .initial
            .special
            .expect("the vector has a special state")
            .faultmask,
        1
    );
}

/// An expected line's outcome holds with its masks; a line of an id `keep` leaves out isn't read.
#[test]
fn an_expected_lines_outcome_is_read_as_the_readme_says() {
    let vectors =
        parse("add-immediate", INPUTS, EXPECTED, |_| true).expect("the example vectors parse");
    let v = &vectors[0];
    let Outcome::Final(end) = &v.outcome else {
        panic!("a completion")
    };
    assert_eq!((end.regs[3], end.regs[15]), (2, 0x2000_a5b0));
    assert_eq!(
        (
            end.xpsr,
            end.special
                .expect("the outcome has the special registers")
                .basepri
        ),
        (0x8100_0000, 0x40)
    );
    assert_eq!(
        (end.writes[0].addr, end.writes[0].data.as_str()),
        (0x2001_8001, "aa")
    );
    let Outcome::Exception(kind) = &vectors[1].outcome else {
        panic!("an exception")
    };
    assert_eq!(kind.as_str(), Some("undef_instr"));
    let Outcome::Exception(kind) = &vectors[2].outcome else {
        panic!("a lockup")
    };
    assert_eq!(kind.as_str(), Some("lockup"));
    let only = parse("add-immediate", INPUTS, EXPECTED, |id| id.ends_with("0c6"))
        .expect("the kept vector parses");
    assert_eq!(only.len(), 1);
}

/// A line whose expected outcome is `!stack_overflow` is read as that exception, as any other; an input's limits are
/// its vector's, and an outcome's change of them its outcome's.
#[test]
fn a_stack_overflow_row_and_the_limits_are_read() {
    let expected = EXPECTED.replacen("!undef_instr", "!stack_overflow", 1);
    let vectors =
        parse("add-immediate", INPUTS, &expected, |_| true).expect("the example vectors parse");
    let Outcome::Exception(kind) = &vectors[1].outcome else {
        panic!("an exception")
    };
    assert_eq!(kind.as_str(), Some("stack_overflow"));
    let inputs = INPUTS.replacen("basepri=20", "basepri=20,msplim=2001b000,psplim=8", 1);
    let expected = EXPECTED.replacen("basepri=40", "basepri=40 msplim=0", 1);
    let vectors =
        parse("add-immediate", &inputs, &expected, |_| true).expect("the example vectors parse");
    let limits = |s: Option<Special>| s.map(|s| (s.msplim, s.psplim));
    assert_eq!(limits(vectors[0].initial.special), Some((0x2001_B000, 8)));
    let Outcome::Final(end) = &vectors[0].outcome else {
        panic!("a completion")
    };
    assert_eq!(limits(end.special), Some((0, 8)));
}

/// A malformed line is an error with its line's number, as are files of another format or of other lengths.
#[test]
fn a_malformed_line_is_an_error() {
    let bad_inputs = [
        INPUTS.replacen("r3=3,r4=4", "r4=4,r3=3", 1),
        INPUTS.replacen("mem=w78563412", "mem=x1", 1),
        INPUTS.replacen("mem=w78563412", "mem=f4", 1),
        INPUTS.replacen("mem=w78563412", "mem=sx", 1),
        INPUTS.replacen("mem=w78563412", "mem=wA", 1),
        INPUTS.replacen("mon=20019a58:4", "mon=20019a58", 1),
        INPUTS.replacen("r14=e,", "r13=2001b840,r14=e,", 1),
        INPUTS.replacen("basepri=20", "basepri=20,msplim=4", 1),
        INPUTS.replacen("I|", "A|", 1),
        INPUTS.replacen("i=0c7", "i=0c8", 1),
        INPUTS[..INPUTS.find("enc=T3,i=0c7").expect("the third input")].to_owned(),
    ];
    let bad_expected = [
        EXPECTED.replacen("r3=2", "r15=2", 1),
        EXPECTED.replacen("w=20018001:aa", "w=20018001:a", 1),
        EXPECTED.replacen("r3=2", "r3=2 r3=5", 1),
        EXPECTED.replacen("r3=2", "r3=2 r03=5", 1),
        EXPECTED.replacen("r3=2", "r3=A", 1),
        EXPECTED.replacen("aa\n", "aa|x\n", 1),
        EXPECTED.replacen("|1 0|", "|1|", 1),
        EXPECTED.replacen("!lockup", "!nothing", 1),
        EXPECTED.replacen("E|", "A|", 1),
        EXPECTED.replacen("|stm32u575", "|unicorn qemu", 1),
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
    assert!(
        err.err()
            .expect("a malformed value is an error")
            .contains("line 2")
    );
}

/// tests/vectors/README.md's patterns, a byte of each written out, and the regions around a pc.
#[test]
fn a_pattern_fills_its_bytes_as_the_readme_writes_them() {
    let p = |token: &str| {
        token
            .parse::<Pattern>()
            .expect("the token is a memory pattern")
    };
    assert_eq!(
        [0, 1, 2, 3].map(|a| p("w12345678").byte(DATA + a)),
        [0x78, 0x56, 0x34, 0x12]
    );
    // 0x2001_8005 * 37 % 125 is 52: 54 (0x36), with the sign of an odd address, of an even one's successor, of the
    // halfword's number, and of the word's.
    let at = DATA + 5;
    assert_eq!(
        [0, 1, 2, 3].map(|k| p(&format!("f{k}")).byte(at)),
        [0xB6, 0x36, 0x36, 0xB6]
    );
    assert_eq!(p("f0/sp").byte(at), 0xB4);
    // The word at 0x2001_8008, number 2: 0x2000_4000 + 2 * 64 + 3.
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

/// The chip and the translator a test of the oracles' windows' vectors runs them on (specs/planned/memory-access/fast-path.md,
/// "Tests that decide done"): the windows, the fast path on; the windows with their data in the map's second memory
/// ([`Second`]); or the windows, the fast path off. A test of each, so that each keeps the unit tests' limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    Map,
    Second,
    Off,
}

/// Runs the vectors of `file`, of `encoding` and at `pc` alone where given, on the translator, on `variant`, in order
/// on one memory; fails with no vector, with a vector of a class that doesn't decode to the class's instruction and the
/// encoding, and with the first few divergences.
fn run_on(file: &str, encoding: Option<&str>, variant: Variant, pc: Option<u32>) {
    let mut vectors = load(file, encoding);
    vectors.retain(|v| pc.is_none_or(|pc| v.initial.regs[15] == pc));
    assert!(
        !vectors.is_empty(),
        "{file} {encoding:?} {pc:x?}: no vector"
    );
    if let Some(encoding) = encoding {
        let class = class(file);
        let expected = (class != "undefined").then(|| (class.as_str(), encoding.to_owned()));
        for v in &vectors {
            assert_eq!(decoded(&v.insn), expected, "{}: decodes to", v.name);
        }
    }
    assert_none_diverges(&vectors, variant, &format!("{file} {encoding:?} {pc:x?}"));
}

/// Every eighth vector of the JSON file `file` from its vector `first`, 0 to 7, as [`run_on`] runs them.
fn run_eighth(file: &str, first: usize) {
    let vectors = eighth(load(file, None), first);
    assert!(!vectors.is_empty(), "{file} {first}: no vector");
    assert_none_diverges(&vectors, Variant::Map, &format!("{file} {first}"));
}

/// Every eighth of `vectors` from the one at `first`, 0 to 7.
fn eighth(vectors: Vec<Vector>, first: usize) -> Vec<Vector> {
    vectors.into_iter().skip(first).step_by(8).collect()
}

/// Fails with the first few divergences of `vectors`, those of `source`, on `variant`.
fn assert_none_diverges(vectors: &[Vector], variant: Variant, source: &str) {
    let failures = divergences(vectors.iter(), variant);
    let mut report = String::new();
    for failure in failures.iter().take(10) {
        writeln!(report, "{failure}").expect("writing to a String succeeds");
    }
    assert!(
        failures.is_empty(),
        "{} of {} vectors of {source} diverge; the first ones:\n{report}",
        failures.len(),
        vectors.len()
    );
}

/// The first difference of each of `vectors` from its outcome, run in order on one memory of their format, each
/// vector's bytes written where they differ from what the last run left, and on one translator, flushed between them;
/// the oracles' windows' vectors on `variant`.
fn divergences<'v>(vectors: impl Iterator<Item = &'v Vector>, variant: Variant) -> Vec<String> {
    let vectors: Vec<&Vector> = vectors.collect();
    match vectors.first() {
        Some(v) if v.pattern.is_none() => {
            let completes = |v: &&Vector| matches!(v.outcome, Outcome::Final(_));
            if vectors.iter().any(completes) {
                divergences_on(&vectors, Runner::<Used>::new())
            } else {
                divergences_on(&vectors, Runner::<An505>::new())
            }
        }
        _ => match variant {
            Variant::Map => divergences_on(&vectors, Runner::<Windows>::new()),
            Variant::Second => divergences_on(&vectors, Runner::<Second>::new()),
            Variant::Off => divergences_on(&vectors, Runner::<Windows>::off()),
        },
    }
}

/// The same, on the chip `C` of the vectors' format, on `runner`.
fn divergences_on<C: Format>(vectors: &[&Vector], mut runner: Runner<C>) -> Vec<String> {
    let mut memory = Memory::default();
    let mut space = None;
    let mut expected = Expected::default();
    let mut failures = Vec::new();
    for v in vectors {
        let before = memory.before(space.take(), v);
        let run = ran_on(&mut runner, core_on(v, before));
        let checked = verdict(v, &v.outcome, &run).and_then(|()| strays(expected.of(v), &run));
        if let Err(e) = checked {
            failures.push(format!("{}: {e}", v.name));
        }
        space = memory.left(run.memory);
    }
    failures
}

/// The memory a completed run of `vector` from `before` must leave: `before` with the outcome's writes; none for an
/// exception, whose state after the entry isn't compared.
fn after<C: Chip>(before: &Bus<C>, vector: &Vector) -> Option<Bus<C>> {
    let Outcome::Final(end) = &vector.outcome else {
        return None;
    };
    let mut b = before.clone();
    for (addr, byte) in bytes_of(&end.writes) {
        poke(&mut b, addr, &[byte]);
    }
    Some(b)
}

/// What [`after`] gives, vector for vector, on one memory of its own: no copy of a chip's memory for each vector.
struct Expected<C: Chip> {
    memory: Memory,
    space: Option<Bus<C>>,
}

impl<C: Chip> Default for Expected<C> {
    fn default() -> Self {
        Self {
            memory: Memory::default(),
            space: None,
        }
    }
}

impl<C: Format> Expected<C> {
    /// The memory a completed run of `vector` must leave; none for an exception.
    fn of(&mut self, vector: &Vector) -> Option<&Bus<C>> {
        let Outcome::Final(end) = &vector.outcome else {
            return None;
        };
        let mut b = self.memory.before(self.space.take(), vector);
        for (addr, byte) in bytes_of(&end.writes) {
            poke(&mut b, addr, &[byte]);
        }
        Some(self.space.insert(b))
    }
}

/// Fails where `run` left another memory than `expected`, the memory before it with its outcome's writes: a store the
/// outcome doesn't name, at the first such byte of the data and stack windows.
fn strays<C: Chip>(expected: Option<&Bus<C>>, run: &Run<C>) -> Result<(), String> {
    match (expected, run.memory.as_ref()) {
        (Some(e), Some(left)) if e != left => {
            let first = (DATA..STACK + STACK_SIZE).find(|&a| byte_at(e, a) != byte_at(left, a));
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
        let mut runner = Runner::<Windows>::new();
        for v in vectors.iter().rev() {
            let before = memory.before(space.take(), v);
            assert!(
                before == memory.fresh::<Windows>(v),
                "{}: not its memory",
                v.name
            );
            let expected = after(&before, v);
            let run = ran_on(&mut runner, core_on(v, before));
            assert_eq!(verdict(v, &v.outcome, &run), Ok(()), "{}", v.name);
            assert_eq!(strays(expected.as_ref(), &run), Ok(()), "{}", v.name);
            space = memory.left(run.memory);
        }
    }
}

/// A store the outcome doesn't name diverges: a byte of the stack window changed, or of the code window.
#[test]
fn a_store_the_outcome_does_not_name_diverges() {
    let v = load("str-immediate", None)
        .into_iter()
        .find(|v| matches!(v.outcome, Outcome::Final(_)))
        .expect("str-immediate has a vector that completes");
    let before = Memory::default().before::<Windows>(None, &v);
    let expected = after(&before, &v);
    let mut run = ran(core_on(&v, before));
    assert_eq!(strays(expected.as_ref(), &run), Ok(()));
    let at = STACK + 4;
    let was = byte_at(left(&mut run), at).expect("the stack window holds the byte");
    poke(left(&mut run), at, &[was ^ 1]);
    let stray = strays(expected.as_ref(), &run).expect_err("a changed stack byte is a stray store");
    assert_eq!(stray, "a store the outcome doesn't name at 0x2001b004");
    poke(left(&mut run), at, &[was]);
    poke(left(&mut run), CODE, &[1]);
    let elsewhere =
        strays(expected.as_ref(), &run).expect_err("a changed code byte is a stray store");
    assert_eq!(elsewhere, "a store the outcome doesn't name");
    assert_eq!(strays(None, &run), Ok(()));
}

/// A run that leaves a byte of the outcome's writes other than the outcome has it diverges.
#[test]
fn a_write_the_run_does_not_make_diverges() {
    let v = load("str-immediate", None)
        .into_iter()
        .find(|v| matches!(&v.outcome, Outcome::Final(end) if !end.writes.is_empty()))
        .expect("str-immediate has a vector that writes");
    let mut run = translator(&v);
    assert_eq!(verdict(&v, &v.outcome, &run), Ok(()));
    let Outcome::Final(end) = &v.outcome else {
        panic!("a completion")
    };
    let at = end.writes[0].addr;
    let was = byte_at(left(&mut run), at).expect("a window holds the written byte");
    poke(left(&mut run), at, &[was ^ 1]);
    let diverged =
        verdict(&v, &v.outcome, &run).expect_err("a byte other than the outcome's diverges");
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
            .map(|l| encoding(l.split('|').next().expect("a line has an id")))
            .collect();
        let listed: BTreeSet<String> = listed.iter().map(|e| (*e).to_owned()).collect();
        assert_eq!(found, listed, "{slug}");
    }
}

/// An encoding with a test per pc has each of its vectors in one test: its pcs are apart, each holds vectors, and
/// every vector stands at one of them.
#[test]
fn each_vector_of_an_encoding_with_a_test_per_pc_is_in_one() {
    assert_ne!(SHARDS, []);
    for &(slug, encoding, pcs) in SHARDS {
        let listed: BTreeSet<u32> = pcs.iter().copied().collect();
        assert_eq!(listed.len(), pcs.len(), "{slug} {encoding}: a pc twice");
        let found: BTreeSet<u32> = load(slug, Some(encoding))
            .iter()
            .map(|v| v.initial.regs[15])
            .collect();
        assert_eq!(found, listed, "{slug} {encoding}");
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
        .expect("a WFE vector outside an IT block");
    assert_eq!(verdict(&v, &v.outcome, &translator(&v)), Ok(()));
    let mut asleep = core(&v);
    asleep.arch_mut().state_mut().event = 0;
    assert_eq!(
        verdict(&v, &v.outcome, &ran(asleep)),
        Err("expected completion, got a sleeping PE".to_owned())
    );
    let undefined = Outcome::Exception("undef_instr".into());
    let mut asleep = core(&v);
    asleep.arch_mut().state_mut().event = 0;
    assert_eq!(
        verdict(&v, &undefined, &ran(asleep)),
        Err("expected the exception \"undef_instr\", got a sleeping PE".to_owned())
    );
}

/// A run that halts at its own BKPT reports `bkpt`; one in `SVCall`'s handler `svc`; one in another handler the
/// cause of its CFSR.
#[test]
fn a_breakpoint_end_reports_bkpt() {
    let halted = |pc| CoreState::Stopped {
        stop: Stop::Halted,
        pc,
    };
    let state = |ipsr| Armv8mState {
        ipsr,
        cfsr: 1 << 19,
        ..Armv8mState::default()
    };
    assert_eq!(exception(halted(CODE), CODE, &state(0)), Some("bkpt"));
    assert_eq!(exception(CoreState::Running, CODE, &state(11)), Some("svc"));
    assert_eq!(
        exception(halted(handler(3)), CODE, &state(3)),
        Some("no_cp")
    );
    assert_eq!(exception(CoreState::Running, CODE, &state(0)), None);
    let v = load("bkpt", None)
        .into_iter()
        .next()
        .expect("a BKPT vector");
    assert!(matches!(translator(&v).ran, Ran::Exception("bkpt")));
}

/// The names of the files of the directory `dir` of the root, sorted.
fn names(dir: &str) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(root().join(dir))
        .expect("the vector directory reads")
        .map(|entry| {
            entry
                .expect("each directory entry reads")
                .file_name()
                .into_string()
                .expect("a file name is UTF-8")
        })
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
