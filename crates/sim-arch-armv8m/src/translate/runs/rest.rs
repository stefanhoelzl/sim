//! The rest of the instructions, in the classes A (DSP and SIMD), B (synchronization and unprivileged accesses), and C
//! (system instructions and hints), by their DDI0553 rB.z section titles: each is described.

/// Class A, DSP and SIMD: the multiplies, the saturating and absolute-difference instructions, the parallel adds
/// and subtracts, and the selection, packing, and dual extends; SSAT and USAT of the Main Extension.
pub(super) const CLASS_A: [&str; 65] = [
    "SMULWB, SMULWT",
    "SMLAWB, SMLAWT",
    "SMUAD, SMUADX",
    "SMUSD, SMUSDX",
    "SMLAD, SMLADX",
    "SMLSD, SMLSDX",
    "SMMUL, SMMULR",
    "SMMLA, SMMLAR",
    "SMMLS, SMMLSR",
    "SMLALBB, SMLALBT, SMLALTB, SMLALTT",
    "SMLALD, SMLALDX",
    "SMLSLD, SMLSLDX",
    "UMAAL",
    "USAD8",
    "USADA8",
    "SSAT16",
    "USAT16",
    "QADD",
    "QSUB",
    "QDADD",
    "QDSUB",
    "SADD8",
    "SADD16",
    "SSUB8",
    "SSUB16",
    "SASX",
    "SSAX",
    "QADD8",
    "QADD16",
    "QSUB8",
    "QSUB16",
    "QASX",
    "QSAX",
    "SHADD8",
    "SHADD16",
    "SHSUB8",
    "SHSUB16",
    "SHASX",
    "SHSAX",
    "UADD8",
    "UADD16",
    "USUB8",
    "USUB16",
    "UASX",
    "USAX",
    "UQADD8",
    "UQADD16",
    "UQSUB8",
    "UQSUB16",
    "UQASX",
    "UQSAX",
    "UHADD8",
    "UHADD16",
    "UHSUB8",
    "UHSUB16",
    "UHASX",
    "UHSAX",
    "SEL",
    "PKHBT, PKHTB",
    "SXTB16",
    "UXTB16",
    "SXTAB16",
    "UXTAB16",
    "SSAT",
    "USAT",
];

/// Class B, synchronization and unprivileged accesses: the exclusive and acquire-release accesses, the unprivileged
/// loads and stores, the memory hints.
pub(super) const CLASS_B: [&str; 32] = [
    "LDREX",
    "LDREXB",
    "LDREXH",
    "STREX",
    "STREXB",
    "STREXH",
    "CLREX",
    "LDA",
    "LDAB",
    "LDAH",
    "STL",
    "STLB",
    "STLH",
    "LDAEX",
    "LDAEXB",
    "LDAEXH",
    "STLEX",
    "STLEXB",
    "STLEXH",
    "LDRT",
    "STRT",
    "LDRBT",
    "STRBT",
    "LDRHT",
    "STRHT",
    "LDRSBT",
    "LDRSHT",
    "PLD (literal)",
    "PLD, PLDW (immediate)",
    "PLD, PLDW (register)",
    "PLI (immediate, literal)",
    "PLI (register)",
];

/// Class C, system instructions and hints; the reserved hints of the hint spaces and of the load space behave as
/// NOP [DDI0553 rB.z §C2.2.9.4 p.486, §C2.3.4.1 p.511, §C2.3.7.8 p.520]; NOCP is the coprocessor space, which
/// raises NOCP without a coprocessor [DDI0553 rB.z §C2.3.1 p.489].
pub(super) const CLASS_C: [&str; 16] = [
    "MRS",
    "MSR (register)",
    "CPS",
    "DMB",
    "DSB",
    "ISB",
    "CSDB",
    "SSBB",
    "PSSBB",
    "SVC",
    "YIELD",
    "SEV",
    "WFE",
    "WFI",
    "NOCP",
    "Reserved hint",
];

/// The names the descriptions' tables hold.
fn described() -> Vec<&'static str> {
    crate::descriptions::TABLES
        .instructions()
        .iter()
        .map(|entry| entry.name())
        .collect()
}

/// Each instruction of the three classes is described, once.
#[test]
fn every_instruction_of_the_three_classes_is_described() {
    let described = described();
    let missing: Vec<&str> = CLASS_A
        .iter()
        .chain(&CLASS_B)
        .chain(&CLASS_C)
        .copied()
        .filter(|name| described.iter().filter(|d| *d == name).count() != 1)
        .collect();
    assert_eq!(missing, Vec::<&str>::new());
}
