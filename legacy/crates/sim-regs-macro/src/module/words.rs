//! The hidden whole-word view of a model's registers, until GPDMA's engine rewrite: per register a word read
//! and a word write, for GPDMA's kept engine, which decodes and locks whole register words. The design has one cell
//! per field and no word access (model.md "Register fields"); the view goes with its last user.
//!
//! ```text
//!  GPDMA_CXCR[16] @ 0x64 { EN @ 0 rw; .. }
//!        │
//!        ▼
//!  impl Model {
//!      fn __word_gpdma_cxcr(&self, n: usize) -> u32              reads every field's cell
//!      fn __set_word_gpdma_cxcr(&mut self, n: usize, bits: u32)  writes each field, wakes
//!                                                                the readers of those it changes
//!  }
//! ```
//! A word read records a read of every field of the register; a word write stores every field present (a field a
//! parameter rules out keeps reading 0), model-side, without the field modes, and its register records the cells of
//! the fields it changed. The names start with `__`, so no published page shows them.

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};

use super::fields::{Regs, lower};
use super::list::Reg;
use super::private;

/// The `impl Model` block of the word view of the registers of `regs` that have words; nothing without registers.
pub(super) fn generate(regs: &Regs) -> TokenStream {
    if regs.is_empty() {
        return TokenStream::new();
    }
    // A register served by read methods has no word.
    let methods = (regs.words()).filter_map(|(reg, first)| Some(methods(regs, reg, first?)));
    quote! {
        // An `allow`, not an `expect`: only GPDMA's kept engine uses the word view, and the
        // macro can't see which registers a model reads whole.
        #[allow(dead_code, reason = "a word view that model code may not use")]
        impl Model { #(#methods)* }
    }
}

/// The word read and write of `reg`, whose first element has the storage index `first`.
fn methods(regs: &Regs, reg: &Reg, first: u32) -> TokenStream {
    let p = private();
    let name = lower(&reg.name);
    let (read, write) = (
        format_ident!("__word_{}", name),
        format_ident!("__set_word_{}", name),
    );
    let (param, index) = match &reg.array {
        None => {
            let at = Literal::u32_unsuffixed(first);
            (TokenStream::new(), quote!(#at))
        }
        Some((dim, _)) => {
            let table = (0..dim.count).map(|n| Literal::u32_unsuffixed(first + n));
            let ty = dim
                .index
                .as_ref()
                .map_or_else(|| quote!(usize), |t| quote!(#t));
            // A borrowed table, which the compiler promotes to a constant: an access loads one entry of it, where
            // an array value would be built on the stack at each access (as for a field path, fields.rs).
            (
                quote!(n: #ty,),
                quote!((&[#(#table),*])[#p::element::<#ty>(n)]),
            )
        }
    };
    let absent = regs.absent(reg, &quote!(self)).unwrap_or_else(|| quote!(0));
    let doc_read = format!(
        " `{}` as one word: a read of every field's cell, for GPDMA's kept engine.",
        reg.name
    );
    let doc_write = format!(
        " Writes `bits` into every field of `{}` present, model-side, for GPDMA's kept engine.",
        reg.name
    );
    quote! {
        #[doc = #doc_read]
        #[doc(hidden)]
        fn #read(&self, #param) -> u32 {
            #p::word(&self.__regs, #index)
        }

        #[doc = #doc_write]
        #[doc(hidden)]
        fn #write(&mut self, #param bits: u32) {
            let absent = #absent;
            #p::set_word(&mut self.__regs, #index, bits, absent);
        }
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
