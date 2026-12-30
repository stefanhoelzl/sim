//! The types of the encodings' fields.
//!
//! Each names what its field holds, a register by its role and width, and is built from the field's bits
//! ([`Field`]); the decode functions take them, and the helpers of one field's value are its methods. The decode
//! functions keep their checks: a type only says what a field is. Its kind ([`FieldKind`]) is what
//! [`Encoding::fields`](sim::desc::__private::Encoding::fields) gives the vector generator for each field.
//!
//! - Registers by role: [`Src`], [`Dst`], [`SrcDst`], [`Base`], [`WbBase`], and [`Index`] of 3 or 4 bits, and
//!   [`DstPc`], [`SrcDstPc`], and [`Target`], which may be the pc;
//!   [`Single`] and [`Double`], an FP register.
//! - Conditions: [`Cond`], and IT's [`FirstCond`] and [`ItMask`].
//! - Immediates and shifts: [`Imm`], [`ModImm`], [`BranchOffset`], [`ShiftType`], [`ShiftAmount`], [`RegShiftType`],
//!   and [`Rotate`]; a register list, [`RegList`].
//! - One bit: [`Flag`], and [`SBit`], the only one that sets the flags.
//! - Values Armv8-M names: [`SysM`], [`MsrMask`], [`BarrierOption`], [`Hint`], and [`Op`]; bits that mean
//!   nothing to this ISA, [`Opaque`].
//! - Should-be bits, [`ShouldBe`], DDI0553's `(0)` and `(1)`.
//!
//! A value whose parts lie out of pattern order (a branch offset's `S`, `J1`, `J2`, `imm10`, and `imm11`, MOVT's
//! immediate, PUSH's and POP's `P` and `M`, MOV T2's `op:imm5`, UDF T2's `imm4:imm12`) has a field per part, and its
//! decode function builds the value. The test values of each type are the generator's, not this crate's
//! (specs/architecture/isa-vectors.md, "What the ISA gives the generator").

use sim::desc::{Decode, Decoded, Field, Reg, RegNotPc};

use crate::Armv8m;
use crate::descriptions::helpers::sign_extend;
use crate::descriptions::{Carry, SRType, SetFlags};

/// What a field of an encoding holds: the kind of each field type; its width is the sum of its parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldKind {
    /// [`Src`]: a register the instruction reads, of 3 or 4 bits.
    Src,
    /// [`Dst`]: a register it writes.
    Dst,
    /// [`SrcDst`]: a register it reads and writes.
    SrcDst,
    /// [`Base`]: an address base it doesn't write.
    Base,
    /// [`WbBase`]: an address base it may write back.
    WbBase,
    /// [`Index`]: an index register of an address.
    Index,
    /// [`DstPc`]: a destination that may be the pc.
    DstPc,
    /// [`SrcDstPc`]: a register read and written that may be the pc.
    SrcDstPc,
    /// [`Target`]: the register a branch goes to.
    Target,
    /// [`Single`]: an S register, its number the field's bits rotated left by this.
    Single(u32),
    /// [`Double`]: a D register, its number the field's bits rotated left by this.
    Double(u32),
    /// [`Cond`]: a branch's condition.
    Cond,
    /// [`FirstCond`]: IT's first condition.
    FirstCond,
    /// [`ItMask`]: IT's mask.
    ItMask,
    /// [`ModImm`]: a modified immediate.
    ModImm,
    /// [`ShiftType`]: the type of an immediate shift.
    ShiftType,
    /// [`ShiftAmount`]: the amount of an immediate shift.
    ShiftAmount,
    /// [`RegShiftType`]: the type of a shift by a register.
    RegShiftType,
    /// [`Rotate`]: the rotation of an extend.
    Rotate,
    /// [`RegList`]: a register list.
    RegList,
    /// [`BranchOffset`]: a branch offset of one field.
    BranchOffset,
    /// [`Imm`]: an immediate.
    Imm,
    /// [`Flag`]: one bit.
    Flag,
    /// [`SBit`]: the S bit of a data-processing instruction.
    SBit,
    /// [`SysM`]: the special register of MRS and MSR.
    SysM,
    /// [`MsrMask`]: MSR's mask.
    MsrMask,
    /// [`BarrierOption`]: the option of DMB, DSB, and ISB.
    BarrierOption,
    /// [`Hint`]: a reserved hint's number.
    Hint,
    /// [`Op`]: an opcode.
    Op,
    /// [`Opaque`]: bits that mean nothing to this ISA.
    Opaque,
    /// [`ShouldBe`]: should-be bits of this value.
    ShouldBe(u32),
}

