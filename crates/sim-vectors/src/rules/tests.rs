//! The rules against the decode tables and against the translator. The translator's own view of a word, whether it
//! is UNDEFINED or in an UNPREDICTABLE case at its pc and IT position, is its verdict, which the tests ask its
//! read-only seam `sim_isa_armv8m::__private::verdict` for.

use sim::desc::Isa as _;
use sim::memory::Width;
use sim::time::Cycles1;
use sim_isa_armv8m::__private::{Verdict, verdict};
use sim_isa_armv8m::descriptions::TABLES;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, PriorityBits};

use super::*;
use crate::design::design;
use crate::format::Insn;
use crate::oracle::layout;
use crate::plan::values::levels;
use crate::rng::{Rng, hash};

#[test]
fn fields_concatenate_their_bits_in_order() {
    let pattern = "11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii";
    let letters = letters(pattern);
    let f = Fields::new(0xF102_0301, &letters);
    assert_eq!(
        (f.get('n'), f.get('d'), f.get('i'), f.get('S'), f.get('x')),
        (2, 3, 1, 0, 0)
    );
    let g = Fields::new(0xF50E_330B, &letters);
    assert_eq!(g.get('i'), 0b1011_0000_1011);
    let split = super::letters("01000100 D mmmm ddd");
    assert_eq!(Fields::new(0x4408, &split).get('m'), 1);
}

#[test]
fn a_pattern_gives_its_width_and_its_fixed_bits() {
    assert_eq!(fixed("0001110 iii nnn ddd"), (16, 0xFE00, 0x1C00));
    assert_eq!(
        fixed("11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii"),
        (32, 0xFBE0_8000, 0xF100_0000)
    );
}

#[test]
fn a_split_field_has_its_bits_alone_and_its_value_in_their_order() {
    let pattern = "11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii";
    let letters = letters(pattern);
    let fields = letters.fields();
    let widths: Vec<(char, usize)> = fields.iter().map(|&(c, bits)| (c, bits.len())).collect();
    assert_eq!(widths, [('i', 12), ('S', 1), ('n', 4), ('d', 4)]);
    for (letter, v) in [('i', 0x9A3), ('n', 0b1101), ('d', 0b0010)] {
        let (_, bits) = fields.iter().find(|f| f.0 == letter).unwrap();
        let f = Fields::new(bits.deposit(v), &letters);
        assert_eq!(f.get(letter), v, "{letter}");
        let others = fields.iter().filter(|o| o.0 != letter);
        assert!(others.into_iter().all(|o| f.get(o.0) == 0), "{letter}");
    }
}

/// The instruction and encoding names of the tables, in order.
fn encodings() -> Vec<(usize, usize, &'static str, &'static str)> {
    Armv8m::INSTRUCTIONS
        .iter()
        .enumerate()
        .flat_map(|(i, entry)| {
            entry
                .encodings()
                .iter()
                .enumerate()
                .map(move |(e, enc)| (i, e, entry.name(), enc.name()))
        })
        .collect()
}

#[test]
fn every_encoding_of_the_tables_has_one_rule_whose_pattern_refines_its_own() {
    for (i, e, instruction, encoding) in encodings() {
        let count = RULES
            .iter()
            .filter(|r| r.instruction == instruction && r.encoding == encoding)
            .count();
        assert_eq!(count, 1, "{instruction} {encoding}");
        let tables = Armv8m::INSTRUCTIONS[i].encodings()[e].pattern();
        let (bits, mask, value) = fixed(rule(instruction, encoding).unwrap().pattern);
        assert_eq!(bits, tables.bits(), "{instruction} {encoding}");
        assert_eq!(
            mask & tables.mask(),
            tables.mask(),
            "{instruction} {encoding}: fixes fewer bits"
        );
        assert_eq!(
            value & tables.mask(),
            tables.value(),
            "{instruction} {encoding}: other values"
        );
    }
    assert_eq!(RULES.len(), encodings().len());
}

/// Where the instruction stands: outside an IT block, or with `k` instructions of the block left, itself included.
#[derive(Clone, Copy, Debug)]
enum At {
    Outside,
    Left(u32),
}

impl At {
    /// ITSTATE at the position: in a block of the condition EQ with `k` instructions left.
    const fn itstate(self) -> u8 {
        match self {
            Self::Outside => 0,
            Self::Left(k) => 1 << (4 - k),
        }
    }
}

/// The ISA the seam judges a word on: the DSP extension and four priority bits, as the rules assume.
fn seam_isa() -> Armv8m {
    Armv8m::new(
        Armv8mConfig {
            priority_bits: PriorityBits::Four,
            dsp: true,
        },
        |_| Cycles1::ONE,
    )
    .unwrap()
}

