use std::collections::BTreeSet;

use super::*;
use crate::format::Insn;

/// The same plan, the same inputs of the encoding `encoding` of the class `slug`; every id once, each with the
/// encoding's name first, so that the ids of the class's encodings are apart.
fn the_inputs_are_the_same_on_every_run_and_their_ids_unique((slug, encoding): (&str, &str)) {
    let class = Class::find(slug).expect("the slug names a class");
    let e = class.encodings().iter().position(|&x| x == encoding);
    let e = e.expect("the class has the encoding");
    let first = encoding_inputs(class, e);
    assert_eq!(encoding_inputs(class, e), first, "{slug} {encoding}");
    let ids: BTreeSet<String> = first.iter().map(Input::id).collect();
    assert_eq!(ids.len(), first.len(), "{slug} {encoding}");
    let own = format!("{encoding} ");
    assert!(
        ids.iter().all(|id| id.starts_with(&own)),
        "{slug} {encoding}"
    );
}

/// A test per encoding of CMP (register) and LDR (immediate):
/// `the_inputs_are_the_same_on_every_run_and_their_ids_unique::cmp_register_t3`.
mod the_inputs_are_the_same_on_every_run_and_their_ids_unique {
    use super::the_inputs_are_the_same_on_every_run_and_their_ids_unique;

    sim_test_support::test_each!(the_inputs_are_the_same_on_every_run_and_their_ids_unique; [
        cmp_register_t1 = ("cmp-register", "T1"),
        cmp_register_t2 = ("cmp-register", "T2"),
        cmp_register_t3 = ("cmp-register", "T3"),
        ldr_immediate_t1 = ("ldr-immediate", "T1"),
        ldr_immediate_t2 = ("ldr-immediate", "T2"),
        ldr_immediate_t3 = ("ldr-immediate", "T3"),
        ldr_immediate_t4 = ("ldr-immediate", "T4"),
    ]);
}

/// A class's inputs are its encodings' in their order, under the class's name.
#[test]
fn a_class_s_inputs_are_its_encodings_in_order() {
    let class = Class::find("nop").expect("the slug names a class");
    let file = inputs(class);
    assert_eq!(file.class, class.name());
    let each = (0..class.encodings().len()).flat_map(|e| encoding_inputs(class, e));
    assert!(file.inputs.iter().cloned().eq(each), "{}", class.name());
}

/// The rows of each encoding in order: the design's, the triples', and the others', those whose word stands, then the
/// rows past the plan, each with its case.
#[test]
fn an_encodings_inputs_are_its_standing_rows_in_order() {
    let class = Class::find("cmp-register").expect("the slug names a class");
    let file = inputs(class);
    let (mut at, mut past_rows) = (0, 0);
    let Class::Described(i) = class else {
        panic!("cmp-register is described")
    };
    for e in 0..class.encodings().len() {
        let plan = Plan::new((i, e));
        let rows = Rows::of(&plan);
        let standing: Vec<&Row> = rows.all().filter(|r| plan.word(r).is_some()).collect();
        assert!(standing.len() >= rows.design.rows.len());
        let past = Rows::unpredictable(&plan);
        past_rows += past.len();
        let named = standing.into_iter().chain(past.iter().map(|(row, _)| row));
        for row in named {
            let input = &file.inputs[at];
            assert_eq!(input.id(), format!("{} {}", plan.names().1, row.name));
            at += 1;
        }
    }
    assert_eq!(at, file.inputs.len());
    assert_ne!(past_rows, 0);
}

/// An input's masks are its case's own, its pattern its case's memory, without the low two bits where it loads SP.
#[test]
fn an_inputs_masks_and_pattern_are_its_cases() {
    let class = Class::find("cmp-register").expect("the slug names a class");
    let file = inputs(class);
    let masks: BTreeSet<(u32, u32)> = file.inputs.iter().map(Input::masks).collect();
    assert_eq!(masks.len(), 4, "{masks:?}");
    assert!(file.inputs.iter().all(|i| i.pattern
        == Pattern {
            memory: Memory::Store,
            sp: false
        }));
    let loads = inputs(Class::find("ldr-immediate").expect("the slug names a class"));
    assert!(loads.inputs.iter().any(|i| i.pattern.sp), "a load of SP");
    let functions = loads
        .inputs
        .iter()
        .filter(|i| matches!(i.pattern.memory, Memory::Function(_)));
    assert_ne!(functions.count(), 0);
}

/// The undefined words, each with the bytes no store writes, one in 8 last in an IT block of AL, numbered by encoding.
#[test]
fn the_undefined_words_stand_outside_it_blocks_or_last_under_al() {
    let file = inputs(Class::Undefined);
    assert_eq!(file.class, "undefined");
    let words = undefined(false).len() + undefined(true).len();
    assert_eq!(file.inputs.len(), words);
    let first = &file.inputs[0];
    assert_eq!((first.encoding.as_str(), first.row.as_str()), ("T16", "00"));
    assert!(matches!(first.insn, Insn::Narrow(_)));
    let wide = file
        .inputs
        .iter()
        .find(|i| i.encoding == "T32")
        .expect("the wide encoding exists");
    assert_eq!(wide.row, "00");
    let narrow = file.inputs.iter().filter(|i| i.encoding == "T16");
    narrow.enumerate().for_each(check_undefined);
}

