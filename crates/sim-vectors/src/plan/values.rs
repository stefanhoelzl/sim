//! Every value a case can hold, each written down with the fault it shows: the operands' lists, the levels of a field,
//! the markers of the registers a row doesn't set, the indexes, and the memory's functions.
//!
//! The bytes a store can write (the markers', the lists', the edges', the addresses') have a low nibble other than 6;
//! the memory under a store has no other low nibble, so every byte a store writes changes one.

use crate::oracle::layout;
use crate::rules::Kind;

/// A value of a list and the fault it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The value.
    pub(crate) value: u32,
    /// The fault a case of it shows.
    pub(crate) fault: &'static str,
}

/// A list's entry.
const fn v(value: u32, fault: &'static str) -> Listed {
    Listed { value, fault }
}

/// The edges of a value: 0, 1, the largest, the smallest, -1.
pub(crate) const EDGES: [Listed; 5] = [
    v(0, "0"),
    v(1, "1"),
    v(0x7FFF_FFFF, "the largest"),
    v(0x8000_0000, "the smallest"),
    v(0xFFFF_FFFF, "-1"),
];

/// The edges of a shift amount in a register.
pub(crate) const AMOUNTS: [Listed; 5] = [
    v(0, "no shift, the carry kept"),
    v(1, "one bit"),
    v(31, "the last bit left"),
    v(32, "every bit out, the carry the last"),
    v(33, "every bit out, the carry too"),
];

/// The irregular values of a 32-bit operand.
pub(crate) const GENERAL: &[Listed] = &[
    v(
        0x0000_FFFF,
        "an operation of 16 bits; a carry from bit 15 to 16",
    ),
    v(
        0x0001_0000,
        "an operation of 16 bits sees 0; a product's bits above 31",
    ),
    v(0x0000_7FFF, "the largest halfword"),
    v(0xFFFF_8000, "the smallest halfword, sign-extended"),
    v(0x0000_0080, "a byte taken as signed"),
    v(0x8000_0001, "a bit shifted or rotated out of either end"),
    v(
        0x0000_0003,
        "a small odd factor: an addition or a shift in place of a product",
    ),
    v(
        0xFFFF_FFFD,
        "a small negative one: a signed operation in place of an unsigned one",
    ),
    v(
        0xA53C_C95E,
        "bytes or halfwords exchanged, lanes of signs - + - +",
    ),
    v(0x5BC3_3A9D, "the same, lanes of signs + - + -"),
    v(0x1273_E8D4, "the same, lanes of signs + + - -"),
];

/// The irregular values of an operand of an instruction with an immediate, beside those relative to it.
pub(crate) const IMMEDIATE: &[Listed] = &[
    v(
        0x0000_FFFF,
        "an operation of 16 bits; a carry from bit 15 to 16",
    ),
    v(0x0001_0000, "an operation of 16 bits sees 0"),
    v(0x8000_0001, "a bit of either end"),
    v(0x0000_0080, "a byte taken as signed"),
    v(0x0000_0003, "a small value"),
    v(
        0xA53C_C95E,
        "bytes or halfwords exchanged, lanes of signs - + - +",
    ),
    v(0x5BC3_3A9D, "the same, lanes of signs + - + -"),
];

/// The irregular values of an operand of lanes: the parallel additions and subtractions, the extends, SEL, PKH, USAD8.
pub(crate) const LANES: &[Listed] = &[
    v(
        0x7F7F_7F7F,
        "every byte the largest: a signed overflow of each",
    ),
    v(0x8080_8080, "every byte the smallest"),
    v(0x7FFF_7FFF, "every halfword the largest"),
    v(0x8000_8000, "every halfword the smallest"),
    v(
        0x0101_0101,
        "with -1 a carry out of every byte, into none but the next",
    ),
    v(0x0001_0001, "with -1 a carry out of every halfword"),
    v(
        0x7F80_FF01,
        "each byte another edge: one lane's overflow, another's none",
    ),
    v(0xFF01_7F80, "the same, the halfwords exchanged"),
    v(0xA53C_C95E, "lanes exchanged, signs - + - +"),
    v(0x5BC3_3A9D, "the same, signs + - + -"),
    v(0x1273_E8D4, "the same, signs + + - -"),
];