/// Whether the word of `f` is UNDEFINED by its encoding: a store with the pc as its base, or the P, U, W form of a
/// single load or store with P 0 and W 0. One that is UNPREDICTABLE too is UNPREDICTABLE [DDI0553 rB.z §C1.3.4 p.463
/// RNZWQ], and raising UNDEFINSTR, as the translator does, is one of what it may do [§C1.4.3 p.468].
fn undefined(rule: &Rule, f: Fields) -> bool {
    let stores = rule
        .rulings
        .iter()
        .any(|o| o.reason.contains("Rn == '1111'"));
    let single = rule.pattern.ends_with("1 P U W iiiiiiii");
    stores && pc(f, "n") || single && is(f, 'P', 0) && is(f, 'W', 0)
}

/// Whether the rule finds one.
fn rule_finds_a_case(rule: &Rule, f: Fields, pc: u32, at: At) -> bool {
    let inside = matches!(at, At::Left(_));
    let not_last = matches!(at, At::Left(k) if k > 1);
    rule.forbids(f)
        || (rule.roles.pc_aligned)(f) && !pc.is_multiple_of(4)
        || inside && (rule.in_it)(f)
        || not_last && (rule.writes_pc)(f)
}

/// The tries of a design row's word before the row gives none.
const TRIES: usize = 200;

/// A word of `rule`'s pattern with its fields at the levels of `row` (a copy of Rm, `k`, as its `m`), its
/// registers drawn; the rules don't judge it.
fn word(rng: &mut Rng, rule: &Rule, fields: &[Field], row: &[usize]) -> u32 {
    let (_, _, mut word) = fixed(rule.pattern);
    let mut shift = None;
    let mut m = 0;
    for (&(c, kind, bits), &level) in fields.iter().zip(row) {
        let (v, amount) = match (kind, bits.len(), level) {
            (Kind::Reg, 4, 0) | (Kind::Reg, 3, _) => (rng.below(8), None),
            (Kind::Reg, 4, 1) => (8 + rng.below(5), None),
            (Kind::Reg, 4, group) => (11 + u32::try_from(group).unwrap(), None),
            _ => {
                let (v, amount) = levels(kind, bits.len())[level];
                (v, matches!(kind, Kind::Shift(_)).then_some(amount))
            }
        };
        let v = if c == 'k' && rule.pattern.contains('m') {
            m
        } else {
            v
        };
        m = if c == 'm' { v } else { m };
        if let (Kind::Shift(letter), Some(amount)) = (kind, amount) {
            shift = Some((letter, amount));
        }
        if kind != Kind::Amount {
            word |= bits.deposit(v);
        }
    }
    for &(letter, _, bits) in fields {
        if let Some((_, amount)) = shift.filter(|&(a, _)| a == letter) {
            word |= bits.deposit(amount);
        }
    }
    word
}

/// The words of `rule`, of the encoding `(i, e)`, that the tables find for it, whatever the rules say of them: one for each row of the
/// design of its fields' levels, redrawn within the row's levels until the tables find this encoding; a row none of
/// whose [`TRIES`] words is this encoding's gives none. A 4-bit register has the 5 groups R0 to R7, R8 to R12, SP, LR,
/// and the pc here, not its 16 values: the rules and the tables tell registers apart only by these groups and by
/// equality, which the random registers inside a group reach, and 16 values would give about 8 times the words.
fn words((i, e): (usize, usize), rule: &Rule) -> Vec<u32> {
    let mut rng = Rng::new(hash(&format!("{} {}", rule.instruction, rule.encoding)));
    let (width, ..) = fixed(rule.pattern);
    let is_this = |w: u32| {
        let found = match Insn::from_word(w, width == 32) {
            Insn::Narrow(hw) => TABLES.find16(hw),
            Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
        };
        found == Some((i, e))
    };
    let fields = rule.fields();
    let counts: Vec<usize> = fields
        .iter()
        .map(|(c, kind, bits)| {
            match (kind, bits.len()) {
                _ if *c == 'k' && rule.pattern.contains('m') => 1,
                // The groups R0 to R7, R8 to R12, SP, LR, and the pc.
                (Kind::Reg, 4) => 5,
                (Kind::Reg, 3) => 1,
                _ => kind.classes(bits.len()),
            }
        })
        .collect();
    design(&counts)
        .into_iter()
        .filter_map(|row| {
            (0..TRIES)
                .map(|_| word(&mut rng, rule, &fields, &row))
                .find(|&w| is_this(w))
        })
        .collect()
}