/// The undefined word `i`, the `n`-th of its width: last in an IT block of AL where `n` is 7 mod 8, its number's masks,
/// the store bytes.
fn check_undefined((n, i): (usize, &Input)) {
    let it = i.state.xpsr >> 10 & 0x3F;
    assert_eq!(it, if n % 8 == 7 { 0x3A } else { 0 }, "{}", i.id());
    assert_eq!(i.masks(), masks(n));
    let store = Pattern {
        memory: Memory::Store,
        sp: false,
    };
    assert_eq!(i.pattern, store);
}

/// The inputs of the class `slug` are its committed file, byte for byte: the plan writes no other input than the one the
/// board recorded (tests/vectors/README.md, "Protected paths").
fn check_committed(slug: &str) {
    let class = Class::find(slug).expect("the slug names a class");
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/vectors/inputs")
        .join(format!("{slug}.txt"));
    let committed = std::fs::read_to_string(path).expect("the file is read");
    let written = inputs(class).to_text().expect("the file renders");
    if let Some(line) = written
        .lines()
        .zip(committed.lines())
        .position(|(w, c)| w != c)
    {
        let (w, c) = (written.lines().nth(line), committed.lines().nth(line));
        panic!("{slug} line {}: written {w:?}, committed {c:?}", line + 1);
    }
    assert_eq!(written.lines().count(), committed.lines().count(), "{slug}");
    assert_eq!(written, committed, "{slug}");
}

/// A test per class: `committed::add_immediate`.
mod committed {
    use super::check_committed;