/// The irregular values of a factor of halfwords: the signed multiplies of halfwords and their accumulations.
pub(crate) const HALVES: &[Listed] = &[
    v(
        0x8000_8000,
        "the smallest of both: two products of 2^30, whose sum overflows [DDI0553 rB.z §C2.4.198]",
    ),
    v(0x7FFF_7FFF, "the largest of both"),
    v(0x0001_8000, "the smallest low one, 1 high"),
    v(0x8000_0001, "the smallest high one, 1 low"),
    v(0xFFFF_0001, "-1 high and 1 low: a sum of 0"),
    v(
        0x0002_FFFD,
        "small ones of other signs: a product by the other half",
    ),
    v(0x7FFF_8000, "the largest high, the smallest low"),
    v(0x8000_7FFF, "the smallest high, the largest low"),
    v(0xA53C_C95E, "halves exchanged, both negative"),
    v(0x5BC3_3A9D, "the same, both positive"),
    v(0x1273_E8D4, "the same, other signs"),
];

/// The irregular values of an operand of a saturating addition or subtraction, with a doubling or without.
pub(crate) const SATURATING: &[Listed] = &[
    v(0x4000_0000, "doubled, one over the largest"),
    v(0x3FFF_FFFF, "doubled, under the largest"),
    v(0xC000_0000, "doubled, the smallest exactly"),
    v(0xBFFF_FFFF, "doubled, below the smallest"),
    v(0x7FFF_FFFE, "with 1 the largest exactly, with 2 over it"),
    v(0x8000_0001, "with -1 the smallest exactly"),
    v(2, "past the bound by one"),
    v(0xFFFF_FFFE, "past the other bound by one"),
    v(0xA53C_C95E, "bytes exchanged, a negative one"),
    v(0x5BC3_3A9D, "the same, a positive one"),
    v(0x0000_FFFF, "a saturation to 16 bits"),
];

/// The irregular values of an operand saturated to the word's own bound, beside those relative to it.
pub(crate) const BOUNDED: &[Listed] = &[
    v(0x0000_7FFF, "the largest halfword"),
    v(0xFFFF_8000, "the smallest halfword"),
    v(
        0x7FFF_8000,
        "one halfword over a bound, the other under the other",
    ),
    v(0x0001_FFFF, "the same, small ones"),
    v(0x4000_0000, "a bit a shift moves out"),
    v(0xA53C_C95E, "bytes exchanged, a negative one"),
    v(0x5BC3_3A9D, "the same, a positive one"),
];

/// The irregular values of CLZ, RBIT, and the reversals: the highest bit in each byte and at its edges, set bits under it.
pub(crate) const BITS: &[Listed] = &[
    v(0x0000_0002, "30 leading zeros"),
    v(0x0000_00A5, "24 leading zeros, the low byte's top bit"),
    v(0x0000_0100, "23, one bit over a byte"),
    v(0x0000_A53C, "16, the low halfword's top bit"),
    v(0x0001_0001, "15, one bit over a halfword"),
    v(0x00A5_3CC9, "8, the third byte's top bit"),
    v(0x0100_0000, "7, one bit over three bytes"),
    v(0x4000_0000, "1"),
    v(
        0xA53C_C95E,
        "bytes or bits exchanged, lanes of signs - + - +",
    ),
    v(0x5BC3_3A9D, "the same, lanes of signs + - + -"),
    v(0x1273_E8D4, "the same, lanes of signs + + - -"),
];