/// The rule and the translator find the same cases of the encoding named `name` outside an IT block, last in one, two
/// before its end, and first in a block of four, at both alignments of the pc.
fn the_rule_finds_the_translators_cases(name: &str) {
    let (i, e, instruction, encoding) = encodings()
        .into_iter()
        .find(|(_, _, instruction, encoding)| format!("{instruction} {encoding}") == name)
        .unwrap();
    let rule = rule(instruction, encoding).unwrap();
    let words = words((i, e), rule);
    assert_ne!(
        words.len(),
        0,
        "{name}: no word of the design's rows is this encoding's"
    );
    for at in [At::Outside, At::Left(1), At::Left(2), At::Left(4)] {
        the_rule_finds_them(rule, &words, at);
    }
}

/// The rule and the translator find the same cases among `words` at `at`, at both alignments of the pc.
fn the_rule_finds_them(rule: &Rule, words: &[u32], at: At) {
    // The words that differ, by encoding and the rule's verdict, with an example.
    let mut differ: std::collections::BTreeMap<String, (usize, String)> =
        std::collections::BTreeMap::new();
    let isa = seam_isa();
    let (width, ..) = fixed(rule.pattern);
    for &insn in words {
        let f = rule.fields_of(insn);
        if (rule.foreign)(f) {
            continue;
        }
        let halfwords = match Insn::from_word(insn, width == 32) {
            Insn::Narrow(hw) => [hw, 0],
            Insn::Wide(hw1, hw2) => [hw1, hw2],
        };
        // The verdict reads only bits 1:0 of the pc.
        for pc in [layout::CODE, layout::CODE + 2] {
            let ours = rule_finds_a_case(rule, f, pc, at);
            let theirs = verdict(&isa, halfwords, pc, at.itstate());
            if ours && undefined(rule, f) {
                assert_eq!(theirs, Verdict::Undefined, "{insn:08x} at {pc:#x}, {at:?}");
                continue;
            }
            if ours != matches!(theirs, Verdict::Unpredictable(_)) {
                let key = format!("{} {}: rule {ours}", rule.instruction, rule.encoding);
                let entry = differ
                    .entry(key)
                    .or_insert((0, format!("{insn:08x} at {pc:#x}")));
                entry.0 += 1;
            }
        }
    }
    assert_eq!(differ.len(), 0, "{at:?}: {differ:#?}");
}

/// The list names each encoding of the tables once, in their order.
#[test]
fn each_encoding_has_its_test() {
    let all: Vec<String> = encodings()
        .into_iter()
        .map(|(_, _, instruction, encoding)| format!("{instruction} {encoding}"))
        .collect();
    assert_eq!(ENCODINGS, all);
}

/// The rule `rule` of the encoding `name`.
fn check(name: &str, rule: fn(&str)) {
    rule(name);
}

