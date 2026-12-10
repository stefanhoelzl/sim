//! The translator's cut properties (specs/architecture/testing.md "Concepts"): unit tests, one binary, counted for
//! coverage, a test per encoding and per fixed case. Every encoding of the described instructions stands in the rows
//! of a covering design over the columns of cases.rs; each row's run, cut as its row says up to the end of the word's
//! block, ends as one run and stops where the run at block cap 1 does. The fixed cases are earlier failures, each a
//! raw case with its cuts; `./x fuzz SECONDS` draws random cases and prints a failure as the line that adds it to
//! [`FIXED`], which then takes a test of its own in [`fixed`].
//!
//! carry.rs and flags.rs run programs of flag setters, scopes, and readers the same way, each its own design, and check
//! that each stop and each resume after it is the run at block cap 1's.

#![expect(
    clippy::expect_used,
    reason = "test helpers: each raw value is first reduced into its type's range, so its conversion can't fail"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

mod carry;
mod cases;
mod flags;
mod programs;

use std::borrow::Cow;
use std::collections::BTreeSet;

use sim::RunEnd;
use sim_isa_armv8m::__private::{Verdict, verdict};
use sim_isa_armv8m::Armv8m;
use sim_vectors::design::{design, pairs_of};
use sim_vectors::items::{Pair, pairs};
use sim_vectors::rng::hash;

use cases::{B_SELF, CODE, COUNTS, Case, Cuts, Form, RAM, System};

/// NOP (T1, §C2.4.128).
const NOP: u16 = 0xBF00;

/// The system registers at zero: Thread mode, privileged, no mask set.
const ZERO: System = System {
    q: 0,
    ge: 0,
    exclusive: 0,
    event: 0,
    control: 0,
    ipsr: 0,
    primask: 0,
    basepri: 0,
    faultmask: 0,
};

/// A fixed case: its name, the raw case, and its cuts.
struct Fixed {
    name: &'static str,
    case: Case,
    cuts: Cuts,
}

/// The registers of the earlier failures: each at the RAM's start but those named, R0 to R12 and LR.
const fn at_ram(small: [(usize, u32); 1]) -> [u32; 14] {
    let mut registers = [RAM; 14];
    registers[small[0].0] = small[0].1;
    registers
}

/// The cuts of the earlier failures: every cycle to 600, then 4000.
const EARLIER: Cuts = Cuts {
    first: 1,
    every: 1,
    last: 600,
    end: 4000,
    flags: None,
};

/// The fixed cases: the seven shrunk failures of the random property tests that came before, then the fuzzer's.
const FIXED: &[Fixed] = &[
    Fixed {
        name: "1c00 at block cap 1, one run",
        case: Case {
            code: Cow::Borrowed(&[0x1C00]),
            registers: [RAM; 14],
            flags: [false; 4],
            cap: 1,
            dsp: false,
            system: ZERO,
        },
        cuts: Cuts {
            first: 1,
            every: 1,
            last: 0,
            end: 4000,
            flags: None,
        },
    },
    Fixed {
        name: "1c00 at block cap 1",
        case: Case {
            code: Cow::Borrowed(&[0x1C00]),
            registers: [RAM; 14],
            flags: [false; 4],
            cap: 1,
            dsp: false,
            system: ZERO,
        },
        cuts: EARLIER,
    },
    Fixed {
        name: "bf01 e8bb 8800 4600 4600 4600 at block cap 1",
        case: Case {
            code: Cow::Borrowed(&[0xBF01, 0xE8BB, 0x8800, 0x4600, 0x4600, 0x4600]),
            registers: [RAM; 14],
            flags: [false; 4],
            cap: 1,
            dsp: false,
            system: ZERO,
        },
        cuts: EARLIER,
    },
    Fixed {
        name: "e843 2400 at block cap 1, r3 0",
        case: Case {
            code: Cow::Borrowed(&[0xE843, 0x2400]),
            registers: at_ram([(3, 0)]),
            flags: [false; 4],
            cap: 1,
            dsp: false,
            system: ZERO,
        },
        cuts: EARLIER,
    },
    Fixed {
        name: "e8cb 0141 fb15 f030 at block cap 2, r11 0",
        case: Case {
            code: Cow::Borrowed(&[0xE8CB, 0x0141, 0xFB15, 0xF030]),
            registers: at_ram([(11, 0)]),
            flags: [false; 4],
            cap: 2,
            dsp: false,
            system: ZERO,
        },
        cuts: EARLIER,
    },
    Fixed {
        name: "cf00 at block cap 7",
        case: Case {
            code: Cow::Borrowed(&[0xCF00]),
            registers: [RAM; 14],
            flags: [false; 4],
            cap: 7,
            dsp: false,
            system: ZERO,
        },
        cuts: EARLIER,
    },
    Fixed {
        name: "e843 4500 at block cap 1, r3 0xd9",
        case: Case {
            code: Cow::Borrowed(&[0xE843, 0x4500]),
            registers: at_ram([(3, 0xD9)]),
            flags: [false; 4],
            cap: 1,
            dsp: false,
            system: ZERO,
        },
        cuts: EARLIER,
    },
];

