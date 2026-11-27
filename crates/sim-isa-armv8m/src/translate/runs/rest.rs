//! The rest of the instructions (specs/planned/handler-tier/rest-instructions.md, "Classes"), by their DDI0553 rB.z
//! section titles: each is described, and today's decoder names every word it decodes, so that the L1 runner and
//! the lockstep property choose the words of every instruction.

use crate::decode;
use crate::instr::Instr;
use crate::it::ItState;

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

/// The second halfwords of the sample of a 32-bit first halfword: the edges of each field and 48 drawn by a linear
/// congruential generator seeded by the first halfword.
fn second_halfwords(hw1: u16) -> impl Iterator<Item = u16> {
    let edges = [
        0x0000, 0xFFFF, 0x8000, 0xF000, 0x0F00, 0x00F0, 0x000F, 0xF0F0, 0x0F0F,
    ];
    let mut seed = u32::from(hw1).wrapping_mul(0x9E37_79B9) | 1;
    let drawn = (0..48).map(move |_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed.to_be_bytes()[0..2]
            .try_into()
            .map_or(0, u16::from_be_bytes)
    });
    edges.into_iter().chain(drawn)
}

/// Every word today's decoder decodes to an instruction other than `Undefined` and `UndefinedInIt` (outside an IT
/// block) is named by `described_by_todays_decoder`, with a name the tables hold: every 16-bit halfword, and a
/// sample of 57 second halfwords for each 32-bit first halfword. The first ten unnamed words are reported.
#[test]
fn todays_decoder_names_every_word_it_decodes() {
    let described = described();
    let unnamed: Vec<(u16, Option<u16>, Option<&str>)> = decoded_today()
        .map(|(hw1, hw2)| (hw1, hw2, crate::described_by_todays_decoder(hw1, hw2)))
        .filter(|&(_, _, name)| !name.is_some_and(|n| described.contains(&n)))
        .take(10)
        .collect();
    assert_eq!(unnamed, Vec::new());
}

/// Every 16-bit halfword and the sample of 32-bit words that today's decoder decodes to an instruction other than
/// `Undefined` and `UndefinedInIt`, outside an IT block.
fn decoded_today() -> impl Iterator<Item = (u16, Option<u16>)> {
    (0..=u16::MAX)
        .flat_map(|hw1| {
            let wide = decode::is_wide(hw1);
            let narrow = (!wide).then_some((hw1, None));
            let second = wide.then(|| second_halfwords(hw1).map(move |hw2| (hw1, Some(hw2))));
            narrow.into_iter().chain(second.into_iter().flatten())
        })
        .filter(|&(hw1, hw2)| {
            !matches!(
                decode::decode(hw1, hw2, ItState::new(0)),
                Instr::Undefined | Instr::UndefinedInIt
            )
        })
}

/// The name the tables decode `hw1:hw2` to, where they give an instance.
fn tables_name(hw1: u16, hw2: Option<u16>) -> Option<&'static str> {
    let tables = &crate::descriptions::TABLES;
    let found = match hw2 {
        None => tables.lookup16(hw1),
        Some(hw2) => tables.lookup32(hw1, hw2),
    };
    let decodes = super::super::decode(hw1, hw2.unwrap_or(0)).is_ok();
    found.filter(|_| decodes).map(|(entry, _)| entry.name())
}

/// The words today's decoder names otherwise than the tables, both decoding them, because a pattern fixes more bits
/// than the instruction's own, which the decoding of the more specific pattern then gives (this feature's deviation;
/// feature 3's for the register loads): the literal loads (`Rn` 15) subtracting their offset (`U` 0) in the shape of a
/// register load (`hw2[11:6]` 0), an unprivileged one (`hw2[11:8]` 1110), or, with `Rt` 15, a memory hint's negative
/// immediate form (`hw2[11:8]` 1100): today's decoder names them by the literal form, the tables by the pattern.
const fn named_apart(hw1: u16, hw2: u16) -> bool {
    let literal_subtracting =
        hw1 >> 9 == 0b111_1100 && hw1 & 0x10 != 0 && hw1 & 0xF == 0xF && hw1 & 0x80 == 0;
    let register = hw2 & 0x0FC0 == 0;
    let unprivileged = hw2 & 0x0F00 == 0x0E00;
    let negative_hint = hw2 & 0xFF00 == 0xFC00;
    literal_subtracting && (register || unprivileged || negative_hint)
}

/// Wherever both today's decoder and the tables decode a word, they give it the same name, but where
/// [`named_apart`] traces the difference; the first ten others are reported.
#[test]
fn todays_decoder_and_the_tables_name_each_word_alike() {
    let differing: Vec<(u16, Option<u16>, Option<&str>, &str)> = decoded_today()
        .filter_map(|(hw1, hw2)| tables_name(hw1, hw2).map(|tables| (hw1, hw2, tables)))
        .filter(|&(hw1, hw2, _)| !named_apart(hw1, hw2.unwrap_or(0)))
        .map(|(hw1, hw2, tables)| {
            (
                hw1,
                hw2,
                crate::described_by_todays_decoder(hw1, hw2),
                tables,
            )
        })
        .filter(|&(_, _, today, tables)| today != Some(tables))
        .take(10)
        .collect();
    assert_eq!(differing, Vec::new());
}

/// The hints and barriers today's decoder runs as NOPs are named by their words: YIELD, CSDB, and a reserved hint
/// of each length [DDI0553 rB.z §C2.2.9.4 p.486, §C2.3.4.1 p.511]; SSBB, PSSBB, DSB, DMB, ISB by `opc` and `option`
/// [DDI0553 rB.z §C2.3.4.2 p.512]. An UNDEFINED word (`0xB650`, §C2.2.9 p.485) has no name.
#[test]
fn todays_decoder_names_the_hints_and_barriers_by_their_words() {
    for (hw1, hw2, name) in [
        (0xBF10, None, Some("YIELD")),
        (0xBF50, None, Some("Reserved hint")),
        (0xF3AF, Some(0x8014), Some("CSDB")),
        (0xF3AF, Some(0x80F0), Some("Reserved hint")),
        (0xF3BF, Some(0x8F40), Some("SSBB")),
        (0xF3BF, Some(0x8F44), Some("PSSBB")),
        (0xF3BF, Some(0x8F4F), Some("DSB")),
        (0xF3BF, Some(0x8F5F), Some("DMB")),
        (0xF3BF, Some(0x8F6F), Some("ISB")),
        (0xB650, None, None),
    ] {
        let got = crate::described_by_todays_decoder(hw1, hw2);
        assert_eq!(got, name, "{hw1:04x} {hw2:04x?}");
    }
}
