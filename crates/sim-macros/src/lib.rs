//! The macros of instruction descriptions (specs/planned/handler-tier/descriptions.md): they translate what an ISA
//! author writes against `sim::desc` into its const IR. The generated code names `::sim::desc` and its hidden
//! `::sim::desc::__private`.
//!
//! - `#[derive(CoreState)]` on a declaration struct: a `Slot<T>` constant per field, a `RegisterFile<T>` per array
//!   field, and the slot count.
//! - `#[instruction(isa = I)]` on the `impl` of an instruction's struct: its `#[ir] fn operation(&self, isa: &I)`
//!   and its `#[encoding]` functions become the `Instruction` implementation.
//! - `#[encoding(parts...)]` on a decode function: the pattern of fixed bits and fields.
//! - `#[ir]` on a function or method: its body becomes IR, a helper's a `const fn` that adds its ops to its caller's
//!   builder, a root's (the ISA's `step` and `reset`) an `Ir` constant.
//! - `x86!(x; ...)`: x86-64 assembly into a block (specs/planned/handler-tier/translator.md), a thin wrapper over
//!   `dynasm!`; an instruction that writes the host flags only inside the ISA's flag setter.

#![forbid(unsafe_code)]

mod encoding;
mod instruction;
mod ir;
mod pattern;
mod state;
#[cfg(test)]
mod tests;
mod translate;
#[cfg(test)]
mod translation_tests;
mod x86;

use proc_macro::TokenStream;

/// The typed slots of a core state declaration.
#[proc_macro_derive(CoreState)]
pub fn core_state(input: TokenStream) -> TokenStream {
    emit(state::expand(input.into()))
}

/// An instruction: its operation and its encodings, on the `impl` of its struct.
#[proc_macro_attribute]
pub fn instruction(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(instruction::expand(attr.into(), item.into()))
}

/// An encoding's pattern, on its decode function.
#[proc_macro_attribute]
pub fn encoding(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(encoding::expand(attr.into(), item.into()))
}

/// A function or method whose body is IR.
#[proc_macro_attribute]
pub fn ir(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(ir::expand(&attr.into(), item.into()))
}

/// x86-64 assembly written into a block: `x86!(x; mov eax, Rd(r))`, `dynasm!`'s syntax; a flag-writing instruction
/// only in the scope of the ISA's flag setter.
#[proc_macro]
pub fn x86(input: TokenStream) -> TokenStream {
    emit(x86::expand(&input.into()))
}

/// The expansion, or the error at its span.
fn emit(expansion: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    expansion
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