/// The fixed case `FIXED[index]` holds the property `holds`.
fn the_fixed_case_holds(index: usize, holds: fn(&Case, Cuts) -> Result<(), String>) {
    let fixed = &FIXED[index];
    let verdict = holds(&fixed.case, fixed.cuts);
    assert_eq!(verdict, Ok(()), "{}", fixed.name);
}

/// A test per fixed case, by its index in [`FIXED`], and per property, each on translators of its own.
mod fixed {
    use super::the_fixed_case_holds;

    sim_test_support::test_each!(the_fixed_case_holds; [
        c1c00_at_block_cap_1_one_run = 0,
        c1c00_at_block_cap_1 = 1,
        bf01_e8bb_8800_4600_4600_4600_at_block_cap_1 = 2,
        e843_2400_at_block_cap_1_r3_0 = 3,
        e8cb_0141_fb15_f030_at_block_cap_2_r11_0 = 4,
        cf00_at_block_cap_7 = 5,
        e843_4500_at_block_cap_1_r3_0xd9 = 6,
    ]; [
        ends_as_one_run = crate::cases::ends_as_one_run,
        stops_as_cap_1 = crate::cases::stops_as_cap_1,
    ]);

    /// The tests above take every fixed case: a new one needs its own test.
    #[test]
    fn every_fixed_case_has_a_test() {
        assert_eq!(super::FIXED.len(), 7);
    }
}

#[test]
fn each_neighbor_is_a_straight_line_instruction_that_keeps_the_registers_and_the_memory() {
    let isa = cases::isa_with(true);
    let quiet = cases::QUIET.iter().map(|n| (n, true));
    for ((name, words), quiet) in quiet.chain(cases::SETTING.iter().map(|n| (n, false))) {
        let halfwords = [words[0], words.get(1).copied().unwrap_or(0)];
        // Outside an IT block, and the first of an IT EQ block of four (ITSTATE 0x01).
        for itstate in [0x00, 0x01] {
            let found = verdict(&isa, halfwords, CODE, itstate);
            assert_eq!(
                found,
                Verdict::Instruction,
                "{name} at ITSTATE {itstate:#x}"
            );
        }
        // The neighbor alone, then after ITTTT EQ (T1, §C2.4.68) with Z set.
        for prefix in [&[][..], &[0xBF01]] {
            check_neighbor(name, words, prefix, quiet);
        }
    }
}

/// The neighbor `name` of the halfwords `words` after `prefix`, run one instruction a step from all flags set: its pc
/// past it, the registers and the memory kept, and the flags kept where `quiet`, else changed (the registers hold RAM
/// addresses, so no result is negative or zero).
fn check_neighbor(name: &str, words: &[u16], prefix: &[u16], quiet: bool) {
    let mut code = prefix.to_vec();
    code.extend(words);
    code.extend([NOP, NOP, NOP, B_SELF]);
    let case = Case {
        code: Cow::Owned(code),
        registers: core::array::from_fn(|i| {
            RAM + 4 * u32::try_from(i).expect("a register index fits a u32")
        }),
        flags: [true; 4],
        cap: 1,
        dsp: true,
        system: ZERO,
    };
    let start = cases::core(&case);
    let (mut stepped, mut translator) = (start.clone(), cases::translator());
    for _ in 0..=prefix.len() {
        let end = cases::step(&mut translator, &mut stepped);
        assert_eq!(end, RunEnd::BudgetSpent, "{name}");
    }
    let past = CODE
        + 2 * u32::try_from(prefix.len() + words.len()).expect("the program's length fits a u32");
    assert_eq!(stepped.state.pc, past, "{name}");
    let registers = |c: &sim_engine::Core<Armv8m, _>| (c.state.r, c.state.sp, c.state.lr);
    assert_eq!(registers(&stepped), registers(&start), "{name}");
    assert!(stepped.bus() == start.bus(), "{name}");
    let flags = |c: &sim_engine::Core<Armv8m, _>| [c.state.n, c.state.z, c.state.c, c.state.v];
    let kept = flags(&stepped) == flags(&start);
    assert_eq!(kept, quiet, "{name}: flags {:?}", flags(&stepped));
}