    sim_test_support::test_each!(check_committed; [
        adc_immediate = "adc-immediate",
        adc_register = "adc-register",
        add_immediate = "add-immediate",
        add_register = "add-register",
        add_sp_plus_immediate = "add-sp-plus-immediate",
        add_sp_plus_register = "add-sp-plus-register",
        adr = "adr",
        and_immediate = "and-immediate",
        and_register = "and-register",
        b = "b",
        bfc = "bfc",
        bfi = "bfi",
        bic_immediate = "bic-immediate",
        bic_register = "bic-register",
        bkpt = "bkpt",
        bl = "bl",
        blx_blxns = "blx-blxns",
        bx_bxns = "bx-bxns",
        cbnz_cbz = "cbnz-cbz",
        clrex = "clrex",
        clz = "clz",
        cmn_immediate = "cmn-immediate",
        cmn_register = "cmn-register",
        cmp_immediate = "cmp-immediate",
        cmp_register = "cmp-register",
        cps = "cps",
        csdb = "csdb",
        dmb = "dmb",
        dsb = "dsb",
        eor_immediate = "eor-immediate",
        eor_register = "eor-register",
        isb = "isb",
        it = "it",
        lda = "lda",
        ldab = "ldab",
        ldaex = "ldaex",
        ldaexb = "ldaexb",
        ldaexh = "ldaexh",
        ldah = "ldah",
        ldm_ldmia_ldmfd = "ldm-ldmia-ldmfd",
        ldmdb_ldmea = "ldmdb-ldmea",
        ldr_immediate = "ldr-immediate",
        ldr_literal = "ldr-literal",
        ldr_register = "ldr-register",
        ldrb_immediate = "ldrb-immediate",
        ldrb_literal = "ldrb-literal",
        ldrb_register = "ldrb-register",
        ldrbt = "ldrbt",
        ldrd_immediate = "ldrd-immediate",
        ldrd_literal = "ldrd-literal",
        ldrex = "ldrex",
        ldrexb = "ldrexb",
        ldrexh = "ldrexh",
        ldrh_immediate = "ldrh-immediate",
        ldrh_literal = "ldrh-literal",
        ldrh_register = "ldrh-register",
        ldrht = "ldrht",
        ldrsb_immediate = "ldrsb-immediate",
        ldrsb_literal = "ldrsb-literal",
        ldrsb_register = "ldrsb-register",
        ldrsbt = "ldrsbt",
        ldrsh_immediate = "ldrsh-immediate",
        ldrsh_literal = "ldrsh-literal",
        ldrsh_register = "ldrsh-register",
        ldrsht = "ldrsht",
        ldrt = "ldrt",
        mla = "mla",
        mls = "mls",
        mov_immediate = "mov-immediate",
        mov_movs_register_shifted_register = "mov-movs-register-shifted-register",
        mov_register = "mov-register",
        movt = "movt",
        mrs = "mrs",
        msr_register = "msr-register",
        mul = "mul",
        mvn_immediate = "mvn-immediate",
        mvn_register = "mvn-register",
        nocp = "nocp",
        nop = "nop",
        orn_immediate = "orn-immediate",
        orn_register = "orn-register",
        orr_immediate = "orr-immediate",
        orr_register = "orr-register",
        pkhbt_pkhtb = "pkhbt-pkhtb",
        pld_literal = "pld-literal",
        pld_pldw_immediate = "pld-pldw-immediate",
        pld_pldw_register = "pld-pldw-register",
        pli_immediate_literal = "pli-immediate-literal",
        pli_register = "pli-register",
        pssbb = "pssbb",
        qadd = "qadd",
        qadd16 = "qadd16",
        qadd8 = "qadd8",
        qasx = "qasx",
        qdadd = "qdadd",
        qdsub = "qdsub",
        qsax = "qsax",
        qsub = "qsub",
        qsub16 = "qsub16",
        qsub8 = "qsub8",
        rbit = "rbit",
        reserved_hint = "reserved-hint",
        rev = "rev",
        rev16 = "rev16",
        revsh = "revsh",
        rsb_immediate = "rsb-immediate",
        rsb_register = "rsb-register",
        sadd16 = "sadd16",
        sadd8 = "sadd8",
        sasx = "sasx",
        sbc_immediate = "sbc-immediate",
        sbc_register = "sbc-register",
        sbfx = "sbfx",
        sdiv = "sdiv",
        sel = "sel",
        sev = "sev",
        shadd16 = "shadd16",
        shadd8 = "shadd8",
        shasx = "shasx",
        shsax = "shsax",
        shsub16 = "shsub16",
        shsub8 = "shsub8",
        smlabb_smlabt_smlatb_smlatt = "smlabb-smlabt-smlatb-smlatt",
        smlad_smladx = "smlad-smladx",
        smlal = "smlal",
        smlalbb_smlalbt_smlaltb_smlaltt = "smlalbb-smlalbt-smlaltb-smlaltt",
        smlald_smlaldx = "smlald-smlaldx",
        smlawb_smlawt = "smlawb-smlawt",
        smlsd_smlsdx = "smlsd-smlsdx",
        smlsld_smlsldx = "smlsld-smlsldx",
        smmla_smmlar = "smmla-smmlar",
        smmls_smmlsr = "smmls-smmlsr",
        smmul_smmulr = "smmul-smmulr",
        smuad_smuadx = "smuad-smuadx",
        smulbb_smulbt_smultb_smultt = "smulbb-smulbt-smultb-smultt",
        smull = "smull",
        smulwb_smulwt = "smulwb-smulwt",
        smusd_smusdx = "smusd-smusdx",
        ssat = "ssat",
        ssat16 = "ssat16",
        ssax = "ssax",
        ssbb = "ssbb",
        ssub16 = "ssub16",
        ssub8 = "ssub8",
        stl = "stl",
        stlb = "stlb",
        stlex = "stlex",
        stlexb = "stlexb",
        stlexh = "stlexh",
        stlh = "stlh",
        stm_stmia_stmea = "stm-stmia-stmea",
        stmdb_stmfd = "stmdb-stmfd",
        str_immediate = "str-immediate",
        str_register = "str-register",
        strb_immediate = "strb-immediate",
        strb_register = "strb-register",
        strbt = "strbt",
        strd_immediate = "strd-immediate",
        strex = "strex",
        strexb = "strexb",
        strexh = "strexh",
        strh_immediate = "strh-immediate",
        strh_register = "strh-register",
        strht = "strht",
        strt = "strt",
        sub_immediate = "sub-immediate",
        sub_register = "sub-register",
        sub_sp_minus_immediate = "sub-sp-minus-immediate",
        sub_sp_minus_register = "sub-sp-minus-register",
        svc = "svc",
        sxtab = "sxtab",
        sxtab16 = "sxtab16",
        sxtah = "sxtah",
        sxtb = "sxtb",
        sxtb16 = "sxtb16",
        sxth = "sxth",
        tbb_tbh = "tbb-tbh",
        teq_immediate = "teq-immediate",
        teq_register = "teq-register",
        tst_immediate = "tst-immediate",
        tst_register = "tst-register",
        uadd16 = "uadd16",
        uadd8 = "uadd8",
        uasx = "uasx",
        ubfx = "ubfx",
        udf = "udf",
        udiv = "udiv",
        uhadd16 = "uhadd16",
        uhadd8 = "uhadd8",
        uhasx = "uhasx",
        uhsax = "uhsax",
        uhsub16 = "uhsub16",
        uhsub8 = "uhsub8",
        umaal = "umaal",
        umlal = "umlal",
        umull = "umull",
        undefined = "undefined",
        uqadd16 = "uqadd16",
        uqadd8 = "uqadd8",
        uqasx = "uqasx",
        uqsax = "uqsax",
        uqsub16 = "uqsub16",
        uqsub8 = "uqsub8",
        usad8 = "usad8",
        usada8 = "usada8",
        usat = "usat",
        usat16 = "usat16",
        usax = "usax",
        usub16 = "usub16",
        usub8 = "usub8",
        uxtab = "uxtab",
        uxtab16 = "uxtab16",
        uxtah = "uxtah",
        uxtb = "uxtb",
        uxtb16 = "uxtb16",
        uxth = "uxth",
        wfe = "wfe",
        wfi = "wfi",
        yield_hint = "yield",
    ]);
}
