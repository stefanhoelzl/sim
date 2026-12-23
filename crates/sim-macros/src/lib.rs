//! The macros of instruction descriptions (specs/architecture/translator.md, "Descriptions and decoding"): they turn
//! what an ISA author writes against `sim::desc` into its decode tables' entries and the translator's lowerings. The
//! generated code names `::sim::desc` and its hidden `::sim::desc::__private`.
//!
//! - `#[instruction(isa = I)]` on the `impl` of an instruction's struct: its `#[encoding]` functions become the
//!   `Instruction` implementation, its `emit`, `effects`, and `cost` the translator's `Translation`.
//! - `#[encoding(parts...)]` on a decode function: the pattern of fixed bits and typed fields, `name: Type[width]`,
//!   a later `name[width]` joining more bits to the field; `name: Type[width] != 0b...` a SEE, the field's value whose
//!   words are another encoding's, which the decode tables give the next pattern that matches them.
//! - `x86!(x; ...)`: x86-64 assembly into a block, a thin wrapper over `dynasm!`; an instruction that writes the host
//!   flags only inside a scope of the architecture that may write them (translator.md, "The host flags").

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod encoding;
mod instruction;
mod pattern;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod translation_tests;
mod x86;

use proc_macro::TokenStream;
use proc_macro2::Span;

/// An instruction: its encodings and its translation, on the `impl` of its struct.
#[proc_macro_attribute]
pub fn instruction(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(instruction::expand(attr.into(), item.into()))
}

/// An encoding's pattern, on its decode function.
#[proc_macro_attribute]
pub fn encoding(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(encoding::expand(attr.into(), item.into()))
}

/// x86-64 assembly written into a block: `x86!(x; mov eax, Rd(r))`, `dynasm!`'s syntax; a flag-writing instruction
/// only in a scope of the architecture that may write the host flags.
#[proc_macro]
pub fn x86(input: TokenStream) -> TokenStream {
    emit(x86::expand(&input.into()))
}

/// The macros' errors, at `span`.
pub(crate) fn err<T>(span: Span, message: impl core::fmt::Display) -> syn::Result<T> {
    Err(syn::Error::new(span, message))
}

/// The expansion, or the error at its span.
fn emit(expansion: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    expansion
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
