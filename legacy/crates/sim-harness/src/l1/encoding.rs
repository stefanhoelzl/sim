//! Encoding templates: an instruction encoding as a bit pattern with named fields, plus a validity rule.
//!
//! Pattern syntax (spaces ignored): `0`/`1` are fixed bits (including should-be bits, always given their
//! required value); any letter is a field bit. Bits of the same letter concatenate MSB-first in order of
//! appearance, e.g. `i` in `11110 i 0 1000 s nnnn 0 iii dddd iiiiiiii` is `i:imm3:imm8`. 16-character
//! patterns are 16-bit instructions, 32-character patterns are `hw1:hw2` of a 32-bit instruction.

use super::rng::Rng;

/// Field values of one instance of an encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fields {
    word: u32,
    pattern: &'static str,
}

impl Fields {
    /// Fields of a given instruction word (tests only).
    #[cfg(test)]
    pub(crate) fn for_test(word: u32, pattern: &'static str) -> Self {
        Self { word, pattern }
    }

    /// Value of the field named `name` (0 if the encoding has no such field).
    #[must_use]
    pub(crate) fn get(&self, name: char) -> u32 {
        let bits = bits_of(self.pattern);
        let width = bits.len();
        bits.iter()
            .enumerate()
            .filter(|(_, c)| **c == name)
            .fold(0, |acc, (i, _)| {
                (acc << 1) | ((self.word >> (width - 1 - i)) & 1)
            })
    }

    /// True if none of the named register fields is SP (13) or PC (15) ("`BadReg`").
    #[must_use]
    pub(crate) fn bad(&self, names: &str) -> bool {
        names.chars().all(|c| !matches!(self.get(c), 13 | 15))
    }

    /// True if none of the named register fields is PC.
    #[must_use]
    pub(crate) fn no_pc(&self, names: &str) -> bool {
        names.chars().all(|c| self.get(c) != 15)
    }

    /// True if none of the named register fields is SP.
    #[must_use]
    pub(crate) fn no_sp(&self, names: &str) -> bool {
        names.chars().all(|c| self.get(c) != 13)
    }

    /// True if the named fields hold pairwise different values.
    #[must_use]
    pub(crate) fn distinct(&self, names: &str) -> bool {
        let v: Vec<u32> = names.chars().map(|c| self.get(c)).collect();
        v.iter()
            .enumerate()
            .all(|(i, a)| v[i + 1..].iter().all(|b| a != b))
    }

    /// True if the 12-bit field `name` (`i:imm3:imm8`) is a valid modified immediate: the replicated forms
    /// (`imm12[11:10] == 00`, `imm12[9:8] != 00`) need a non-zero byte.
    #[must_use]
    pub(crate) fn modimm(&self, name: char) -> bool {
        let v = self.get(name);
        !(0x100..0x400).contains(&v) || v & 0xFF != 0
    }

    /// The instruction as raw bytes in memory order (halfwords little-endian, `hw1` first).
    #[must_use]
    pub(crate) fn bytes(&self) -> Vec<u8> {
        if bits_of(self.pattern).len() == 16 {
            u16::try_from(self.word).unwrap_or(0).to_le_bytes().to_vec()
        } else {
            let [a, b, c, d] = self.word.to_be_bytes();
            vec![b, a, d, c]
        }
    }
}

/// How the generator prepares registers and state for an encoding (beyond random operands).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Setup {
    /// Register field holding a base address (points into the data window, or the code window for PC).
    pub base: Option<char>,
    /// Register field holding a small index/offset.
    pub index: Option<char>,
    /// Register field holding a branch target (code window, Thumb bit usually set).
    pub target: Option<char>,
    /// Store-exclusive of this size: the monitor is often set up for the store's address.
    pub excl_store: Option<u8>,
    /// Immediate offset field of a store-exclusive (scaled by 4).
    pub excl_imm: Option<char>,
    /// The monitor may be set for any data address (an instruction that only clears or ignores it: `CLREX`).
    pub excl_anywhere: bool,
    /// Start inside an IT block.
    pub it: ItMode,
    /// The FP context the vector carries (format 2).
    pub fp: FpMode,
    /// Register field whose value is made a multiple of 4: an operand of an SP write. (Unicorn keeps SP bits 1:0
    /// that QEMU and the architecture clear, so unaligned results are a disagreement unrelated to the encoding.)
    pub aligned: Option<char>,
    /// The vector carries an `MSPLIM` near SP (format 2), so that SP writes straddle the limit.
    pub stack_limit: bool,
}

