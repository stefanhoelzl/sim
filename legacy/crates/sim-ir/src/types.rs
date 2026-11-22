//! Value types, SSA values and the neutral identifiers the IR carries without interpreting them.

/// The type of an SSA value.
///
/// Integer values are bit patterns without signedness; operations choose signed or unsigned meaning.
/// `F32` and `F64` are reserved for inline host floating point (crates/sim-ir/README.md "Decisions"): the
/// builder rejects them until that work item defines their operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ty {
    /// 1-bit boolean (flags, comparison results).
    I1,
    /// 8-bit integer.
    I8,
    /// 16-bit integer.
    I16,
    /// 32-bit integer.
    I32,
    /// 64-bit integer.
    I64,
    /// Reserved: 32-bit IEEE 754 float.
    F32,
    /// Reserved: 64-bit IEEE 754 float.
    F64,
}

impl Ty {
    /// Width in bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        match self {
            Self::I1 => 1,
            Self::I8 => 8,
            Self::I16 => 16,
            Self::I32 | Self::F32 => 32,
            Self::I64 | Self::F64 => 64,
        }
    }

    /// Mask of the bits a value of this type occupies (values are kept zero-extended in a `u64`).
    ///
    /// ```
    /// # use sim_ir::Ty;
    /// assert_eq!(Ty::I16.mask(), 0xFFFF);
    /// assert_eq!(Ty::I64.mask(), u64::MAX);
    /// ```
    #[must_use]
    pub const fn mask(self) -> u64 {
        u64::MAX >> (64 - self.bits())
    }

    /// `true` for the integer types `I1`..`I64`.
    #[must_use]
    pub const fn is_int(self) -> bool {
        !matches!(self, Self::F32 | Self::F64)
    }
}

/// An SSA value: defined exactly once in a block, typed.
///
/// Values are created by the [`Builder`](crate::Builder); the index is unique within a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Val {
    index: u32,
    ty: Ty,
}

impl Val {
    /// A value with an explicit index: only the builder (and the test generator) allocate values.
    #[must_use]
    pub(crate) const fn new(index: u32, ty: Ty) -> Self {
        Self { index, ty }
    }

    /// The value's index, unique within its block.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.index
    }

    /// The value's type.
    #[must_use]
    pub const fn ty(self) -> Ty {
        self.ty
    }

    pub(crate) const fn slot(self) -> usize {
        self.index as usize
    }
}

macro_rules! neutral_id {
    ($(#[$doc:meta])* $name:ident($inner:ty)) => {
        $(#[$doc])*
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
        )]
        pub struct $name(pub $inner);
    };
}

neutral_id!(
    /// An entry in the front-end's helper table (system registers, FP, fences, ...).
    HelperId(u16)
);
neutral_id!(
    /// A synchronous event reported to the core model (SVC, UDF, BKPT, ECALL, EBREAK, ...).
    TrapId(u16)
);
neutral_id!(
    /// A wait instruction (WFI, WFE, ...), interpreted by the core model.
    WaitKind(u16)
);
neutral_id!(
    /// A forward branch target inside one block.
    LabelId(u32)
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_and_masks() {
        let all = [Ty::I1, Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::F32, Ty::F64];
        let bits: Vec<u32> = all.iter().map(|t| t.bits()).collect();
        assert_eq!(bits, [1, 8, 16, 32, 64, 32, 64]);
        assert_eq!(Ty::I1.mask(), 1);
        assert_eq!(Ty::I32.mask(), 0xFFFF_FFFF);
        assert!(Ty::I8.is_int() && !Ty::F32.is_int() && !Ty::F64.is_int());
    }

    #[test]
    fn values_carry_index_and_type() {
        let v = Val::new(7, Ty::I16);
        assert_eq!((v.index(), v.ty(), v.slot()), (7, Ty::I16, 7));
    }
}