/// The methods of the register fields of 4 bits, which may be SP or the pc.
pub(crate) trait Register: Copy {
    /// The register's number, 0 to 15.
    fn number(self) -> u32;

    /// The register.
    fn reg(self) -> Reg {
        Reg::new(self.number())
    }

    /// Whether it is SP or the pc, UNPREDICTABLE in most 32-bit encodings [DDI0553 rB.z §C1.4.3 p.468].
    fn sp_or_pc(self) -> bool {
        matches!(self.number(), 13 | 15)
    }

    /// The register that decoding excludes from being the pc: UNPREDICTABLE if it is.
    fn not_pc(self) -> Decoded<RegNotPc> {
        RegNotPc::new(self.number()).ok_or(Decode::Unpredictable)
    }

    /// The register, UNPREDICTABLE if it is SP or the pc [DDI0553 rB.z §C1.4.3 p.468]: the check and the conversion in
    /// one step.
    fn not_sp_or_pc(self) -> Decoded<RegNotPc> {
        if self.number() == 13 {
            return Err(Decode::Unpredictable);
        }
        self.not_pc()
    }
}

/// The register types of a role, each of 3 or 4 bits: one of 3 bits names R0 to R7, never the pc, and gives a
/// [`RegNotPc`] without a check; one of 4 bits is a [`Register`].
macro_rules! registers {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name<const N: u32>(u32);

        impl Field<Armv8m, 3> for $name<3> {
            const KIND: FieldKind = FieldKind::$name;

            fn from_bits(bits: u32) -> Self {
                Self(bits)
            }
        }

        impl Field<Armv8m, 4> for $name<4> {
            const KIND: FieldKind = FieldKind::$name;

            fn from_bits(bits: u32) -> Self {
                Self(bits)
            }
        }

        impl $name<3> {
            /// The register, R0 to R7.
            pub(crate) fn reg(self) -> RegNotPc {
                low(self.0)
            }
        }

        impl Register for $name<4> {
            fn number(self) -> u32 {
                self.0
            }
        }
    )*};
}

registers!(
    /// A register the instruction reads.
    Src,
    /// A register the instruction writes; the decode function checks SP and the pc.
    Dst,
    /// A register the instruction reads and writes.
    SrcDst,
    /// An address base the instruction doesn't write.
    Base,
    /// An address base the encoding may write back.
    WbBase,
    /// An index register of an address.
    Index,
);

/// The register of a field of three bits, R0 to R7: never the pc.
fn low(n: u32) -> RegNotPc {
    RegNotPc::new(n & 0b111).unwrap_or_default()
}

/// The register types of 4 bits of one role each.
macro_rules! wide_registers {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name(u32);

        impl Field<Armv8m, 4> for $name {
            const KIND: FieldKind = FieldKind::$name;

            fn from_bits(bits: u32) -> Self {
                Self(bits)
            }
        }

        impl Register for $name {
            fn number(self) -> u32 {
                self.0
            }
        }
    )*};
}

wide_registers!(
    /// A destination that may be the pc, whose write is a branch.
    DstPc,
    /// A register read and written, and a branch where it is the pc.
    SrcDstPc,
    /// The register a branch goes to (BX, BLX).
    Target,
);

/// An address base the instruction doesn't write, of 4 bits, never the pc.
///
/// Its encoding SEEs 1111 (`Rn: BaseNotPc[4] != 0b1111`): the decode tables give those words to another encoding, so
/// its register is R0 to R14, a [`RegNotPc`] without a check (a word of its SEE, which the tables don't give it, reads
/// as R0). Its kind is [`FieldKind::Base`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BaseNotPc(RegNotPc);