sim_test_support::test_each!(check; const ENCODINGS: &[&str] = [
    add_immediate_t1 = "ADD (immediate) T1",
    add_immediate_t2 = "ADD (immediate) T2",
    add_immediate_t3 = "ADD (immediate) T3",
    add_immediate_t4 = "ADD (immediate) T4",
    add_sp_plus_immediate_t1 = "ADD (SP plus immediate) T1",
    add_sp_plus_immediate_t2 = "ADD (SP plus immediate) T2",
    add_sp_plus_immediate_t3 = "ADD (SP plus immediate) T3",
    add_sp_plus_immediate_t4 = "ADD (SP plus immediate) T4",
    add_register_t1 = "ADD (register) T1",
    add_register_t2 = "ADD (register) T2",
    add_register_t3 = "ADD (register) T3",
    cmn_immediate_t1 = "CMN (immediate) T1",
    cmp_immediate_t1 = "CMP (immediate) T1",
    cmp_immediate_t2 = "CMP (immediate) T2",
    mov_immediate_t1 = "MOV (immediate) T1",
    mov_immediate_t2 = "MOV (immediate) T2",
    mov_immediate_t3 = "MOV (immediate) T3",
    mov_register_t1 = "MOV (register) T1",
    mov_register_t2 = "MOV (register) T2",
    mov_register_t3 = "MOV (register) T3",
    mul_t1 = "MUL T1",
    mul_t2 = "MUL T2",
    and_immediate_t1 = "AND (immediate) T1",
    and_register_t1 = "AND (register) T1",
    and_register_t2 = "AND (register) T2",
    bic_immediate_t1 = "BIC (immediate) T1",
    bic_register_t1 = "BIC (register) T1",
    bic_register_t2 = "BIC (register) T2",
    orr_immediate_t1 = "ORR (immediate) T1",
    orr_register_t1 = "ORR (register) T1",
    orr_register_t2 = "ORR (register) T2",
    orn_immediate_t1 = "ORN (immediate) T1",
    orn_register_t1 = "ORN (register) T1",
    eor_immediate_t1 = "EOR (immediate) T1",
    eor_register_t1 = "EOR (register) T1",
    eor_register_t2 = "EOR (register) T2",
    mvn_immediate_t1 = "MVN (immediate) T1",
    mvn_register_t1 = "MVN (register) T1",
    mvn_register_t2 = "MVN (register) T2",
    tst_immediate_t1 = "TST (immediate) T1",
    tst_register_t1 = "TST (register) T1",
    tst_register_t2 = "TST (register) T2",
    teq_immediate_t1 = "TEQ (immediate) T1",
    teq_register_t1 = "TEQ (register) T1",
    adc_immediate_t1 = "ADC (immediate) T1",
    adc_register_t1 = "ADC (register) T1",
    adc_register_t2 = "ADC (register) T2",
    sbc_immediate_t1 = "SBC (immediate) T1",
    sbc_register_t1 = "SBC (register) T1",
    sbc_register_t2 = "SBC (register) T2",
    sub_immediate_t1 = "SUB (immediate) T1",
    sub_immediate_t2 = "SUB (immediate) T2",
    sub_immediate_t3 = "SUB (immediate) T3",
    sub_immediate_t4 = "SUB (immediate) T4",
    sub_register_t1 = "SUB (register) T1",
    sub_register_t2 = "SUB (register) T2",
    rsb_immediate_t1 = "RSB (immediate) T1",
    rsb_immediate_t2 = "RSB (immediate) T2",
    rsb_register_t1 = "RSB (register) T1",
    cmp_register_t1 = "CMP (register) T1",
    cmp_register_t2 = "CMP (register) T2",
    cmp_register_t3 = "CMP (register) T3",
    cmn_register_t1 = "CMN (register) T1",
    cmn_register_t2 = "CMN (register) T2",
    add_sp_plus_register_t1 = "ADD (SP plus register) T1",
    add_sp_plus_register_t2 = "ADD (SP plus register) T2",
    add_sp_plus_register_t3 = "ADD (SP plus register) T3",
    sub_sp_minus_immediate_t1 = "SUB (SP minus immediate) T1",
    sub_sp_minus_immediate_t2 = "SUB (SP minus immediate) T2",
    sub_sp_minus_immediate_t3 = "SUB (SP minus immediate) T3",
    sub_sp_minus_register_t1 = "SUB (SP minus register) T1",
    adr_t1 = "ADR T1",
    adr_t2 = "ADR T2",
    adr_t3 = "ADR T3",
    movt_t1 = "MOVT T1",
    mov_movs_register_shifted_register_t1 = "MOV, MOVS (register-shifted register) T1",
    mov_movs_register_shifted_register_t2 = "MOV, MOVS (register-shifted register) T2",
    mla_t1 = "MLA T1",
    mls_t1 = "MLS T1",
    umull_t1 = "UMULL T1",
    umlal_t1 = "UMLAL T1",
    smull_t1 = "SMULL T1",
    smlal_t1 = "SMLAL T1",
    udiv_t1 = "UDIV T1",
    sdiv_t1 = "SDIV T1",
    clz_t1 = "CLZ T1",
    rbit_t1 = "RBIT T1",
    rev_t1 = "REV T1",
    rev_t2 = "REV T2",
    rev16_t1 = "REV16 T1",
    rev16_t2 = "REV16 T2",
    revsh_t1 = "REVSH T1",
    revsh_t2 = "REVSH T2",
    ubfx_t1 = "UBFX T1",
    sbfx_t1 = "SBFX T1",
    bfi_t1 = "BFI T1",
    bfc_t1 = "BFC T1",
    uxtb_t1 = "UXTB T1",
    uxtb_t2 = "UXTB T2",
    uxth_t1 = "UXTH T1",
    uxth_t2 = "UXTH T2",
    sxtb_t1 = "SXTB T1",
    sxtb_t2 = "SXTB T2",
    sxth_t1 = "SXTH T1",
    sxth_t2 = "SXTH T2",
    smulbb_smulbt_smultb_smultt_t1 = "SMULBB, SMULBT, SMULTB, SMULTT T1",
    smlabb_smlabt_smlatb_smlatt_t1 = "SMLABB, SMLABT, SMLATB, SMLATT T1",
    uxtab_t1 = "UXTAB T1",
    uxtah_t1 = "UXTAH T1",
    sxtab_t1 = "SXTAB T1",
    sxtah_t1 = "SXTAH T1",
    smulwb_smulwt_t1 = "SMULWB, SMULWT T1",
    smlawb_smlawt_t1 = "SMLAWB, SMLAWT T1",
    smuad_smuadx_t1 = "SMUAD, SMUADX T1",
    smusd_smusdx_t1 = "SMUSD, SMUSDX T1",
    smlad_smladx_t1 = "SMLAD, SMLADX T1",
    smlsd_smlsdx_t1 = "SMLSD, SMLSDX T1",
    smmul_smmulr_t1 = "SMMUL, SMMULR T1",
    smmla_smmlar_t1 = "SMMLA, SMMLAR T1",
    smmls_smmlsr_t1 = "SMMLS, SMMLSR T1",
    smlalbb_smlalbt_smlaltb_smlaltt_t1 = "SMLALBB, SMLALBT, SMLALTB, SMLALTT T1",
    smlald_smlaldx_t1 = "SMLALD, SMLALDX T1",
    smlsld_smlsldx_t1 = "SMLSLD, SMLSLDX T1",
    umaal_t1 = "UMAAL T1",
    usad8_t1 = "USAD8 T1",
    usada8_t1 = "USADA8 T1",
    ssat16_t1 = "SSAT16 T1",
    usat16_t1 = "USAT16 T1",
    qadd_t1 = "QADD T1",
    qsub_t1 = "QSUB T1",
    qdadd_t1 = "QDADD T1",
    qdsub_t1 = "QDSUB T1",
    sadd8_t1 = "SADD8 T1",
    sadd16_t1 = "SADD16 T1",
    ssub8_t1 = "SSUB8 T1",
    ssub16_t1 = "SSUB16 T1",
    sasx_t1 = "SASX T1",
    ssax_t1 = "SSAX T1",
    qadd8_t1 = "QADD8 T1",
    qadd16_t1 = "QADD16 T1",
    qsub8_t1 = "QSUB8 T1",
    qsub16_t1 = "QSUB16 T1",
    qasx_t1 = "QASX T1",
    qsax_t1 = "QSAX T1",
    shadd8_t1 = "SHADD8 T1",
    shadd16_t1 = "SHADD16 T1",
    shsub8_t1 = "SHSUB8 T1",
    shsub16_t1 = "SHSUB16 T1",
    shasx_t1 = "SHASX T1",
    shsax_t1 = "SHSAX T1",
    uadd8_t1 = "UADD8 T1",
    uadd16_t1 = "UADD16 T1",
    usub8_t1 = "USUB8 T1",
    usub16_t1 = "USUB16 T1",
    uasx_t1 = "UASX T1",
    usax_t1 = "USAX T1",
    uqadd8_t1 = "UQADD8 T1",
    uqadd16_t1 = "UQADD16 T1",
    uqsub8_t1 = "UQSUB8 T1",
    uqsub16_t1 = "UQSUB16 T1",
    uqasx_t1 = "UQASX T1",
    uqsax_t1 = "UQSAX T1",
    uhadd8_t1 = "UHADD8 T1",
    uhadd16_t1 = "UHADD16 T1",
    uhsub8_t1 = "UHSUB8 T1",
    uhsub16_t1 = "UHSUB16 T1",
    uhasx_t1 = "UHASX T1",
    uhsax_t1 = "UHSAX T1",
    sel_t1 = "SEL T1",
    pkhbt_pkhtb_t1 = "PKHBT, PKHTB T1",
    sxtb16_t1 = "SXTB16 T1",
    uxtb16_t1 = "UXTB16 T1",
    sxtab16_t1 = "SXTAB16 T1",
    uxtab16_t1 = "UXTAB16 T1",
    ssat_t1 = "SSAT T1",
    usat_t1 = "USAT T1",
    ldrex_t1 = "LDREX T1",
    ldrexb_t1 = "LDREXB T1",
    ldrexh_t1 = "LDREXH T1",
    strex_t1 = "STREX T1",
    strexb_t1 = "STREXB T1",
    strexh_t1 = "STREXH T1",
    clrex_t1 = "CLREX T1",
    lda_t1 = "LDA T1",
    ldab_t1 = "LDAB T1",
    ldah_t1 = "LDAH T1",
    stl_t1 = "STL T1",
    stlb_t1 = "STLB T1",
    stlh_t1 = "STLH T1",
    ldaex_t1 = "LDAEX T1",
    ldaexb_t1 = "LDAEXB T1",
    ldaexh_t1 = "LDAEXH T1",
    stlex_t1 = "STLEX T1",
    stlexb_t1 = "STLEXB T1",
    stlexh_t1 = "STLEXH T1",
    ldrt_t1 = "LDRT T1",
    strt_t1 = "STRT T1",
    ldrbt_t1 = "LDRBT T1",
    strbt_t1 = "STRBT T1",
    ldrht_t1 = "LDRHT T1",
    strht_t1 = "STRHT T1",
    ldrsbt_t1 = "LDRSBT T1",
    ldrsht_t1 = "LDRSHT T1",
    pld_literal_t1 = "PLD (literal) T1",
    pld_pldw_immediate_t1 = "PLD, PLDW (immediate) T1",
    pld_pldw_immediate_t2 = "PLD, PLDW (immediate) T2",
    pld_pldw_register_t1 = "PLD, PLDW (register) T1",
    pli_immediate_literal_t1 = "PLI (immediate, literal) T1",
    pli_immediate_literal_t2 = "PLI (immediate, literal) T2",
    pli_immediate_literal_t3 = "PLI (immediate, literal) T3",
    pli_register_t1 = "PLI (register) T1",
    reserved_hint_t1 = "Reserved hint T1",
    reserved_hint_t2 = "Reserved hint T2",
    reserved_hint_register = "Reserved hint REGISTER",
    reserved_hint_negative = "Reserved hint NEGATIVE",
    reserved_hint_positive = "Reserved hint POSITIVE",
    reserved_hint_literal = "Reserved hint LITERAL",
    mrs_t1 = "MRS T1",
    msr_register_t1 = "MSR (register) T1",
    cps_t1 = "CPS T1",
    dmb_t1 = "DMB T1",
    dsb_t1 = "DSB T1",
    isb_t1 = "ISB T1",
    csdb_t1 = "CSDB T1",
    ssbb_t1 = "SSBB T1",
    pssbb_t1 = "PSSBB T1",
    svc_t1 = "SVC T1",
    yield_t1 = "YIELD T1",
    yield_t2 = "YIELD T2",
    sev_t1 = "SEV T1",
    sev_t2 = "SEV T2",
    wfe_t1 = "WFE T1",
    wfe_t2 = "WFE T2",
    wfi_t1 = "WFI T1",
    wfi_t2 = "WFI T2",
    nocp_t1 = "NOCP T1",
    nocp_t2 = "NOCP T2",
    ldr_immediate_t1 = "LDR (immediate) T1",
    ldr_immediate_t2 = "LDR (immediate) T2",
    ldr_immediate_t3 = "LDR (immediate) T3",
    ldr_immediate_t4 = "LDR (immediate) T4",
    ldr_literal_t1 = "LDR (literal) T1",
    ldr_literal_t2 = "LDR (literal) T2",
    ldr_register_t1 = "LDR (register) T1",
    ldr_register_t2 = "LDR (register) T2",
    ldrb_immediate_t1 = "LDRB (immediate) T1",
    ldrb_immediate_t2 = "LDRB (immediate) T2",
    ldrb_immediate_t3 = "LDRB (immediate) T3",
    ldrb_literal_t1 = "LDRB (literal) T1",
    ldrb_register_t1 = "LDRB (register) T1",
    ldrb_register_t2 = "LDRB (register) T2",
    ldrh_immediate_t1 = "LDRH (immediate) T1",
    ldrh_immediate_t2 = "LDRH (immediate) T2",
    ldrh_immediate_t3 = "LDRH (immediate) T3",
    ldrh_literal_t1 = "LDRH (literal) T1",
    ldrh_register_t1 = "LDRH (register) T1",
    ldrh_register_t2 = "LDRH (register) T2",
    ldrsb_immediate_t1 = "LDRSB (immediate) T1",
    ldrsb_immediate_t2 = "LDRSB (immediate) T2",
    ldrsb_literal_t1 = "LDRSB (literal) T1",
    ldrsb_register_t1 = "LDRSB (register) T1",
    ldrsb_register_t2 = "LDRSB (register) T2",
    ldrsh_immediate_t1 = "LDRSH (immediate) T1",
    ldrsh_immediate_t2 = "LDRSH (immediate) T2",
    ldrsh_literal_t1 = "LDRSH (literal) T1",
    ldrsh_register_t1 = "LDRSH (register) T1",
    ldrsh_register_t2 = "LDRSH (register) T2",
    str_immediate_t1 = "STR (immediate) T1",
    str_immediate_t2 = "STR (immediate) T2",
    str_immediate_t3 = "STR (immediate) T3",
    str_immediate_t4 = "STR (immediate) T4",
    str_register_t1 = "STR (register) T1",
    str_register_t2 = "STR (register) T2",
    strb_immediate_t1 = "STRB (immediate) T1",
    strb_immediate_t2 = "STRB (immediate) T2",
    strb_immediate_t3 = "STRB (immediate) T3",
    strb_register_t1 = "STRB (register) T1",
    strb_register_t2 = "STRB (register) T2",
    strh_immediate_t1 = "STRH (immediate) T1",
    strh_immediate_t2 = "STRH (immediate) T2",
    strh_immediate_t3 = "STRH (immediate) T3",
    strh_register_t1 = "STRH (register) T1",
    strh_register_t2 = "STRH (register) T2",
    ldrd_immediate_t1 = "LDRD (immediate) T1",
    ldrd_literal_t1 = "LDRD (literal) T1",
    strd_immediate_t1 = "STRD (immediate) T1",
    ldm_ldmia_ldmfd_t1 = "LDM, LDMIA, LDMFD T1",
    ldm_ldmia_ldmfd_t2 = "LDM, LDMIA, LDMFD T2",
    ldm_ldmia_ldmfd_t3 = "LDM, LDMIA, LDMFD T3",
    ldmdb_ldmea_t1 = "LDMDB, LDMEA T1",
    stm_stmia_stmea_t1 = "STM, STMIA, STMEA T1",
    stm_stmia_stmea_t2 = "STM, STMIA, STMEA T2",
    stmdb_stmfd_t1 = "STMDB, STMFD T1",
    stmdb_stmfd_t2 = "STMDB, STMFD T2",
    b_t1 = "B T1",
    b_t2 = "B T2",
    b_t3 = "B T3",
    b_t4 = "B T4",
    bl_t1 = "BL T1",
    bx_bxns_t1 = "BX, BXNS T1",
    it_t1 = "IT T1",
    blx_blxns_t1 = "BLX, BLXNS T1",
    cbnz_cbz_t1 = "CBNZ, CBZ T1",
    tbb_tbh_t1 = "TBB, TBH T1",
    nop_t1 = "NOP T1",
    nop_t2 = "NOP T2",
    bkpt_t1 = "BKPT T1",
    udf_t1 = "UDF T1",
    udf_t2 = "UDF T2",
]; [
    the_rule_finds_the_translators_cases = crate::rules::tests::the_rule_finds_the_translators_cases,
    its_rows_at_an_offset_are_accesses = crate::plan::tests::its_rows_at_an_offset_are_accesses,
    its_rows_in_it_blocks_have_an_effect = crate::plan::tests::its_rows_in_it_blocks_have_an_effect,
]);

