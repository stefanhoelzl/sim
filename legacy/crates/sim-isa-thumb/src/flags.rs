//! The encoding of `APSR.N` and `APSR.Z` in their state fields ([`StateReg::N`], [`StateReg::Z`]), as in
//! QEMU's Arm target.
//!
//! Each is a 32-bit word that flag-setting instructions write with their result, so a
//! block stores the result twice instead of computing two flags. N is bit 31 of its word; Z is set when its
//! word is 0. N and Z are separate words because MSR, exception return and debugger writes can set both,
//! which no single result encodes.
//!
//! These functions are the only definition of the encoding: the translation (`translate::alu`) emits it and
//! the core model converts with it where it assembles or restores the xPSR.
//!
//! [`StateReg::N`]: crate::StateReg::N
//! [`StateReg::Z`]: crate::StateReg::Z

/// `APSR.N` from its word.
#[must_use]
pub const fn n_of(nf: u32) -> bool {
    nf >> 31 == 1
}

/// `APSR.Z` from its word.
#[must_use]
pub const fn z_of(zf: u32) -> bool {
    zf == 0
}

/// The words `(N, Z)` holding the flag values `n` and `z`.
#[must_use]
pub const fn encode_nz(n: bool, z: bool) -> (u32, u32) {
    (if n { 1 << 31 } else { 0 }, if z { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_word_gives_the_architected_n_and_z() {
        for (res, n, z) in [
            (0, false, true),
            (1, false, false),
            (0x7FFF_FFFF, false, false),
            (0x8000_0000, true, false),
            (0xFFFF_FFFF, true, false),
        ] {
            assert_eq!((n_of(res), z_of(res)), (n, z), "{res:#x}");
        }
    }

    #[test]
    fn every_n_z_pair_round_trips_through_its_words() {
        for (n, z) in [(false, false), (false, true), (true, false), (true, true)] {
            let (nf, zf) = encode_nz(n, z);
            assert_eq!((n_of(nf), z_of(zf)), (n, z));
        }
        assert_eq!(encode_nz(true, true), (0x8000_0000, 0));
        assert_eq!(encode_nz(false, false), (0, 1));
    }
}