/// NZCVQ (bits 8:4) and GE (3:0) where an instruction reads the APSR whole, the level l: NZCV l, Q and GE parities of bits of l,
/// each of others. So NZCV and GE each take every value, and each bit has its own column of values.
pub(crate) const APSRS: [u32; 16] = [
    0x000, 0x039, 0x05B, 0x062, 0x09E, 0x0A7, 0x0C5, 0x0FC, 0x114, 0x12D, 0x14F, 0x176, 0x18A,
    0x1B3, 0x1D1, 0x1E8,
];

/// The low two bits of a branch target, the Thumb bit set first.
pub(crate) const TARGET_BITS: [u32; 4] = [1, 3, 0, 2];

/// The irregular values of a dividend and a divisor.
pub(crate) const DIVISION: &[Listed] = &[
    v(2, "a division by a shift: the rounding of an odd dividend"),
    v(0xFFFF_FFFE, "the same, a negative one"),
    v(3, "a quotient that doesn't end; a remainder of 1 or 2"),
    v(0xFFFF_FFFD, "the same, a negative one"),
    v(
        7,
        "a small dividend: a quotient below 1, a remainder over half the divisor",
    ),
    v(0xFFFF_FFF9, "rounding toward minus infinity"),
    v(0x0001_0000, "a dividend or a divisor of 16 bits"),
    v(0x4000_0000, "a quotient of one bit"),
    v(
        0xC000_0001,
        "a large negative odd dividend: the sign taken after a shift",
    ),
    v(
        0x5BC3_3A9D,
        "every byte of a quotient; a float's 24 bits are too few",
    ),
    v(0xA53C_C95E, "the same, a negative one"),
];

/// The irregular values MSR writes: each bit of the APSR's flags, GE, BASEPRI, and CONTROL apart from the others of its
/// field, with a bit of each other field, since a special register takes its own field only [DDI0553 rB.z §B3.5, §B3.13,
/// §B3.4, §C2.4.126].
pub(crate) const STATUS: &[Listed] = &[
    v(
        0x4001_0012,
        "Z, GE0, the priority 0x10, SPSEL, each taken from another bit",
    ),
    v(
        0x2002_0021,
        "C, GE1, the priority 0x20, nPRIV, PRIMASK, and FAULTMASK",
    ),
    v(
        0x1004_0040,
        "V, GE2, the priority 0x40; a mask set by a bit but 0",
    ),
    v(
        0x0808_0083,
        "Q, GE3, the priority 0x80, nPRIV and SPSEL together",
    ),
    v(0xF000_0000, "NZCV without Q"),
    v(0x000F_0000, "GE without NZCVQ"),
    v(
        0x07F0_FC0C,
        "the bits no field has: IT, T, the reserved ones",
    ),
    v(0x1030_0A40, "a stack pointer in the stack window"),
    v(0x1030_0A54, "the same, not a multiple of 8"),
    v(0xA53C_C95E, "bytes exchanged"),
    v(0x5BC3_3A9D, "the same, other signs"),
];

/// The irregular amounts of a register shift, whose low byte alone counts [DDI0553 rB.z §C2.4.121].
pub(crate) const AMOUNT: &[Listed] = &[
    v(21, "the bits 0, 2, and 4 of an amount"),
    v(6, "the bits 1 and 2"),
    v(24, "the bits 3 and 4"),
    v(64, "a multiple of 32 but 32"),
    v(128, "the low byte's bit 7: an amount taken as signed"),
    v(255, "the largest amount"),
    v(0x0000_0100, "bit 8 alone: an amount of 0"),
    v(0x8000_0000, "bit 31 alone: an amount of 0"),
    v(0xFFFF_FF01, "an amount of 1 under set bits"),
    v(0xA53C_C920, "an amount of 32 under set bits"),
    v(0x0000_0121, "an amount of 33 under bit 8"),
];