/// TST, TEQ, CMP, and CMN write no pc, whatever their `Rd`-like field: the old `writes_pc` defect
/// (`A-vectors-it-positions`).
#[test]
fn compares_and_tests_write_no_pc() {
    let mut rng = Rng::new(2);
    for rule in RULES.iter().filter(|r| {
        ["TST", "TEQ", "CMP", "CMN"]
            .iter()
            .any(|n| r.instruction.starts_with(n))
    }) {
        let fields = rule.fields();
        for _ in 0..64 {
            let row: Vec<usize> = fields
                .iter()
                .map(|(_, kind, bits)| {
                    rng.below(u32::try_from(kind.classes(bits.len())).unwrap()) as usize
                })
                .collect();
            assert!(
                !(rule.writes_pc)(rule.fields_of(word(&mut rng, rule, &fields, &row))),
                "{}",
                rule.instruction
            );
        }
    }
    assert!(RULES.iter().any(|r| r.instruction == "TST (register)"));
}

#[test]
fn never_and_always() {
    let none = letters("");
    let f = Fields::new(0, &none);
    assert!(!never(f) && always(f));
    assert!(rule("no such", "T1").is_none());
}

#[test]
fn bkpts_rule_sets_the_escalated_breakpoint() {
    let rulings = rule("BKPT", "T1").unwrap().rulings;
    let ruling = rulings[0];
    assert_eq!(ruling.exception(), Some(&crate::format::Exception::Bkpt));
    assert!(
        ruling.reason.contains("§B13.4.1 RDVCR"),
        "{}",
        ruling.reason
    );
    let built = r("BKPT", "T1", "10111110 iiiiiiii").rulings(rulings);
    assert_eq!(built.rulings.len(), 1);
    assert_eq!(built.rulings[0].reason, ruling.reason);
}

