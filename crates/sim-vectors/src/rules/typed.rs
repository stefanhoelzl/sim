//! The decoder's typed fields against the rules (specs/planned/hw-oracle/typed-fields.md), one test per encoding:
//! each field of the decoder but a should-be one is one letter of the rule, of the same bits, and each letter one
//! field; the field type's test values are the levels of the letter's kind; a should-be field's value is the rule's
//! fixed bits there; and a register type's role is the letter's role in the rule.

use sim::desc::__private::{Encoding, EncodingField};
use sim::desc::Isa as _;
use sim_isa_armv8m::Armv8m;
use sim_isa_armv8m::fields::FieldKind;

use super::{Bits, Kind, Rule, fixed, rule};
use crate::plan::typed::{Column, values};
use crate::plan::values::levels;

/// What a register field is: an address's base, its index, a branch's target, or a value the instruction reads, writes
/// as the pc, both, or neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Base,
    Index,
    Target,
    Value { reads: bool, pc: bool },
}

/// The role of a register type, `None` for a type that isn't a register.
fn role_of_type(kind: FieldKind) -> Option<Role> {
    let value = |reads, pc| Some(Role::Value { reads, pc });
    match kind {
        FieldKind::Base | FieldKind::WbBase => Some(Role::Base),
        FieldKind::Index => Some(Role::Index),
        FieldKind::Target => Some(Role::Target),
        FieldKind::Src | FieldKind::SrcDst => value(true, false),
        FieldKind::Dst => value(false, false),
        FieldKind::DstPc => value(false, true),
        FieldKind::SrcDstPc => value(true, true),
        _ => None,
    }
}

/// The copy of Rm (`Rm2`) of CLZ, RBIT, and the T2 of REV, REV16, and REVSH: a register the instruction reads, which
/// [`Rule::operands`] leaves out, as the rules' function `COPY_OF_M` makes it equal Rm (rules/table.rs).
const COPY_OF_M: char = 'k';

/// The role of the register letter `c` in `rule`: its base, index, or target, else a value it reads where it is one
/// of [`Rule::operands`] or [`COPY_OF_M`], and writes as the pc where its `.pc(..)` depends on it ([`writes_pc_by`]).
fn role_in_rule(rule: &Rule, c: char) -> Role {
    let roles = &rule.roles;
    if roles.base == Some(c) {
        Role::Base
    } else if roles.index == Some(c) {
        Role::Index
    } else if roles.target == Some(c) {
        Role::Target
    } else {
        Role::Value {
            reads: c == COPY_OF_M || rule.operands().contains(&c),
            pc: writes_pc_by(rule, c),
        }
    }
}

/// Whether `rule` writes the pc by its register letter `c`: with every register field 15 it does, and with `c` 0
/// instead it doesn't.
fn writes_pc_by(rule: &Rule, c: char) -> bool {
    let registers = rule.fields().into_iter().filter(|f| f.1 == Kind::Reg);
    let (all, of_c) = registers.fold((0, 0), |(all, of_c), (letter, _, bits)| {
        (all | bits.0, if letter == c { bits.0 } else { of_c })
    });
    (rule.writes_pc)(rule.fields_of(all)) && !(rule.writes_pc)(rule.fields_of(all & !of_c))
}

/// The bits of `field`.
fn bits(field: &EncodingField<Armv8m>) -> Bits {
    let parts = field.parts().iter();
    Bits(parts.fold(0, |mask, &(lowest, width)| {
        mask | (u32::MAX >> (32 - width)) << lowest
    }))
}

/// The encoding named `name`, `instruction encoding`: its indices in the tables, the encoding, and its rule.
fn encoding(name: &str) -> ((usize, usize), &'static Encoding<Armv8m>, &'static Rule) {
    let mut all = Armv8m::INSTRUCTIONS
        .iter()
        .enumerate()
        .flat_map(|(i, entry)| {
            let encodings = entry.encodings().iter().enumerate();
            encodings.map(move |(e, encoding)| ((i, e), entry.name(), encoding))
        });
    let (at, instruction, encoding) = all
        .find(|(_, instruction, e)| format!("{instruction} {}", e.name()) == name)
        .unwrap();
    (at, encoding, rule(instruction, encoding.name()).unwrap())
}

/// The decoder's fields of the encoding named `name` are its rule's: each field the letter of its bits, with the
/// levels of the letter's kind and its role, a should-be field the rule's fixed bits, and every letter a field.
fn the_fields_are_the_rules(name: &str) {
    let (at, encoding, rule) = encoding(name);
    let (_, fixed_mask, fixed_value) = fixed(rule.pattern);
    let letters = rule.fields();
    let mut found = Vec::new();
    for (k, field) in encoding.fields().iter().enumerate() {
        let (here, bits) = (format!("{name}: {}", field.name()), bits(field));
        if let FieldKind::ShouldBe(v) = field.kind() {
            assert_eq!(
                fixed_mask & bits.0,
                bits.0,
                "{here}: the rule fixes the bits"
            );
            assert_eq!(
                bits.extract(fixed_value),
                v,
                "{here}: the rule's fixed bits"
            );
            continue;
        }
        let letter = letters.iter().find(|&&(_, _, b)| b == bits);
        assert!(letter.is_some(), "{here}: no letter of its bits");
        let &(c, kind, _) = letter.unwrap();
        found.push(c);
        let typed = values(&Column::new(at, k));
        let expected = Some(levels(kind, bits.len()));
        assert_eq!(typed, expected, "{here}: the values of '{c}'");
        if let Some(role) = role_of_type(field.kind()) {
            assert_eq!(role, role_in_rule(rule, c), "{here}: the role of '{c}'");
        }
    }
    let all: Vec<char> = letters.iter().map(|f| f.0).collect();
    assert_eq!(found, all, "{name}: the letters in pattern order");
}

/// The list names each encoding of the tables once, in their order.
#[test]
fn each_encoding_has_its_test() {
    let all: Vec<String> = Armv8m::INSTRUCTIONS
        .iter()
        .flat_map(|entry| {
            let encodings = entry.encodings().iter();
            encodings.map(move |e| format!("{} {}", entry.name(), e.name()))
        })
        .collect();
    assert_eq!(ENCODINGS, all);
}

/// The check `check` of the encoding `name`.
fn check(name: &str, check: fn(&str)) {
    check(name);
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
    the_fields_are_the_rules = crate::rules::typed::the_fields_are_the_rules,
]);