/// The values of an index, in the small range that keeps the address in the data window.
pub(crate) const INDEXES: [Listed; 8] = [
    v(0, "the base alone"),
    v(1, "the shift of one bit"),
    v(7, "a shift in place of a product"),
    v(0x24, "a multiple of 4"),
    v(0x101, "an index taken as a byte"),
    v(
        0xFFFF_FFFF,
        "a negative index: an address of 33 bits, an index taken as unsigned",
    ),
    v(0xFFFF_FFDC, "a negative multiple of 4"),
    v(0xFFFF_FEFF, "a negative index taken as a byte"),
];

/// The registers a row sets nothing of, R0 to R14: byte n of them, R0's lowest first, is the n-th of 5, 58, 111, ...
/// (steps of 53 modulo 256) but 0, 1, 0x7F, 0x80, 0xFF, and those of low nibble 6. So no two bytes of all are equal: a
/// register read or written for another, a byte lane, and a byte in place of a word each show. 7 words are negative, and
/// 7 or 8 bytes of every lane; the low two bits take each value.
pub(crate) const MARKERS: [u32; 15] = [
    0xA46F_3A05,
    0x7843_0ED9,
    0x4C17_E2AD,
    0x5520_EB81,
    0x29F4_BF8A,
    0xFDC8_935E,
    0xD19C_6732,
    0xDAA5_703B,
    0xAE79_440F,
    0x824D_18E3,
    0x8B21_ECB7,
    0x5F2A_F5C0,
    0x33FE_C994,
    0x07D2_9D68,
    0x10DB_713C,
];

/// BASEPRI's levels where an instruction reads it: each of the 4 priority bits' values [DDI0553 rB.z §B3.13], none, and the
/// highest to the lowest priority, which `BASEPRI_MAX` compares.
pub(crate) const PRIORITIES: [u32; 16] = [
    0x00, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xA0, 0xB0, 0xC0, 0xD0, 0xE0, 0xF0,
];

/// The values of a field of `kind` and `width` bits, a shift type's each with its amount: one a level, all different.
///
/// An immediate: 0, all ones, the lowest bit, the highest, then a few patterns ([`patterns`]) in which each bit has its own
/// column of values, so that two bits exchanged, or one dropped, change one. A register list: all, the lowest alone, the
/// highest alone, the patterns, and their complements (a list with gaps, its order, its count). A modified immediate
/// `i:imm3:imm8`: each form with bytes of both signs, rotations with other low bits. A shift: LSL, LSR, and ASR of 0, 1,
/// 31, and one of the patterns 21, 6, and 24 of an amount's 5 bits, which every type decodes alike; RRX and ROR of 1, 31,
/// and 21.
pub(crate) fn levels(kind: Kind, width: usize) -> Vec<(u32, u32)> {
    let ones = (1u32 << width) - 1;
    let top = 1 << (width - 1);
    let mut out: Vec<(u32, u32)> = match kind {
        Kind::Reg => (0..=ones).map(plain).collect(),
        Kind::Amount => vec![(0, 0)],
        Kind::Cond => (0..14).map(plain).collect(),
        Kind::Shift(_) => [(0, 21), (1, 6), (2, 24), (3, 21)]
            .into_iter()
            .flat_map(|(y, pattern)| [0, 1, 31, pattern].map(|amount| (y, amount)))
            .collect(),
        Kind::ModImm => MODIFIED.map(plain).to_vec(),
        Kind::Imm => [0, ones, 1, top]
            .into_iter()
            .chain(patterns(width))
            .map(plain)
            .collect(),
        Kind::List => [ones, 1, top]
            .into_iter()
            .chain(patterns(width))
            .chain(patterns(width).map(|p| ones & !p))
            .map(plain)
            .collect(),
        Kind::Values(values) => values.iter().copied().map(plain).collect(),
        Kind::Mask => (1..=ones).map(plain).collect(),
        Kind::Number(taken) => (0..=ones)
            .filter(|v| !taken.contains(v))
            .map(plain)
            .collect(),
    };
    let mut seen = Vec::new();
    out.retain(|level| {
        let new = !seen.contains(level);
        seen.push(*level);
        new
    });
    out
}

