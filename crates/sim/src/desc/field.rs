//! The fields of an encoding's pattern: [`Field`], the type an ISA gives a field, and [`EncodingField`], a field as
//! [`Encoding::fields`](super::__private::Encoding::fields) gives it.

use super::isa::Isa;

/// A type of a field of `W` bits of the ISA `I`: built from the field's bits, and naming its kind.
///
/// A field `name: Type[w]` of `#[encoding]`, with its later parts `name[w]`, takes a `Type` that implements
/// `Field<I, W>` for the sum `W` of the parts' widths; its bits are the parts' joined in pattern order.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no field type of `{I}` of {W} bits",
    label = "a field of {W} bits"
)]
pub trait Field<I: Isa, const W: u32>: Sized {
    /// The kind: what the field holds, as the ISA names it.
    const KIND: I::FieldKind;

    /// The value of the field's bits, `bits` below 2^`W`.
    fn from_bits(bits: u32) -> Self;
}

/// A field of an encoding: its name, its bits, and its kind.
#[derive(Debug)]
pub struct EncodingField<I: Isa> {
    name: &'static str,
    parts: &'static [(u32, u32)],
    kind: I::FieldKind,
}

impl<I: Isa> EncodingField<I> {
    /// The field `name` of the parts `parts`, each its lowest bit and its width in pattern order, and the kind `kind`.
    #[must_use]
    pub const fn new(name: &'static str, parts: &'static [(u32, u32)], kind: I::FieldKind) -> Self {
        Self { name, parts, kind }
    }

    /// The name, as the pattern writes it.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The parts, the highest first: each its lowest bit in the instruction (a halfword, or `hw1:hw2`) and its width.
    /// The field's value is the parts' bits joined in this order.
    #[must_use]
    pub const fn parts(&self) -> &'static [(u32, u32)] {
        self.parts
    }

    /// The kind.
    #[must_use]
    pub const fn kind(&self) -> I::FieldKind {
        self.kind
    }
}
