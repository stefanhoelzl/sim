//! The flag words of the state, N, Z, C, V, Q, and GE, which the code accesses as bytes alone: a flag store writes one
//! byte (`setcc`), and a wider read of the word soon after it waits until the store has left the store buffer. The words'
//! other bytes are 0: Rust and MSR write 0 or 1 (GE four bits). Only this module knows the words' offsets, and the
//! state's `field!` refuses them, so no code reads or writes a flag word at another width. A read of the carry for `adc`
//! is `cmp BYTE [c], 1`, then `cmc` where CF is to hold C.

use core::mem::offset_of;

use sim::__private::Assemble;
use sim::desc::x86;

use super::emitter::{FlagScope, Rd};
use super::{r_offset, short_field};
use crate::Armv8mState;

/// The byte offset of GE in the state, the last of the flag words.
const GE_AT: usize = offset_of!(Armv8mState, ge);

// compile-time: the offsets of R0 to R12 and of the flag words, the last of which is GE's, fit the 8-bit displacement of
// the code's accesses.
const _: () = assert!(r_offset(12) < GE_AT && GE_AT < 128);

/// A flag word, by its displacement from the state register (r14), which no other module knows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlagWord(i8);

/// A host flag, as `setcc` tests it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum HostFlag {
    /// SF.
    Sign,
    /// ZF.
    Zero,
    /// CF.
    Carry,
    /// NOT CF.
    NotCarry,
    /// OF.
    Overflow,
}

impl FlagWord {
    /// APSR.N.
    pub(crate) const N: Self = Self(short_field(offset_of!(Armv8mState, n)));
    /// APSR.Z.
    pub(crate) const Z: Self = Self(short_field(offset_of!(Armv8mState, z)));
    /// APSR.C.
    pub(crate) const C: Self = Self(short_field(offset_of!(Armv8mState, c)));
    /// APSR.V.
    pub(crate) const V: Self = Self(short_field(offset_of!(Armv8mState, v)));
    /// APSR.Q.
    pub(crate) const Q: Self = Self(short_field(offset_of!(Armv8mState, q)));
    /// APSR.GE.
    pub(crate) const GE: Self = Self(short_field(GE_AT));

    /// Stores the host flag `flag`.
    pub(crate) fn store_host(self, x: &mut impl Assemble, flag: HostFlag) {
        let at = self.0;
        match flag {
            HostFlag::Sign => x86!(x; sets BYTE [BYTE r14 + at]),
            HostFlag::Zero => x86!(x; setz BYTE [BYTE r14 + at]),
            HostFlag::Carry => x86!(x; setc BYTE [BYTE r14 + at]),
            HostFlag::NotCarry => x86!(x; setnc BYTE [BYTE r14 + at]),
            HostFlag::Overflow => x86!(x; seto BYTE [BYTE r14 + at]),
        }
    }

    /// Stores the constant `value`.
    pub(crate) fn store_constant(self, x: &mut impl Assemble, value: i8) {
        let at = self.0;
        x86!(x; mov BYTE [BYTE r14 + at], value);
    }

    /// Stores the low byte of `value`.
    pub(crate) fn store_low(self, x: &mut impl Assemble, value: Rd) {
        let at = self.0;
        x86!(x; mov BYTE [BYTE r14 + at], Rb(value.id()));
    }

    /// Loads the word's value into `into`.
    pub(crate) fn load(self, x: &mut impl Assemble, into: Rd) {
        let at = self.0;
        x86!(x; movzx Rd(into.id()), BYTE [BYTE r14 + at]);
    }

    /// Compares the word with `value`: with 1, CF is NOT the flag.
    pub(super) fn compare(self, f: &mut FlagScope<'_, '_>, value: i8) {
        let at = self.0;
        x86!(f; cmp BYTE [BYTE r14 + at], value);
    }

    /// `al` XOR the word into `al`.
    pub(super) fn xor_into_al(self, f: &mut FlagScope<'_, '_>) {
        let at = self.0;
        x86!(f; xor al, BYTE [BYTE r14 + at]);
    }

    /// `al` OR the word into `al`.
    pub(super) fn or_into_al(self, f: &mut FlagScope<'_, '_>) {
        let at = self.0;
        x86!(f; or al, BYTE [BYTE r14 + at]);
    }
}