/// A field's value without an amount.
const fn plain(v: u32) -> (u32, u32) {
    (v, 0)
}

/// The modified immediates of [`levels`]: a byte alone, in the low, the high, and every halfword's byte, then rotated by 8,
/// 9, 14, 21, 24, and 31, in which each bit of a rotation has its own column of values.
const MODIFIED: [u32; 16] = [
    0x001, 0x0FF, 0x080, 0x055, 0x180, 0x155, 0x280, 0x255, 0x380, 0x355, 0x400, 0x4FF, 0x72A,
    0xAFF, 0xC55, 0xF80,
];

/// The patterns of `width` bits: bit b (from 0) is set in the pattern k where b + 1 has the bit k, so that each bit's
/// values over the patterns are another number, and none is 0.
pub(crate) fn patterns(width: usize) -> impl Iterator<Item = u32> {
    let count = (width + 1).next_power_of_two().trailing_zeros();
    (0..count).map(move |k| {
        (0..width)
            .filter(|b| (b + 1) >> k & 1 == 1)
            .fold(0, |p, b| p | 1 << b)
    })
}

/// The pcs of the code window, each with the fault it shows: the middle, whose low bits carry into the page with an offset,
/// at both alignments; the window's ends, 8 KiB from its first and last byte so that a literal is inside, where an offset
/// borrows and carries through many bits; and a page's end, where an instruction of 32 bits crosses the page.
pub(crate) const PCS: [u32; 8] = [
    layout::CODE + 0xA5AC,
    layout::CODE + 0xA5AE,
    layout::CODE + 0x2000,
    layout::CODE + 0x2002,
    layout::CODE + layout::CODE_SIZE - 0x2004,
    layout::CODE + layout::CODE_SIZE - 0x2002,
    layout::CODE + 0x6FFC,
    layout::CODE + 0x6FFE,
];

/// The branch targets in a register but their low two bits, each with the fault it shows: forward of every pc in its page but
/// near, where only low bits differ (the pc's others kept); the window's first word, backward of every pc, its low bits 0; the
/// window's last, forward of every pc, its low bits set; a far one of mixed bits.
pub(crate) const TARGETS: [u32; 4] = [
    layout::CODE + 0xA5F8,
    layout::CODE,
    layout::CODE + layout::CODE_SIZE - 4,
    layout::CODE + 0x5678,
];

/// The targets a load of the pc loads: the first four are words of the function of the address ([`Memory::Targets`]), one
/// for each value of the low two bits, the next the same words of [`TARGETS`] with the Thumb bit, all words alike.
pub(crate) const LOADED_TARGETS: usize = TARGET_BITS.len() + TARGETS.len();

/// What the words of memory hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Memory {
    /// Every word this.
    Word(u32),
    /// Every byte of the function of this number.
    Function(usize),
    /// Words that are branch targets in the code window, their low two bits these.
    Targets(u32),
    /// The bytes no store writes: low nibble 6, the high nibble stepping by 5 from byte to byte.
    Store,
}

/// The functions of a load's memory, each with the fault it shows. The low 7 bits of a byte are 2 to 126 and differ from
/// those of the 124 bytes on either side, so a wrong address shows; the sign alternates.
pub(crate) const FUNCTIONS: [(&str, &str); 4] = [
    (
        "odd",
        "odd bytes negative: an aligned halfword or word negative, its low byte not",
    ),
    (
        "even",
        "even bytes negative: an aligned halfword or word positive, its low byte negative",
    ),
    (
        "half",
        "every second halfword negative in both bytes: the wrong half of a word",
    ),
    (
        "word",
        "every second word negative in every byte: the sign of the next word",
    ),
];