#[test]
fn width_of_the_tables_lengths() {
    // A 32-bit pattern starts with a first halfword the ISA reads as 32 bits long, a 16-bit one with one it doesn't.
    for r in &RULES {
        let (bits, _, value) = fixed(r.pattern);
        let first = match Insn::from_word(value, bits == 32) {
            Insn::Narrow(hw) | Insn::Wide(hw, _) => hw,
        };
        let wide = Armv8m::length(first) == Width::W32;
        assert_eq!(wide, bits == 32, "{} {}", r.instruction, r.encoding);
    }
}

/// Words on both sides of the limits of the UNPREDICTABLE lines of DDI0553 rB.z §C2.4.
#[test]
fn the_rules_limits_are_ddi0553s() {
    let words: [(&str, &str, u32, bool); 17] = [
        // ADD SP, SP, Rm: LSL #3, LSL #4 [§C2.4.4 p.535].
        ("ADD (SP plus register)", "T3", 0xEB0D_0DC0, false),
        ("ADD (SP plus register)", "T3", 0xEB0D_1D00, true),
        // Not both of R0 to R7: (R8, R0), (R0, R8), (R0, R0) [§C2.4.41 p.602].
        ("CMP (register)", "T2", 0x4580, false),
        ("CMP (register)", "T2", 0x4540, false),
        ("CMP (register)", "T2", 0x4500, true),
        // msbit 31, 32, and 18, of lsbit 8 [§C2.4.258 p.969; §C2.4.176 p.839].
        ("UBFX", "T1", 0xF3C0_001F, false),
        ("UBFX", "T1", 0xF3C0_005F, true),
        ("UBFX", "T1", 0xF3C0_208A, false),
        ("SBFX", "T1", 0xF340_001F, false),
        ("SBFX", "T1", 0xF340_005F, true),
        // Writeback into Rt, into Rt2, into neither, and no writeback [§C2.4.85 p.683; §C2.4.229 p.922].
        ("LDRD (immediate)", "T1", 0xE9F1_1200, true),
        ("LDRD (immediate)", "T1", 0xE9F2_1200, true),
        ("LDRD (immediate)", "T1", 0xE9F3_1200, false),
        ("LDRD (immediate)", "T1", 0xE9D1_1200, false),
        ("STRD (immediate)", "T1", 0xE9E1_1200, true),
        ("STRD (immediate)", "T1", 0xE9E2_1200, true),
        ("STRD (immediate)", "T1", 0xE9E3_1200, false),
    ];
    for (instruction, encoding, word, unpredictable) in words {
        let rule = rule(instruction, encoding).unwrap();
        let found = rule.forbids(rule.fields_of(word));
        assert_eq!(found, unpredictable, "{instruction} {word:x}");
    }
}