impl Field<Armv8m, 4> for BaseNotPc {
    const KIND: FieldKind = FieldKind::Base;

    fn from_bits(bits: u32) -> Self {
        Self(RegNotPc::new(bits).unwrap_or_default())
    }
}

impl BaseNotPc {
    /// The register.
    pub(crate) const fn reg(self) -> RegNotPc {
        self.0
    }
}

/// The five bits `v` rotated left by `r`, below 5.
const fn rotated(v: u32, r: u32) -> u32 {
    (v << r | v >> (5 - r)) & 0b1_1111
}

/// The number of an S register, `Vd:D`, `Vn:N`, or `Vm:M`.
///
/// `R` is the rotation to the left that makes the number of the field's bits, joined in pattern order: 1 where the lowest
/// bit comes first (`D` and `M` before `Vd` and `Vm`), 0 where it comes last (`N` after `Vn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Single<const R: u32>(u32);

impl<const R: u32> Field<Armv8m, 5> for Single<R> {
    const KIND: FieldKind = FieldKind::Single(R);

    fn from_bits(bits: u32) -> Self {
        Self(rotated(bits, R))
    }
}

impl<const R: u32> Single<R> {
    /// The register's number, 0 to 31.
    pub(crate) const fn number(self) -> u32 {
        self.0
    }
}

/// The number of a D register, `D:Vd`, `N:Vn`, or `M:Vm`.
///
/// `R` is as [`Single`]'s: 0 where the highest bit comes first (`D`, `M`), 4 where it comes last (`N`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Double<const R: u32>(u32);

impl<const R: u32> Field<Armv8m, 5> for Double<R> {
    const KIND: FieldKind = FieldKind::Double(R);

    fn from_bits(bits: u32) -> Self {
        Self(rotated(bits, R))
    }
}

impl<const R: u32> Double<R> {
    /// The register's number, 0 to 31.
    pub(crate) const fn number(self) -> u32 {
        self.0
    }

    /// The S register that holds its low word: UNDEFINED above D15, which an FPU of 16 D registers doesn't have
    /// (`VFPSmallRegisterBank`).
    pub(crate) const fn first(self) -> Decoded<u32> {
        if self.0 > 15 {
            Err(Decode::Undefined)
        } else {
            Ok(self.0 << 1)
        }
    }
}

/// A destination register that may be the pc: the register, 0 for the pc, and whether it is the pc. An operation
/// writes the register only where it isn't the pc.
pub(crate) trait Destination: Register {
    /// The destination and whether it is the pc.
    fn destination(self) -> (RegNotPc, bool) {
        RegNotPc::new(self.number()).map_or((RegNotPc::default(), true), |d| (d, false))
    }
}

impl Destination for DstPc {}
impl Destination for SrcDstPc {}

/// The field types whose value is their bits, of each width `W` listed.
macro_rules! values {
    ($($(#[$doc:meta])* $name:ident [$($width:literal),+]),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name(u32);

        $(
            impl Field<Armv8m, $width> for $name {
                const KIND: FieldKind = FieldKind::$name;

                fn from_bits(bits: u32) -> Self {
                    Self(bits)
                }
            }
        )+
    )*};
}

/// The accessor `value()` of the field types of [`values!`] whose value a decode function reads.
macro_rules! value {
    ($($name:ident),* $(,)?) => {$(
        impl $name {
            /// The value of the field's bits.
            pub(crate) const fn value(self) -> u32 {
                self.0
            }
        }
    )*};
}

values!(
    /// A branch's condition, 4 bits.
    Cond[4],
    /// IT's `firstcond`.
    FirstCond[4],
    /// IT's mask.
    ItMask[4],
    /// The amount of an immediate shift, `imm3:imm2` or `imm5`, which [`ShiftType::decode`] reads.
    ShiftAmount[5],
    /// The type of a shift by a register (`DecodeRegShift`).
    RegShiftType[2],
    /// The rotation of an extend, in bytes.
    Rotate[2],
    /// One bit.
    Flag[1],
    /// The special register of MRS and MSR, `SYSm`.
    SysM[8],
    /// MSR's mask.
    MsrMask[2],
    /// The option of DMB, DSB, and ISB.
    BarrierOption[4],
    /// A reserved hint's number.
    Hint[4, 8],
);

value!(
    Cond,
    FirstCond,
    ItMask,
    ShiftAmount,
    RegShiftType,
    Rotate,
    Flag,
    SysM,
    MsrMask
);

impl Flag {
    /// Whether the bit is 1.
    pub(crate) const fn is_set(self) -> bool {
        self.0 == 1
    }
}

/// The field types of `N` bits whose value is their bits, by `value()`.
macro_rules! sized_values {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name<const N: u32>(u32);

        impl<const N: u32> Field<Armv8m, N> for $name<N> {
            const KIND: FieldKind = FieldKind::$name;

            fn from_bits(bits: u32) -> Self {
                Self(bits)
            }
        }

        impl<const N: u32> $name<N> {
            /// The value of the field's bits.
            pub(crate) const fn value(self) -> u32 {
                self.0
            }
        }
    )*};
}

