//! `#[derive(CoreState)]`: a `Slot<T>` constant per field, a `RegisterFile<T>` per array field `[T; 16]`, in field
//! order, and the slot count. The declaration is never built; its `Debug` implementation reads its fields, so a
//! declaration has no dead fields.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Expr, Fields, Lit, Type};

use crate::translate::err;

/// The registers of a register file.
const REGISTERS: u16 = 16;

/// The derive's output for the declaration struct `input`.
pub(crate) fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let message = "`CoreState` derives on a struct with named fields";
    let Data::Struct(data) = &input.data else {
        return err(input.span(), message);
    };
    let Fields::Named(fields) = &data.fields else {
        return err(input.span(), message);
    };
    if !input.generics.params.is_empty() {
        return err(
            input.generics.span(),
            "a core state has no generic parameters",
        );
    }
    let name = &input.ident;
    let mut consts = Vec::new();
    let mut reads = Vec::new();
    let mut index: u16 = 0;
    for (field, ident) in fields
        .named
        .iter()
        .flat_map(|f| f.ident.iter().map(move |i| (f, i)))
    {
        let upper = format_ident!("{}", ident.to_string().to_uppercase(), span = ident.span());
        let doc = format!("The slot of `{ident}`.");
        consts.push(match &field.ty {
            Type::Array(array) => {
                if !matches!(&array.len, Expr::Lit(l) if matches!(&l.lit, Lit::Int(n) if n.base10_digits() == "16")) {
                    return err(array.span(), "an array field is a register file of 16 entries: `[T; 16]`");
                }
                let ty = &array.elem;
                let base = index;
                index += REGISTERS;
                quote!(#[doc = #doc] pub const #upper: ::sim::desc::RegisterFile<#ty> = ::sim::desc::RegisterFile::new(#base);)
            }
            ty => {
                let slot = index;
                index += 1;
                quote!(#[doc = #doc] pub const #upper: ::sim::desc::Slot<#ty> = ::sim::desc::Slot::new(#slot);)
            }
        });
        reads.push(quote!(.field(stringify!(#ident), &self.#ident)));
    }
    let slots = usize::from(index);
    Ok(quote! {
        impl #name { #(#consts)* }
        impl ::sim::desc::CoreState for #name {
            const SLOTS: usize = #slots;
        }
        impl ::core::fmt::Debug for #name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.debug_struct(stringify!(#name)) #(#reads)* .finish()
            }
        }
    })
}
