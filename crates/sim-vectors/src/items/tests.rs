//! The classes of a word's fields, the inverse of the plan's choices, and the test that every committed word has them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use sim_arch_armv8m::fields::FieldKind;

use sim_arch_armv8m::descriptions::TABLES;

use crate::format::Insn;
use crate::plan::typed::{Level, at, column, fields, values};
use crate::plan::{Forbidden, Plan};

/// The class of the value `v` of a field of `kind` and test values `levels`, a shift's with its `amount`: its place
/// among the levels.
fn class_of(kind: FieldKind, levels: &[Level], v: u32, amount: u32) -> Option<usize> {
    let amount = match kind {
        // Its shift type's level has it.
        FieldKind::ShiftAmount => return Some(0),
        FieldKind::ShiftType => amount,
        _ => 0,
    };
    levels.iter().position(|&level| level == (v, amount))
}

/// The kinds and test values of the fields of every encoding of the tables.
fn kinds() -> Vec<(FieldKind, Vec<Level>)> {
    let mut all: Vec<(FieldKind, Vec<Level>)> = Vec::new();
    let instructions = TABLES.instructions().iter().enumerate();
    let encodings =
        instructions.flat_map(|(i, entry)| (0..entry.encodings().len()).map(move |e| (i, e)));
    for at in encodings {
        for field in fields(at) {
            let kind = (field.kind, field.levels);
            if !all.contains(&kind) {
                all.push(kind);
            }
        }
    }
    all
}

#[test]
fn a_value_classifies_to_the_level_it_is_of() {
    let kinds = kinds();
    assert!(kinds.len() > 20, "{kinds:?}");
    for (kind, levels) in kinds {
        for (level, &(v, amount)) in levels.iter().enumerate() {
            let found = class_of(kind, &levels, v, amount);
            let expected = if kind == FieldKind::ShiftAmount {
                0
            } else {
                level
            };
            assert_eq!(found, Some(expected), "{kind:?}: {v:#x}");
        }
    }
}

/// A field, by its instruction, encoding, and name.
type Named = (&'static str, &'static str, &'static str);

#[test]
fn a_value_has_its_class() {
    let reg = ("ADD (register)", "T3", "Rn");
    let low = ("ADD (register)", "T1", "Rm");
    let amount = ("ADD (register)", "T3", "imm5");
    let cond = ("B", "T1", "cond");
    let shift = ("ADD (register)", "T3", "sr_type");
    let modified = ("ADD (immediate)", "T3", "imm12");
    let bit = ("LDR (immediate)", "T4", "P");
    let imm = ("ADD (immediate)", "T2", "imm8");
    let list = ("LDM, LDMIA, LDMFD", "T1", "register_list");
    let sysm = ("MRS", "T1", "SYSm");
    let mask = ("IT", "T1", "mask");
    let classes: [(Named, u32, u32, Option<usize>); 36] = [
        (reg, 0, 0, Some(0)),
        (reg, 7, 0, Some(7)),
        (reg, 8, 0, Some(8)),
        (reg, 12, 0, Some(12)),
        (reg, 13, 0, Some(13)),
        (reg, 14, 0, Some(14)),
        (reg, 15, 0, Some(15)),
        (low, 7, 0, Some(7)),
        (amount, 31, 0, Some(0)),
        (cond, 13, 0, Some(13)),
        (cond, 14, 0, None),
        (shift, 0, 0, Some(0)),
        (shift, 0, 1, Some(1)),
        (shift, 0, 2, None),
        (shift, 3, 0, Some(12)),
        (shift, 3, 31, Some(14)),
        (modified, 0x0FF, 0, Some(1)),
        (modified, 0x380, 0, Some(8)),
        (modified, 0x300, 0, None),
        (modified, 0x355, 0, Some(9)),
        (modified, 0x400, 0, Some(10)),
        (bit, 0, 0, Some(0)),
        (bit, 1, 0, Some(1)),
        (imm, 0, 0, Some(0)),
        (imm, 0xFF, 0, Some(1)),
        (imm, 1, 0, Some(2)),
        (imm, 2, 0, None),
        (list, 0x01, 0, Some(1)),
        (list, 0xFF, 0, Some(0)),
        (list, 0x41, 0, None),
        (list, 0xAA, 0, Some(6)),
        (sysm, 5, 0, Some(5)),
        (sysm, 0x100, 0, None),
        (mask, 0b1000, 0, Some(7)),
        (mask, 0b0111, 0, Some(6)),
        (mask, 0, 0, None),
    ];
    for ((instruction, encoding, name), v, amount, class) in classes {
        let levels = values(&column(instruction, encoding, name)).expect("the column has levels");
        let typed = fields(at(instruction, encoding));
        let kind = typed
            .iter()
            .find(|f| f.levels == levels)
            .expect("the field exists")
            .kind;
        let found = class_of(kind, &levels, v, amount);
        assert_eq!(found, class, "{name} {v:#x} {amount}");
    }
}

/// The committed inputs file of the class `slug`: its class's name and its lines but the first.
fn committed(slug: &str) -> (String, Vec<String>) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/inputs");
    let text = std::fs::read_to_string(dir.join(format!("{slug}.txt"))).expect("the file is read");
    let mut lines = text.lines();
    let class = lines
        .next()
        .expect("the file has a first line")
        .split('|')
        .nth(1)
        .expect("the first line has a class")
        .to_owned();
    (class, lines.map(str::to_owned).collect())
}