#[test]
fn a_memory_access_has_its_base_and_its_index_register() {
    let accesses = RULES.iter().filter(|r| {
        ["LD", "ST", "PLD", "PLI", "TBB"]
            .iter()
            .any(|name| r.instruction.starts_with(name))
    });
    let mut indexed = 0;
    for r in accesses {
        let name = format!("{} {}", r.instruction, r.encoding);
        let register = |c| {
            letters(r.pattern)
                .fields()
                .iter()
                .any(|f| f.0 == c)
                .then_some(c)
        };
        if register('n').is_some() {
            assert_eq!(r.roles.base, Some('n'), "{name}");
            assert_eq!(r.roles.index, register('m'), "{name}");
            indexed += usize::from(r.roles.index.is_some());
        }
    }
    assert!(indexed > 10, "{indexed}");
}

/// A rule keeps the list, the relative values, and the state it is given.
#[test]
fn a_rule_has_its_list_its_relative_values_and_its_state() {
    const RELATIVE_D: &[Pick] = &[(|f| f.get('d')) as Pick; 4];
    let rule = r("X", "T1", "0000 dddd")
        .values(&[])
        .chosen('d', RELATIVE_D)
        .corners(&[[('d', 1); 3]])
        .state(&[Reads::Pc]);
    assert_eq!((rule.values, rule.state), (&[][..], &[Reads::Pc][..]));
    let picks = rule.chosen.unwrap().1.iter();
    let relative: Vec<u32> = picks.map(|pick| pick(rule.fields_of(5))).collect();
    assert_eq!(relative, [5; 4]);
    assert_eq!(rule.corners, [[('d', 1); 3]]);
    let plain = r("X", "T1", "0000 dddd");
    assert_eq!(plain.values, GENERAL);
    assert!(plain.chosen.is_none() && plain.state.is_empty());
}