impl Setup {
    /// Random operands only.
    pub(crate) const NONE: Self = Self {
        base: None,
        index: None,
        target: None,
        excl_store: None,
        excl_imm: None,
        excl_anywhere: false,
        it: ItMode::None,
        fp: FpMode::Off,
        aligned: None,
        stack_limit: false,
    };
}

/// The FP registers and context registers of a vector (specs/architecture/fp-and-stack-limit.md "Guarantees").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FpMode {
    /// No FP state: a format 1 vector.
    Off,
    /// Random S0-S31 (edge values) and FPSCR, CPACR full access, an active FP context.
    Active,
    /// As [`FpMode::Active`] with CPACR = 0: every FP encoding raises NOCP.
    NoAccess,
    /// As [`FpMode::Active`] without an active FP context and with a random FPDSCR: the first FP
    /// instruction replaces FPSCR by FPDSCR.
    Inactive,
}

/// ITSTATE before the instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItMode {
    /// Outside an IT block.
    None,
    /// Any position inside an IT block.
    Any,
    /// Last instruction of an IT block.
    Last,
}

/// One encoding of one instruction.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Encoding {
    /// Name, e.g. `ADD_imm_T3`.
    pub name: &'static str,
    /// Bit pattern (see the module docs).
    pub pattern: &'static str,
    /// True for field values that are a valid, predictable instance of this encoding.
    pub valid: fn(&Fields) -> bool,
    /// State preparation.
    pub setup: Setup,
}

impl Encoding {
    /// Draws random field values until `valid` accepts them (at most 10 000 tries).
    pub(crate) fn sample(&self, rng: &mut Rng) -> Option<Fields> {
        let bits = bits_of(self.pattern);
        let width = bits.len();
        let (mut fixed, mut ones) = (0u32, 0u32);
        for (i, c) in bits.iter().enumerate() {
            let bit = 1 << (width - 1 - i);
            match c {
                '0' => fixed |= bit,
                '1' => {
                    fixed |= bit;
                    ones |= bit;
                }
                _ => {}
            }
        }
        let free = !fixed & if width == 16 { 0xFFFF } else { u32::MAX };
        (0..10_000).find_map(|_| {
            let f = Fields {
                word: (rng.next_u32() & free) | ones,
                pattern: self.pattern,
            };
            (self.valid)(&f).then_some(f)
        })
    }
}

fn bits_of(pattern: &str) -> Vec<char> {
    pattern.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Accepts every instance.
#[must_use]
pub(super) fn any(_: &Fields) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADD: Encoding = Encoding {
        name: "ADD_imm_T3",
        pattern: "11110 i 0 1000 s nnnn 0 iii dddd iiiiiiii",
        valid: |f| f.bad("dn") && f.modimm('i'),
        setup: Setup::NONE,
    };

    #[test]
    fn fields_and_bytes() {
        let f = Fields {
            word: 0xF102_0301,
            pattern: ADD.pattern,
        };
        assert_eq!(
            (f.get('n'), f.get('d'), f.get('i'), f.get('s'), f.get('x')),
            (2, 3, 1, 0, 0)
        );
        assert_eq!(f.bytes(), vec![0x02, 0xf1, 0x01, 0x03]);
        let short = Fields {
            word: 0x4408,
            pattern: "01000100 d mmmm ddd",
        };
        assert_eq!(short.bytes(), vec![0x08, 0x44]);
        assert_eq!(short.get('m'), 1);
    }

    #[test]
    fn predicates() {
        let f = Fields {
            word: 0xF10D_0F00,
            pattern: ADD.pattern,
        };
        assert!(
            !f.bad("n")
                && !f.bad("d")
                && f.no_sp("d")
                && !f.no_pc("d")
                && f.no_pc("n")
                && !f.no_sp("n")
        );
        assert!(f.distinct("nd") && !f.distinct("ii"));
        let rep = |imm12: u32| Fields {
            word: ((imm12 >> 11) << 26) | (((imm12 >> 8) & 7) << 12) | (imm12 & 0xFF),
            pattern: ADD.pattern,
        };
        assert!(rep(0x000).modimm('i'));
        assert!(!rep(0x100).modimm('i'));
        assert!(rep(0x101).modimm('i'));
        assert!(rep(0x400).modimm('i'));
    }

    #[test]
    fn sampling_respects_pattern_and_rule() {
        let mut rng = Rng::new(9);
        for _ in 0..200 {
            let f = ADD.sample(&mut rng).unwrap();
            assert_eq!(f.word & 0xFBE0_8000, 0xF100_0000);
            assert!(f.bad("dn"));
        }
        let never = Encoding {
            valid: |_| false,
            ..ADD
        };
        assert!(never.sample(&mut rng).is_none());
        assert!(any(&Fields {
            word: 0,
            pattern: "0000000000000000"
        }));
    }
}