impl Memory {
    /// The byte at `addr`; without its low two bits where a word of it is loaded to SP (`sp`), so that the word is a
    /// multiple of 4 at any alignment.
    pub(crate) fn byte(self, addr: u32, sp: bool) -> u8 {
        let lane = |word: u32| word.to_le_bytes()[addr as usize % 4];
        let byte = match self {
            Self::Word(word) => lane(word),
            Self::Function(k) => {
                let sign = match k {
                    0 => addr,
                    1 => addr + 1,
                    2 => addr >> 1,
                    _ => addr >> 2,
                } & 1;
                // Below 128.
                let low = u8::try_from(2 + u64::from(addr) * 37 % 125).unwrap_or(0);
                if sign == 1 { low | 0x80 } else { low }
            }
            Self::Targets(bits) => lane(layout::CODE + 0x4000 + ((addr >> 2 & 0xFF) << 6) + bits),
            Self::Store => u8::try_from(((addr % 16 * 5 + 3) % 16) << 4 | 6).unwrap_or(0),
        };
        if sp { byte & !3 } else { byte }
    }
}

/// Bit `k` of the state an instruction preserves, in the row `number`: the parity of the bits of `number` that `k` has. The
/// columns of the k are those of an orthogonal array: within any 32 rows from a multiple of 32, every two of the 31 take
/// all four pairs of values.
pub(crate) const fn preserved(number: usize, k: usize) -> bool {
    (number & k).count_ones() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const LISTS: [(&[Listed], &[Listed]); 10] = [
        (GENERAL, &EDGES),
        (IMMEDIATE, &EDGES),
        (LANES, &EDGES),
        (HALVES, &EDGES),
        (SATURATING, &EDGES),
        (BOUNDED, &EDGES),
        (BITS, &EDGES),
        (DIVISION, &EDGES),
        (STATUS, &EDGES),
        (AMOUNT, &AMOUNTS),
    ];

    #[test]
    fn a_value_has_its_fault() {
        let listed = v(7, "seven");
        assert_eq!((listed.value, listed.fault), (7, "seven"));
    }

    #[test]
    fn every_value_of_a_list_is_another_and_names_its_fault() {
        for (list, edges) in LISTS {
            let values: BTreeSet<u32> = edges.iter().chain(list).map(|l| l.value).collect();
            assert_eq!(values.len(), edges.len() + list.len());
            assert!(list.iter().all(|l| !l.fault.is_empty()));
        }
        let indexes: BTreeSet<u32> = INDEXES.iter().map(|l| l.value).collect();
        assert_eq!(indexes.len(), INDEXES.len());
    }

    #[test]
    fn no_two_bytes_of_the_markers_are_equal_and_they_follow_their_rule() {
        let edge = |b: u8| matches!(b, 0 | 1 | 0x7F | 0x80 | 0xFF) || b & 0xF == 6;
        let steps = (0..=255u8).map(|n| 5u8.wrapping_add(n.wrapping_mul(53)));
        let ruled: Vec<u8> = steps.filter(|b| !edge(*b)).take(60).collect();
        let bytes: Vec<u8> = MARKERS.iter().flat_map(|m| m.to_le_bytes()).collect();
        assert_eq!(bytes, ruled);
        assert_eq!(bytes.iter().collect::<BTreeSet<_>>().len(), 60);
        let low: BTreeSet<u32> = MARKERS.iter().map(|m| m & 3).collect();
        assert_eq!(low.len(), 4);
        assert_eq!(MARKERS.iter().filter(|m| **m >> 31 == 1).count(), 7);
    }

    #[test]
    fn a_stored_byte_is_never_the_memorys() {
        let values = GENERAL.iter().chain(&EDGES).map(|l| l.value);
        for byte in values.chain(MARKERS).flat_map(u32::to_le_bytes) {
            assert_ne!(byte & 0xF, 6, "{byte:x}");
        }
        let store = |a| Memory::Store.byte(layout::DATA + a, false);
        assert!((0..64).all(|a| store(a) & 0xF == 6 && store(a) != store(a + 1)));
    }

    #[test]
    fn a_loads_bytes_differ_from_their_neighbors_and_have_both_signs() {
        for k in 0..FUNCTIONS.len() {
            let byte = |a| Memory::Function(k).byte(layout::DATA + a, false);
            let bytes: Vec<u8> = (0..125).map(byte).collect();
            let low: BTreeSet<u8> = bytes.iter().map(|b| b & 0x7F).collect();
            assert_eq!(low.len(), 125);
            assert_eq!(
                bytes.iter().map(|b| b >> 7).collect::<BTreeSet<_>>().len(),
                2
            );
        }
        let functions: BTreeSet<Vec<u8>> = (0..FUNCTIONS.len())
            .map(|k| (0..8).map(|a| Memory::Function(k).byte(a, false)).collect())
            .collect();
        assert_eq!(functions.len(), FUNCTIONS.len());
        assert!((0..8).all(|a| Memory::Function(0).byte(a, true).is_multiple_of(4)));
    }

    #[test]
    fn a_target_is_a_word_of_the_code_window() {
        for a in (layout::DATA..layout::DATA + 64).step_by(4) {
            let bytes = [0, 1, 2, 3].map(|k| Memory::Targets(3).byte(a + k, false));
            let word = u32::from_le_bytes(bytes);
            assert!((layout::CODE..layout::CODE + layout::CODE_SIZE).contains(&word));
            assert_eq!(word & 3, 3);
        }
    }

    /// The bits of a field are told apart by its levels: no exchange of two keeps every level.
    #[test]
    fn each_bit_of_an_immediate_has_its_own_column() {
        for width in 1..=12 {
            let column = |b: usize| patterns(width).map(|p| p >> b & 1).collect::<Vec<_>>();
            let columns: BTreeSet<Vec<u32>> = (0..width).map(column).collect();
            assert_eq!(columns.len(), width);
            assert!(columns.iter().all(|c| c.contains(&1)));
        }
    }

    #[test]
    fn a_fields_levels_are_all_different() {
        let values: BTreeSet<_> = levels(Kind::Imm, 8).into_iter().collect();
        let expected = [0, 0xFF, 1, 0x80, 0x55, 0x66, 0x78].map(plain);
        assert_eq!(values, expected.into());
        assert_eq!(levels(Kind::Imm, 1), [(0, 0), (1, 0)]);
        assert_eq!(levels(Kind::Shift('i'), 2).len(), 16);
        assert_eq!(levels(Kind::List, 13).len(), 11);
        assert_eq!(levels(Kind::ModImm, 12).len(), 16);
    }

    #[test]
    fn the_apsrs_are_their_rule_and_tell_each_bit_apart() {
        let parity = |l: u32, k: u32| (l & k).count_ones() & 1;
        let ge = |l| {
            [3, 6, 12, 7]
                .iter()
                .rev()
                .fold(0, |v, &k| v << 1 | parity(l, k))
        };
        let all: Vec<u32> = (0..16)
            .map(|l| l << 5 | parity(l, 15) << 4 | ge(l))
            .collect();
        assert_eq!(all, APSRS);
        assert_eq!(
            APSRS.iter().map(|a| a & 0xF).collect::<BTreeSet<_>>().len(),
            16
        );
        let column = |b: u32| APSRS.map(|a| a >> b & 1).to_vec();
        assert_eq!((0..9).map(column).collect::<BTreeSet<_>>().len(), 9);
    }

    #[test]
    fn every_two_preserved_bits_take_four_pairs() {
        for (a, b) in (1..32).flat_map(|a| (a + 1..32).map(move |b| (a, b))) {
            let pairs: BTreeSet<(bool, bool)> = (0..32)
                .map(|n| (preserved(n, a), preserved(n, b)))
                .collect();
            assert_eq!(pairs.len(), 4, "{a} {b}");
        }
    }
}