/// Every encoding's test runs [`rows`].
#[test]
fn the_rows_of_every_encoding_hold_every_pair_of_levels() {
    let held: BTreeSet<Pair> = rows().iter().flat_map(|row| pairs_of(row)).collect();
    let missing: Vec<Pair> = pairs(&COUNTS).filter(|p| !held.contains(p)).collect();
    assert_eq!(missing, []);
}

#[test]
fn the_list_of_encodings_is_the_tables_encodings() {
    let tables: Vec<(&str, &str)> = cases::forms()
        .iter()
        .map(|f| (f.name, f.encoding))
        .collect();
    assert_eq!(ENCODINGS, tables);
}

/// The rows every encoding runs: the design over the columns' level counts.
fn rows() -> Vec<Vec<usize>> {
    design(&COUNTS)
}

/// The encodings whose word no row retires: BKPT T1 ends every run at its breakpoint, in an IT block
/// too.
const NEVER_RETIRED: [(&str, &str); 1] = [("BKPT", "T1")];

/// The seed of the row `index` of `form`'s rows.
fn seed(form: &Form, index: usize) -> u64 {
    hash(&format!("{} {} {index}", form.name, form.encoding))
}

/// The rows of the encoding `encoding` of the instruction `name`: each row's case holds both properties, and in at
/// least one the run at block cap 1 retires the word without an exception, so that cuts land in the word's block,
/// in none for the encodings of [`NEVER_RETIRED`].
fn check_encoding(name: &str, encoding: &str) {
    let form = cases::forms()
        .into_iter()
        .find(|f| f.name == name && f.encoding == encoding)
        .expect("the form of the instruction and encoding exists");
    let mut retired = 0;
    for (index, row) in rows().iter().enumerate() {
        let planned = cases::systematic(&form, row, seed(&form, index));
        let (case, cuts) = (&planned.case, planned.cuts);
        let verdict = cases::check(case, cuts);
        assert_eq!(verdict, Ok(()), "row {index} {row:?}: {case:x?} {cuts:?}");
        retired += usize::from(planned.retired);
    }
    let raises = NEVER_RETIRED.contains(&(name, encoding));
    assert_eq!(retired == 0, raises, "{retired} rows retire the word");
}

/// A test per encoding, and the list of the encodings in the tables' order.
macro_rules! encodings {
    ($($test:ident: $name:literal $encoding:literal,)*) => {
        /// The encodings with a test, in the tables' order.
        const ENCODINGS: &[(&str, &str)] = &[$(($name, $encoding)),*];
        $(
            #[test]
            fn $test() {
                check_encoding($name, $encoding);
            }
        )*
    };
}