sized_values!(
    /// An immediate of `N` bits.
    Imm,
    /// A register list of `N` bits, bit `i` register `i`.
    RegList,
    /// An opcode of `N` bits.
    Op,
    /// Bits that mean nothing to this ISA: NOCP's coprocessor bits.
    Opaque,
);

/// Should-be bits of the value `V`, DDI0553's `(0)` and `(1)`: a value other than `V` is CONSTRAINED UNPREDICTABLE
/// [DDI0553 rB.z §C1.4.1 p.467 RJMVZ], which most decode functions decode as `V`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShouldBe<const V: u32>(u32);

impl<const W: u32, const V: u32> Field<Armv8m, W> for ShouldBe<V> {
    const KIND: FieldKind = FieldKind::ShouldBe(V);

    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

impl<const V: u32> ShouldBe<V> {
    /// Whether the bits are `V`.
    pub(crate) const fn holds(self) -> bool {
        self.0 == V
    }

    /// The bits of `mask` (a bit each of the field's value) as the Cortex-M33 decodes them, fixed: UNDEFINED where one
    /// of them isn't `V`'s, one of the behaviors DDI0553 permits [DDI0553 rB.z §C1.2.3 p.454 RWHJJ]; the others it
    /// decodes as `V`. The board raises UNDEFINSTR for the `(0)` at bit 15 of a shifted register's second halfword, at
    /// bit 13 of a hint's or a barrier's (MRS and MSR too, not WFI), and at bit 10 of the first halfword and bit 5 of
    /// the second of a bitfield's or a saturate's [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, the rows
    /// `should-be-*` of tests/vectors/results/].
    pub(crate) const fn fixed(self, mask: u32) -> Decoded<()> {
        if (self.0 ^ V) & mask == 0 {
            Ok(())
        } else {
            Err(Decode::Undefined)
        }
    }
}

/// The S bit of a data-processing instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SBit(u32);

impl Field<Armv8m, 1> for SBit {
    const KIND: FieldKind = FieldKind::SBit;

    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

impl SBit {
    /// Whether the encoding sets the flags: always if S is 1, else never.
    pub(crate) const fn setflags(self) -> SetFlags {
        if self.0 == 1 {
            SetFlags::Always
        } else {
            SetFlags::Never
        }
    }
}

/// A modified immediate, `i:imm3:imm8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModImm(u32);

impl Field<Armv8m, 12> for ModImm {
    const KIND: FieldKind = FieldKind::ModImm;

    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

impl ModImm {
    /// `T32ExpandImm_C` without its `carry_in` [DDI0553 rB.z §E2.1.399 p.2078]: the constant and its carry; `None` for
    /// the UNPREDICTABLE constants.
    pub(crate) const fn expand_c(self) -> Option<(u32, Carry)> {
        let imm12 = self.0;
        let byte = imm12 & 0xFF;
        if imm12 >> 10 == 0 {
            let imm32 = match (imm12 >> 8) & 0b11 {
                0b00 => return Some((byte, Carry::Unchanged)),
                0b01 => byte << 16 | byte,
                0b10 => byte << 24 | byte << 8,
                _ => byte << 24 | byte << 16 | byte << 8 | byte,
            };
            if byte == 0 {
                None
            } else {
                Some((imm32, Carry::Unchanged))
            }
        } else {
            let imm32 = (0x80 | (imm12 & 0x7F)).rotate_right(imm12 >> 7);
            let carry = if imm32 >> 31 == 1 {
                Carry::Set
            } else {
                Carry::Clear
            };
            Some((imm32, carry))
        }
    }