/// Every committed word of the inputs of the class `slug` classifies, a row of an UNPREDICTABLE word's
/// (`unpredictable-*`) in the plan of the encoding's UNPREDICTABLE words, every other in its plan; how many.
fn the_committed_words_classify(slug: &str) -> usize {
    let (class, lines) = committed(slug);
    let class = class.as_str();
    let mut plans = BTreeMap::new();
    let mut forbidden_plans = BTreeMap::new();
    let mut words = 0;
    let text = format!("I|{class}|{}\n{}\n", crate::format::ISA, lines.join("\n"));
    let inputs = crate::format::InputFile::parse(&text).expect("the inputs parse");
    for input in &inputs.inputs {
        let (encoding, insn): (&str, Insn) = (&input.encoding, input.insn);
        let id = input.id();
        let forbidden = input.row.starts_with("unpredictable-");
        let plan = plans
            .entry(encoding)
            .or_insert_with(|| Plan::new(at(class, encoding)));
        let classes = if forbidden {
            let forbidden = forbidden_plans
                .entry(encoding)
                .or_insert_with(|| Forbidden::of(plan));
            forbidden.field_classes(insn.word())
        } else {
            plan.field_classes(insn.word())
        };
        assert!(classes.iter().all(|c| !c.is_empty()), "{id}");
        words += 1;
    }
    words
}

/// The check `check` of the class `slug`.
fn committed_class(slug: &str, check: fn(&str)) {
    check(slug);
}

/// The committed words of the class `slug` classify.
pub(crate) fn every_committed_word_classifies(slug: &str) {
    the_committed_words_classify(slug);
}

/// A test per committed inputs file but the undefined words': `committed::add_immediate::words_classify`.
mod committed {
    use super::committed_class;

    sim_test_support::test_each!(committed_class; const CLASSES: &[&str] = [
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
    ]; [
        words_classify = crate::items::tests::every_committed_word_classifies,
    ]);

    /// The list names every committed inputs file but the undefined words' and those whose header is an FP class's, and
    /// their words are more than 10 000. The FP classes' half of the rule is `inputs::fp_tests`'s: its list names every file
    /// of an FP header, and their words classify there. A file whose header is neither is on neither list and fails here.
    #[test]
    fn every_committed_word_of_the_inputs_classifies() {
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/inputs");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .expect("the directory is read")
            .map(|e| {
                e.expect("the entry is readable")
                    .path()
                    .file_stem()
                    .expect("the file has a stem")
                    .to_str()
                    .expect("the name is utf-8")
                    .to_owned()
            })
            .filter(|slug| super::committed(slug).0 != crate::cases::Class::Undefined.name())
            .filter(|slug| !crate::routes::is_fp_class(slug))
            .collect();
        files.sort_unstable();
        let mut listed: Vec<&str> = CLASSES.to_vec();
        listed.sort_unstable();
        assert_eq!(listed, files);
        let words: usize = CLASSES
            .iter()
            .map(|slug| super::committed(slug).1.len())
            .sum();
        assert!(words > 10_000, "{words}");
    }
}