encodings! {
    add_immediate_t1: "ADD (immediate)" "T1",
    add_immediate_t2: "ADD (immediate)" "T2",
    add_immediate_t3: "ADD (immediate)" "T3",
    add_immediate_t4: "ADD (immediate)" "T4",
    add_sp_plus_immediate_t1: "ADD (SP plus immediate)" "T1",
    add_sp_plus_immediate_t2: "ADD (SP plus immediate)" "T2",
    add_sp_plus_immediate_t3: "ADD (SP plus immediate)" "T3",
    add_sp_plus_immediate_t4: "ADD (SP plus immediate)" "T4",
    add_register_t1: "ADD (register)" "T1",
    add_register_t2: "ADD (register)" "T2",
    add_register_t3: "ADD (register)" "T3",
    cmn_immediate_t1: "CMN (immediate)" "T1",
    cmp_immediate_t1: "CMP (immediate)" "T1",
    cmp_immediate_t2: "CMP (immediate)" "T2",
    mov_immediate_t1: "MOV (immediate)" "T1",
    mov_immediate_t2: "MOV (immediate)" "T2",
    mov_immediate_t3: "MOV (immediate)" "T3",
    mov_register_t1: "MOV (register)" "T1",
    mov_register_t2: "MOV (register)" "T2",
    mov_register_t3: "MOV (register)" "T3",
    mul_t1: "MUL" "T1",
    mul_t2: "MUL" "T2",
    and_immediate_t1: "AND (immediate)" "T1",
    and_register_t1: "AND (register)" "T1",
    and_register_t2: "AND (register)" "T2",
    bic_immediate_t1: "BIC (immediate)" "T1",
    bic_register_t1: "BIC (register)" "T1",
    bic_register_t2: "BIC (register)" "T2",
    orr_immediate_t1: "ORR (immediate)" "T1",
    orr_register_t1: "ORR (register)" "T1",
    orr_register_t2: "ORR (register)" "T2",
    orn_immediate_t1: "ORN (immediate)" "T1",
    orn_register_t1: "ORN (register)" "T1",
    eor_immediate_t1: "EOR (immediate)" "T1",
    eor_register_t1: "EOR (register)" "T1",
    eor_register_t2: "EOR (register)" "T2",
    mvn_immediate_t1: "MVN (immediate)" "T1",
    mvn_register_t1: "MVN (register)" "T1",
    mvn_register_t2: "MVN (register)" "T2",
    tst_immediate_t1: "TST (immediate)" "T1",
    tst_register_t1: "TST (register)" "T1",
    tst_register_t2: "TST (register)" "T2",
    teq_immediate_t1: "TEQ (immediate)" "T1",
    teq_register_t1: "TEQ (register)" "T1",
    adc_immediate_t1: "ADC (immediate)" "T1",
    adc_register_t1: "ADC (register)" "T1",
    adc_register_t2: "ADC (register)" "T2",
    sbc_immediate_t1: "SBC (immediate)" "T1",
    sbc_register_t1: "SBC (register)" "T1",
    sbc_register_t2: "SBC (register)" "T2",
    sub_immediate_t1: "SUB (immediate)" "T1",
    sub_immediate_t2: "SUB (immediate)" "T2",
    sub_immediate_t3: "SUB (immediate)" "T3",
    sub_immediate_t4: "SUB (immediate)" "T4",
    sub_register_t1: "SUB (register)" "T1",
    sub_register_t2: "SUB (register)" "T2",
    rsb_immediate_t1: "RSB (immediate)" "T1",
    rsb_immediate_t2: "RSB (immediate)" "T2",
    rsb_register_t1: "RSB (register)" "T1",
    cmp_register_t1: "CMP (register)" "T1",
    cmp_register_t2: "CMP (register)" "T2",
    cmp_register_t3: "CMP (register)" "T3",
    cmn_register_t1: "CMN (register)" "T1",
    cmn_register_t2: "CMN (register)" "T2",
    add_sp_plus_register_t1: "ADD (SP plus register)" "T1",
    add_sp_plus_register_t2: "ADD (SP plus register)" "T2",
    add_sp_plus_register_t3: "ADD (SP plus register)" "T3",
    sub_sp_minus_immediate_t1: "SUB (SP minus immediate)" "T1",
    sub_sp_minus_immediate_t2: "SUB (SP minus immediate)" "T2",
    sub_sp_minus_immediate_t3: "SUB (SP minus immediate)" "T3",
    sub_sp_minus_register_t1: "SUB (SP minus register)" "T1",
    adr_t1: "ADR" "T1",
    adr_t2: "ADR" "T2",
    adr_t3: "ADR" "T3",
    movt_t1: "MOVT" "T1",
    mov_movs_register_shifted_register_t1: "MOV, MOVS (register-shifted register)" "T1",
    mov_movs_register_shifted_register_t2: "MOV, MOVS (register-shifted register)" "T2",
    mla_t1: "MLA" "T1",
    mls_t1: "MLS" "T1",
    umull_t1: "UMULL" "T1",
    umlal_t1: "UMLAL" "T1",
    smull_t1: "SMULL" "T1",
    smlal_t1: "SMLAL" "T1",
    udiv_t1: "UDIV" "T1",
    sdiv_t1: "SDIV" "T1",
    clz_t1: "CLZ" "T1",
    rbit_t1: "RBIT" "T1",
    rev_t1: "REV" "T1",
    rev_t2: "REV" "T2",
    rev16_t1: "REV16" "T1",
    rev16_t2: "REV16" "T2",
    revsh_t1: "REVSH" "T1",
    revsh_t2: "REVSH" "T2",
    ubfx_t1: "UBFX" "T1",
    sbfx_t1: "SBFX" "T1",
    bfi_t1: "BFI" "T1",
    bfc_t1: "BFC" "T1",
    uxtb_t1: "UXTB" "T1",
    uxtb_t2: "UXTB" "T2",
    uxth_t1: "UXTH" "T1",
    uxth_t2: "UXTH" "T2",
    sxtb_t1: "SXTB" "T1",
    sxtb_t2: "SXTB" "T2",
    sxth_t1: "SXTH" "T1",
    sxth_t2: "SXTH" "T2",
    smulbb_smulbt_smultb_smultt_t1: "SMULBB, SMULBT, SMULTB, SMULTT" "T1",
    smlabb_smlabt_smlatb_smlatt_t1: "SMLABB, SMLABT, SMLATB, SMLATT" "T1",
    uxtab_t1: "UXTAB" "T1",
    uxtah_t1: "UXTAH" "T1",
    sxtab_t1: "SXTAB" "T1",
    sxtah_t1: "SXTAH" "T1",
    smulwb_smulwt_t1: "SMULWB, SMULWT" "T1",
    smlawb_smlawt_t1: "SMLAWB, SMLAWT" "T1",
    smuad_smuadx_t1: "SMUAD, SMUADX" "T1",
    smusd_smusdx_t1: "SMUSD, SMUSDX" "T1",
    smlad_smladx_t1: "SMLAD, SMLADX" "T1",
    smlsd_smlsdx_t1: "SMLSD, SMLSDX" "T1",
    smmul_smmulr_t1: "SMMUL, SMMULR" "T1",
    smmla_smmlar_t1: "SMMLA, SMMLAR" "T1",
    smmls_smmlsr_t1: "SMMLS, SMMLSR" "T1",
    smlalbb_smlalbt_smlaltb_smlaltt_t1: "SMLALBB, SMLALBT, SMLALTB, SMLALTT" "T1",
    smlald_smlaldx_t1: "SMLALD, SMLALDX" "T1",
    smlsld_smlsldx_t1: "SMLSLD, SMLSLDX" "T1",
    umaal_t1: "UMAAL" "T1",
    usad8_t1: "USAD8" "T1",
    usada8_t1: "USADA8" "T1",
    ssat16_t1: "SSAT16" "T1",
    usat16_t1: "USAT16" "T1",
    qadd_t1: "QADD" "T1",
    qsub_t1: "QSUB" "T1",
    qdadd_t1: "QDADD" "T1",
    qdsub_t1: "QDSUB" "T1",
    sadd8_t1: "SADD8" "T1",
    sadd16_t1: "SADD16" "T1",
    ssub8_t1: "SSUB8" "T1",
    ssub16_t1: "SSUB16" "T1",
    sasx_t1: "SASX" "T1",
    ssax_t1: "SSAX" "T1",
    qadd8_t1: "QADD8" "T1",
    qadd16_t1: "QADD16" "T1",
    qsub8_t1: "QSUB8" "T1",
    qsub16_t1: "QSUB16" "T1",
    qasx_t1: "QASX" "T1",
    qsax_t1: "QSAX" "T1",
    shadd8_t1: "SHADD8" "T1",
    shadd16_t1: "SHADD16" "T1",
    shsub8_t1: "SHSUB8" "T1",
    shsub16_t1: "SHSUB16" "T1",
    shasx_t1: "SHASX" "T1",
    shsax_t1: "SHSAX" "T1",
    uadd8_t1: "UADD8" "T1",
    uadd16_t1: "UADD16" "T1",
    usub8_t1: "USUB8" "T1",
    usub16_t1: "USUB16" "T1",
    uasx_t1: "UASX" "T1",
    usax_t1: "USAX" "T1",
    uqadd8_t1: "UQADD8" "T1",
    uqadd16_t1: "UQADD16" "T1",
    uqsub8_t1: "UQSUB8" "T1",
    uqsub16_t1: "UQSUB16" "T1",
    uqasx_t1: "UQASX" "T1",
    uqsax_t1: "UQSAX" "T1",
    uhadd8_t1: "UHADD8" "T1",
    uhadd16_t1: "UHADD16" "T1",
    uhsub8_t1: "UHSUB8" "T1",
    uhsub16_t1: "UHSUB16" "T1",
    uhasx_t1: "UHASX" "T1",
    uhsax_t1: "UHSAX" "T1",
    sel_t1: "SEL" "T1",
    pkhbt_pkhtb_t1: "PKHBT, PKHTB" "T1",
    sxtb16_t1: "SXTB16" "T1",
    uxtb16_t1: "UXTB16" "T1",
    sxtab16_t1: "SXTAB16" "T1",
    uxtab16_t1: "UXTAB16" "T1",
    ssat_t1: "SSAT" "T1",
    usat_t1: "USAT" "T1",
    ldrex_t1: "LDREX" "T1",
    ldrexb_t1: "LDREXB" "T1",
    ldrexh_t1: "LDREXH" "T1",
    strex_t1: "STREX" "T1",
    strexb_t1: "STREXB" "T1",
    strexh_t1: "STREXH" "T1",
    clrex_t1: "CLREX" "T1",
    lda_t1: "LDA" "T1",
    ldab_t1: "LDAB" "T1",
    ldah_t1: "LDAH" "T1",
    stl_t1: "STL" "T1",
    stlb_t1: "STLB" "T1",
    stlh_t1: "STLH" "T1",
    ldaex_t1: "LDAEX" "T1",
    ldaexb_t1: "LDAEXB" "T1",
    ldaexh_t1: "LDAEXH" "T1",
    stlex_t1: "STLEX" "T1",
    stlexb_t1: "STLEXB" "T1",
    stlexh_t1: "STLEXH" "T1",
    ldrt_t1: "LDRT" "T1",
    strt_t1: "STRT" "T1",
    ldrbt_t1: "LDRBT" "T1",
    strbt_t1: "STRBT" "T1",
    ldrht_t1: "LDRHT" "T1",
    strht_t1: "STRHT" "T1",
    ldrsbt_t1: "LDRSBT" "T1",
    ldrsht_t1: "LDRSHT" "T1",
    pld_literal_t1: "PLD (literal)" "T1",
    pld_pldw_immediate_t1: "PLD, PLDW (immediate)" "T1",
    pld_pldw_immediate_t2: "PLD, PLDW (immediate)" "T2",
    pld_pldw_register_t1: "PLD, PLDW (register)" "T1",
    pli_immediate_literal_t1: "PLI (immediate, literal)" "T1",
    pli_immediate_literal_t2: "PLI (immediate, literal)" "T2",
    pli_immediate_literal_t3: "PLI (immediate, literal)" "T3",
    pli_register_t1: "PLI (register)" "T1",
    reserved_hint_t1: "Reserved hint" "T1",
    reserved_hint_t2: "Reserved hint" "T2",
    reserved_hint_register: "Reserved hint" "REGISTER",
    reserved_hint_negative: "Reserved hint" "NEGATIVE",
    reserved_hint_positive: "Reserved hint" "POSITIVE",
    reserved_hint_literal: "Reserved hint" "LITERAL",
    mrs_t1: "MRS" "T1",
    msr_register_t1: "MSR (register)" "T1",
    cps_t1: "CPS" "T1",
    dmb_t1: "DMB" "T1",
    dsb_t1: "DSB" "T1",
    isb_t1: "ISB" "T1",
    csdb_t1: "CSDB" "T1",
    ssbb_t1: "SSBB" "T1",
    pssbb_t1: "PSSBB" "T1",
    svc_t1: "SVC" "T1",
    yield_t1: "YIELD" "T1",
    yield_t2: "YIELD" "T2",
    sev_t1: "SEV" "T1",
    sev_t2: "SEV" "T2",
    wfe_t1: "WFE" "T1",
    wfe_t2: "WFE" "T2",
    wfi_t1: "WFI" "T1",
    wfi_t2: "WFI" "T2",
    nocp_t1: "NOCP" "T1",
    nocp_t2: "NOCP" "T2",
    ldr_immediate_t1: "LDR (immediate)" "T1",
    ldr_immediate_t2: "LDR (immediate)" "T2",
    ldr_immediate_t3: "LDR (immediate)" "T3",
    ldr_immediate_t4: "LDR (immediate)" "T4",
    ldr_literal_t1: "LDR (literal)" "T1",
    ldr_literal_t2: "LDR (literal)" "T2",
    ldr_register_t1: "LDR (register)" "T1",
    ldr_register_t2: "LDR (register)" "T2",
    ldrb_immediate_t1: "LDRB (immediate)" "T1",
    ldrb_immediate_t2: "LDRB (immediate)" "T2",
    ldrb_immediate_t3: "LDRB (immediate)" "T3",
    ldrb_literal_t1: "LDRB (literal)" "T1",
    ldrb_register_t1: "LDRB (register)" "T1",
    ldrb_register_t2: "LDRB (register)" "T2",
    ldrh_immediate_t1: "LDRH (immediate)" "T1",
    ldrh_immediate_t2: "LDRH (immediate)" "T2",
    ldrh_immediate_t3: "LDRH (immediate)" "T3",
    ldrh_literal_t1: "LDRH (literal)" "T1",
    ldrh_register_t1: "LDRH (register)" "T1",
    ldrh_register_t2: "LDRH (register)" "T2",
    ldrsb_immediate_t1: "LDRSB (immediate)" "T1",
    ldrsb_immediate_t2: "LDRSB (immediate)" "T2",
    ldrsb_literal_t1: "LDRSB (literal)" "T1",
    ldrsb_register_t1: "LDRSB (register)" "T1",
    ldrsb_register_t2: "LDRSB (register)" "T2",
    ldrsh_immediate_t1: "LDRSH (immediate)" "T1",
    ldrsh_immediate_t2: "LDRSH (immediate)" "T2",
    ldrsh_literal_t1: "LDRSH (literal)" "T1",
    ldrsh_register_t1: "LDRSH (register)" "T1",
    ldrsh_register_t2: "LDRSH (register)" "T2",
    str_immediate_t1: "STR (immediate)" "T1",
    str_immediate_t2: "STR (immediate)" "T2",
    str_immediate_t3: "STR (immediate)" "T3",
    str_immediate_t4: "STR (immediate)" "T4",
    str_register_t1: "STR (register)" "T1",
    str_register_t2: "STR (register)" "T2",
    strb_immediate_t1: "STRB (immediate)" "T1",
    strb_immediate_t2: "STRB (immediate)" "T2",
    strb_immediate_t3: "STRB (immediate)" "T3",
    strb_register_t1: "STRB (register)" "T1",
    strb_register_t2: "STRB (register)" "T2",
    strh_immediate_t1: "STRH (immediate)" "T1",
    strh_immediate_t2: "STRH (immediate)" "T2",
    strh_immediate_t3: "STRH (immediate)" "T3",
    strh_register_t1: "STRH (register)" "T1",
    strh_register_t2: "STRH (register)" "T2",
    ldrd_immediate_t1: "LDRD (immediate)" "T1",
    ldrd_literal_t1: "LDRD (literal)" "T1",
    strd_immediate_t1: "STRD (immediate)" "T1",
    ldm_ldmia_ldmfd_t1: "LDM, LDMIA, LDMFD" "T1",
    ldm_ldmia_ldmfd_t2: "LDM, LDMIA, LDMFD" "T2",
    ldm_ldmia_ldmfd_t3: "LDM, LDMIA, LDMFD" "T3",
    ldmdb_ldmea_t1: "LDMDB, LDMEA" "T1",
    stm_stmia_stmea_t1: "STM, STMIA, STMEA" "T1",
    stm_stmia_stmea_t2: "STM, STMIA, STMEA" "T2",
    stmdb_stmfd_t1: "STMDB, STMFD" "T1",
    stmdb_stmfd_t2: "STMDB, STMFD" "T2",
    b_t1: "B" "T1",
    b_t2: "B" "T2",
    b_t3: "B" "T3",
    b_t4: "B" "T4",
    bl_t1: "BL" "T1",
    bx_bxns_t1: "BX, BXNS" "T1",
    it_t1: "IT" "T1",
    blx_blxns_t1: "BLX, BLXNS" "T1",
    cbnz_cbz_t1: "CBNZ, CBZ" "T1",
    tbb_tbh_t1: "TBB, TBH" "T1",
    nop_t1: "NOP" "T1",
    nop_t2: "NOP" "T2",
    bkpt_t1: "BKPT" "T1",
    udf_t1: "UDF" "T1",
    udf_t2: "UDF" "T2",
}