    /// `T32ExpandImm` [DDI0553 rB.z §E2.1.398 p.2078]; `None` for the UNPREDICTABLE constants. A crate interface: the
    /// vector generator (sim-vectors) reads it for the values around an immediate.
    ///
    /// ```
    /// use sim::desc::Field as _;
    /// use sim_arch_armv8m::fields::ModImm;
    ///
    /// // A byte in every byte of the word, and 1 rotated right by 8 (`i:imm3:a` 0b10000).
    /// assert_eq!(ModImm::from_bits(0x355).expand(), Some(0x5555_5555));
    /// assert_eq!(ModImm::from_bits(0x400).expand(), Some(0x8000_0000));
    /// // A byte 0 in the halfword forms is UNPREDICTABLE.
    /// assert_eq!(ModImm::from_bits(0x100).expand(), None);
    /// ```
    #[must_use]
    pub const fn expand(self) -> Option<u32> {
        match self.expand_c() {
            Some((imm32, _)) => Some(imm32),
            None => None,
        }
    }
}

/// The type of an immediate shift, `sr_type` or MOV's `op`, which [`ShiftType::decode`] reads with its amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShiftType(u32);

impl Field<Armv8m, 2> for ShiftType {
    const KIND: FieldKind = FieldKind::ShiftType;

    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

impl ShiftType {
    /// `DecodeImmShift` of the type and `amount` [DDI0553 rB.z §E2.1.97 p.1959]. A crate interface: the vector generator
    /// (sim-vectors) reads it for the values a shift takes to a bound.
    ///
    /// ```
    /// use sim::desc::Field as _;
    /// use sim_arch_armv8m::descriptions::SRType;
    /// use sim_arch_armv8m::fields::{ShiftAmount, ShiftType};
    ///
    /// let shift = |t: u32, amount: u32| ShiftType::from_bits(t).decode(ShiftAmount::from_bits(amount));
    /// assert_eq!(shift(0b00, 3), (SRType::Lsl, 3));
    /// // LSR and ASR by 0 are by 32, ROR by 0 is RRX.
    /// assert_eq!(shift(0b01, 0), (SRType::Lsr, 32));
    /// assert_eq!(shift(0b11, 0), (SRType::Rrx, 1));
    /// ```
    #[must_use]
    pub const fn decode(self, amount: ShiftAmount) -> (SRType, u32) {
        let imm5 = amount.value();
        let shift_n = if imm5 == 0 { 32 } else { imm5 };
        match self.0 & 0b11 {
            0b00 => (SRType::Lsl, imm5),
            0b01 => (SRType::Lsr, shift_n),
            0b10 => (SRType::Asr, shift_n),
            _ if imm5 == 0 => (SRType::Rrx, 1),
            _ => (SRType::Ror, imm5),
        }
    }

    /// The value of the field's bits.
    pub(crate) const fn value(self) -> u32 {
        self.0
    }
}

/// A branch offset of one field of `N` bits, in halfwords: B T1's and T2's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchOffset<const N: u32>(u32);

impl<const N: u32> Field<Armv8m, N> for BranchOffset<N> {
    const KIND: FieldKind = FieldKind::BranchOffset;

    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

impl<const N: u32> BranchOffset<N> {
    /// The offset in bytes, `SignExtend(imm:'0', 32)`.
    pub(crate) const fn offset(self) -> u32 {
        sign_extend(self.0 << 1, N + 1)
    }
}
